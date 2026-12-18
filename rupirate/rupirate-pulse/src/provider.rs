use std::sync::Arc;

use laravel::config::{Config, Env};
#[cfg(feature = "queues")]
use laravel::container::Inject;
use laravel::container::{Container, Registrar};
#[cfg(feature = "queues")]
use laravel::event::Event;
use laravel::foundation::ServiceProvider;
#[cfg(feature = "queues")]
use laravel::queue::events::JobProcessed;
#[cfg(feature = "queues")]
use laravel::queue::QueueManager;

use laravel::time::ToSpan;

use crate::config::PulseConfig;
use crate::dashboard;
use crate::pulse::Pulse;

// Laravel Rust: `migrations!` is a module-level declaration.
laravel::db::migrations!(fn migrations = "database/migrations");
#[cfg(feature = "queues")]
laravel::db::migrations!(fn queue_migrations = "database/queue_migrations");

/// Entry point for the pulse package.
///
/// Install it in an application with:
///
/// ```ignore
/// Application::configure().with_providers(|providers| {
///     providers.add(rupirate::pulse::PulseServiceProvider);
/// })
/// ```
///
/// Then run `migrate` once for the `pulse_aggregates` table (and
/// `pulse_job_metrics` with the `queues` feature) and attach the
/// `record_pulse` middleware to the routes you want measured.
/// The provider:
///
/// - discovers the `PULSE_*` configuration and registers one
///   [`Pulse`],
/// - registers the migrations and the `pulse:prune` and
///   `pulse:summary` commands,
/// - with the `queues` feature, listens to the framework
///   `JobProcessed` event once for slow jobs and throughput
///   metrics, logging and swallowing recording failures so
///   monitoring never fails a job,
/// - at boot registers the slow-query listener on the framework
///   database listener (the `queries` feature), hands the queues
///   card the queue manager, and starts the background flush
///   loop, so every process that records (web, worker, console)
///   also persists its buffer without writing on the request
///   path,
/// - and registers the dashboard routes only when
///   `PULSE_DASHBOARD_ENABLED=true`. Every dashboard route still
///   requires the `X-Pulse-Token` header; with no token set, the
///   dashboard refuses everyone.
///
/// A bad setting fails the boot with a clear message.
pub struct PulseServiceProvider;

impl ServiceProvider for PulseServiceProvider {
    fn config(&self, config: &mut Config, env: &Env) {
        config.discover(env!("CARGO_CRATE_NAME"), env);
    }

    fn register(&self, app: &mut Registrar) {
        let config = app.config().section::<PulseConfig>().clone();
        if let Err(error) = config.validate() {
            panic!("invalid pulse configuration: {error}");
        }
        app.instance_as::<Pulse>(Arc::new(Pulse::new(config.clone())));
        app.migrations().add(migrations());
        #[cfg(feature = "queues")]
        app.migrations().add(queue_migrations());
        app.commands()
            .add::<crate::commands::Prune>()
            .add::<crate::commands::Summary>();
        #[cfg(feature = "queues")]
        app.events().listen(record_processed);
        if config.dashboard_enabled {
            let prefix = config.prefix().to_owned();
            // Token-authenticated, no session: register outside
            // the web group so CSRF middleware does not block API
            // clients presenting the custom token header.
            app.routing().routes(move |routes| {
                dashboard::routes(routes, &prefix);
            });
        }
    }

    async fn boot(&self, app: &Container) -> laravel::Result<()> {
        let Ok(pulse) = app.resolve::<Pulse>().await else {
            return Ok(());
        };
        if pulse.config().enabled {
            // The framework query listener: every successful query
            // with its elapsed time and SQL. The recorder compares
            // the threshold first and never reads bindings.
            #[cfg(feature = "queries")]
            laravel::db::listen(pulse.slow_queries().listener());
            start_flush_loop((*pulse).clone());
        }
        #[cfg(feature = "queues")]
        match app.resolve::<QueueManager>().await {
            Ok(manager) => pulse.set_queue_manager(manager),
            Err(error) => {
                log::warn!("pulse could not resolve the queue manager: {error}");
            }
        }
        Ok(())
    }
}

/// Record one job attempt: the slow tail into the buffer and the
/// throughput bucket into `pulse_job_metrics`, from the one
/// listener. Failures are logged, never propagated: a metrics
/// table problem must not fail the job being monitored.
#[cfg(feature = "queues")]
async fn record_processed(event: Event<JobProcessed>, pulse: Inject<Pulse>) {
    pulse.slow_jobs().record(&event);
    if let Err(error) = pulse.job_metrics().record(&event).await {
        log::warn!(
            "pulse could not record a {} attempt on {}:{}: {error}",
            event.job.name,
            event.job.connection,
            event.job.queue
        );
    }
}

/// Flush the buffer on the configured interval from a background
/// task the framework waits for at shutdown. Without it, a worker
/// process would record slow jobs into a buffer nobody persists.
/// Admission failure (a custom runtime, a shutting-down app) is
/// logged and recording stays fail-open: dashboard reads and
/// `pulse.flush()` still flush on demand.
fn start_flush_loop(pulse: Pulse) {
    let interval = pulse.config().flush_seconds.clamp(1, 3600) as i64;
    let started = laravel::task::background(async move {
        loop {
            laravel::task::sleep(interval.seconds()).await;
            if pulse.buffered() > 0 {
                if let Err(error) = pulse.flush().await {
                    log::warn!("pulse could not flush recorded entries: {error}");
                }
            }
        }
    });
    if let Err(error) = started {
        log::warn!("pulse could not start its flush loop: {error}");
    }
}
