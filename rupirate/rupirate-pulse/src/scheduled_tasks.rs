//! Scheduled-task monitoring: last run, outcome, and missed runs.
//!
//! The framework scheduler dispatches an event as each task
//! starts, finishes, and is skipped, and each event carries the
//! task name and its five-field cron expression. What the
//! framework does not expose is the schedule itself: there is no
//! registry a package can enumerate, so pulse cannot list tasks
//! that have never run unless the application registers them.
//! Registration is therefore explicit, one call per task, and it
//! is what makes a task that never fires visible as missed
//! instead of absent. A task nobody registered still appears
//! after its first run, learned from its events, expression
//! included.
//!
//! State lives in `pulse_scheduled_tasks`, one row per task,
//! because the scheduler runs in its own process and the
//! dashboard reads from another. Run history aggregates into
//! `pulse_aggregates` like every other signal, so pruning bounds
//! it. Recording failures are logged and swallowed by the
//! provider listeners: monitoring must never fail the task it
//! monitors, and a listener error would fail `schedule:run`.

use laravel::db;
use laravel::schedule::events::{
    ScheduledTaskFinished, ScheduledTaskSkipped, ScheduledTaskStarting,
};
use laravel::schedule::{TaskInfo, TaskResult};

use crate::aggregates::{kind, now};
use crate::config::PulseConfig;
use crate::cron::Cron;
use crate::error::PulseError;
use crate::pulse::Pulse;
use crate::sanitize::sanitize_text;

/// Most tasks one dashboard read evaluates. Registration and
/// recording refuse new tasks past this, so hostile task names
/// cannot mint unbounded rows.
const MAX_TASKS: i64 = 1000;

/// How a scheduled task stands right now.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "lowercase")]
pub enum TaskState {
    /// Registered, not yet due, and never run.
    Pending,
    /// Ran for its latest expected time and finished cleanly.
    Ok,
    /// A run is in progress.
    Running,
    /// An expected time has passed within the grace period and
    /// no run has started for it yet.
    Due,
    /// An expected time passed beyond the grace period with no
    /// run and no recorded skip for it.
    Missed,
    /// The last run failed and nothing newer is due.
    Failed,
    /// Pulse cannot evaluate the schedule: no expression or
    /// interval is registered, or the expression cannot be read.
    /// Runs still record; only the expectation is unknown.
    Unknown,
}

/// One scheduled task and how it stands, for a dashboard card.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ScheduledTask {
    /// Task name, as registered or as the scheduler reports it.
    pub name: String,
    /// Five-field cron expression in UTC, when the task runs on
    /// one.
    pub expression: Option<String>,
    /// Interval between expected runs, in seconds, when the task
    /// runs on an interval instead of a cron expression.
    pub interval_seconds: Option<i64>,
    /// How long past an expected time a run may start before the
    /// task counts as missed, in seconds.
    pub grace_seconds: i64,
    /// How the task stands at the moment of the read.
    pub state: TaskState,
    /// When the task was first registered or first seen running,
    /// Unix seconds.
    pub registered_at: i64,
    /// When the last run started, Unix seconds.
    pub last_started_at: Option<i64>,
    /// When the last run finished, Unix seconds.
    pub last_finished_at: Option<i64>,
    /// How long the last finished run took, milliseconds.
    pub last_duration_ms: Option<i64>,
    /// The last run's outcome: `never`, `running`, `succeeded`,
    /// or `failed`.
    pub last_outcome: String,
    /// The last finished run's exit code, when it has one.
    pub last_exit_code: Option<i64>,
    /// How late the last run started against its expected time,
    /// in seconds. Zero when it started on time.
    pub last_lateness_seconds: Option<i64>,
    /// Whether the last run started past its grace period. A
    /// late run is not a missed run, but it is the warning
    /// before one.
    pub last_run_late: bool,
    /// Finished runs recorded.
    pub runs: i64,
    /// Finished runs that failed.
    pub failures: i64,
    /// Due runs the scheduler skipped: a `when` or `skip`
    /// predicate, another runner, or an overlap lock. A skip
    /// covers its expected time, so a skipped task is not
    /// reported missed for it.
    pub skips: i64,
    /// When the scheduler last skipped a due run, Unix seconds.
    pub last_skipped_at: Option<i64>,
    /// The next expected run, Unix seconds. For an interval task
    /// that is overdue this is the expected time already past.
    pub next_expected_at: Option<i64>,
    /// The latest expected time the task is due or missed for,
    /// when it is either.
    pub expected_at: Option<i64>,
}

