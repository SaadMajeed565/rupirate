use laravel::db::Transaction;

/// The refresh tokens. Like access tokens, a refresh token's ID is
/// the SHA-256 of the token string itself.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_refresh_tokens", |table| {
            table.string("id").primary();
            table.string("access_token_id");
            table.boolean("revoked");
            table.big_integer("expires_at").nullable();
            table.timestamps();
        })
        .await
}
