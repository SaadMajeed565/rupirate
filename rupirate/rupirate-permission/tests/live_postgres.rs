//! Live Postgres proof: the package migrations and the full
//! role/permission flow on a real Postgres server.
//!
//! Gated: set `PERMISSION_TEST_DATABASE_URL` (for example
//! `postgres://user:pass@127.0.0.1:15432/permission_test`) to run
//! it. Without the variable these tests return immediately, so the
//! normal suite needs no Postgres. Point it at a throwaway database
//! only: the refresh-database step recreates the tables in numbered
//! copies of it. The same variable switches every other test file
//! in this suite from in-memory SQLite to that database, so
//! `PERMISSION_TEST_DATABASE_URL=postgres://... cargo test -p
//! rupirate-permission` runs the full suite on Postgres.
//!
//! This exists because the model-uuid migration combined
//! `drop_primary` with making `model_id` nullable in one alter,
//! which SQLite's table rebuild accepts and Postgres rejects
//! (`column "model_id" is in a primary key`, proven live
//! 2026-12-15). The migration now drops the primary keys first;
//! this test keeps it that way.

use laravel::Application;
use rupirate_permission::{PermissionServiceProvider, Permissions, Roles};

fn database_url() -> Option<String> {
    std::env::var("PERMISSION_TEST_DATABASE_URL")
        .ok()
        .filter(|url| !url.is_empty())
}

