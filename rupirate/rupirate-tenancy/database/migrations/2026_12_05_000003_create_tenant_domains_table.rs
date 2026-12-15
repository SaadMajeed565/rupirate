use laravel::db::Transaction;

pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tenant_domains", |table| {
            table.id();
            table.string("tenant_id").index();
            table.string("domain").unique();
            table.timestamps();
        })
        .await
}
