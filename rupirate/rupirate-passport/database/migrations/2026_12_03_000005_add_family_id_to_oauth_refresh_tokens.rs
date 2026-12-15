use laravel::db::Transaction;

/// Token families (R-C1): every refresh token belongs to a family, so
/// a stolen token exercised after the victim rotated it can be
/// detected and the whole family revoked. `family_id` is an opaque
/// identifier, not a secret. `replaced_by` is the id (hash) of the
/// refresh token that replaced this one on rotation. `revoked_at` is
/// when the token was revoked, in Unix seconds.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_refresh_tokens", |table| {
            table.string("family_id").nullable();
            table.string("replaced_by").nullable();
            table.big_integer("revoked_at").nullable();
        })
        .await?;
    // Backfill: each pre-family refresh token is its own family,
    // seeded from the access token it was issued with (each refresh
    // token is paired with exactly one access token).
    laravel::db::query!(
        tx,
        "UPDATE oauth_refresh_tokens SET family_id = access_token_id WHERE family_id IS NULL"
    )
    .update()
    .await?;
    tx.schema()
        .alter("oauth_refresh_tokens", |table| {
            table.string("family_id").change();
            table.index("family_id");
        })
        .await?;
    Ok(())
}
