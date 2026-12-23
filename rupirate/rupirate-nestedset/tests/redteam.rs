use laravel::db::Values;
use laravel::model::{create, model, Changes, Draft, Hooks};
use laravel::Application;
use rupirate_nestedset::{
    NestedSet, NestedSetError, NestedSetOptions, NestedSetServiceProvider, TreeScope,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(NestedSetServiceProvider);
        })
        .create()
}

/// Categories scoped by a text shop slug, so scope values can
/// carry hostile input.
#[model(hooks)]
pub struct Category {
    pub id: i64,
    pub shop: String,
    pub name: String,
    pub parent_id: Option<i64>,
    pub lft: i64,
    pub rgt: i64,
    pub depth: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl NestedSet for Category {
    fn nested_set_options() -> NestedSetOptions<Self> {
        NestedSetOptions::create(
            Category::parent_id,
            Category::lft,
            Category::rgt,
            Category::depth,
        )
        .within(TreeScope::by(Category::shop))
    }
}

impl Hooks for Category {
    async fn creating(category: &mut Draft<Self>) -> laravel::Result<()> {
        Category::tree_creating(category).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Category::tree_updating(changes)
    }

    async fn deleting(&self) -> laravel::Result<()> {
        self.tree_deleting().await
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS categories (id INTEGER PRIMARY KEY AUTOINCREMENT, shop TEXT NOT NULL, name TEXT NOT NULL, parent_id INTEGER NULL, lft INTEGER NOT NULL DEFAULT 0, rgt INTEGER NOT NULL DEFAULT 0, depth INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS categories_shop_lft ON categories (shop, lft)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS categories_shop_rgt ON categories (shop, rgt)");
}

async fn make(shop: &str, name: &str) -> Category {
    create!(Category {
        shop: shop.to_string(),
        name: name.to_string()
    })
    .await
    .unwrap()
}

async fn reload(id: i64) -> Category {
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(id))
        .first()
        .await
        .unwrap()
        .unwrap()
}

async fn names(shop: &str) -> Vec<String> {
    Category::tree_ordered()
        .filter(Category::shop.eq(shop.to_string()))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|category| category.name)
        .collect()
}

/// A +- C +- E, B root, in shop "main".
async fn sample() -> (Category, Category, Category, Category) {
    let a = make("main", "A").await;
    let b = make("main", "B").await;
    let mut c = make("main", "C").await;
    c.append_to(&a).await.unwrap();
    let mut e = make("main", "E").await;
    e.append_to(&c).await.unwrap();
    (
        reload(a.id).await,
        reload(b.id).await,
        reload(c.id).await,
        reload(e.id).await,
    )
}

#[laravel::test(app = create_app)]
async fn move_into_own_subtree_is_refused_and_writes_nothing(app: Application) {
    create_tables().await;
    let _ = app;

    let (mut a, _b, mut c, e) = sample().await;
    for refused in [
        a.append_to(&e).await,
        a.prepend_to(&c).await,
        a.insert_before(&e).await,
        a.insert_after(&c).await,
        c.append_to(&e).await,
    ] {
        assert!(
            matches!(refused, Err(NestedSetError::MoveIntoOwnSubtree { .. })),
            "got {refused:?}"
        );
    }
    // Self-targets are refused too.
    let a_clone = reload(a.id).await;
    assert!(matches!(
        a.append_to(&a_clone).await,
        Err(NestedSetError::MoveIntoOwnSubtree { .. })
    ));
    assert!(matches!(
        a.insert_before(&a_clone).await,
        Err(NestedSetError::InvalidMove(_))
    ));

    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
    assert!(a.verify_tree().await.unwrap().is_healthy());
}

#[laravel::test(app = create_app)]
async fn cross_scope_moves_are_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let (mut a, _b, _c, _e) = sample().await;
    let other = make("other", "Other").await;
    let mut other_child = make("other", "OtherChild").await;
    other_child.append_to(&other).await.unwrap();

