use laravel::db::Transaction;

/// The `pulse_job_metrics` table: one row per minute bucket, queue,
/// job, and outcome, incremented by the recorder as job events
/// arrive. Aggregating at write time keeps storage bounded by
/// queues times jobs times minutes kept, never by jobs run.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("pulse_job_metrics", |table| {
            table.id();
            table.big_integer("bucket_start");
            table.string("connection");
            table.string("queue");
            table.string("job_name");
            table.string("outcome");
            table.big_integer("attempts");
            table.big_integer("total_duration_ms");
            table.big_integer("max_duration_ms");
            table.timestamps();
            table.unique(["bucket_start", "connection", "queue", "job_name", "outcome"]);
            table.index(["bucket_start"]);
            table.index(["queue", "bucket_start"]);
        })
        .await
}
