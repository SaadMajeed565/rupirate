use laravel::db::AnyTransaction;

/// The `suspicious_login_attempts` table: one row per recorded login
/// attempt, successful or failed, like upstream's `login_attempts`
/// table. `observed_at` is Unix seconds (indexed, like upstream's Rust
/// port); `reasons` and `properties` are JSON.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("suspicious_login_attempts", |table| {
            table.id();
            table.string("user_id").nullable();
            table.string("identifier");
            table.string("email").nullable();
            table.string("ip");
            table.text("user_agent");
            table.string("device");
            table.string("network");
            table.string("country_code").nullable();
            table.string("city").nullable();
            table.double("latitude").nullable();
            table.double("longitude").nullable();
            table.boolean("success");
            table.boolean("blocked");
            table.boolean("device_cookie");
            table.integer("risk_score").nullable();
            table.json("reasons").nullable();
            table.json("properties").nullable();
            table.big_integer("observed_at");
            table.index(["user_id", "observed_at"]);
            table.index(["identifier", "observed_at"]);
            table.index(["ip", "observed_at"]);
            table.index(["observed_at"]);
        })
        .await
}
