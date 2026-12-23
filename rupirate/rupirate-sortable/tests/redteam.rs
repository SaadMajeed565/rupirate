//! Hostile tests: impossible positions, forged reorder lists,
//! cross-scope swaps, racing reorders and creates, stale models,
//! overflow, and scope values carrying SQL.

use laravel::model::{create, model, Draft, Hooks};
use laravel::Application;
use rupirate_sortable::{
    OrderScope, Sortable, SortableError, SortableOptions, SortableServiceProvider,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(SortableServiceProvider);
        })
        .create()
}

#[model(hooks)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for Task {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Task::order_column).within(OrderScope::by(Task::project_id))
    }
}

impl Hooks for Task {
    async fn creating(task: &mut Draft<Self>) -> laravel::Result<()> {
        Task::sort_creating(task).await
    }
}

/// Scoped by a text column, for injection attempts through the value.
#[model(hooks)]
pub struct TenantItem {
    pub id: i64,
    pub tenant: String,
    pub name: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for TenantItem {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(TenantItem::order_column).within(OrderScope::by(TenantItem::tenant))
    }
}

impl Hooks for TenantItem {
    async fn creating(item: &mut Draft<Self>) -> laravel::Result<()> {
        TenantItem::sort_creating(item).await
    }
}

/// Starting value at the edge of the column type.
#[model(hooks)]
pub struct Huge {
    pub id: i64,
    pub name: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for Huge {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Huge::order_column).starting_at(i64::MAX)
    }
}

impl Hooks for Huge {
    async fn creating(huge: &mut Draft<Self>) -> laravel::Result<()> {
        Huge::sort_creating(huge).await
    }
}

/// Fixed-scope model: only published rows are in the sequence.
#[model(hooks)]
pub struct PublishedItem {
    pub id: i64,
    pub name: String,
    pub published: bool,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for PublishedItem {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(PublishedItem::order_column)
            .within(OrderScope::where_eq(PublishedItem::published, true))
    }
}

