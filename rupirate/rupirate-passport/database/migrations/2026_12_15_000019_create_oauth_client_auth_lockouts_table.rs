use laravel::db::Transaction;

/// Client-authentication lockout: one row per confidential client
/// with recent failed authentication attempts. `failed_attempts`
/// counts failures inside the window that started at
/// `window_started_at` (Unix seconds); `locked_until` (Unix
/// seconds, nullable) is set when the count reaches the configured
/// maximum. A successful authentication deletes the row, and
/// `purge_expired` deletes rows whose window and lock have both
/// passed. The thresholds live in config
/// (`PASSPORT_CLIENT_AUTH_MAX_FAILURES` and friends); this table is
/// only the counter, so changing the config needs no migration.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_client_auth_lockouts", |table| {
            table.big_integer("client_id").primary();
            table.integer("failed_attempts");
            table.big_integer("window_started_at");
            table.big_integer("locked_until").nullable();
            table.timestamps();
        })
        .await?;
    Ok(())
}
