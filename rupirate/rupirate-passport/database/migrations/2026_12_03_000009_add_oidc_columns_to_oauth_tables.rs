use laravel::db::Transaction;

/// OIDC persistence: the `nonce` and `auth_time` a code was issued
/// with, so the ID token minted at exchange (and at every refresh
/// after it) can carry them. `nonce` is the value the authorize
/// request supplied, if any; `auth_time` is when the user
/// authenticated at the authorize step (Unix seconds). Both live on
/// the access token row too, because a refresh mints a fresh ID
/// token from the token being rotated — the code is long gone by
/// then. NULL for rows issued before this migration (their refreshed
/// ID tokens simply omit `auth_time` / `nonce`).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_auth_codes", |table| {
            table.string("nonce").nullable();
            table.big_integer("auth_time").nullable();
        })
        .await?;
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            table.string("nonce").nullable();
            table.big_integer("auth_time").nullable();
        })
        .await?;
    Ok(())
}
