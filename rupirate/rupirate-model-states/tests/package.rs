use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Mutex;

use laravel::model::{create, model, update, Changes, Draft, Hooks};
use laravel::Application;
use rupirate_model_states::{
    HasStates, ModelStatesError, ModelStatesServiceProvider, State, StateField, Transitions,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(ModelStatesServiceProvider);
        })
        .create()
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OrderState {
    Pending,
    Paid,
    Shipped,
    Delivered,
    Cancelled,
    Refunded,
}

impl State for OrderState {
    fn name(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Shipped => "shipped",
            Self::Delivered => "delivered",
            Self::Cancelled => "cancelled",
            Self::Refunded => "refunded",
        }
    }
    fn all() -> &'static [Self] {
        &[
            Self::Pending,
            Self::Paid,
            Self::Shipped,
            Self::Delivered,
            Self::Cancelled,
            Self::Refunded,
        ]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum PaymentState {
    Unpaid,
    Paid,
}

impl State for PaymentState {
    fn name(&self) -> &'static str {
        match self {
            Self::Unpaid => "unpaid",
            Self::Paid => "paid",
        }
    }
    fn all() -> &'static [Self] {
        &[Self::Unpaid, Self::Paid]
    }
}

/// The running example: an order with a status machine, a second
/// payment machine, a guard, and an audit hook.
#[model(hooks)]
pub struct Order {
    pub id: i64,
    pub state: String,
    pub payment_state: String,
    pub total: i64,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Order {
    fn payment_states() -> StateField<Self, PaymentState> {
        StateField::new(
            Order::payment_state,
            PaymentState::Unpaid,
            Transitions::new().allow(PaymentState::Unpaid, PaymentState::Paid),
        )
    }
}

impl HasStates for Order {
    type State = OrderState;

    fn state_field() -> StateField<Self, OrderState> {
        StateField::new(
            Order::state,
            OrderState::Pending,
            Transitions::new()
                .allow(OrderState::Pending, OrderState::Paid)
                .allow(OrderState::Paid, OrderState::Shipped)
                .allow(OrderState::Paid, OrderState::Refunded)
                .allow(OrderState::Shipped, OrderState::Delivered)
                .allow_from(
                    &[OrderState::Pending, OrderState::Paid],
                    OrderState::Cancelled,
                ),
        )
        .guard(|order, _from, to| {
            if to == OrderState::Paid && order.total <= 0 {
                Err("an order with no total cannot be paid".to_string())
            } else {
                Ok(())
            }
        })
        .after_transition(|order, from, to| {
            Box::pin(async move {
                create!(Audit {
                    order_id: order.id,
                    from_state: from.name().to_string(),
                    to_state: to.name().to_string()
                })
                .await
                .map_err(|error| error.to_string())?;
                Ok(())
            })
        })
    }
}

impl Hooks for Order {
    async fn creating(order: &mut Draft<Self>) -> laravel::Result<()> {
        Order::states_creating(order)?;
        Order::payment_states().creating(order)?;
        Ok(())
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Order::states_updating(changes)?;
        Order::payment_states().updating(changes)?;
        Ok(())
    }
}

#[model]
pub struct Audit {
    pub id: i64,
    pub order_id: i64,
    pub from_state: String,
    pub to_state: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum InvoiceState {
    Draft,
    Sent,
    Paid,
}

impl State for InvoiceState {
    fn name(&self) -> &'static str {
        match self {
            Self::Draft => "draft",
            Self::Sent => "sent",
            Self::Paid => "paid",
        }
    }
    fn all() -> &'static [Self] {
        &[Self::Draft, Self::Sent, Self::Paid]
    }
}

/// Hook entries carry the invoice's `marker`, a per-test unique
/// value, because the invoice tests run in parallel against
/// separate databases whose row ids collide. Filtering by marker
/// keeps one test's hooks out of another's assertions.
static HOOK_LOG: Mutex<Vec<(i64, &'static str)>> = Mutex::new(Vec::new());
static NEXT_MARKER: AtomicI64 = AtomicI64::new(1);

fn log_hook(marker: i64, entry: &'static str) {
    HOOK_LOG.lock().unwrap().push((marker, entry));
}

fn hook_log(marker: i64) -> Vec<&'static str> {
    HOOK_LOG
        .lock()
        .unwrap()
        .iter()
        .filter(|(m, _)| *m == marker)
        .map(|(_, entry)| *entry)
        .collect()
}