fn create() -> Application {
    let url = database_url().unwrap_or_else(|| "sqlite::memory:".to_string());
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", url)
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PermissionServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn migrations_and_flow_on_live_postgres(app: Application) {
    if database_url().is_none() {
        return;
    }
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;

    roles.create("editor", None).await.unwrap();
    permissions.create("edit posts", None).await.unwrap();
    roles
        .assign_permission("editor", "edit posts", None)
        .await
        .unwrap();

    // Integer and string model ids both round-trip through the
    // rebuilt pivots (nullable model_id, model_uuid alongside).
    roles.give("user", 42, "editor", None).await.unwrap();
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    roles.give("user", uuid, "editor", None).await.unwrap();
    assert!(roles.has("user", 42, "editor", None).await.unwrap());
    assert!(roles.has("user", uuid, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    assert!(permissions
        .can("user", uuid, "edit posts", None)
        .await
        .unwrap());
    assert!(!roles.has("user", "42", "editor", None).await.unwrap());

    permissions
        .give("user", uuid, "edit posts", None)
        .await
        .unwrap();
    assert!(permissions
        .has_direct("user", uuid, "edit posts", None)
        .await
        .unwrap());

    roles.revoke("user", 42, "editor", None).await.unwrap();
    assert!(!permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    assert!(roles.delete("editor", None).await.unwrap());
    assert!(!roles.has("user", uuid, "editor", None).await.unwrap());
}

/// Upgrade path: a database that only ran the first migration
/// (pre-uuid, pre-teams schema, composite primary keys on the model
/// pivots) with live rows in it, then the pending migrations run.
/// The rows must survive with `model_uuid` and `team_id` NULL, and
/// string model ids must work afterwards. This is the exact shape
/// that failed on Postgres before the primary keys were dropped
/// first: the populated pivots still carry `model_id` in a primary
/// key when `add_model_uuid` starts.
#[laravel::test(app = create)]
async fn upgrade_from_pre_uuid_schema_on_live_postgres(app: Application) {
    use laravel::testing::MakesConsoleRequests;

    if database_url().is_none() {
        return;
    }
    let connection = laravel::db::default_connection().unwrap();
    let statement = |sql: &'static str| {
        let connection = connection.clone();
        async move {
            connection.query(sql).statement().await.unwrap();
        }
    };

    // Roll the refreshed database back to the state after only
    // `2026_12_02_000001_create_permission_tables` had run.
    for table in [
        "model_has_roles",
        "model_has_permissions",
        "role_has_permissions",
        "roles",
        "permissions",
    ] {
        statement(match table {
            "model_has_roles" => "DROP TABLE model_has_roles",
            "model_has_permissions" => "DROP TABLE model_has_permissions",
            "role_has_permissions" => "DROP TABLE role_has_permissions",
            "roles" => "DROP TABLE roles",
            _ => "DROP TABLE permissions",
        })
        .await;
    }
    statement(
        "DELETE FROM migrations WHERE migration <> '2026_12_02_000001_create_permission_tables'",
    )
    .await;

    // The pre-uuid schema, with the same schema-builder calls the
    // first migration makes.
    connection
        .schema()
        .create("roles", |table| {
            table.id();
            table.string("name");
            table.string("guard_name");
            table.timestamps();
            table.unique(["name", "guard_name"]);
        })
        .await
        .unwrap();
    connection
        .schema()
        .create("permissions", |table| {
            table.id();
            table.string("name");
            table.string("guard_name");
            table.timestamps();
            table.unique(["name", "guard_name"]);
        })
        .await
        .unwrap();
    connection
        .schema()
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
        .await
        .unwrap();
    connection
        .schema()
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
        .await
        .unwrap();
    connection
        .schema()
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
        .unwrap();

    // Live rows in the old shape: integer model 42 holds the role
    // and the permission directly.
    for sql in [
        "INSERT INTO roles (id, name, guard_name, created_at, updated_at) VALUES (1, 'editor', 'web', now(), now())",
        "INSERT INTO permissions (id, name, guard_name, created_at, updated_at) VALUES (1, 'edit posts', 'web', now(), now())",
        "INSERT INTO role_has_permissions (role_id, permission_id) VALUES (1, 1)",
        "INSERT INTO model_has_roles (role_id, model_type, model_id) VALUES (1, 'user', 42)",
        "INSERT INTO model_has_permissions (permission_id, model_type, model_id) VALUES (1, 'user', 42)",
    ] {
        statement(sql).await;
    }

    // Run the pending migrations (add_model_uuid, then add_team_id)
    // through the framework's migrate command, as an upgrading app
    // would.
    app.command("migrate --force").await.assert_successful();

    // Every migration is recorded, in order.
    let rows = connection
        .query("SELECT migration FROM migrations ORDER BY id")
        .select()
        .await
        .unwrap();
    let names: Vec<String> = rows
        .iter()
        .map(|row| row.try_get("migration").unwrap())
        .collect();
    assert_eq!(
        names,
        [
            "2026_12_02_000001_create_permission_tables",
            "2026_12_05_000001_add_model_uuid",
            "2026_12_05_000002_add_team_id",
        ]
    );

    // The pre-existing rows survived, with the new columns NULL.
    let preserved: Option<i64> = laravel::db::query!(
        "SELECT COUNT(*) FROM model_has_roles WHERE role_id = 1 AND model_type = 'user' AND model_id = 42 AND model_uuid IS NULL AND team_id IS NULL"
    )
    .scalar()
    .await
    .unwrap();
    assert_eq!(preserved, Some(1));
    let preserved: Option<i64> = laravel::db::query!(
        "SELECT COUNT(*) FROM model_has_permissions WHERE permission_id = 1 AND model_type = 'user' AND model_id = 42 AND model_uuid IS NULL AND team_id IS NULL"
    )
    .scalar()
    .await
    .unwrap();
    assert_eq!(preserved, Some(1));

    // The upgraded schema serves the old integer model and a new
    // string model side by side.
    let roles = app.resolve::<Roles>().await;
    let permissions = app.resolve::<Permissions>().await;
    assert!(roles.has("user", 42, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", 42, "edit posts", None)
        .await
        .unwrap());
    let uuid = "550e8400-e29b-41d4-a716-446655440000";
    roles.give("user", uuid, "editor", None).await.unwrap();
    assert!(roles.has("user", uuid, "editor", None).await.unwrap());
    assert!(permissions
        .can("user", uuid, "edit posts", None)
        .await
        .unwrap());
}
