use laravel::model::{create, model, Draft, Hooks};
use laravel::Application;
use rupirate_sortable::{
    OrderScope, Ordering, Sortable, SortableError, SortableOptions, SortableServiceProvider,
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

/// The running example: tasks ordered within their project.
#[model(hooks)]
pub struct Task {
    pub id: i64,
    pub project_id: i64,
    pub title: String,
    pub slug: String,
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

/// Ordered across the whole table.
#[model(hooks)]
pub struct Item {
    pub id: i64,
    pub name: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for Item {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Item::order_column)
    }
}

impl Hooks for Item {
    async fn creating(item: &mut Draft<Self>) -> laravel::Result<()> {
        Item::sort_creating(item).await
    }
}

/// Zero-based positions.
#[model(hooks)]
pub struct Step {
    pub id: i64,
    pub name: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for Step {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Step::order_column).starting_at(0)
    }
}

impl Hooks for Step {
    async fn creating(step: &mut Draft<Self>) -> laravel::Result<()> {
        Step::sort_creating(step).await
    }
}

/// Not sorted on create; placed by hand.
#[model(hooks)]
pub struct Manual {
    pub id: i64,
    pub name: String,
    pub order_column: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Sortable for Manual {
    fn sortable_options() -> SortableOptions<Self> {
        SortableOptions::create(Manual::order_column).do_not_sort_when_creating()
    }
}

impl Hooks for Manual {
    async fn creating(manual: &mut Draft<Self>) -> laravel::Result<()> {
        Manual::sort_creating(manual).await
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS tasks (id INTEGER PRIMARY KEY AUTOINCREMENT, project_id INTEGER NOT NULL, title TEXT NOT NULL, slug TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!(
        "CREATE UNIQUE INDEX IF NOT EXISTS tasks_order_unique ON tasks (project_id, order_column)"
    );
    ddl!("CREATE TABLE IF NOT EXISTS items (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS items_order_unique ON items (order_column)");
    ddl!("CREATE TABLE IF NOT EXISTS steps (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS manuals (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, order_column INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

async fn make_task(project_id: i64, title: &str) -> Task {
    create!(Task {
        project_id,
        title: title.to_string(),
        slug: title.to_lowercase()
    })
    .await
    .unwrap()
}

async fn task_titles(project_id: i64) -> Vec<String> {
    Task::ordered()
        .filter(Task::project_id.eq(project_id))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|task| task.title)
        .collect()
}

async fn task_orders(project_id: i64) -> Vec<i64> {
    Task::ordered()
        .filter(Task::project_id.eq(project_id))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|task| task.order_column)
        .collect()
}

#[laravel::test(app = create_app)]
async fn create_appends_to_the_end_of_its_scope(app: Application) {
    create_tables().await;
    let _ = app;

    let first = make_task(1, "Alpha").await;
    let second = make_task(1, "Beta").await;
    let other_project = make_task(2, "Gamma").await;

    assert_eq!(first.order_column, 1);
    assert_eq!(second.order_column, 2);
    // Each project is its own sequence.
    assert_eq!(other_project.order_column, 1);
    assert_eq!(task_titles(1).await, vec!["Alpha", "Beta"]);
}

#[laravel::test(app = create_app)]
async fn explicit_order_on_create_is_kept(app: Application) {
    create_tables().await;
    let _ = app;

    let placed = create!(Task {
        project_id: 1,
        title: "Placed".to_string(),
        slug: "placed".to_string(),
        order_column: 50
    })
    .await
    .unwrap();
    assert_eq!(placed.order_column, 50);

    // The next automatic row goes after the maximum.
    let next = make_task(1, "Next").await;
    assert_eq!(next.order_column, 51);
}

#[laravel::test(app = create_app)]
async fn moves_rewrite_the_scope_densely(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    let mut beta = make_task(1, "Beta").await;
    let mut gamma = make_task(1, "Gamma").await;
    let _delta = make_task(1, "Delta").await;
    let untouched = make_task(2, "Other").await;

    assert!(gamma.move_order_up().await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Alpha", "Gamma", "Beta", "Delta"]
    );
    assert_eq!(gamma.order_column, 2);

    assert!(alpha.move_to_end().await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Gamma", "Beta", "Delta", "Alpha"]
    );
    assert_eq!(alpha.order_column, 4);

    assert!(beta.move_to_start().await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Beta", "Gamma", "Delta", "Alpha"]
    );

    assert!(beta.move_order_down().await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Gamma", "Beta", "Delta", "Alpha"]
    );

    // Dense values throughout, and the other project never moved.
    assert_eq!(task_orders(1).await, vec![1, 2, 3, 4]);
    assert_eq!(untouched.order_column, 1);
    assert_eq!(task_titles(2).await, vec!["Other"]);
}

#[laravel::test(app = create_app)]
async fn moves_at_the_ends_are_noops(app: Application) {
    create_tables().await;
    let _ = app;

    let mut first = make_task(1, "Alpha").await;
    let mut last = make_task(1, "Beta").await;

    assert!(!first.move_order_up().await.unwrap());
    assert!(!first.move_to_start().await.unwrap());
    assert!(!last.move_order_down().await.unwrap());
    assert!(!last.move_to_end().await.unwrap());
    assert_eq!(task_orders(1).await, vec![1, 2]);
}

#[laravel::test(app = create_app)]
async fn move_to_position_shifts_the_rows_between(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    let _beta = make_task(1, "Beta").await;
    let _gamma = make_task(1, "Gamma").await;
    let mut delta = make_task(1, "Delta").await;

    assert!(delta.move_to_position(2).await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Alpha", "Delta", "Beta", "Gamma"]
    );
    assert_eq!(delta.order_column, 2);

    assert!(alpha.move_to_position(4).await.unwrap());
    assert_eq!(
        task_titles(1).await,
        vec!["Delta", "Beta", "Gamma", "Alpha"]
    );

    // Already there.
    assert!(!alpha.move_to_position(4).await.unwrap());
}

#[laravel::test(app = create_app)]
async fn swap_order_exchanges_two_rows(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    let _beta = make_task(1, "Beta").await;
    let mut gamma = make_task(1, "Gamma").await;

    assert!(alpha.swap_order(&mut gamma).await.unwrap());
    assert_eq!(task_titles(1).await, vec!["Gamma", "Beta", "Alpha"]);
    assert_eq!(alpha.order_column, 3);
    assert_eq!(gamma.order_column, 1);

    // Swapping with itself changes nothing.
    let mut same = make_task(1, "Delta").await;
    assert!(!same.clone().swap_order(&mut same).await.unwrap());
}

#[laravel::test(app = create_app)]
async fn reorder_scope_takes_a_permutation(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;
    let gamma = make_task(1, "Gamma").await;

    let count = alpha
        .reorder_scope(vec![gamma.id, alpha.id, beta.id])
        .await
        .unwrap();
    assert_eq!(count, 3);
    assert_eq!(task_titles(1).await, vec!["Gamma", "Alpha", "Beta"]);
    assert_eq!(task_orders(1).await, vec![1, 2, 3]);
}

#[laravel::test(app = create_app)]
async fn positions_and_neighbours_read_fresh(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;
    let gamma = make_task(1, "Gamma").await;

    assert_eq!(alpha.order_position().await.unwrap(), Some(1));
    assert_eq!(beta.order_position().await.unwrap(), Some(2));
    assert!(alpha.is_first_in_order().await.unwrap());
    assert!(gamma.is_last_in_order().await.unwrap());
    assert!(!beta.is_first_in_order().await.unwrap());
    assert!(!beta.is_last_in_order().await.unwrap());
    assert_eq!(
        beta.next_in_order().await.unwrap().map(|task| task.title),
        Some("Gamma".to_string())
    );
    assert_eq!(
        beta.previous_in_order()
            .await
            .unwrap()
            .map(|task| task.title),
        Some("Alpha".to_string())
    );
    assert!(alpha.previous_in_order().await.unwrap().is_none());
    assert!(gamma.next_in_order().await.unwrap().is_none());
    assert_eq!(beta.order_value(), 2);
}

#[laravel::test(app = create_app)]
async fn ordered_desc_reverses(app: Application) {
    create_tables().await;
    let _ = app;

    make_task(1, "Alpha").await;
    make_task(1, "Beta").await;

    let titles: Vec<String> = Task::ordered_desc()
        .filter(Task::project_id.eq(1))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|task| task.title)
        .collect();
    assert_eq!(titles, vec!["Beta", "Alpha"]);
}

#[laravel::test(app = create_app)]
async fn whole_table_set_new_order(app: Application) {
    create_tables().await;
    let _ = app;

    let one = create!(Item {
        name: "One".to_string()
    })
    .await
    .unwrap();
    let two = create!(Item {
        name: "Two".to_string()
    })
    .await
    .unwrap();
    let three = create!(Item {
        name: "Three".to_string()
    })
    .await
    .unwrap();
    assert_eq!(
        (one.order_column, two.order_column, three.order_column),
        (1, 2, 3)
    );

    let count = Item::set_new_order(vec![three.id, one.id, two.id])
        .await
        .unwrap();
    assert_eq!(count, 3);
    let names: Vec<String> = Item::ordered()
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert_eq!(names, vec!["Three", "One", "Two"]);
}

#[laravel::test(app = create_app)]
async fn set_new_order_starting_at_places_a_partial_list_after(app: Application) {
    create_tables().await;
    let _ = app;

    let one = create!(Item {
        name: "One".to_string()
    })
    .await
    .unwrap();
    let two = create!(Item {
        name: "Two".to_string()
    })
    .await
    .unwrap();

    // A partial list starting past the maximum conflicts with nothing.
    Item::set_new_order_starting_at(vec![one.id], 100)
        .await
        .unwrap();
    let items = Item::ordered().get().await.unwrap();
    assert_eq!(items[0].id, two.id);
    assert_eq!(items[1].order_column, 100);
}

#[laravel::test(app = create_app)]
async fn set_new_order_by_custom_column(app: Application) {
    create_tables().await;
    let _ = app;

    // Whole-table model keyed by name through the custom column.
    let one = create!(Item {
        name: "one".to_string()
    })
    .await
    .unwrap();
    let two = create!(Item {
        name: "two".to_string()
    })
    .await
    .unwrap();
    let _ = (one, two);

    let count = Item::set_new_order_by(Item::name, vec!["two".to_string(), "one".to_string()])
        .await
        .unwrap();
    assert_eq!(count, 2);
    let names: Vec<String> = Item::ordered()
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|item| item.name)
        .collect();
    assert_eq!(names, vec!["two", "one"]);
}

#[laravel::test(app = create_app)]
async fn zero_based_starting_value(app: Application) {
    create_tables().await;
    let _ = app;

    let first = create!(Step {
        name: "First".to_string()
    })
    .await
    .unwrap();
    let mut second = create!(Step {
        name: "Second".to_string()
    })
    .await
    .unwrap();
    assert_eq!(first.order_column, 0);
    assert_eq!(second.order_column, 1);

    assert!(second.move_to_start().await.unwrap());
    assert_eq!(second.order_column, 0);
    let orders: Vec<i64> = Step::ordered()
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|step| step.order_column)
        .collect();
    assert_eq!(orders, vec![0, 1]);
}

