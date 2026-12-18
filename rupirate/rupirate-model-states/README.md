# rupirate-model-states

Typed state machines on model columns, for Laravel Rust.

A model declares its states as a Rust enum, its allowed moves as a transition map, and the two together as a state field. New rows start in the initial state, a direct assignment that skips the machine is refused, and every transition writes with a compare-and-swap inside a transaction, so an invalid move changes nothing and two racing moves cannot both win. It is a port of `spatie/laravel-model-states` for Laravel PHP, rebuilt natively in Rust with typed states instead of state class names in configuration. It is not affiliated with Spatie or Laravel.

## Features

- Typed state enums with an allowlist: a stored or submitted value that is not a declared state is refused, never passed through.
- An allowed-transition map (`Transitions`), including `allow_from`, `allow_to`, and `allow_any_to`. Everything undeclared is refused, self-transitions included.
- Strict initial states on create, so mass-assigning `state = "shipped"` cannot skip the machine. Imports can opt out per field.
- Direct assignments checked in `Hooks::updating`, so setting the column and saving cannot bypass the map.
- Guards that veto with a reason, before and after hooks inside the transaction that roll back with it, and committed hooks for mail and other external side effects.
- Compare-and-swap transitions: the loser of a race gets `ConcurrentTransition` and writes nothing.
- `force_transition_to` for admin corrections, `repair_state` for unknown stored values, and `where_state` query scopes.
- A second machine on the same model (order status plus payment status) as a plain `StateField` value.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["model_states"] }
```

```bash
# Or with cargo:
cargo add rupirate --features model_states
```

Examples use the facade paths (`rupirate::model_states::`). If you installed the crate directly, use `rupirate_model_states::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-model-states = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-model-states = { path = "../rupirate-model-states" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::model_states::ModelStatesServiceProvider);
})
```

Add a string `state` column to the model's table, with the initial state as the database default as a second line of defence, and an index if you query by state.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

```rust
use laravel::model::{model, Changes, Draft, Hooks};
use rupirate::model_states::{HasStates, State, StateField, Transitions};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OrderState {
    Pending,
    Paid,
    Shipped,
    Cancelled,
}

impl State for OrderState {
    fn name(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Shipped => "shipped",
            Self::Cancelled => "cancelled",
        }
    }
    fn all() -> &'static [Self] {
        &[Self::Pending, Self::Paid, Self::Shipped, Self::Cancelled]
    }
}

#[model(hooks)]
pub struct Order {
    pub id: i64,
    pub state: String,
    pub total: i64,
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
                .allow_from(
                    &[OrderState::Pending, OrderState::Paid],
                    OrderState::Cancelled,
                ),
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
```

Create orders as usual; each one starts as `pending`. Then move them:

```rust
order.transition_to(OrderState::Paid).await?;
order.transition_to(OrderState::Cancelled).await?; // allowed from paid

// Orders waiting for payment:
let pending = Order::where_state(OrderState::Pending).get().await?;
```

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `MODEL_STATES_STRICT_INITIAL` | `true` | Whether fields built by the injected `States` service require new models to start in the initial state. |

A model's own `StateField` carries its own settings and does not read this configuration.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-model-states/DOCUMENTATION.md) for the full guide: guards and hooks, racing transitions, forced transitions and repair, and a second machine on one model.

## Limitations

- The state column is a string column holding the state's `name`. There is no per-state class with behaviour methods as in the PHP package; behaviour lives in guards, hooks, and your own matches on the enum.
- Writes through a query (`update`, `insert`, `upsert`) run no hooks in Laravel Rust, so they bypass the machine. Transition through `transition_to`, or treat query writes as an admin path.
- Guards and before/after hooks can run more than once when the database retries a deadlocked transaction, so keep them idempotent. External side effects belong in committed hooks.
- Transition history is not stored. Write an audit row from an after hook if you need one; it commits exactly when the transition does.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-model-states/LICENSE).
