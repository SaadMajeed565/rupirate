use laravel::db::Transaction;

/// DPoP proof identifiers (RFC 9449 §4.3, §11.1): the `jti` of every
/// accepted DPoP proof, so a proof cannot be replayed while it could
/// still be accepted. Only the hash of the `jti` is stored. A proof
/// is accepted when its `iat` is at most 300 seconds in the past and
/// at most 60 seconds in the future, so a `jti` is remembered for
/// 360 seconds; `purge_expired` removes rows past that.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_dpop_jtis", |table| {
            table.string("id").primary();
            table.big_integer("expires_at");
            table.timestamps();
        })
        .await?;
    Ok(())
}
