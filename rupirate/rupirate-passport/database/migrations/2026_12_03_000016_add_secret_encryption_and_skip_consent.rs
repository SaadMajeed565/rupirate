use laravel::db::Transaction;

/// The review-fixes program (2026-12-03): the columns for encrypted
/// client secrets (AES-256-GCM, so `client_secret_jwt` can use the
/// raw secret as its HMAC key) and for the first-party
/// `skip_consent` flag (Laravel Passport's `skipsAuthorization`).
///
/// Existing hashed secrets stay hashed (`secret_encrypted` is false
/// and the stored value is the hex SHA-256): they keep working for
/// `client_secret_basic` / `client_secret_post`, and rotating the
/// secret after enabling the encryption key stores it encrypted.
/// Never edit an old migration — new columns only ever arrive here.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            // Whether the `secret` column holds an encrypted secret
            // (`enc:v1:<base64 nonce+ciphertext>`) instead of a
            // SHA-256 hash. False for every pre-existing client.
            table.boolean("secret_encrypted").default(false);
            // First-party clients only: skip the consent screen at
            // authorize (the user must still be authenticated).
            table.boolean("skip_consent").default(false);
        })
        .await?;
    Ok(())
}
