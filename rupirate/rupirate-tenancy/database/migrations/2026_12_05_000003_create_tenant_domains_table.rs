use laravel::db::AnyTransaction;

pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("tenant_domains", |table| {
            table.id();
            table.string("tenant_id").index();
            table.string("domain").unique();
            table.timestamps();
        })
        .await
}
