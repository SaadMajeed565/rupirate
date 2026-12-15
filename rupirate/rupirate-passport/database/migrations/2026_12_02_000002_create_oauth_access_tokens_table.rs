use laravel::db::Transaction;

/// The access tokens. A token's ID is the SHA-256 of the token
/// string itself; the plaintext token is never stored. `expires_at`
/// is Unix seconds, NULL when the token never expires.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_access_tokens", |table| {
            table.string("id").primary();
            table.big_integer("user_id").nullable();
            table.big_integer("client_id");
            table.string("name").nullable();
            // The scopes, as a JSON array of strings.
            table.text("scopes");
            table.boolean("revoked");
            table.big_integer("expires_at").nullable();
            table.timestamps();
        })
        .await
}
