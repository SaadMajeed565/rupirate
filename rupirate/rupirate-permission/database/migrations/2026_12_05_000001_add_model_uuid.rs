use laravel::db::Transaction;

/// String model ids (UUIDs, ULIDs, any string key) on the two model
/// pivot tables.
///
/// Each pivot gains a nullable `model_uuid` column alongside the
/// integer `model_id`: an integer model stores its id in `model_id`
/// with `model_uuid` NULL, a string model stores its id in
/// `model_uuid` with `model_id` NULL. Exactly one is set, so the two
/// id forms can never collide.
///
/// The composite primary keys have to go: a primary key cannot hold
/// the nullable `model_uuid` (Postgres rejects NULL in a primary
/// key), and the old `(role_id, model_type, model_id)` key cannot
/// express a string id. Duplicates are prevented by the service
/// instead: every assign checks for an existing row first. A
/// concurrent double-assign can still leave a duplicate row; that is
/// benign (checks are set-based, reads dedupe, sync and revoke
/// delete every matching row), and it is the price of supporting
/// string ids on every database. The `role_has_permissions` pivot
/// keeps its primary key: it holds no model id.
///
/// `model_id` becomes nullable in the same change, so a string-id
/// row can leave it NULL. Existing integer rows are untouched: their
/// `model_id` values are copied over by the rebuild, `model_uuid`
/// stays NULL.
///
/// The framework's migrations are forward-only (no down/rollback
/// support), so there is no down migration for this one either.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    // Drop the primary keys first, in their own statements. Postgres
    // rejects `alter column model_id drop not null` while the column
    // is still in a primary key, and the schema builder emits column
    // changes before `drop_primary` within one alter, so combining
    // them fails on Postgres (proven live 2026-12-15) even though
    // SQLite's table rebuild accepts it.
    tx.schema()
        .alter("model_has_roles", |table| {
            table.drop_primary();
        })
        .await?;
    tx.schema()
        .alter("model_has_permissions", |table| {
            table.drop_primary();
        })
        .await?;
    tx.schema()
        .alter("model_has_roles", |table| {
            table.string("model_uuid").nullable();
            table.big_integer("model_id").nullable().change();
            table.index(["model_type", "model_uuid"]);
        })
        .await?;
    tx.schema()
        .alter("model_has_permissions", |table| {
            table.string("model_uuid").nullable();
            table.big_integer("model_id").nullable().change();
            table.index(["model_type", "model_uuid"]);
        })
        .await
}
