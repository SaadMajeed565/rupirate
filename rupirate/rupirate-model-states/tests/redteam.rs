use laravel::db::Values;
use laravel::model::{create, model, Changes, Draft, Hooks};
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
    Cancelled,
}

impl State for OrderState {
    fn name(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Cancelled => "cancelled",
        }
    }
    fn all() -> &'static [Self] {
        &[Self::Pending, Self::Paid, Self::Cancelled]
    }
}

#[model(hooks)]
pub struct Order {
    pub id: i64,
    pub state: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl HasStates for Order {
    type State = OrderState;

    fn state_field() -> StateField<Self, OrderState> {
        StateField::new(
            Order::state,
            OrderState::Pending,
            Transitions::new()
                .allow(OrderState::Pending, OrderState::Paid)
                .allow(OrderState::Pending, OrderState::Cancelled),
        )
    }
}

impl Hooks for Order {
    async fn creating(order: &mut Draft<Self>) -> laravel::Result<()> {
        Order::states_creating(order)
    }

    async fn updating(&mut self, changes: &Changes<Self>) -> laravel::Result<()> {
        Order::states_updating(changes)
    }
}

async fn create_tables() {
    laravel::db::query!("CREATE TABLE IF NOT EXISTS orders (id INTEGER PRIMARY KEY AUTOINCREMENT, state TEXT NOT NULL DEFAULT 'pending', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)")
        .statement()
        .await
        .unwrap();
}

async fn reload(id: i64) -> Order {
    laravel::model::__query::<Order>()
        .filter(Order::id.eq(id))
        .first()
        .await
        .unwrap()
        .unwrap()
}

#[laravel::test(app = create_app)]
async fn stale_model_loses_the_race_cleanly(app: Application) {
    create_tables().await;
    let _ = app;

    let order = create!(Order {}).await.unwrap();
    let mut winner = reload(order.id).await;
    let mut loser = reload(order.id).await;

    winner.transition_to(OrderState::Paid).await.unwrap();
    // The loser still thinks the order is pending, where cancelling
    // is allowed. The compare-and-swap refuses it.
    let lost = loser.transition_to(OrderState::Cancelled).await;
    match lost {
        Err(ModelStatesError::ConcurrentTransition { expected, actual }) => {
            assert_eq!(expected, "pending");
            assert_eq!(actual, "paid");
        }
        other => panic!("expected ConcurrentTransition, got {other:?}"),
    }
    assert_eq!(loser.state, "pending");
    assert_eq!(reload(order.id).await.state, "paid");
}

#[laravel::test(app = create_app)]
async fn racing_transitions_have_exactly_one_winner(app: Application) {
    create_tables().await;
    let _ = app;

    let order = create!(Order {}).await.unwrap();
    let mut first = reload(order.id).await;
    let mut second = reload(order.id).await;

    let (one, two) = tokio::join!(
        first.transition_to(OrderState::Paid),
        second.transition_to(OrderState::Cancelled)
    );
    let winners = [one.is_ok(), two.is_ok()].iter().filter(|ok| **ok).count();
    assert_eq!(winners, 1);
    let stored = reload(order.id).await.state;
    assert!(stored == "paid" || stored == "cancelled");
}

#[laravel::test(app = create_app)]
async fn unknown_stored_value_is_refused_and_repairable(app: Application) {
    create_tables().await;
    let _ = app;

    let order = create!(Order {}).await.unwrap();
    // A value written behind the package's back, as an import, a
    // manual edit, or a removed state would leave it.
    laravel::model::__query::<Order>()
        .filter(Order::id.eq(order.id))
        .update_values(Values::new().set("state", "shipped".to_string()))
        .await
        .unwrap();

    let mut broken = reload(order.id).await;
    assert!(matches!(
        broken.current_state(),
        Err(ModelStatesError::UnknownState { .. })
    ));
    assert!(!broken.is_in_state(OrderState::Pending));
    assert!(matches!(
        broken.transition_to(OrderState::Paid).await,
        Err(ModelStatesError::UnknownState { .. })
    ));
    assert!(matches!(
        broken.force_transition_to(OrderState::Paid).await,
        Err(ModelStatesError::UnknownState { .. })
    ));

    let repaired = Order::state_field()
        .repair_state(&mut broken, OrderState::Pending)
        .await
        .unwrap();
    assert!(repaired);
    assert_eq!(broken.state, "pending");
    assert_eq!(reload(order.id).await.state, "pending");

    // Repairing to the state already stored is a no-op.
    let noop = Order::state_field()
        .repair_state(&mut broken, OrderState::Pending)
        .await
        .unwrap();
    assert!(!noop);

    // Repair must not bypass the transition map for a known state.
    assert!(Order::state_field()
        .repair_state(&mut broken, OrderState::Paid)
        .await
        .is_err());
    assert_eq!(reload(order.id).await.state, "pending");
}

#[laravel::test(app = create_app)]
async fn request_values_are_allowlisted(app: Application) {
    create_tables().await;
    let _ = app;

    let field = Order::state_field();
    assert_eq!(field.parse_state("paid").unwrap(), OrderState::Paid);
    for hostile in [
        "Paid",
        "PAID",
        " paid",
        "paid ",
        "paid' OR '1'='1",
        "pending,paid",
        "",
        "shipped",
    ] {
        assert!(
            matches!(
                field.parse_state(hostile),
                Err(ModelStatesError::UnknownState { .. })
            ),
            "accepted hostile value {hostile:?}"
        );
    }

    // A huge stored value is truncated in the error, not echoed
    // whole into logs.
    let huge = "x".repeat(10_000);
    match field.parse_state(&huge) {
        Err(ModelStatesError::UnknownState { value }) => {
            assert!(value.chars().count() <= 131);
        }
        other => panic!("expected UnknownState, got {other:?}"),
    }
}

#[laravel::test(app = create_app)]
async fn deleted_row_reports_not_found(app: Application) {
    create_tables().await;
    let _ = app;

    let mut order = create!(Order {}).await.unwrap();
    laravel::model::__query::<Order>()
        .filter(Order::id.eq(order.id))
        .delete()
        .await
        .unwrap();

    let gone = order.transition_to(OrderState::Paid).await;
    assert!(matches!(gone, Err(ModelStatesError::NotFound { .. })));
    assert_eq!(order.state, "pending");
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum DuplicateNames {
    A,
    B,
}

impl State for DuplicateNames {
    fn name(&self) -> &'static str {
        "same"
    }
    fn all() -> &'static [Self] {
        &[Self::A, Self::B]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum MissingFromAll {
    A,
    B,
}

impl State for MissingFromAll {
    fn name(&self) -> &'static str {
        match self {
            Self::A => "a",
            Self::B => "b",
        }
    }
    fn all() -> &'static [Self] {
        &[Self::A]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum BadName {
    A,
}

impl State for BadName {
    fn name(&self) -> &'static str {
        "not a state!"
    }
    fn all() -> &'static [Self] {
        &[Self::A]
    }
}

