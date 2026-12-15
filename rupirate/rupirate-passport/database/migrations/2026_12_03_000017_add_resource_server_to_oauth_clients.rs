use laravel::db::Transaction;

/// The review-fixes program (2026-12-03): the per-client
/// `resource_server` flag. A client marked as a resource server may
/// introspect tokens issued to other clients, so a separate resource
/// server can validate tokens. Off by default: without the flag, a
/// token only answers to the client it was issued to, exactly as
/// before.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            // Whether this client is a resource server allowed to
            // introspect other clients' tokens. False for every
            // pre-existing client.
            table.boolean("resource_server").default(false);
        })
        .await?;
    Ok(())
}