/// One stored row, as written.
#[derive(Debug, Clone, db::FromRow)]
struct TaskRow {
    name: String,
    expression: Option<String>,
    interval_seconds: Option<i64>,
    grace_seconds: i64,
    registered_at: i64,
    last_seen_at: i64,
    last_started_at: Option<i64>,
    last_finished_at: Option<i64>,
    last_duration_ms: Option<i64>,
    last_outcome: String,
    last_exit_code: Option<i64>,
    last_lateness_seconds: Option<i64>,
    runs: i64,
    failures: i64,
    skips: i64,
    last_skipped_at: Option<i64>,
}

/// Declaring one task to monitor, from
/// [`ScheduledTasks::monitor`]. Set exactly one schedule, a cron
/// expression or an interval, then register.
#[derive(Clone)]
pub struct MonitorTask {
    tasks: ScheduledTasks,
    name: String,
    expression: Option<String>,
    interval_seconds: Option<i64>,
    grace_seconds: Option<i64>,
}

impl MonitorTask {
    /// Expect the task on a five-field cron expression in UTC,
    /// the same expression the framework scheduler runs it on.
    #[must_use]
    pub fn cron(mut self, expression: impl Into<String>) -> Self {
        self.expression = Some(expression.into());
        self.interval_seconds = None;
        self
    }

    /// Expect the task every `seconds`, counted from its last
    /// start, or from registration before its first run. For
    /// recurring work the cron scheduler does not drive, such as
    /// a tick or an external timer.
    #[must_use]
    pub fn every_seconds(mut self, seconds: i64) -> Self {
        self.interval_seconds = Some(seconds);
        self.expression = None;
        self
    }

    /// How long past an expected time a run may start before the
    /// task counts as missed. Defaults to
    /// `PULSE_SCHEDULE_GRACE_SECONDS`.
    #[must_use]
    pub fn grace_seconds(mut self, seconds: i64) -> Self {
        self.grace_seconds = Some(seconds);
        self
    }

    /// Register the task, or update its schedule and grace when
    /// it is already registered. Idempotent: call it at boot in
    /// every process, beside the schedule definition, so a task
    /// that never fires is visible as missed rather than absent.
    /// Run history is kept across re-registration.
    ///
    /// # Errors
    ///
    /// [`PulseError::InvalidInput`] when no schedule is set, the
    /// expression cannot be read, or a value is out of range; a
    /// framework error when the table cannot be written.
    pub async fn register(self) -> laravel::Result<()> {
        self.register_at(now()).await
    }

    /// Register as of an explicit time, for tests.
    ///
    /// # Errors
    ///
    /// As [`MonitorTask::register`].
    pub async fn register_at(self, at_unix_seconds: i64) -> laravel::Result<()> {
        let grace = self
            .grace_seconds
            .unwrap_or(self.tasks.config.schedule_grace_seconds);
        if !(0..=604_800).contains(&grace) {
            return Err(PulseError::InvalidInput(
                "the grace period must be between 0 and 604800 seconds".to_owned(),
            )
            .into_laravel_error());
        }
        let expression = match (&self.expression, self.interval_seconds) {
            (Some(expression), None) => {
                Cron::parse(expression).map_err(|error| {
                    PulseError::InvalidInput(format!("the cron expression cannot be read: {error}"))
                        .into_laravel_error()
                })?;
                let trimmed = expression.trim();
                if trimmed.chars().count() > 64 {
                    return Err(PulseError::InvalidInput(
                        "the cron expression is longer than 64 characters".to_owned(),
                    )
                    .into_laravel_error());
                }
                Some(trimmed.to_owned())
            }
            (None, Some(interval)) => {
                if !(1..=31_536_000).contains(&interval) {
                    return Err(PulseError::InvalidInput(
                        "the interval must be between 1 and 31536000 seconds".to_owned(),
                    )
                    .into_laravel_error());
                }
                None
            }
            _ => {
                return Err(PulseError::InvalidInput(
                    "set exactly one schedule: cron(...) or every_seconds(...)".to_owned(),
                )
                .into_laravel_error())
            }
        };
        let name = task_name(&self.name);
        self.tasks
            .upsert_registration(
                &name,
                expression.as_deref(),
                self.interval_seconds,
                grace,
                at_unix_seconds,
            )
            .await
    }
}

