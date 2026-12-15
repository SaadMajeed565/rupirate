use laravel::db::Transaction;

/// The authorization codes. Single-use: exchanging a code revokes it.
/// `expires_at` is Unix seconds. PKCE lives here too: the challenge
/// and its method, `S256` or `plain`.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_auth_codes", |table| {
            table.string("id").primary();
            table.big_integer("user_id");
            table.big_integer("client_id");
            // The scopes, as a JSON array of strings.
            table.text("scopes");
            table.string("redirect_uri").nullable();
            table.string("code_challenge").nullable();
            table.string("code_challenge_method").nullable();
            table.big_integer("expires_at");
            table.boolean("revoked");
            table.timestamps();
        })
        .await
}
