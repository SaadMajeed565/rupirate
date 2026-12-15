use laravel::db::Transaction;

/// Token families (R-C1): every access token belongs to a family, so
/// revoking a family kills the live access tokens too — not just the
/// refresh tokens. `family_id` is an opaque identifier, not a secret.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            table.string("family_id").nullable();
        })
        .await?;
    // Backfill: each pre-family access token is its own family,
    // seeded from its own id.
    laravel::db::query!(
        tx,
        "UPDATE oauth_access_tokens SET family_id = id WHERE family_id IS NULL"
    )
    .update()
    .await?;
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            table.string("family_id").change();
            table.index("family_id");
        })
        .await?;
    Ok(())
}