/// Scheduled-task monitoring: registration, run recording, and
/// the status card.
///
/// Reach it through
/// [`Pulse::scheduled_tasks`](crate::Pulse::scheduled_tasks).
/// The provider listens to the framework scheduler events, so
/// runs record themselves in the `schedule:run` process.
/// Register each task explicitly so a task that never runs is
/// reported missed instead of missing:
///
/// ```ignore
/// pulse
///     .scheduled_tasks()
///     .monitor("emails:send")
///     .cron("0 8 * * *")
///     .register()
///     .await?;
/// ```
///
/// Name the task with `Task::name` in the schedule definition
/// and register the same name here. Without a name the scheduler
/// reports a command task by its full command line, arguments
/// included, and the two spellings will not meet.
#[derive(Clone)]
pub struct ScheduledTasks {
    pulse: Pulse,
    config: PulseConfig,
}

impl ScheduledTasks {
    /// Build over a pulse instance.
    #[must_use]
    pub fn new(pulse: Pulse) -> Self {
        let config = pulse.config().clone();
        Self { pulse, config }
    }

    /// Declare a task to monitor.
    #[must_use]
    pub fn monitor(&self, name: impl Into<String>) -> MonitorTask {
        MonitorTask {
            tasks: self.clone(),
            name: name.into(),
            expression: None,
            interval_seconds: None,
            grace_seconds: None,
        }
    }

    fn recording(&self) -> bool {
        self.config.enabled && self.config.schedule_recording_enabled
    }

    /// Record a task starting, from the framework event.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written. The
    /// provider listener logs and swallows it.
    pub async fn record_start(&self, event: &ScheduledTaskStarting) -> laravel::Result<()> {
        self.record_start_at(&event.task.name, Some(&event.task.expression), now())
            .await
    }

    /// Record a task finishing, from the framework event. A
    /// failed task also dispatches a failed event after this
    /// one; pulse records the finish once, here, so failures
    /// never double count. A predicate or lock failure dispatches
    /// only the failed event and records no run: the task did not
    /// run, and missed detection says so.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written. The
    /// provider listener logs and swallows it.
    pub async fn record_finish(&self, event: &ScheduledTaskFinished) -> laravel::Result<()> {
        self.record_result(&event.result).await
    }

    /// Record a due task the scheduler skipped, from the
    /// framework event.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written. The
    /// provider listener logs and swallows it.
    pub async fn record_skip(&self, event: &ScheduledTaskSkipped) -> laravel::Result<()> {
        self.record_skip_at(&event.task.name, Some(&event.task.expression), now())
            .await
    }

    async fn record_result(&self, result: &TaskResult) -> laravel::Result<()> {
        let duration_ms = i64::try_from(result.duration.as_millis()).unwrap_or(i64::MAX);
        self.record_finish_at(
            &result.task.name,
            Some(&result.task.expression),
            result.succeeded(),
            duration_ms,
            result.exit_code.map(i64::from),
            now(),
        )
        .await
    }