impl Hooks for PublishedItem {
    async fn creating(item: &mut Draft<Self>) -> laravel::Result<()> {
        PublishedItem::sort_creating(item).await
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, title TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!(
        "CREATE UNIQUE INDEX IF NOT EXISTS tasks_order_unique ON tasks (project_id, order_column)"
    );
    ddl!("CREATE TABLE IF NOT EXISTS tenant_items (id INTEGER PRIMARY KEY AUTOINCREMENT, tenant TEXT NOT NULL, name TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS published_items (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, published INTEGER NOT NULL DEFAULT 0, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS huges (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

async fn make_task(project_id: i64, title: &str) -> Task {
    create!(Task {
        project_id,
        title: title.to_string()
    })
    .await
    .unwrap()
}

async fn orders(project_id: i64) -> Vec<(i64, i64)> {
    Task::ordered()
        .filter(Task::project_id.eq(project_id))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|task| (task.id, task.order_column))
        .collect()
}

#[laravel::test(app = create_app)]
async fn hostile_positions_are_refused_without_writing(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    make_task(1, "Beta").await;
    let before = orders(1).await;

    for position in [0, -1, -100, 3, 1_000_000, i64::MIN, i64::MAX] {
        let error = alpha.move_to_position(position).await.unwrap_err();
        assert!(
            matches!(error, SortableError::InvalidPosition { .. }),
            "position {position} gave {error:?}"
        );
    }
    assert_eq!(orders(1).await, before);
}

#[laravel::test(app = create_app)]
async fn forged_reorder_lists_are_refused_whole(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;
    let gamma = make_task(1, "Gamma").await;
    let foreign = make_task(2, "Foreign").await;
    let before = orders(1).await;

    // Duplicate id.
    let error = alpha
        .reorder_scope(vec![alpha.id, alpha.id, beta.id])
        .await
        .unwrap_err();
    assert!(matches!(error, SortableError::DuplicateIds { .. }));

    // Unknown id.
    let error = alpha
        .reorder_scope(vec![alpha.id, beta.id, 999_999])
        .await
        .unwrap_err();
    assert!(matches!(error, SortableError::UnknownIds { .. }));

    // An id from another scope is unknown here, not a way to pull
    // the row across.
    let error = alpha
        .reorder_scope(vec![alpha.id, beta.id, foreign.id])
        .await
        .unwrap_err();
    assert!(matches!(error, SortableError::UnknownIds { .. }));

    // Partial list: gamma left out.
    let error = alpha
        .reorder_scope(vec![beta.id, alpha.id])
        .await
        .unwrap_err();
    assert!(matches!(
        error,
        SortableError::IncompleteOrder {
            expected: 3,
            given: 2
        }
    ));

    // Empty list.
    let error = alpha.reorder_scope(vec![]).await.unwrap_err();
    assert!(matches!(error, SortableError::EmptyOrder));

    // Nothing moved, in either project.
    assert_eq!(orders(1).await, before);
    assert_eq!(orders(2).await, vec![(foreign.id, 1)]);
    let _ = gamma;
}

#[laravel::test(app = create_app)]
async fn swap_across_scopes_is_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    let mut foreign = make_task(2, "Foreign").await;

    let error = alpha.swap_order(&mut foreign).await.unwrap_err();
    assert!(matches!(error, SortableError::NotInScope { .. }));
    assert_eq!(orders(1).await, vec![(alpha.id, 1)]);
    assert_eq!(orders(2).await, vec![(foreign.id, 1)]);
}

#[laravel::test(app = create_app)]
async fn set_new_order_refuses_conflicts_and_scoped_models(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;

    // Task is scoped by project: the static API has no row to read
    // the scope from and must say so.
    let error = Task::set_new_order(vec![beta.id, alpha.id])
        .await
        .unwrap_err();
    assert!(matches!(error, SortableError::InvalidOptions(_)));
    assert_eq!(orders(1).await, vec![(alpha.id, 1), (beta.id, 2)]);
}

#[laravel::test(app = create_app)]
async fn stale_and_deleted_models_cannot_move(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    make_task(1, "Beta").await;

    // The row moved to another project behind the model's back.
    let id = alpha.id;
    laravel::db::query!("UPDATE tasks SET project_id = 2, order_column = 9 WHERE id = {id}")
        .statement()
        .await
        .unwrap();
    let error = alpha.move_order_down().await.unwrap_err();
    assert!(matches!(error, SortableError::NotInScope { .. }));

    // The row was deleted behind the model's back.
    let mut beta = make_task(1, "Gamma").await;
    let id = beta.id;
    laravel::db::query!("DELETE FROM tasks WHERE id = {id}")
        .statement()
        .await
        .unwrap();
    let error = beta.move_to_start().await.unwrap_err();
    assert!(matches!(error, SortableError::NotInScope { .. }));
    assert_eq!(beta.order_position().await.unwrap(), None);
}

#[laravel::test(app = create_app)]
async fn racing_reorders_leave_a_dense_permutation(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;
    let gamma = make_task(1, "Gamma").await;
    let delta = make_task(1, "Delta").await;

    // Two drag-and-drop clients submit opposite orders at once.
    let forward = vec![alpha.id, beta.id, gamma.id, delta.id];
    let reverse = vec![delta.id, gamma.id, beta.id, alpha.id];
    let (first, second) = tokio::join!(
        alpha.reorder_scope(forward.clone()),
        beta.reorder_scope(reverse.clone())
    );
    // At least one wins; a loser may fail on a lock, but neither may
    // corrupt the sequence.
    assert!(first.is_ok() || second.is_ok());

    let after = orders(1).await;
    let values: Vec<i64> = after.iter().map(|(_, value)| *value).collect();
    assert_eq!(values, vec![1, 2, 3, 4]);
    let ids: Vec<i64> = after.iter().map(|(id, _)| *id).collect();
    assert!(ids == forward || ids == reverse, "ids {ids:?}");
}

#[laravel::test(app = create_app)]
async fn racing_moves_leave_a_dense_permutation(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    let mut beta = make_task(1, "Beta").await;
    make_task(1, "Gamma").await;
    make_task(1, "Delta").await;

    let (first, second) = tokio::join!(alpha.move_to_end(), beta.move_to_end());
    assert!(first.is_ok() || second.is_ok());

    let values: Vec<i64> = orders(1).await.iter().map(|(_, value)| *value).collect();
    assert_eq!(values, vec![1, 2, 3, 4]);
}

#[laravel::test(app = create_app)]
async fn racing_creates_never_duplicate_a_position(app: Application) {
    create_tables().await;
    let _ = app;

    make_task(1, "Seed").await;

    // Both creates read the same maximum; the unique index makes
    // the loser fail instead of duplicating the position.
    let (first, second) = tokio::join!(
        create!(Task {
            project_id: 1,
            title: "Racer A".to_string()
        }),
        create!(Task {
            project_id: 1,
            title: "Racer B".to_string()
        })
    );
    assert!(first.is_ok() || second.is_ok());

    let values: Vec<i64> = orders(1).await.iter().map(|(_, value)| *value).collect();
    let mut unique = values.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(
        values.len(),
        unique.len(),
        "duplicated positions: {values:?}"
    );
}

#[laravel::test(app = create_app)]
async fn scope_values_cannot_inject_sql(app: Application) {
    create_tables().await;
    let _ = app;

    let hostile = "acme' OR '1'='1";
    let first = create!(TenantItem {
        tenant: hostile.to_string(),
        name: "First".to_string()
    })
    .await
    .unwrap();
    let second = create!(TenantItem {
        tenant: "acme".to_string(),
        name: "Second".to_string()
    })
    .await
    .unwrap();
    let third = create!(TenantItem {
        tenant: hostile.to_string(),
        name: "Third".to_string()
    })
    .await
    .unwrap();

    // The hostile tenant is one literal scope; "acme" is another.
    assert_eq!(first.order_column, 1);
    assert_eq!(second.order_column, 1);
    assert_eq!(third.order_column, 2);

    let mut third = third;
    assert!(third.move_to_start().await.unwrap());
    let names: Vec<String> = TenantItem::ordered()
        .filter(TenantItem::tenant.eq(hostile))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert_eq!(names, vec!["Third", "First"]);
}

#[laravel::test(app = create_app)]
async fn order_overflow_is_refused_not_wrapped(app: Application) {
    create_tables().await;
    let _ = app;

    let first = create!(Huge {
        name: "First".to_string()
    })
    .await
    .unwrap();
    assert_eq!(first.order_column, i64::MAX);

    // The next row cannot be placed past i64::MAX.
    let second = create!(Huge {
        name: "Second".to_string()
    })
    .await;
    assert!(second.is_err());

    // A dense rewrite of two rows starting at i64::MAX overflows.
    laravel::db::query!(
        "INSERT INTO huges (name, order_column, created_at, updated_at) \
         VALUES ('Manual', 1, '2026-01-01 00:00:00', '2026-01-01 00:00:00')"
    )
    .statement()
    .await
    .unwrap();
    let mut first = first;
    let error = first.move_order_down().await.unwrap_err();
    assert!(matches!(error, SortableError::OrderOverflow));
}

#[laravel::test(app = create_app)]
async fn duplicate_order_values_are_repaired_by_a_move(app: Application) {
    create_tables().await;
    let _ = app;

    // No unique index on tenant_items: simulate legacy duplicates.
    let mut alpha = create!(TenantItem {
        tenant: "acme".to_string(),
        name: "Alpha".to_string(),
        order_column: 5
    })
    .await
    .unwrap();
    create!(TenantItem {
        tenant: "acme".to_string(),
        name: "Beta".to_string(),
        order_column: 5
    })
    .await
    .unwrap();
    create!(TenantItem {
        tenant: "acme".to_string(),
        name: "Gamma".to_string(),
        order_column: 5
    })
    .await
    .unwrap();

    assert!(alpha.move_to_end().await.unwrap());
    let values: Vec<i64> = TenantItem::ordered()
        .filter(TenantItem::tenant.eq("acme"))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.order_column)
        .collect();
    assert_eq!(values, vec![1, 2, 3]);
}

#[laravel::test(app = create_app)]
async fn oversized_reorder_lists_are_refused_before_any_query(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let ids: Vec<i64> = (0..=rupirate_sortable::MAX_REORDER_IDS as i64).collect();
    let error = alpha.reorder_scope(ids).await.unwrap_err();
    assert!(matches!(
        error,
        SortableError::TooManyIds { given, max }
            if given == rupirate_sortable::MAX_REORDER_IDS + 1
                && max == rupirate_sortable::MAX_REORDER_IDS
    ));
    assert_eq!(orders(1).await, vec![(alpha.id, 1)]);
}

#[laravel::test(app = create_app)]
async fn ordered_applies_fixed_scope_conditions(app: Application) {
    create_tables().await;
    let _ = app;
    create!(PublishedItem {
        name: "Visible".to_string(),
        published: true
    })
    .await
    .unwrap();
    create!(PublishedItem {
        name: "Hidden".to_string(),
        published: false,
        order_column: 1
    })
    .await
    .unwrap();
    let names: Vec<String> = PublishedItem::ordered()
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert_eq!(names, vec!["Visible"]);
}
