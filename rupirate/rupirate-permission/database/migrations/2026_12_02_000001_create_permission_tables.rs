use laravel::db::Transaction;

/// Roles, permissions, and their links to models and each other,
/// following Spatie Permission's table layout — including composite
/// primary keys and cascading foreign keys so concurrent assigns cannot
/// duplicate pivots and deletes cannot leave orphans.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .create("roles", |table| {
            table.id();
            table.string("name");
            table.string("guard_name");
            table.timestamps();
            table.unique(["name", "guard_name"]);
        })
        .await?;
    tx.schema()
        .create("permissions", |table| {
            table.id();
            table.string("name");
            table.string("guard_name");
            table.timestamps();
            table.unique(["name", "guard_name"]);
        })
        .await?;
    tx.schema()
        .create("model_has_roles", |table| {
            table.big_integer("role_id");
            table.string("model_type");
            table.big_integer("model_id");
            table.primary(["role_id", "model_type", "model_id"]);
            table.index(["model_type", "model_id"]);
            table
                .foreign(["role_id"])
                .references("roles", ["id"])
                .cascade_on_delete();
        })
        .await?;
    tx.schema()
        .create("model_has_permissions", |table| {
            table.big_integer("permission_id");
            table.string("model_type");
            table.big_integer("model_id");
            table.primary(["permission_id", "model_type", "model_id"]);
            table.index(["model_type", "model_id"]);
            table
                .foreign(["permission_id"])
                .references("permissions", ["id"])
                .cascade_on_delete();
        })
        .await?;
    tx.schema()
        .create("role_has_permissions", |table| {
            table.big_integer("role_id");
            table.big_integer("permission_id");
            table.primary(["role_id", "permission_id"]);
            table
                .foreign(["role_id"])
                .references("roles", ["id"])
                .cascade_on_delete();
            table
                .foreign(["permission_id"])
                .references("permissions", ["id"])
                .cascade_on_delete();
        })
        .await
}