#[test]
fn broken_definitions_fail_validation() {
    let duplicate = StateField::<Order, DuplicateNames>::new(
        Order::state,
        DuplicateNames::A,
        Transitions::new(),
    );
    assert!(matches!(
        duplicate.validate(),
        Err(ModelStatesError::InvalidDefinition(_))
    ));

    let missing_initial = StateField::<Order, MissingFromAll>::new(
        Order::state,
        MissingFromAll::B,
        Transitions::new(),
    );
    assert!(matches!(
        missing_initial.validate(),
        Err(ModelStatesError::InvalidDefinition(_))
    ));

    let missing_transition = StateField::<Order, MissingFromAll>::new(
        Order::state,
        MissingFromAll::A,
        Transitions::new().allow(MissingFromAll::A, MissingFromAll::B),
    );
    assert!(matches!(
        missing_transition.validate(),
        Err(ModelStatesError::InvalidDefinition(_))
    ));

    let bad_name = StateField::<Order, BadName>::new(Order::state, BadName::A, Transitions::new());
    assert!(matches!(
        bad_name.validate(),
        Err(ModelStatesError::InvalidDefinition(_))
    ));
}

/// An after hook that rewrites the row behind the transition's
/// back must not be able to smuggle a different state past the map:
/// the transition verifies the row still holds what it wrote and
/// rolls everything back when it does not.
#[model(hooks)]
pub struct Saboteur {
    pub id: i64,
    pub state: String,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl HasStates for Saboteur {
    type State = OrderState;

    fn state_field() -> StateField<Self, OrderState> {
        StateField::new(
            Saboteur::state,
            OrderState::Pending,
            Transitions::new().allow(OrderState::Pending, OrderState::Paid),
        )
        .after_transition(|row, _from, _to| {
            Box::pin(async move {
                laravel::model::__query::<Saboteur>()
                    .filter(Saboteur::id.eq(row.id))
                    .update_values(Values::new().set("state", "cancelled".to_string()))
                    .await
                    .map_err(|error| error.to_string())?;
                Ok(())
            })
        })
    }
}

impl Hooks for Saboteur {
    async fn creating(row: &mut Draft<Self>) -> laravel::Result<()> {
        Saboteur::states_creating(row)
    }
}

#[laravel::test(app = create_app)]
async fn hook_rewriting_the_row_rolls_back(app: Application) {
    create_tables().await;
    laravel::db::query!("CREATE TABLE IF NOT EXISTS saboteurs (id INTEGER PRIMARY KEY AUTOINCREMENT, state TEXT NOT NULL DEFAULT 'pending', created_at TEXT NOT NULL, updated_at TEXT NOT NULL)")
        .statement()
        .await
        .unwrap();
    let _ = app;

    let mut row = create!(Saboteur {}).await.unwrap();
    let failed = row.transition_to(OrderState::Paid).await;
    assert!(
        matches!(failed, Err(ModelStatesError::ConcurrentTransition { .. })),
        "expected ConcurrentTransition, got {failed:?}"
    );
    assert_eq!(row.state, "pending");
    let stored = laravel::model::__query::<Saboteur>()
        .filter(Saboteur::id.eq(row.id))
        .first()
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, "pending");
}

#[laravel::test(app = create_app)]
async fn stale_repair_loses_the_race_cleanly(app: Application) {
    create_tables().await;
    let _ = app;

    let order = create!(Order {}).await.unwrap();
    laravel::model::__query::<Order>()
        .filter(Order::id.eq(order.id))
        .update_values(Values::new().set("state", "bogus".to_string()))
        .await
        .unwrap();
    let mut stale = reload(order.id).await;

    // Someone else repairs the row first.
    laravel::model::__query::<Order>()
        .filter(Order::id.eq(order.id))
        .update_values(Values::new().set("state", "paid".to_string()))
        .await
        .unwrap();

    let lost = Order::state_field()
        .repair_state(&mut stale, OrderState::Pending)
        .await;
    assert!(
        matches!(lost, Err(ModelStatesError::ConcurrentTransition { .. })),
        "expected ConcurrentTransition, got {lost:?}"
    );
    assert_eq!(stale.state, "bogus");
    assert_eq!(reload(order.id).await.state, "paid");
}
