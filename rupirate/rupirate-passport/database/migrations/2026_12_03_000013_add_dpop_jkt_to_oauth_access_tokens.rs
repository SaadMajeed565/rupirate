use laravel::db::Transaction;

/// DPoP (RFC 9449): the JWK SHA-256 thumbprint (`cnf.jkt`) of the
/// public key an access token is bound to, when it is bound. A
/// `NULL` value means the token is an ordinary bearer token.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            table.string("dpop_jkt").nullable();
        })
        .await?;
    Ok(())
}
