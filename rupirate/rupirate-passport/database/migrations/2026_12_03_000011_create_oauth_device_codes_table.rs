use laravel::db::Transaction;

/// The device authorization grant (RFC 8628). A device asks for a
/// code pair; the user enters the short `user_code` on the
/// verification page and approves it; the device polls until the
/// grant is approved, denied, or expires. Only hashes of the codes
/// are stored, like every other secret in this crate. `status` is
/// `pending`, `approved`, or `denied`; expiry is time-based
/// (`expires_at`), not a status. `last_polled_at` and
/// `interval_seconds` enforce the poll interval: a device that polls
/// faster than its interval gets `slow_down` and its interval grows
/// by 5 seconds.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("oauth_device_codes", |table| {
            table.string("id").primary();
            table.string("user_code");
            table.big_integer("client_id");
            table.text("scopes");
            table.big_integer("user_id").nullable();
            table.string("status");
            table.big_integer("expires_at");
            table.big_integer("last_polled_at").nullable();
            table.big_integer("interval_seconds");
            table.timestamps();
            table.index("user_code");
            table.index("client_id");
            table
                .foreign(["client_id"])
                .references("oauth_clients", ["id"])
                .cascade_on_delete();
        })
        .await?;
    Ok(())
}
