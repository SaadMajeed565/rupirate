use laravel::db::Transaction;

/// Per-client configuration: a client may override the server-wide
/// token lifetimes and narrow the scopes it may request. All three
/// columns are NULL by default, meaning "follow the server default":
/// `access_token_minutes` / `refresh_token_minutes` fall back to
/// `PASSPORT_ACCESS_TOKEN_MINUTES` / `PASSPORT_REFRESH_TOKEN_MINUTES`,
/// and `allowed_scopes` (comma-separated) falls back to the global
/// scope list. Personal-access tokens always use the server-wide
/// personal lifetime; there is no per-client personal lifetime.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            table.big_integer("access_token_minutes").nullable();
            table.big_integer("refresh_token_minutes").nullable();
            table.text("allowed_scopes").nullable();
        })
        .await?;
    Ok(())
}
