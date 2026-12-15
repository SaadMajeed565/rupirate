use laravel::db::Transaction;

/// Indexes and foreign keys (A-M2). `purge_expired` and the token
/// lookups previously full-scanned three tables on every run; the
/// indexes cover the columns they filter on. The foreign keys cascade
/// on delete, so deleting a client no longer orphans its tokens and
/// codes, and deleting an access token no longer orphans its refresh
/// tokens.
///
/// Order matters on SQLite: the foreign keys are added to the tables
/// that other tables reference *first* (`oauth_access_tokens` before
/// `oauth_refresh_tokens`), so no table is rebuilt while another
/// table already references it.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            table.index("client_id");
            table.index("user_id");
            table.index("expires_at");
            table
                .foreign(["client_id"])
                .references("oauth_clients", ["id"])
                .cascade_on_delete();
        })
        .await?;
    tx.schema()
        .alter("oauth_refresh_tokens", |table| {
            table.index("access_token_id");
            table
                .foreign(["access_token_id"])
                .references("oauth_access_tokens", ["id"])
                .cascade_on_delete();
        })
        .await?;
    tx.schema()
        .alter("oauth_auth_codes", |table| {
            table.index("client_id");
            table
                .foreign(["client_id"])
                .references("oauth_clients", ["id"])
                .cascade_on_delete();
        })
        .await?;
    Ok(())
}