#[laravel::test(app = create_app)]
async fn do_not_sort_when_creating_leaves_the_default(app: Application) {
    create_tables().await;
    let _ = app;

    let manual = create!(Manual {
        name: "Manual".to_string(),
        order_column: 7
    })
    .await
    .unwrap();
    assert_eq!(manual.order_column, 7);
}

#[laravel::test(app = create_app)]
async fn renumber_repairs_gaps(app: Application) {
    create_tables().await;
    let _ = app;

    let alpha = make_task(1, "Alpha").await;
    let beta = make_task(1, "Beta").await;
    let gamma = make_task(1, "Gamma").await;

    // Simulate a delete and manual edits leaving sparse values.
    let id = alpha.id;
    laravel::db::query!("UPDATE tasks SET order_column = 10 WHERE id = {id}")
        .statement()
        .await
        .unwrap();
    let id = beta.id;
    laravel::db::query!("UPDATE tasks SET order_column = 30 WHERE id = {id}")
        .statement()
        .await
        .unwrap();
    let id = gamma.id;
    laravel::db::query!("UPDATE tasks SET order_column = 20 WHERE id = {id}")
        .statement()
        .await
        .unwrap();

    let count = alpha.renumber_scope().await.unwrap();
    assert_eq!(count, 3);
    assert_eq!(task_titles(1).await, vec!["Alpha", "Gamma", "Beta"]);
    assert_eq!(task_orders(1).await, vec![1, 2, 3]);
}

#[laravel::test(app = create_app)]
async fn ordering_service_carries_config_defaults(app: Application) {
    create_tables().await;

    let ordering = app.resolve::<Ordering>().await;
    assert_eq!(ordering.starting_at(), 1);
    assert!(ordering.sorts_when_creating());
    let options = ordering.options(Item::order_column);
    assert_eq!(options.starting_value(), 1);
    assert!(options.sorts_when_creating());
    assert!(options.scope().is_whole_table());
}

#[laravel::test(app = create_app)]
async fn invalid_position_is_a_typed_error(app: Application) {
    create_tables().await;
    let _ = app;

    let mut alpha = make_task(1, "Alpha").await;
    make_task(1, "Beta").await;

    let error = alpha.move_to_position(3).await.unwrap_err();
    assert!(matches!(
        error,
        SortableError::InvalidPosition {
            position: 3,
            count: 2
        }
    ));
    assert_eq!(task_orders(1).await, vec![1, 2]);
}