    assert!(matches!(
        a.append_to(&other).await,
        Err(NestedSetError::NotInTree { .. })
    ));
    assert!(matches!(
        a.insert_before(&other_child).await,
        Err(NestedSetError::NotInTree { .. })
    ));
    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
    assert_eq!(names("other").await, vec!["Other", "OtherChild"]);
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert!(other.verify_tree().await.unwrap().is_healthy());
}

#[laravel::test(app = create_app)]
async fn hostile_scope_values_form_their_own_tree(app: Application) {
    create_tables().await;
    let _ = app;

    let _tree = sample().await;
    let hostile = "main' OR '1'='1";
    let root = make(hostile, "Hostile").await;
    assert_eq!((root.lft, root.rgt), (1, 2));
    assert_eq!(names(hostile).await, vec!["Hostile"]);
    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
}

#[laravel::test(app = create_app)]
async fn create_cannot_set_tree_columns(app: Application) {
    create_tables().await;
    let _ = app;

    let (a, _b, _c, _e) = sample().await;
    let with_parent = create!(Category {
        shop: "main".to_string(),
        name: "Sneaky".to_string(),
        parent_id: Some(a.id)
    })
    .await;
    assert!(with_parent.is_err());

    let with_values = create!(Category {
        shop: "main".to_string(),
        name: "Sneaky".to_string(),
        lft: 2,
        rgt: 3
    })
    .await;
    assert!(with_values.is_err());
    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
}

#[laravel::test(app = create_app)]
async fn stale_and_deleted_nodes_are_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let (a, mut b, _c, _e) = sample().await;
    // Delete B behind its back, then try to move the stale model.
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(b.id))
        .delete()
        .await
        .unwrap();
    assert!(matches!(
        b.append_to(&a).await,
        Err(NestedSetError::NotInTree { .. })
    ));
    assert!(matches!(
        b.ancestors().await,
        Err(NestedSetError::NotInTree { .. })
    ));
    // B was the last root, so its removal left no gap.
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert_eq!(a.fix_tree().await.unwrap().rewritten, 0);
    assert_eq!(names("main").await, vec!["A", "C", "E"]);
}

#[laravel::test(app = create_app)]
async fn corrupt_parents_block_writes_and_fix(app: Application) {
    create_tables().await;
    let _ = app;

    let (mut a, b, c, _e) = sample().await;
    // A parent cycle written behind the package's back: A under C.
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(a.id))
        .update_values(Values::new().set("parent_id", Some(c.id)))
        .await
        .unwrap();

    let report = b.verify_tree().await.unwrap();
    assert!(!report.is_healthy(), "{report:?}");
    assert!(matches!(
        b.fix_tree().await,
        Err(NestedSetError::CorruptTree { .. })
    ));
    let mut b_move = reload(b.id).await;
    let a_now = reload(a.id).await;
    assert!(matches!(
        b_move.append_to(&a_now).await,
        Err(NestedSetError::CorruptTree { .. })
    ));
    // Nothing was rewritten: B still holds its original values.
    let b_stored = reload(b.id).await;
    assert_eq!((b_stored.lft, b_stored.rgt), (b.lft, b.rgt));

    // An orphan parent is likewise unfixable by renumbering.
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(a.id))
        .update_values(Values::new().set("parent_id", Some(999_999_i64)))
        .await
        .unwrap();
    assert!(matches!(
        b.fix_tree().await,
        Err(NestedSetError::CorruptTree { .. })
    ));

    // Repair the parent by hand and fix succeeds.
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(a.id))
        .update_values(Values::new().set("parent_id", Option::<i64>::None))
        .await
        .unwrap();
    a = reload(a.id).await;
    a.fix_tree().await.unwrap();
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
}

