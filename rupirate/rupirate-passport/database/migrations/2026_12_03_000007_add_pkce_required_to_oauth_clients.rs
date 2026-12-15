use laravel::db::Transaction;

/// Per-client PKCE requirement (R-H2): `pkce_required` overrides the
/// server-wide `pkce_mode` for one client. NULL means "follow the
/// server default". New public clients are created with `true`, so
/// their requirement survives a later server default change.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            table.boolean("pkce_required").nullable();
        })
        .await?;
    Ok(())
}
