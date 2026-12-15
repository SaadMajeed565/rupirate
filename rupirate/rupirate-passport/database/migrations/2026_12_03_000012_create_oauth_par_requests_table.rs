use laravel::db::Transaction;

/// Pushed authorization requests (RFC 9126). A client pushes its
/// authorize parameters to the server and gets a `request_uri`
/// back; the user is then sent to `/oauth/authorize` with only that
/// URI, so the parameters never travel through the browser. The
/// request is single-use: it is deleted when the authorize page
/// resolves it. Only the hash of the URI's random part is stored.
/// `params` is the authorize parameters as JSON (client id,
/// redirect URI, scope, state, PKCE challenge, nonce).
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_par_requests", |table| {
            table.string("id").primary();
            table.big_integer("client_id");
            table.text("params");
            table.big_integer("expires_at");
            table.timestamps();
            table.index("client_id");
            table
                .foreign(["client_id"])
                .references("oauth_clients", ["id"])
                .cascade_on_delete();
        })
        .await?;
    Ok(())
}
