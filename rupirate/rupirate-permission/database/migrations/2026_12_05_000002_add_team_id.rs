use laravel::db::Transaction;

/// Team scoping (upstream Spatie's teams feature): a nullable
/// `team_id` on the `roles` table and on the two model pivot tables.
///
/// - `roles.team_id`: NULL is a global role (one role shared by every
///   team, unique by name); a value is a team role, and the same name
///   can exist on different teams. The unique constraint moves from
///   `(name, guard_name)` to `(team_id, name, guard_name)`.
/// - `model_has_roles.team_id` / `model_has_permissions.team_id`:
///   the team an assignment belongs to. NULL is an assignment made
///   with no team set; it is visible only when no team is set (the
///   pivot filter is an exact match, upstream Spatie's rule).
///
/// `role_has_permissions` gets no `team_id`: the role row carries the
/// scope (a global role's permissions apply wherever the role is
/// assigned; a team role's permissions apply only in its team), so
/// the link needs none.
///
/// Existing rows keep `team_id` NULL, which is the global scope, so
/// the change is backward-compatible: with teams off, every row is
/// global and behaviour is unchanged.
///
/// The framework's migrations are forward-only (no down/rollback
/// support), so there is no down migration for this one either.
pub async fn migrate(tx: &mut Transaction<'_>) -> laravel::Result<()> {
    tx.schema()
        .alter("roles", |table| {
            table.big_integer("team_id").nullable();
            table.drop_unique(["name", "guard_name"]);
            table.unique(["team_id", "name", "guard_name"]);
            table.index(["team_id"]);
        })
        .await?;
    tx.schema()
        .alter("model_has_roles", |table| {
            table.big_integer("team_id").nullable();
            table.index(["team_id"]);
        })
        .await?;
    tx.schema()
        .alter("model_has_permissions", |table| {
            table.big_integer("team_id").nullable();
            table.index(["team_id"]);
        })
        .await
}