/// Hooks that can be made to fail by column flags, to prove
/// ordering and rollback.
#[model(hooks)]
pub struct Invoice {
    pub id: i64,
    pub marker: i64,
    pub state: String,
    pub fail_before: bool,
    pub fail_after: bool,
    pub fail_committed: bool,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl HasStates for Invoice {
    type State = InvoiceState;

    fn state_field() -> StateField<Self, InvoiceState> {
        StateField::new(
            Invoice::state,
            InvoiceState::Draft,
            Transitions::new()
                .allow(InvoiceState::Draft, InvoiceState::Sent)
                .allow(InvoiceState::Sent, InvoiceState::Sent)
                .allow(InvoiceState::Sent, InvoiceState::Paid),
        )
        .before_transition(|invoice, _from, _to| {
            Box::pin(async move {
                log_hook(invoice.marker, "before");
                create!(Audit {
                    order_id: invoice.id,
                    from_state: "before".to_string(),
                    to_state: "before".to_string()
                })
                .await
                .map_err(|error| error.to_string())?;
                if invoice.fail_before {
                    return Err("before hook refused".to_string());
                }
                Ok(())
            })
        })
        .after_transition(|invoice, _from, _to| {
            Box::pin(async move {
                log_hook(invoice.marker, "after");
                create!(Audit {
                    order_id: invoice.id,
                    from_state: "after".to_string(),
                    to_state: "after".to_string()
                })
                .await
                .map_err(|error| error.to_string())?;
                if invoice.fail_after {
                    return Err("after hook refused".to_string());
                }
                Ok(())
            })
        })
        .on_committed(|invoice, _from, _to| {
            Box::pin(async move {
                log_hook(invoice.marker, "committed");
                if invoice.fail_committed {
                    return Err("committed hook refused".to_string());
                }
                Ok(())
            })
        })
    }
}

impl Hooks for Invoice {
    async fn creating(invoice: &mut Draft<Self>) -> laravel::Result<()> {
        Invoice::states_creating(invoice)
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Invoice::states_updating(changes)
    }
}

/// Imports may start in any declared state.
#[model(hooks)]
pub struct Import {
    pub id: i64,
    pub state: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl HasStates for Import {
    type State = OrderState;

    fn state_field() -> StateField<Self, OrderState> {
        StateField::new(
            Import::state,
            OrderState::Pending,
            Transitions::new().allow(OrderState::Pending, OrderState::Paid),
        )
        .allow_any_initial_state()
    }
}

impl Hooks for Import {
    async fn creating(import: &mut Draft<Self>) -> laravel::Result<()> {
        Import::states_creating(import)
    }
}

async fn create_tables() {
    macro_rules! ddl {
        ($sql:literal) => {
            laravel::db::query!($sql).statement().await.unwrap()
        };
    }
    ddl!("CREATE TABLE IF NOT EXISTS orders (id INTEGER PRIMARY KEY AUTOINCREMENT, state TEXT NOT NULL DEFAULT 'pending', payment_state TEXT NOT NULL DEFAULT 'unpaid', total INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS audits (id INTEGER PRIMARY KEY AUTOINCREMENT, order_id INTEGER NOT NULL, from_state TEXT NOT NULL, to_state TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS invoices (id INTEGER PRIMARY KEY AUTOINCREMENT, state TEXT NOT NULL DEFAULT 'draft', fail_before INTEGER NOT NULL DEFAULT 0, fail_after INTEGER NOT NULL DEFAULT 0, fail_committed INTEGER NOT NULL DEFAULT 0, marker INTEGER NOT NULL DEFAULT 0, created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
    ddl!("CREATE TABLE IF NOT EXISTS imports (id INTEGER PRIMARY KEY AUTOINCREMENT, state TEXT NOT NULL DEFAULT 'pending', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)");
}

async fn make_order(total: i64) -> Order {
    create!(Order { total }).await.unwrap()
}

async fn stored_order_state(id: i64) -> String {
    Order::where_state_in(OrderState::all())
        .get()
        .await
        .unwrap()
        .into_iter()
        .find(|order| order.id == id)
        .map(|order| order.state)
        .unwrap_or_default()
}

async fn audit_count() -> usize {
    laravel::model::__query::<Audit>()
        .get()
        .await
        .unwrap()
        .len()
}

#[laravel::test(app = create_app)]
async fn create_starts_in_the_initial_state(app: Application) {
    create_tables().await;
    let _ = app;

    let order = make_order(100).await;
    assert_eq!(order.state, "pending");
    assert_eq!(order.payment_state, "unpaid");
    assert_eq!(order.current_state().unwrap(), OrderState::Pending);
    assert!(order.is_in_state(OrderState::Pending));
    assert!(order.can_transition_to(OrderState::Paid).unwrap());
    assert!(!order.can_transition_to(OrderState::Shipped).unwrap());
    assert_eq!(
        order.allowed_next_states().unwrap(),
        vec![OrderState::Paid, OrderState::Cancelled]
    );
}

#[laravel::test(app = create_app)]
async fn create_cannot_skip_the_machine(app: Application) {
    create_tables().await;
    let _ = app;

    let skipped = create!(Order {
        total: 100,
        state: "shipped".to_string()
    })
    .await;
    assert!(skipped.is_err());

    let unknown = create!(Order {
        total: 100,
        state: "bogus".to_string()
    })
    .await;
    assert!(unknown.is_err());

    // The import model opted out of strict initial states, but the
    // allowlist still applies.
    let imported = create!(Import {
        state: "shipped".to_string()
    })
    .await
    .unwrap();
    assert_eq!(imported.state, "shipped");
    let bad_import = create!(Import {
        state: "bogus".to_string()
    })
    .await;
    assert!(bad_import.is_err());
}

#[laravel::test(app = create_app)]
async fn transitions_follow_the_map_and_write_audit(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = make_order(100).await;

    let invalid = order.transition_to(OrderState::Shipped).await;
    assert!(matches!(
        invalid,
        Err(ModelStatesError::InvalidTransition { .. })
    ));
    assert_eq!(order.state, "pending");
    assert_eq!(audit_count().await, 0);

    let transition = order.transition_to(OrderState::Paid).await.unwrap();
    assert_eq!(transition.from, OrderState::Pending);
    assert_eq!(transition.to, OrderState::Paid);
    assert!(transition.changed);
    assert!(!transition.forced);
    assert_eq!(order.state, "paid");
    assert_eq!(stored_order_state(order.id).await, "paid");
    assert_eq!(audit_count().await, 1);

    order.transition_to(OrderState::Shipped).await.unwrap();
    order.transition_to(OrderState::Delivered).await.unwrap();
    assert_eq!(audit_count().await, 3);

    // Delivered is final.
    let from_final = order.transition_to(OrderState::Cancelled).await;
    assert!(matches!(
        from_final,
        Err(ModelStatesError::InvalidTransition { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn guard_vetoes_without_writing(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = make_order(0).await;
    let rejected = order.transition_to(OrderState::Paid).await;
    assert!(matches!(
        rejected,
        Err(ModelStatesError::GuardRejected { .. })
    ));
    assert_eq!(order.state, "pending");
    assert_eq!(stored_order_state(order.id).await, "pending");
    assert_eq!(audit_count().await, 0);
}

#[laravel::test(app = create_app)]
async fn second_machine_on_the_same_model(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = make_order(100).await;
    Order::payment_states()
        .transition_to(&mut order, PaymentState::Paid)
        .await
        .unwrap();
    assert_eq!(order.payment_state, "paid");
    assert_eq!(order.state, "pending");

    // Direct assignment on the second column is checked too.
    let bypass = update!(order {
        payment_state: "unpaid".to_string()
    })
    .await;
    assert!(bypass.is_err());
}

#[laravel::test(app = create_app)]
async fn direct_update_cannot_bypass_the_map(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = make_order(100).await;
    let bypass = update!(order {
        state: "shipped".to_string()
    })
    .await;
    assert!(bypass.is_err());
    assert_eq!(stored_order_state(order.id).await, "pending");

    // An allowed direct change goes through, without hooks.
    update!(order {
        state: "paid".to_string()
    })
    .await
    .unwrap();
    assert_eq!(order.state, "paid");
    assert_eq!(audit_count().await, 0);

    // An unknown value is refused on update as well.
    let unknown = update!(order {
        state: "bogus".to_string()
    })
    .await;
    assert!(unknown.is_err());
    assert_eq!(stored_order_state(order.id).await, "paid");
}

#[laravel::test(app = create_app)]
async fn where_state_queries(app: Application) {
    create_tables().await;
    let _ = app;

    let mut first = make_order(100).await;
    let _second = make_order(100).await;
    first.transition_to(OrderState::Paid).await.unwrap();

    let pending = Order::where_state(OrderState::Pending).get().await.unwrap();
    assert_eq!(pending.len(), 1);
    let open = Order::where_state_in(&[OrderState::Pending, OrderState::Paid])
        .get()
        .await
        .unwrap();
    assert_eq!(open.len(), 2);
    let none = Order::where_state_in(&[]).get().await.unwrap();
    assert!(none.is_empty());
}

#[laravel::test(app = create_app)]
async fn force_transition_bypasses_only_the_map(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = make_order(100).await;
    let forced = order
        .force_transition_to(OrderState::Delivered)
        .await
        .unwrap();
    assert!(forced.forced);
    assert_eq!(order.state, "delivered");
    // Hooks still ran.
    assert_eq!(audit_count().await, 1);

    // Forcing to the current state is a no-op with no hooks.
    let noop = order
        .force_transition_to(OrderState::Delivered)
        .await
        .unwrap();
    assert!(!noop.changed);
    assert_eq!(audit_count().await, 1);

    // The guard still applies to a forced transition.
    let mut empty = make_order(0).await;
    let guarded = empty.force_transition_to(OrderState::Paid).await;
    assert!(matches!(
        guarded,
        Err(ModelStatesError::GuardRejected { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn hook_ordering_and_self_transition(app: Application) {
    create_tables().await;
    let _ = app;
    let marker = NEXT_MARKER.fetch_add(1, Ordering::SeqCst);

    let mut invoice = create!(Invoice {
        marker,
        fail_before: false,
        fail_after: false,
        fail_committed: false
    })
    .await
    .unwrap();
    invoice.transition_to(InvoiceState::Sent).await.unwrap();
    assert_eq!(hook_log(marker), vec!["before", "after", "committed"]);

    // The explicitly allowed self-transition runs hooks again.
    let resent = invoice.transition_to(InvoiceState::Sent).await.unwrap();
    assert!(resent.changed);
    assert_eq!(
        hook_log(marker),
        vec![
            "before",
            "after",
            "committed",
            "before",
            "after",
            "committed"
        ]
    );
}

#[laravel::test(app = create_app)]
async fn failing_hooks_roll_back_state_and_hook_writes(app: Application) {
    create_tables().await;
    let _ = app;

    let mut before = create!(Invoice {
        marker: 0,
        fail_before: true,
        fail_after: false,
        fail_committed: false
    })
    .await
    .unwrap();
    let failed = before.transition_to(InvoiceState::Sent).await;
    assert!(matches!(
        failed,
        Err(ModelStatesError::HookFailed {
            phase: "before",
            ..
        })
    ));
    assert_eq!(before.state, "draft");
    assert_eq!(audit_count().await, 0);

    let mut after = create!(Invoice {
        marker: 0,
        fail_before: false,
        fail_after: true,
        fail_committed: false
    })
    .await
    .unwrap();
    let failed = after.transition_to(InvoiceState::Sent).await;
    assert!(matches!(
        failed,
        Err(ModelStatesError::HookFailed { phase: "after", .. })
    ));
    assert_eq!(after.state, "draft");
    // Both hooks wrote audit rows before the failure; the rollback
    // took them with it.
    assert_eq!(audit_count().await, 0);
    let stored = laravel::model::__query::<Invoice>()
        .get()
        .await
        .unwrap()
        .into_iter()
        .find(|invoice| invoice.id == after.id)
        .unwrap();
    assert_eq!(stored.state, "draft");
}

#[laravel::test(app = create_app)]
async fn committed_hook_failure_keeps_the_transition(app: Application) {
    create_tables().await;
    let _ = app;

    let mut invoice = create!(Invoice {
        marker: 0,
        fail_before: false,
        fail_after: false,
        fail_committed: true
    })
    .await
    .unwrap();
    let failed = invoice.transition_to(InvoiceState::Sent).await;
    assert!(matches!(
        failed,
        Err(ModelStatesError::CommittedHookFailed { .. })
    ));
    // The transition committed, and the model says so.
    assert_eq!(invoice.state, "sent");
    let stored = laravel::model::__query::<Invoice>()
        .get()
        .await
        .unwrap()
        .into_iter()
        .find(|row| row.id == invoice.id)
        .unwrap();
    assert_eq!(stored.state, "sent");
}
