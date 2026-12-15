use laravel::db::Transaction;

/// Indexes for the two unindexed filters (A-M3). `revoke_all_for`
/// and `list_tokens_for` filter on `(tokenable_type, tokenable_id)`,
/// and `prune_expired` filters on `expires_at` — all three
/// full-scanned the table before this migration.
///
/// The framework's migrations are forward-only (no down/rollback
/// support), so there is no down migration for this one either.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("personal_access_tokens", |table| {
            table.index(["tokenable_type", "tokenable_id"]);
            table.index("expires_at");
        })
        .await
}