    /// Record one start with explicit fields and time, for
    /// custom schedulers and tests. An unregistered task is
    /// registered on the spot with the expression given, so its
    /// next expected run is known from its first run on.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn record_start_at(
        &self,
        name: &str,
        expression: Option<&str>,
        at_unix_seconds: i64,
    ) -> laravel::Result<()> {
        if !self.recording() {
            return Ok(());
        }
        let name = task_name(name);
        let expression = expression.and_then(clean_expression);
        let expression = expression.as_deref();
        self.ensure_row(&name, expression, at_unix_seconds).await?;
        let at = at_unix_seconds;
        // Lateness is judged now, while the stored start is
        // still the previous run's: an interval deadline counts
        // from that start, and after this update it would count
        // from this run itself.
        let lateness = self
            .row(&name)
            .await?
            .and_then(|row| expected_before(&row, at))
            .map(|expected| at.saturating_sub(expected).max(0));
        db::query!(
            "UPDATE pulse_scheduled_tasks SET last_started_at = {at}, last_outcome = 'running', last_lateness_seconds = {lateness}, last_seen_at = {at}, expression = COALESCE(expression, {expression}), updated_at = CURRENT_TIMESTAMP WHERE name = {name}"
        )
        .update()
        .await
        .map(|_| ())
    }

    /// Record one finish with explicit fields and time, for
    /// custom schedulers and tests.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn record_finish_at(
        &self,
        name: &str,
        expression: Option<&str>,
        succeeded: bool,
        duration_ms: i64,
        exit_code: Option<i64>,
        at_unix_seconds: i64,
    ) -> laravel::Result<()> {
        if !self.recording() {
            return Ok(());
        }
        let name = task_name(name);
        let expression = expression.and_then(clean_expression);
        let expression = expression.as_deref();
        self.ensure_row(&name, expression, at_unix_seconds).await?;
        let row = self.row(&name).await?;
        let duration_ms = duration_ms.clamp(0, 86_400_000);
        // A finish with no recorded start for this run still
        // proves a run happened: its start is the finish minus
        // the duration, so missed detection judges the real run.
        let started = match row.as_ref().and_then(|row| row.last_started_at) {
            Some(started)
                if row
                    .as_ref()
                    .is_some_and(|row| row.last_outcome == "running")
                    || started >= at_unix_seconds.saturating_sub(duration_ms / 1000 + 1) =>
            {
                started
            }
            _ => at_unix_seconds.saturating_sub(duration_ms / 1000),
        };
        // A recorded start already judged its lateness. A
        // finish with no start judges it here.
        let lateness = match row.as_ref() {
            Some(row) if row.last_outcome == "running" => row.last_lateness_seconds,
            _ => row
                .as_ref()
                .and_then(|row| expected_before(row, started))
                .map(|expected| started.saturating_sub(expected).max(0)),
        };
        let outcome = if succeeded { "succeeded" } else { "failed" };
        let failures = i64::from(!succeeded);
        let at = at_unix_seconds;
        // Transaction-wrapped: runs/failures are relative.
        db::transaction(async |tx| {
            db::query!(
                tx,
                "UPDATE pulse_scheduled_tasks SET last_started_at = {started}, last_finished_at = {at}, last_duration_ms = {duration_ms}, last_outcome = {outcome}, last_exit_code = {exit_code}, last_lateness_seconds = {lateness}, runs = runs + 1, failures = failures + {failures}, last_seen_at = {at}, expression = COALESCE(expression, {expression}), updated_at = CURRENT_TIMESTAMP WHERE name = {name}"
            )
            .update()
            .await
        })
        .await?;
        // History aggregates like every other signal, bounded by
        // keys times minutes kept and pruned with the rest. It
        // writes directly, as job metrics do: the scheduler
        // process exits when its tasks finish, and a buffered
        // entry could die with it.
        let mut entries = vec![crate::aggregates::PendingEntry {
            kind: kind::SCHEDULED_TASK,
            key: name.clone(),
            duration_ms,
            at,
        }];
        if !succeeded {
            entries.push(crate::aggregates::PendingEntry {
                kind: kind::SCHEDULED_TASK_FAILED,
                key: name,
                duration_ms: 0,
                at,
            });
        }
        self.pulse.aggregates().record(&entries).await
    }

    /// Record one skip with explicit fields and time, for custom
    /// schedulers and tests.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn record_skip_at(
        &self,
        name: &str,
        expression: Option<&str>,
        at_unix_seconds: i64,
    ) -> laravel::Result<()> {
        if !self.recording() {
            return Ok(());
        }
        let name = task_name(name);
        let expression = expression.and_then(clean_expression);
        let expression = expression.as_deref();
        self.ensure_row(&name, expression, at_unix_seconds).await?;
        let at = at_unix_seconds;
        db::transaction(async |tx| {
            db::query!(
                tx,
                "UPDATE pulse_scheduled_tasks SET skips = skips + 1, last_skipped_at = {at}, last_seen_at = {at}, expression = COALESCE(expression, {expression}), updated_at = CURRENT_TIMESTAMP WHERE name = {name}"
            )
            .update()
            .await
        })
        .await
        .map(|_| ())
    }

    /// Every monitored task and how it stands now, missed and
    /// failed first, then by name.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn list(&self) -> laravel::Result<Vec<ScheduledTask>> {
        self.list_at(now()).await
    }

    /// Every monitored task as of an explicit time, for tests
    /// and for judging a past moment.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn list_at(&self, at_unix_seconds: i64) -> laravel::Result<Vec<ScheduledTask>> {
        let limit = MAX_TASKS;
        let rows: Vec<TaskRow> = db::query!(
            "SELECT name, expression, interval_seconds, grace_seconds, registered_at, last_seen_at, last_started_at, last_finished_at, last_duration_ms, last_outcome, last_exit_code, last_lateness_seconds, runs, failures, skips, last_skipped_at FROM pulse_scheduled_tasks ORDER BY name ASC LIMIT {limit}"
        )
        .select_as::<TaskRow>()
        .await?;
        let mut tasks: Vec<ScheduledTask> = rows
            .iter()
            .map(|row| evaluate(row, at_unix_seconds))
            .collect();
        tasks.sort_by_key(|task| (state_rank(task.state), task.name.clone()));
        Ok(tasks)
    }

    /// One task by name, as it stands now.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn find(&self, name: &str) -> laravel::Result<Option<ScheduledTask>> {
        self.find_at(name, now()).await
    }

    /// One task by name as of an explicit time.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be read.
    pub async fn find_at(
        &self,
        name: &str,
        at_unix_seconds: i64,
    ) -> laravel::Result<Option<ScheduledTask>> {
        Ok(self
            .row(&task_name(name))
            .await?
            .map(|row| evaluate(&row, at_unix_seconds)))
    }

    /// Delete tasks nobody has registered, run, or skipped within
    /// the configured retention, and whose next expected run is
    /// also past. A monthly task waiting for its next run is
    /// kept however old its last run is; a task removed from the
    /// application goes stale and is pruned. Run history in
    /// `pulse_aggregates` prunes with the other aggregates.
    /// Returns rows removed. Run by `pulse:prune`.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn prune(&self) -> laravel::Result<u64> {
        self.prune_at(now()).await
    }

    /// Prune as of an explicit time, for tests.
    ///
    /// # Errors
    ///
    /// A framework error when the table cannot be written.
    pub async fn prune_at(&self, at_unix_seconds: i64) -> laravel::Result<u64> {
        let cutoff = at_unix_seconds
            .saturating_sub(i64::from(self.config.retention_days).saturating_mul(86_400));
        let rows: Vec<TaskRow> = db::query!(
            "SELECT name, expression, interval_seconds, grace_seconds, registered_at, last_seen_at, last_started_at, last_finished_at, last_duration_ms, last_outcome, last_exit_code, last_lateness_seconds, runs, failures, skips, last_skipped_at FROM pulse_scheduled_tasks WHERE last_seen_at < {cutoff}"
        )
        .select_as::<TaskRow>()
        .await?;
        let mut pruned = 0;
        for row in rows {
            // Keep a task still waiting for its next expected
            // run: silence between runs is its schedule, not
            // staleness. A task already due or missed, with
            // nothing seen within retention, was removed from
            // the application or its scheduler stopped; either
            // way the row has said what it can.
            let judged = evaluate(&row, at_unix_seconds);
            let waiting = matches!(
                judged.state,
                TaskState::Pending | TaskState::Ok | TaskState::Running | TaskState::Failed
            ) && judged
                .next_expected_at
                .is_some_and(|next| next > at_unix_seconds);
            if row.last_seen_at >= cutoff || waiting {
                continue;
            }
            let name = &row.name;
            pruned += db::query!("DELETE FROM pulse_scheduled_tasks WHERE name = {name}")
                .delete()
                .await?;
        }
        Ok(pruned)
    }

    async fn row(&self, name: &str) -> laravel::Result<Option<TaskRow>> {
        let rows: Vec<TaskRow> = db::query!(
            "SELECT name, expression, interval_seconds, grace_seconds, registered_at, last_seen_at, last_started_at, last_finished_at, last_duration_ms, last_outcome, last_exit_code, last_lateness_seconds, runs, failures, skips, last_skipped_at FROM pulse_scheduled_tasks WHERE name = {name} LIMIT 1"
        )
        .select_as::<TaskRow>()
        .await?;
        Ok(rows.into_iter().next())
    }

    async fn upsert_registration(
        &self,
        name: &str,
        expression: Option<&str>,
        interval_seconds: Option<i64>,
        grace_seconds: i64,
        at: i64,
    ) -> laravel::Result<()> {
        let updated = db::query!(
            "UPDATE pulse_scheduled_tasks SET expression = {expression}, interval_seconds = {interval_seconds}, grace_seconds = {grace_seconds}, last_seen_at = {at}, updated_at = CURRENT_TIMESTAMP WHERE name = {name}"
        )
        .update()
        .await?;
        if updated > 0 {
            return Ok(());
        }
        self.check_capacity().await?;
        let inserted = db::query!(
            "INSERT INTO pulse_scheduled_tasks (name, expression, interval_seconds, grace_seconds, registered_at, last_seen_at, last_outcome, runs, failures, skips, created_at, updated_at) VALUES ({name}, {expression}, {interval_seconds}, {grace_seconds}, {at}, {at}, 'never', 0, 0, 0, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
        )
        .insert()
        .await;
        match inserted {
            Ok(_) => Ok(()),
            // Another process registered it first; update that row.
            Err(error) => {
                let updated = db::query!(
                    "UPDATE pulse_scheduled_tasks SET expression = {expression}, interval_seconds = {interval_seconds}, grace_seconds = {grace_seconds}, last_seen_at = {at}, updated_at = CURRENT_TIMESTAMP WHERE name = {name}"
                )
                .update()
                .await?;
                if updated > 0 {
                    Ok(())
                } else {
                    Err(error)
                }
            }
        }
    }

    /// Insert a row for a task first seen through its events,
    /// learning its expression. An existing registration keeps
    /// its schedule: events never overwrite what the application
    /// declared, they only fill a missing expression.
    async fn ensure_row(
        &self,
        name: &str,
        expression: Option<&str>,
        at: i64,
    ) -> laravel::Result<()> {
        if self.row(name).await?.is_some() {
            return Ok(());
        }
        if self.check_capacity().await.is_err() {
            // Past the cap, recording drops the new task with a
            // log line instead of failing the work it observes.
            log::warn!("pulse schedule monitor is at its task cap; not recording {name}");
            return Ok(());
        }
        let expression = expression.and_then(clean_expression);
        let grace = self.config.schedule_grace_seconds;
        let inserted = db::query!(
            "INSERT INTO pulse_scheduled_tasks (name, expression, interval_seconds, grace_seconds, registered_at, last_seen_at, last_outcome, runs, failures, skips, created_at, updated_at) VALUES ({name}, {expression}, NULL, {grace}, {at}, {at}, 'never', 0, 0, 0, CURRENT_TIMESTAMP, CURRENT_TIMESTAMP)"
        )
        .insert()
        .await;
        match inserted {
            Ok(_) => Ok(()),
            // Another process created the row first; the caller's
            // update lands on it.
            Err(_) if self.row(name).await?.is_some() => Ok(()),
            Err(error) => Err(error),
        }
    }

    async fn check_capacity(&self) -> laravel::Result<()> {
        let counts: Vec<(i64,)> = db::query!("SELECT COUNT(*) FROM pulse_scheduled_tasks")
            .select_as()
            .await?;
        if counts.first().is_some_and(|(count,)| *count >= MAX_TASKS) {
            return Err(PulseError::InvalidInput(format!(
                "pulse monitors at most {MAX_TASKS} scheduled tasks"
            ))
            .into_laravel_error());
        }
        Ok(())
    }
}