#[laravel::test(app = create_app)]
async fn overflow_values_are_refused_then_repaired(app: Application) {
    create_tables().await;
    let _ = app;

    let (a, b, _c, _e) = sample().await;
    // Corrupt B's values to the edge of i64.
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(b.id))
        .update_values(Values::new().set("lft", i64::MAX - 1).set("rgt", i64::MAX))
        .await
        .unwrap();

    // A new root cannot be placed after i64::MAX.
    let refused = create!(Category {
        shop: "main".to_string(),
        name: "Overflow".to_string()
    })
    .await;
    assert!(refused.is_err());

    // Fix renumbers from the parent column, ignoring the corrupt
    // magnitudes (sibling order by left value puts B last).
    a.fix_tree().await.unwrap();
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert_eq!(names("main").await, vec!["A", "C", "E", "B"]);
    let b = reload(b.id).await;
    assert_eq!((b.lft, b.rgt), (7, 8));

    // And creates work again.
    let root = make("main", "F").await;
    assert_eq!((root.lft, root.rgt), (9, 10));
}

#[laravel::test(app = create_app)]
async fn racing_moves_leave_a_healthy_tree(app: Application) {
    create_tables().await;
    let _ = app;

    let (a, b, _c, _e) = sample().await;
    let mut x = make("main", "X").await;
    let mut y = make("main", "Y").await;
    let (one, two) = tokio::join!(x.append_to(&a), y.append_to(&b));
    one.unwrap();
    two.unwrap();
    assert!(a.verify_tree().await.unwrap().is_healthy());
    let order = names("main").await;
    assert_eq!(order.len(), 6);
    assert!(order.contains(&"X".to_string()));
    assert!(order.contains(&"Y".to_string()));

    // Racing the same node to two parents: both serialize, the
    // last one wins, and the tree stays healthy either way.
    let mut first = reload(x.id).await;
    let mut second = reload(x.id).await;
    let (one, two) = tokio::join!(first.append_to(&a), second.append_to(&b));
    one.unwrap();
    two.unwrap();
    assert!(a.verify_tree().await.unwrap().is_healthy());
    let x_now = reload(x.id).await;
    assert!(x_now.parent_id == Some(a.id) || x_now.parent_id == Some(b.id));
}

#[test]
fn broken_options_fail_validation() {
    // The left column declared twice.
    let duplicate = NestedSetOptions::<Category>::create(
        Category::parent_id,
        Category::lft,
        Category::lft,
        Category::depth,
    );
    assert!(matches!(
        duplicate.validate(),
        Err(NestedSetError::InvalidOptions(_))
    ));

    // The key as a tree column.
    let key_column = NestedSetOptions::<Category>::create(
        Category::parent_id,
        Category::id,
        Category::rgt,
        Category::depth,
    );
    assert!(matches!(
        key_column.validate(),
        Err(NestedSetError::InvalidOptions(_))
    ));

    // A scope over a tree column.
    let scoped = NestedSetOptions::<Category>::create(
        Category::parent_id,
        Category::lft,
        Category::rgt,
        Category::depth,
    )
    .within(TreeScope::by(Category::lft));
    assert!(matches!(
        scoped.validate(),
        Err(NestedSetError::InvalidOptions(_))
    ));

    // A negative maximum depth.
    let depth = NestedSetOptions::<Category>::create(
        Category::parent_id,
        Category::lft,
        Category::rgt,
        Category::depth,
    )
    .max_depth(-1);
    assert!(matches!(
        depth.validate(),
        Err(NestedSetError::InvalidOptions(_))
    ));
}

// --- Security audit 2026-12-23 (group G) ---

#[laravel::test(app = create_app)]
async fn audit_scope_column_change_is_refused(app: Application) {
    create_tables().await;
    let _ = app;
    let (a, _b, _c, _e) = sample().await;
    let mut moved = reload(a.id).await;
    // Hopping tenant by direct assignment would strand the subtree
    // in the other tree with colliding left/right values.
    let result = laravel::model::update!(moved {
        shop: "other".to_string()
    })
    .await;
    assert!(result.is_err(), "scope hop was allowed");
    assert_eq!(reload(a.id).await.shop, "main");
}
