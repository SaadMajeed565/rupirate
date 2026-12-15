use laravel::db::Transaction;

/// The review-fixes program (2026-12-03): the token family an
/// authorization code issued, so a replay of the code can revoke
/// the pair it minted (RFC 6749 section 4.1.2: the server SHOULD
/// revoke all tokens previously issued from the code). The family
/// is written back to the code row in the same conditional update
/// that claims it, so the claim and the family write are atomic.
/// Nullable: codes issued before this migration have no family,
/// and a replay of one just returns InvalidGrant as before.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_auth_codes", |table| {
            // The token family the code issued, when it issued one.
            table.string("family_id").nullable();
        })
        .await?;
    Ok(())
}