/// The stored name: sanitized like every recorded key, so a
/// command line carrying a credential-shaped argument does not
/// store it, and never empty.
fn task_name(name: &str) -> String {
    let cleaned = sanitize_text(name);
    if cleaned.is_empty() {
        return "unknown task".to_owned();
    }
    if cleaned == name.trim() {
        return cleaned;
    }
    // Sanitizing changed the name (truncation or redaction):
    // distinct tasks must not merge into one row, so carry a
    // short hash of the original. Register and event paths both
    // come through here, so the identity stays consistent.
    // FNV-1a: stable across processes, no dependency. Identity
    // disambiguation only, never a security decision.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in name.trim().as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    let suffix = format!("{:08x}", hash as u32);
    let base: String = cleaned.chars().take(191 - 9).collect();
    format!("{base}#{suffix}")
}

/// An expression fit to store: parseable and within the column
/// bound. Anything else stores as no expression (Unknown state)
/// rather than a truncated different schedule.
fn clean_expression(expression: &str) -> Option<String> {
    let trimmed = expression.trim();
    if trimmed.chars().count() > 64 || Cron::parse(trimmed).is_err() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

/// The expected time a run starting at `started` answers to: the
/// latest cron firing at or before it, or the interval deadline
/// counted from the previous start or registration.
fn expected_before(row: &TaskRow, started: i64) -> Option<i64> {
    if let Some(expression) = &row.expression {
        return Cron::parse(expression).ok()?.previous_at_or_before(started);
    }
    let interval = row.interval_seconds?;
    // The anchor is the start before this run when one is stored
    // and is not this run itself.
    let anchor = match row.last_started_at {
        Some(previous) if previous < started => previous,
        _ => row.registered_at,
    };
    Some(anchor.saturating_add(interval))
}

/// Judge one stored row at one moment. Pure, so missed and late
/// detection is testable without a database.
fn evaluate(row: &TaskRow, at: i64) -> ScheduledTask {
    let (state, next_expected_at, expected_at) = judge(row, at);
    ScheduledTask {
        name: row.name.clone(),
        expression: row.expression.clone(),
        interval_seconds: row.interval_seconds,
        grace_seconds: row.grace_seconds,
        state,
        registered_at: row.registered_at,
        last_started_at: row.last_started_at,
        last_finished_at: row.last_finished_at,
        last_duration_ms: row.last_duration_ms,
        last_outcome: row.last_outcome.clone(),
        last_exit_code: row.last_exit_code,
        last_lateness_seconds: row.last_lateness_seconds,
        last_run_late: row
            .last_lateness_seconds
            .is_some_and(|late| late > row.grace_seconds),
        runs: row.runs,
        failures: row.failures,
        skips: row.skips,
        last_skipped_at: row.last_skipped_at,
        next_expected_at,
        expected_at,
    }
}

fn judge(row: &TaskRow, at: i64) -> (TaskState, Option<i64>, Option<i64>) {
    // The latest expected time at or before now, and the next
    // one after it. A task registered after an expected time
    // owes nothing for it: expectations start at registration.
    let (latest, next) = if let Some(expression) = &row.expression {
        let Ok(cron) = Cron::parse(expression) else {
            return (TaskState::Unknown, None, None);
        };
        (
            cron.previous_at_or_before(at)
                .filter(|expected| *expected >= row.registered_at),
            cron.next_after(at),
        )
    } else if let Some(interval) = row.interval_seconds {
        let anchor = row.last_started_at.unwrap_or(row.registered_at);
        let expected = anchor.saturating_add(interval);
        if expected <= at {
            (Some(expected), Some(expected))
        } else {
            (None, Some(expected))
        }
    } else {
        return (TaskState::Unknown, None, None);
    };

    let covered = |expected: i64| {
        row.last_started_at
            .is_some_and(|started| started >= expected)
            || row
                .last_skipped_at
                .is_some_and(|skipped| skipped >= expected)
    };
    if let Some(expected) = latest {
        if !covered(expected) {
            if at > expected.saturating_add(row.grace_seconds) {
                return (TaskState::Missed, next, Some(expected));
            }
            return (TaskState::Due, next, Some(expected));
        }
    }
    let state = match row.last_outcome.as_str() {
        "running" => TaskState::Running,
        "failed" => TaskState::Failed,
        "succeeded" => TaskState::Ok,
        _ => TaskState::Pending,
    };
    (state, next, None)
}

fn state_rank(state: TaskState) -> u8 {
    match state {
        TaskState::Missed => 0,
        TaskState::Failed => 1,
        TaskState::Due => 2,
        TaskState::Running => 3,
        TaskState::Unknown => 4,
        TaskState::Pending => 5,
        TaskState::Ok => 6,
    }
}

/// The task identity an event carries, for the provider
/// listeners' log lines.
#[must_use]
pub fn event_task_name(task: &TaskInfo) -> String {
    task_name(&task.name)
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2026-12-21 00:00:00 UTC, a Monday.
    const MONDAY: i64 = 1_797_811_200;

    fn row(expression: Option<&str>) -> TaskRow {
        TaskRow {
            name: "emails:send".to_owned(),
            expression: expression.map(str::to_owned),
            interval_seconds: None,
            grace_seconds: 300,
            registered_at: MONDAY,
            last_seen_at: MONDAY,
            last_started_at: None,
            last_finished_at: None,
            last_duration_ms: None,
            last_outcome: "never".to_owned(),
            last_exit_code: None,
            last_lateness_seconds: None,
            runs: 0,
            failures: 0,
            skips: 0,
            last_skipped_at: None,
        }
    }

    #[test]
    fn missed_due_and_pending() {
        // Daily at 08:00, registered Monday midnight.
        let task = row(Some("0 8 * * *"));
        assert_eq!(evaluate(&task, MONDAY + 3600).state, TaskState::Pending);
        assert_eq!(
            evaluate(&task, MONDAY + 3600).next_expected_at,
            Some(MONDAY + 8 * 3600)
        );
        // 08:02, inside the five-minute grace: due, not missed.
        let due = evaluate(&task, MONDAY + 8 * 3600 + 120);
        assert_eq!(due.state, TaskState::Due);
        assert_eq!(due.expected_at, Some(MONDAY + 8 * 3600));
        // 08:06, past grace with no run: missed.
        assert_eq!(
            evaluate(&task, MONDAY + 8 * 3600 + 360).state,
            TaskState::Missed
        );
    }

    #[test]
    fn a_run_or_skip_covers_its_expected_time() {
        let mut task = row(Some("0 8 * * *"));
        task.last_started_at = Some(MONDAY + 8 * 3600 + 30);
        task.last_outcome = "succeeded".to_owned();
        assert_eq!(evaluate(&task, MONDAY + 12 * 3600).state, TaskState::Ok);

        // A predicate skip covers the day it skipped.
        let mut skipped = row(Some("0 8 * * *"));
        skipped.last_skipped_at = Some(MONDAY + 8 * 3600);
        skipped.skips = 1;
        assert_eq!(
            evaluate(&skipped, MONDAY + 12 * 3600).state,
            TaskState::Pending
        );
        // The next day is owed again.
        assert_eq!(
            evaluate(&skipped, MONDAY + 86_400 + 9 * 3600).state,
            TaskState::Missed
        );
    }

    #[test]
    fn registration_starts_the_expectation() {
        // Registered Monday noon for an 08:00 task: Monday's run
        // is not owed, Tuesday's is.
        let mut task = row(Some("0 8 * * *"));
        task.registered_at = MONDAY + 12 * 3600;
        assert_eq!(
            evaluate(&task, MONDAY + 13 * 3600).state,
            TaskState::Pending
        );
        assert_eq!(
            evaluate(&task, MONDAY + 86_400 + 9 * 3600).state,
            TaskState::Missed
        );
    }

    #[test]
    fn interval_expectations() {
        let mut task = row(None);
        task.interval_seconds = Some(3600);
        assert_eq!(evaluate(&task, MONDAY + 1800).state, TaskState::Pending);
        assert_eq!(
            evaluate(&task, MONDAY + 1800).next_expected_at,
            Some(MONDAY + 3600)
        );
        assert_eq!(
            evaluate(&task, MONDAY + 3600 + 400).state,
            TaskState::Missed
        );
        // A start re-anchors the interval.
        task.last_started_at = Some(MONDAY + 3700);
        task.last_outcome = "succeeded".to_owned();
        let judged = evaluate(&task, MONDAY + 3700 + 1800);
        assert_eq!(judged.state, TaskState::Ok);
        assert_eq!(judged.next_expected_at, Some(MONDAY + 7300));
    }

    #[test]
    fn failed_running_and_unknown() {
        let mut task = row(Some("0 8 * * *"));
        task.last_started_at = Some(MONDAY + 8 * 3600);
        task.last_outcome = "failed".to_owned();
        assert_eq!(evaluate(&task, MONDAY + 9 * 3600).state, TaskState::Failed);
        task.last_outcome = "running".to_owned();
        assert_eq!(evaluate(&task, MONDAY + 9 * 3600).state, TaskState::Running);
        // An unreadable expression is unknown, never guessed.
        let odd = row(Some("0 8 * * L"));
        assert_eq!(evaluate(&odd, MONDAY).state, TaskState::Unknown);
        let bare = row(None);
        assert_eq!(evaluate(&bare, MONDAY).state, TaskState::Unknown);
    }

    #[test]
    fn lateness_against_the_expected_time() {
        let mut task = row(Some("0 8 * * *"));
        // Started twenty minutes after the 08:00 expectation.
        assert_eq!(
            expected_before(&task, MONDAY + 8 * 3600 + 1200),
            Some(MONDAY + 8 * 3600)
        );
        task.expression = None;
        task.interval_seconds = Some(3600);
        assert_eq!(expected_before(&task, MONDAY + 4000), Some(MONDAY + 3600));
    }
}

#[cfg(test)]
mod audit_tests {
    use super::*;

    #[test]
    fn audit_evaluate_extreme_values_do_not_overflow() {
        let mut task = TaskRow {
            name: "x".to_owned(),
            expression: None,
            interval_seconds: Some(i64::MAX),
            grace_seconds: i64::MAX,
            registered_at: i64::MAX - 10,
            last_seen_at: i64::MAX - 10,
            last_started_at: None,
            last_finished_at: None,
            last_duration_ms: None,
            last_outcome: "never".to_owned(),
            last_exit_code: None,
            last_lateness_seconds: None,
            runs: 0,
            failures: 0,
            skips: 0,
            last_skipped_at: None,
        };
        let _ = evaluate(&task, i64::MAX);
        task.interval_seconds = Some(60);
        task.registered_at = 0;
        task.last_started_at = Some(i64::MAX - 30);
        let _ = evaluate(&task, i64::MAX);
        let _ = expected_before(&task, i64::MAX);
    }
}
