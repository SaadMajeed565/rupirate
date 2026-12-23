//! Scheduled-task monitoring: explicit registration, run
//! recording from the framework scheduler events, missed and
//! late detection against injected times, aggregation, and
//! pruning.
#![cfg(feature = "schedule")]

use laravel::testing::{MakesConsoleRequests, MakesHttpRequests};
use laravel::Application;
use rupirate_pulse::{Pulse, PulseServiceProvider, TaskState};

const TOKEN: &str = "test-pulse-token-123456";
// 2026-12-21 00:00:00 UTC, a Monday.
const MONDAY: i64 = 1_797_811_200;

fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .with_env("SESSION_DRIVER", "memory")
        .with_env("PULSE_DASHBOARD_ENABLED", "true")
        .with_env("PULSE_ACCESS_TOKEN", TOKEN)
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PulseServiceProvider);
        })
        .with_schedule(|schedule, _| {
            schedule.call(|| async {}).name("heartbeat").every_minute();
            schedule
                .call(|| async { Err::<(), _>(laravel::Error::msg("boom")) })
                .name("always-fails")
                .every_minute();
        })
        .create()
}

#[laravel::test(app = create)]
async fn registered_task_reports_missed_then_ok(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks();
    tasks
        .monitor("emails:send")
        .cron("0 8 * * *")
        .register_at(MONDAY)
        .await
        .unwrap();

    // Before 08:00 the task is pending with a known next run.
    let pending = tasks
        .find_at("emails:send", MONDAY + 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(pending.state, TaskState::Pending);
    assert_eq!(pending.next_expected_at, Some(MONDAY + 8 * 3600));
    assert_eq!(pending.last_outcome, "never");

    // Inside the grace period it is due; past it, missed.
    let due = tasks
        .find_at("emails:send", MONDAY + 8 * 3600 + 120)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(due.state, TaskState::Due);
    let missed = tasks
        .find_at("emails:send", MONDAY + 8 * 3600 + 360)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(missed.state, TaskState::Missed);
    assert_eq!(missed.expected_at, Some(MONDAY + 8 * 3600));

    // A run that starts twenty minutes late is late, not missed,
    // and its lateness is recorded.
    tasks
        .record_start_at("emails:send", Some("0 8 * * *"), MONDAY + 8 * 3600 + 1200)
        .await
        .unwrap();
    tasks
        .record_finish_at(
            "emails:send",
            Some("0 8 * * *"),
            true,
            45_000,
            Some(0),
            MONDAY + 8 * 3600 + 1245,
        )
        .await
        .unwrap();
    let done = tasks
        .find_at("emails:send", MONDAY + 12 * 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(done.state, TaskState::Ok);
    assert_eq!(done.last_outcome, "succeeded");
    assert_eq!(done.last_duration_ms, Some(45_000));
    assert_eq!(done.last_lateness_seconds, Some(1200));
    assert!(done.last_run_late);
    assert_eq!(done.runs, 1);
    assert_eq!(done.failures, 0);
    assert_eq!(done.next_expected_at, Some(MONDAY + 86_400 + 8 * 3600));

    // The next day is owed again.
    let missed_again = tasks
        .find_at("emails:send", MONDAY + 86_400 + 9 * 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(missed_again.state, TaskState::Missed);
}

#[laravel::test(app = create)]
async fn failure_and_skip_recording(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks();
    tasks
        .monitor("reports:generate")
        .cron("0 6 * * *")
        .grace_seconds(600)
        .register_at(MONDAY)
        .await
        .unwrap();

    tasks
        .record_finish_at(
            "reports:generate",
            Some("0 6 * * *"),
            false,
            2_000,
            Some(1),
            MONDAY + 6 * 3600 + 2,
        )
        .await
        .unwrap();
    let failed = tasks
        .find_at("reports:generate", MONDAY + 7 * 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(failed.state, TaskState::Failed);
    assert_eq!(failed.last_exit_code, Some(1));
    assert_eq!(failed.failures, 1);
    // A finish with no recorded start still proves the run.
    assert_eq!(failed.last_started_at, Some(MONDAY + 6 * 3600));

    // A skip covers its expected time: no missed report for a
    // task a predicate held back.
    tasks
        .record_skip_at(
            "reports:generate",
            Some("0 6 * * *"),
            MONDAY + 86_400 + 6 * 3600,
        )
        .await
        .unwrap();
    let skipped = tasks
        .find_at("reports:generate", MONDAY + 86_400 + 12 * 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(skipped.state, TaskState::Failed);
    assert_eq!(skipped.skips, 1);
}

#[laravel::test(app = create)]
async fn interval_tasks_and_auto_registration(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks();
    tasks
        .monitor("cache:warm")
        .every_seconds(3600)
        .register_at(MONDAY)
        .await
        .unwrap();
    assert_eq!(
        tasks
            .find_at("cache:warm", MONDAY + 1800)
            .await
            .unwrap()
            .unwrap()
            .state,
        TaskState::Pending
    );
    assert_eq!(
        tasks
            .find_at("cache:warm", MONDAY + 3600 + 400)
            .await
            .unwrap()
            .unwrap()
            .state,
        TaskState::Missed
    );

    // An interval run starting past its deadline is late
    // against the previous start, not against registration.
    tasks
        .record_start_at("cache:warm", None, MONDAY + 3600)
        .await
        .unwrap();
    tasks
        .record_finish_at("cache:warm", None, true, 1000, Some(0), MONDAY + 3601)
        .await
        .unwrap();
    tasks
        .record_start_at("cache:warm", None, MONDAY + 7200 + 900)
        .await
        .unwrap();
    tasks
        .record_finish_at("cache:warm", None, true, 1000, Some(0), MONDAY + 7200 + 901)
        .await
        .unwrap();
    let warm = tasks
        .find_at("cache:warm", MONDAY + 7200 + 901)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(warm.last_lateness_seconds, Some(900));
    assert!(warm.last_run_late);

    // An unregistered task is learned from its first run,
    // expression included, and judged from then on.
    tasks
        .record_finish_at(
            "inspire",
            Some("0 * * * *"),
            true,
            100,
            Some(0),
            MONDAY + 3600,
        )
        .await
        .unwrap();
    let learned = tasks
        .find_at("inspire", MONDAY + 3600)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(learned.expression.as_deref(), Some("0 * * * *"));
    assert_eq!(learned.state, TaskState::Ok);
    assert_eq!(learned.next_expected_at, Some(MONDAY + 7200));
    assert_eq!(
        tasks
            .find_at("inspire", MONDAY + 7200 + 400)
            .await
            .unwrap()
            .unwrap()
            .state,
        TaskState::Missed
    );
}

#[laravel::test(app = create)]
async fn registration_validates_and_keeps_history(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks();

    assert!(tasks.monitor("x").register_at(MONDAY).await.is_err());
    assert!(tasks
        .monitor("x")
        .cron("not a cron")
        .register_at(MONDAY)
        .await
        .is_err());
    assert!(tasks
        .monitor("x")
        .every_seconds(0)
        .register_at(MONDAY)
        .await
        .is_err());
    assert!(tasks
        .monitor("x")
        .cron("0 8 * * *")
        .grace_seconds(-1)
        .register_at(MONDAY)
        .await
        .is_err());

    tasks
        .monitor("invoices:sync")
        .cron("0 8 * * *")
        .register_at(MONDAY)
        .await
        .unwrap();
    tasks
        .record_finish_at(
            "invoices:sync",
            Some("0 8 * * *"),
            true,
            500,
            Some(0),
            MONDAY + 8 * 3600,
        )
        .await
        .unwrap();
    // Re-registering with a new schedule keeps the run history.
    tasks
        .monitor("invoices:sync")
        .cron("0 9 * * *")
        .register_at(MONDAY + 86_400)
        .await
        .unwrap();
    let task = tasks
        .find_at("invoices:sync", MONDAY + 86_400)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(task.expression.as_deref(), Some("0 9 * * *"));
    assert_eq!(task.runs, 1);
    assert_eq!(task.registered_at, MONDAY);
}

#[laravel::test(app = create)]
async fn history_aggregates_and_pruning_keeps_waiting_tasks(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks();

    // A daily task last seen 30 days before the prune moment is
    // stale; a monthly task still waiting for its next run is not.
    tasks
        .monitor("daily:gone")
        .cron("0 8 * * *")
        .register_at(MONDAY)
        .await
        .unwrap();
    tasks
        .monitor("monthly:waiting")
        .cron("0 8 1 * *")
        .register_at(MONDAY)
        .await
        .unwrap();
    tasks
        .record_finish_at(
            "daily:gone",
            Some("0 8 * * *"),
            true,
            100,
            Some(0),
            MONDAY + 8 * 3600,
        )
        .await
        .unwrap();
    tasks
        .record_finish_at(
            "daily:gone",
            Some("0 8 * * *"),
            false,
            100,
            Some(1),
            MONDAY + 86_400 + 8 * 3600,
        )
        .await
        .unwrap();

    // Run history aggregates into pulse_aggregates like every
    // other signal.
    let buckets = pulse.aggregates().buckets(MONDAY).await.unwrap();
    let runs: i64 = buckets
        .iter()
        .filter(|bucket| bucket.kind == "scheduled_task")
        .map(|bucket| bucket.count)
        .sum();
    let failures: i64 = buckets
        .iter()
        .filter(|bucket| bucket.kind == "scheduled_task_failed")
        .map(|bucket| bucket.count)
        .sum();
    assert_eq!(runs, 2);
    assert_eq!(failures, 1);

    // Prune 10 days after registration, inside the monthly
    // task's wait but past the 7-day retention for both rows.
    let pruned = tasks.prune_at(MONDAY + 10 * 86_400).await.unwrap();
    assert_eq!(pruned, 1);
    assert!(tasks.find_at("daily:gone", MONDAY).await.unwrap().is_none());
    assert!(tasks
        .find_at("monthly:waiting", MONDAY)
        .await
        .unwrap()
        .is_some());
}

#[laravel::test(app = create)]
async fn scheduler_events_record_real_runs(app: Application) {
    app.command("schedule:run").await.assert_failed();
    let pulse = app.resolve::<Pulse>().await;
    let tasks = pulse.scheduled_tasks().list().await.unwrap();
    let heartbeat = tasks.iter().find(|task| task.name == "heartbeat").unwrap();
    assert_eq!(heartbeat.last_outcome, "succeeded");
    assert_eq!(heartbeat.expression.as_deref(), Some("* * * * *"));
    assert_eq!(heartbeat.runs, 1);
    let failing = tasks
        .iter()
        .find(|task| task.name == "always-fails")
        .unwrap();
    assert_eq!(failing.last_outcome, "failed");
    assert_eq!(failing.failures, 1);
    assert_eq!(failing.state, TaskState::Failed);
}

#[laravel::test(app = create)]
async fn dashboard_shows_scheduled_tasks(app: Application) {
    let pulse = app.resolve::<Pulse>().await;
    pulse
        .scheduled_tasks()
        .monitor("emails:send")
        .cron("0 8 * * *")
        .register()
        .await
        .unwrap();

    let summary = app
        .get("/pulse/api/summary")
        .header("x-pulse-token", TOKEN)
        .await;
    summary.assert_ok();
    assert!(
        summary.text().contains("scheduled_tasks"),
        "{}",
        summary.text()
    );
    assert!(summary.text().contains("emails:send"), "{}", summary.text());

    let page = app.get("/pulse").header("x-pulse-token", TOKEN).await;
    page.assert_ok();
    assert!(page.text().contains("Scheduled tasks"), "{}", page.text());
    assert!(page.text().contains("emails:send"), "{}", page.text());
}
