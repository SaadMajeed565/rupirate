use laravel::db::Transaction;

/// The OAuth clients: applications that ask users to authorize them.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_clients", |table| {
            table.id();
            table.big_integer("user_id").nullable();
            table.string("name");
            // The secret's SHA-256, not the secret itself. NULL for
            // public clients, which authenticate with PKCE instead.
            table.string("secret").nullable();
            // The redirect URIs, as a JSON array of strings.
            table.text("redirect_uris");
            table.boolean("personal_access_client");
            table.boolean("revoked");
            table.timestamps();
        })
        .await
}
