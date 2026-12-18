use laravel::model::{create, model, update, Changes, Draft, Hooks};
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

/// The running example: shop categories, one tree per tenant.
#[model(hooks)]
pub struct Category {
    pub id: i64,
    pub tenant_id: i64,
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
        .within(TreeScope::by(Category::tenant_id))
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

/// A shallow menu: roots and two levels below them, no deeper.
#[model(hooks)]
pub struct Menu {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
    pub lft: i64,
    pub rgt: i64,
    pub depth: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl NestedSet for Menu {
    fn nested_set_options() -> NestedSetOptions<Self> {
        NestedSetOptions::create(Menu::parent_id, Menu::lft, Menu::rgt, Menu::depth).max_depth(2)
    }
}

impl Hooks for Menu {
    async fn creating(menu: &mut Draft<Self>) -> laravel::Result<()> {
        Menu::tree_creating(menu).await
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Menu::tree_updating(changes)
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
    ddl!("CREATE TABLE IF NOT EXISTS categories (id INTEGER PRIMARY KEY AUTOINCREMENT, tenant_id INTEGER NOT NULL, name TEXT NOT NULL, parent_id INTEGER NULL, lft INTEGER NOT NULL DEFAULT 0, rgt INTEGER NOT NULL DEFAULT 0, depth INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS categories_tenant_lft ON categories (tenant_id, lft)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS categories_tenant_rgt ON categories (tenant_id, rgt)");
    ddl!("CREATE TABLE IF NOT EXISTS menus (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT NOT NULL, parent_id INTEGER NULL, lft INTEGER NOT NULL DEFAULT 0, rgt INTEGER NOT NULL DEFAULT 0, depth INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS menus_lft ON menus (lft)");
    ddl!("CREATE UNIQUE INDEX IF NOT EXISTS menus_rgt ON menus (rgt)");
}

async fn make_category(tenant_id: i64, name: &str) -> Category {
    create!(Category {
        tenant_id,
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

async fn tree_names(tenant_id: i64) -> Vec<String> {
    Category::tree_ordered()
        .filter(Category::tenant_id.eq(tenant_id))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|category| category.name)
        .collect()
}

/// A +- C +- E
///   +- D
/// B
struct Sample {
    a: Category,
    b: Category,
    c: Category,
    d: Category,
    e: Category,
}

async fn sample() -> Sample {
    let a = make_category(1, "A").await;
    let b = make_category(1, "B").await;
    let mut c = make_category(1, "C").await;
    c.append_to(&a).await.unwrap();
    let mut d = make_category(1, "D").await;
    d.append_to(&a).await.unwrap();
    let mut e = make_category(1, "E").await;
    e.append_to(&c).await.unwrap();
    Sample {
        a: reload(a.id).await,
        b: reload(b.id).await,
        c: reload(c.id).await,
        d: reload(d.id).await,
        e: reload(e.id).await,
    }
}

#[laravel::test(app = create_app)]
async fn create_places_roots_and_append_builds_the_tree(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    assert_eq!(tree_names(1).await, vec!["A", "C", "E", "D", "B"]);
    assert_eq!((tree.a.lft, tree.a.rgt, tree.a.depth), (1, 8, 0));
    assert_eq!((tree.c.lft, tree.c.rgt, tree.c.depth), (2, 5, 1));
    assert_eq!((tree.e.lft, tree.e.rgt, tree.e.depth), (3, 4, 2));
    assert_eq!((tree.d.lft, tree.d.rgt, tree.d.depth), (6, 7, 1));
    assert_eq!((tree.b.lft, tree.b.rgt, tree.b.depth), (9, 10, 0));
    assert!(tree.a.is_root());
    assert!(tree.e.is_leaf());
    assert_eq!(tree.a.descendant_count(), 3);
    assert!(tree.a.is_ancestor_of(&tree.e));
    assert!(tree.e.is_descendant_of(&tree.a));
    assert!(!tree.b.is_ancestor_of(&tree.e));

    let report = tree.a.verify_tree().await.unwrap();
    assert!(report.is_healthy(), "{report:?}");
    assert_eq!(report.nodes, 5);
}

#[laravel::test(app = create_app)]
async fn range_queries_answer_without_walking(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    let ancestors: Vec<String> = tree
        .e
        .ancestors()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(ancestors, vec!["A", "C"]);

    let descendants: Vec<String> = tree
        .a
        .descendants()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(descendants, vec!["C", "E", "D"]);

    let children: Vec<String> = tree
        .a
        .children()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(children, vec!["C", "D"]);

    let siblings: Vec<String> = tree
        .c
        .siblings()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(siblings, vec!["D"]);

    assert_eq!(tree.e.parent_node().await.unwrap().unwrap().name, "C");
    assert!(tree.a.parent_node().await.unwrap().is_none());

    let roots: Vec<String> = Category::tree_roots()
        .filter(Category::tenant_id.eq(1))
        .get()
        .await
        .unwrap()
        .into_iter()
        .map(|node| node.name)
        .collect();
    assert_eq!(roots, vec!["A", "B"]);
}

#[laravel::test(app = create_app)]
async fn moves_place_subtrees(app: Application) {
    create_tables().await;
    let _ = app;

    let mut tree = sample().await;

    // Prepend D under B: B +- D, A keeps C +- E.
    assert!(tree.d.prepend_to(&tree.b).await.unwrap());
    assert_eq!(tree.d.parent_id, Some(tree.b.id));
    assert_eq!(tree_names(1).await, vec!["A", "C", "E", "B", "D"]);

    // Insert E after B as a root. D is B's child, so it still
    // reads inside B, before E.
    assert!(tree.e.insert_after(&tree.b).await.unwrap());
    assert_eq!(tree.e.parent_id, None);
    assert_eq!(tree_names(1).await, vec!["A", "C", "B", "D", "E"]);

    // Insert C before A.
    let a = reload(tree.a.id).await;
    assert!(tree.c.insert_before(&a).await.unwrap());
    assert_eq!(tree_names(1).await, vec!["C", "A", "B", "D", "E"]);

    // Sibling moves, and no-ops at the ends.
    let mut e = reload(tree.e.id).await;
    assert!(!e.move_down().await.unwrap());
    assert!(e.move_up().await.unwrap());
    assert_eq!(tree_names(1).await, vec!["C", "A", "E", "B", "D"]);
    assert!(e.move_down().await.unwrap());
    assert_eq!(tree_names(1).await, vec!["C", "A", "B", "D", "E"]);

    // Make D a root, then the first root; repeating is a no-op.
    let mut d = reload(tree.d.id).await;
    assert!(d.make_root().await.unwrap());
    assert_eq!(tree_names(1).await, vec!["C", "A", "B", "E", "D"]);
    assert!(!d.make_root().await.unwrap());
    assert!(d.make_root_first().await.unwrap());
    assert_eq!(tree_names(1).await, vec!["D", "C", "A", "B", "E"]);
    assert!(!d.make_root_first().await.unwrap());

    let report = d.verify_tree().await.unwrap();
    assert!(report.is_healthy(), "{report:?}");
}

#[laravel::test(app = create_app)]
async fn append_where_it_already_is_is_a_no_op(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    let mut d = reload(tree.d.id).await;
    let a = reload(tree.a.id).await;
    assert!(!d.append_to(&a).await.unwrap());
    let mut c = reload(tree.c.id).await;
    assert!(!c.prepend_to(&a).await.unwrap());
    assert_eq!(tree_names(1).await, vec!["A", "C", "E", "D", "B"]);
}

#[laravel::test(app = create_app)]
async fn delete_subtree_and_promote_children(app: Application) {
    create_tables().await;
    let _ = app;

    let mut tree = sample().await;
    // Promote C's child E into C's place under A.
    assert_eq!(tree.c.delete_promoting_children().await.unwrap(), 1);
    assert_eq!(tree_names(1).await, vec!["A", "E", "D", "B"]);
    let e = reload(tree.e.id).await;
    assert_eq!(e.parent_id, Some(tree.a.id));
    assert_eq!(e.depth, 1);

    // Delete A's whole subtree.
    let mut a = reload(tree.a.id).await;
    assert_eq!(a.delete_subtree().await.unwrap(), 3);
    assert_eq!(tree_names(1).await, vec!["B"]);
    let b = reload(tree.b.id).await;
    assert_eq!((b.lft, b.rgt), (1, 2));
    assert!(b.verify_tree().await.unwrap().is_healthy());
}

#[laravel::test(app = create_app)]
async fn direct_assignment_cannot_corrupt_the_tree(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    let mut d = reload(tree.d.id).await;
    let bypass = update!(d {
        parent_id: Some(tree.b.id)
    })
    .await;
    assert!(bypass.is_err());
    assert_eq!(reload(tree.d.id).await.parent_id, Some(tree.a.id));

    let bypass = update!(d { lft: 99 }).await;
    assert!(bypass.is_err());

    // Ordinary fields still update.
    update!(d {
        name: "D2".to_string()
    })
    .await
    .unwrap();
    assert_eq!(reload(tree.d.id).await.name, "D2");
}

#[laravel::test(app = create_app)]
async fn plain_delete_of_a_parent_is_refused(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    let a = reload(tree.a.id).await;
    assert!(a.delete().await.is_err());
    assert_eq!(tree_names(1).await, vec!["A", "C", "E", "D", "B"]);

    // A leaf deletes plainly and leaves a gap verify can see and
    // fix can repair.
    let e = reload(tree.e.id).await;
    e.delete().await.unwrap();
    let a = reload(tree.a.id).await;
    let report = a.verify_tree().await.unwrap();
    assert!(!report.is_healthy());
    let fixed = a.fix_tree().await.unwrap();
    assert!(fixed.rewritten > 0);
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert_eq!(tree_names(1).await, vec!["A", "C", "D", "B"]);
}

#[laravel::test(app = create_app)]
async fn fix_repairs_values_written_behind_its_back(app: Application) {
    create_tables().await;
    let _ = app;

    let tree = sample().await;
    // Swap C and D's numbering by hand through a query write,
    // parking on negative values to dodge the unique indexes.
    use laravel::db::Values;
    for (id, lft, rgt) in [(tree.c.id, -2, -5), (tree.d.id, 2, 3), (tree.e.id, -3, -4)] {
        laravel::model::__query::<Category>()
            .filter(Category::id.eq(id))
            .update_values(Values::new().set("lft", lft).set("rgt", rgt))
            .await
            .unwrap();
    }
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(tree.c.id))
        .update_values(Values::new().set("lft", 4).set("rgt", 7).set("depth", 9))
        .await
        .unwrap();
    laravel::model::__query::<Category>()
        .filter(Category::id.eq(tree.e.id))
        .update_values(Values::new().set("lft", 5).set("rgt", 6))
        .await
        .unwrap();

    let a = reload(tree.a.id).await;
    let report = a.verify_tree().await.unwrap();
    assert!(!report.is_healthy(), "{report:?}");

    // Sibling order follows the stored left values, so the repair
    // keeps D before C: the order the corrupt values described.
    let fixed = a.fix_tree().await.unwrap();
    assert!(fixed.rewritten > 0);
    assert!(a.verify_tree().await.unwrap().is_healthy());
    assert_eq!(tree_names(1).await, vec!["A", "D", "C", "E", "B"]);
    let c = reload(tree.c.id).await;
    assert_eq!(c.depth, 1);
}

#[laravel::test(app = create_app)]
async fn depth_limit_refuses_deeper_nesting(app: Application) {
    create_tables().await;
    let _ = app;

    let root = create!(Menu {
        name: "root".to_string()
    })
    .await
    .unwrap();
    let mut child = create!(Menu {
        name: "child".to_string()
    })
    .await
    .unwrap();
    child.append_to(&root).await.unwrap();
    let mut grandchild = create!(Menu {
        name: "grandchild".to_string()
    })
    .await
    .unwrap();
    grandchild.append_to(&child).await.unwrap();
    assert_eq!(grandchild.depth, 2);

    let mut too_deep = create!(Menu {
        name: "too deep".to_string()
    })
    .await
    .unwrap();
    let refused = too_deep.append_to(&grandchild).await;
    assert!(
        matches!(
            refused,
            Err(NestedSetError::DepthExceeded { depth: 3, max: 2 })
        ),
        "got {refused:?}"
    );
    // The refused node is still a root, and the tree is healthy.
    let stored = laravel::model::__query::<Menu>()
        .filter(Menu::id.eq(too_deep.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.parent_id, None);
    assert!(root.verify_tree().await.unwrap().is_healthy());
}

#[laravel::test(app = create_app)]
async fn scoped_trees_are_isolated(app: Application) {
    create_tables().await;
    let _ = app;

    let _tree = sample().await;
    let other = make_category(2, "Other").await;
    assert_eq!((other.lft, other.rgt), (1, 2));
    assert_eq!(tree_names(2).await, vec!["Other"]);
    assert_eq!(tree_names(1).await, vec!["A", "C", "E", "D", "B"]);
    assert!(other.verify_tree().await.unwrap().is_healthy());
    assert_eq!(other.verify_tree().await.unwrap().nodes, 1);
}
