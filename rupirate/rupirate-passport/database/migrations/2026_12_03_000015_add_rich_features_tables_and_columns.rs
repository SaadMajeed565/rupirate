use laravel::db::Transaction;

/// The second rich-features program (2026-12-03): the columns and
/// tables for RFC 8414 metadata, token exchange (RFC 8693), JWT
/// client authentication (RFC 7523), DPoP completion (RFC 9449:
/// ES256, `dpop_jkt`, `DPoP-Nonce`), JAR (RFC 9101), RAR (RFC 9396),
/// RP-initiated logout, dynamic registration (RFC 7591/7592), OIDC
/// session management / step-up auth, pairwise subjects, per-scope
/// consent, resource indicators (RFC 8707), the audit trail, the
/// admin API, JARM, and CIBA.
///
/// mTLS (RFC 8705) and the SAML2 bearer grant (RFC 7522) are NOT in
/// this migration: both are documented-blocked (see `src/mtls.rs`
/// and `src/saml.rs`) — the framework does not expose the TLS peer
/// certificate, and no XML-signature crate is available — so no
/// columns for them are added.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("oauth_clients", |table| {
            // JWT client authentication (RFC 7523): the client's
            // public keys, either as a JWKS URL or inline.
            table.string("jwks_uri").nullable();
            table.text("jwks").nullable();
            // The auth method the client uses at the token endpoint
            // (`client_secret_basic`, `client_secret_post`,
            // `private_key_jwt`, `client_secret_jwt`, `none`).
            // NULL means "any method this server supports".
            table.string("token_endpoint_auth_method").nullable();
            // The grant types / response types the client registered
            // (RFC 7591), as JSON arrays. NULL means "any grant this
            // server supports".
            table.text("grant_types").nullable();
            table.text("response_types").nullable();
            // Pairwise subjects (OIDC Core §8.1): the sector
            // identifier, when the client sets one.
            table.string("sector_identifier_uri").nullable();
            // RP-initiated / front- and back-channel logout (OIDC).
            table.string("frontchannel_logout_uri").nullable();
            table.string("backchannel_logout_uri").nullable();
            // The post-logout redirect URIs, as a JSON array.
            table.text("post_logout_redirect_uris").nullable();
            // mTLS (RFC 8705) is blocked, so this column is reserved
            // for a future framework that exposes the peer
            // certificate; it is never read today.
            table.string("tls_client_auth_subject_dn").nullable();
        })
        .await?;
    tx.schema()
        .alter("oauth_auth_codes", |table| {
            // DPoP completion: the key thumbprint the code is bound
            // to (`dpop_jkt` authorize parameter, RFC 9449 §10).
            table.string("dpop_jkt").nullable();
            // Rich authorization requests (RFC 9396), as JSON.
            table.text("authorization_details").nullable();
            // Resource indicators (RFC 8707), space-delimited.
            table.text("resource").nullable();
            // Step-up auth (OIDC Core §3.1.2.1): the satisfied `acr`.
            table.string("acr").nullable();
        })
        .await?;
    tx.schema()
        .alter("oauth_access_tokens", |table| {
            // Rich authorization requests (RFC 9396), as JSON.
            table.text("authorization_details").nullable();
            // Resource indicators (RFC 8707), space-delimited.
            table.text("resource").nullable();
            // Token exchange (RFC 8693): the actor chain, as JSON
            // (`{"act": [...]}`-style, the `act` claim's value).
            table.text("act").nullable();
            // Step-up auth: the satisfied `acr` and `amr` (JSON).
            table.string("acr").nullable();
            table.text("amr").nullable();
        })
        .await?;
    // The audit trail (step 13): one row per significant event.
    // `details` is JSON text; `ip` is the caller's address when
    // the server knows it.
    tx.schema()
        .create("oauth_audit_log", |table| {
            table.id();
            table.big_integer("occurred_at");
            table.string("event");
            table.big_integer("client_id").nullable();
            table.big_integer("user_id").nullable();
            table.string("ip").nullable();
            table.text("details").nullable();
            table.timestamps();
            table.index("client_id");
            table.index("user_id");
            table.index("event");
        })
        .await?;
    // Remembered consent (step 11): the scopes a user already
    // granted a client, so the consent screen can be skipped.
    tx.schema()
        .create("oauth_consents", |table| {
            table.id();
            table.big_integer("user_id");
            table.big_integer("client_id");
            // The consented scopes, as a JSON array of strings.
            table.text("scopes");
            table.big_integer("granted_at");
            table.timestamps();
            table.index("user_id");
            table.index("client_id");
        })
        .await?;
    // Dynamic registration tokens (RFC 7592): the SHA-256 of each
    // registration access token, so a client can manage itself.
    // The plaintext token is shown once, at registration.
    tx.schema()
        .create("oauth_registration_tokens", |table| {
            table.string("id").primary();
            table.big_integer("client_id");
            // Unix seconds, not `timestamps()`: that helper adds a
            // datetime `created_at`, which would collide with this
            // column.
            table.big_integer("created_at");
            table.index("client_id");
        })
        .await?;
    // Single-use client-assertion `jti`s (RFC 7523 §3): the SHA-256
    // of each used assertion id, so an assertion cannot be replayed.
    tx.schema()
        .create("oauth_client_assertion_jtis", |table| {
            table.string("id").primary();
            table.big_integer("expires_at");
            table.timestamps();
        })
        .await?;
    // Single-use DPoP nonces (RFC 9449 §4.3, DPoP-Nonce): the
    // SHA-256 of each nonce the server issued, so a nonce cannot be
    // replayed. A nonce lives 300 seconds.
    tx.schema()
        .create("oauth_dpop_nonces", |table| {
            table.string("id").primary();
            table.big_integer("expires_at");
            table.timestamps();
        })
        .await?;
    // CIBA requests (OpenID Connect CIBA Core §7): one row per
    // backchannel authentication request, pending until the app's
    // authenticator hook approves or denies it (or it expires).
    tx.schema()
        .create("oauth_ciba_requests", |table| {
            // The SHA-256 of the `auth_req_id`.
            table.string("id").primary();
            table.big_integer("client_id");
            table.big_integer("user_id").nullable();
            table.text("scopes");
            table.string("login_hint").nullable();
            table.string("binding_message").nullable();
            table.string("user_code").nullable();
            table.string("client_notification_token").nullable();
            table.string("client_notification_endpoint").nullable();
            // `pending`, `approved`, `denied`, or `expired`.
            table.string("status");
            table.big_integer("expires_at");
            // Unix seconds — see the note on
            // `oauth_registration_tokens` above.
            table.big_integer("created_at");
            table.index("client_id");
        })
        .await?;
    Ok(())
}
