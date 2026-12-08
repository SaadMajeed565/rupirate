use laravel::db::AnyTransaction;

/// Lock flags on the settings table (spatie/laravel-settings v3 stores a
/// `locked` column the same way): a locked setting can't be written or
/// deleted until it is unlocked with `Settings::unlock`.
///
/// Existing rows get `locked = false`, so nothing already stored changes
/// behavior. The framework's migrations are forward-only (no down/rollback
/// support), so there is no down migration for this one either.
pub async fn migrate(tx: &mut AnyTransaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("settings", |table| {
            table.boolean("locked").default(false);
        })
        .await
}
