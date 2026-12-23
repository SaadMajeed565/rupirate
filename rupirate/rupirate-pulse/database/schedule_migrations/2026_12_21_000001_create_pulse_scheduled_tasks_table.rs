use laravel::db::Transaction;

/// The `pulse_scheduled_tasks` table: one row per monitored
/// scheduled task, holding its expected schedule and its last
/// run. State, not history: run history aggregates into
/// `pulse_aggregates` like every other signal, so this table is
/// bounded by tasks monitored, never by runs. It lives in the
/// database because the scheduler records from its own process
/// and the dashboard reads from another.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("pulse_scheduled_tasks", |table| {
            table.id();
            table.string("name");
            table.string("expression").nullable();
            table.big_integer("interval_seconds").nullable();
            table.big_integer("grace_seconds");
            table.big_integer("registered_at");
            table.big_integer("last_seen_at");
            table.big_integer("last_started_at").nullable();
            table.big_integer("last_finished_at").nullable();
            table.big_integer("last_duration_ms").nullable();
            table.string("last_outcome");
            table.big_integer("last_exit_code").nullable();
            table.big_integer("last_lateness_seconds").nullable();
            table.big_integer("runs");
            table.big_integer("failures");
            table.big_integer("skips");
            table.big_integer("last_skipped_at").nullable();
            table.timestamps();
            table.unique(["name"]);
            table.index(["last_seen_at"]);
        })
        .await
}
