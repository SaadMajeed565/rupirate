use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tenants", |table| {
            table.string("id").primary();
            table.string("domain").unique();
            table.string("database");
            table.timestamps();
        })
        .await
}
