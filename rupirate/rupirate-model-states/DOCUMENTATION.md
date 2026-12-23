# rupirate-model-states

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
  - [Declaring states](#declaring-states)
  - [Declaring transitions](#declaring-transitions)
  - [Wiring the model](#wiring-the-model)
- [Transitioning](#transitioning)
  - [Checking before you move](#checking-before-you-move)
  - [Querying by state](#querying-by-state)
  - [Parsing a state from a request](#parsing-a-state-from-a-request)
- [Guards and Hooks](#guards-and-hooks)
  - [Guards](#guards)
  - [Before and after hooks](#before-and-after-hooks)
  - [Committed hooks](#committed-hooks)
- [Creating Models](#creating-models)
- [Direct Assignments](#direct-assignments)
- [Racing Transitions](#racing-transitions)
- [Forced Transitions and Repair](#forced-transitions-and-repair)
- [A Second Machine on One Model](#a-second-machine-on-one-model)
- [Errors](#errors)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [HasStates](#hasstates)
  - [StateField](#statefield)
  - [Transitions](#transitions)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-model-states` gives a model a typed state machine on one string column. You declare the states as a Rust enum, the allowed moves between them, and the state new rows start in. Everything else is refused: an undeclared transition, an unknown state name, a create that tries to start mid-machine.

The pieces are separate types, one per concept. `State` is the enum of states and their stored names. `Transitions` is the allowed-move map. `StateField` binds a column, an initial state, a map, and any guards and hooks. `HasStates` is the trait your model implements to expose the machine. `States` is an injectable service holding application-wide defaults for fields built at runtime.

The running example is an `Order` that moves `pending` to `paid` to `shipped` to `delivered`, and can be cancelled before it ships. Every section reuses that order.

```mermaid
stateDiagram-v2
    [*] --> pending
    pending --> paid
    paid --> shipped
    shipped --> delivered
    pending --> cancelled
    paid --> cancelled
```

Examples use the facade paths (`rupirate::model_states::`). If you installed the crate directly, swap the prefix for `rupirate_model_states::` and every example works unchanged.

## Installation

Recommended, through the rupirate facade (one dependency, enable only what you need):

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["model_states"] }
```

```bash
# Or with cargo:
cargo add rupirate --features model_states
```

Examples use the facade paths (`rupirate::model_states::`). If you installed the crate directly, use `rupirate_model_states::` instead.

Or install the crate directly:

```toml
[dependencies]
rupirate-model-states = "0.2.0"
```

Register the provider:

```rust
use laravel::Application;
use rupirate::model_states::ModelStatesServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(ModelStatesServiceProvider);
});
```


The provider registers the `States` service from the configuration, for code that builds fields at runtime. No package migration is needed, and there is no config file to publish. Add a string `state` column to the model's table. Give it the initial state as the database default as a second line of defence, and an index if you query by state:

```rust
table.string("state").default("pending");
table.index(["state"]);
```

## Getting Started

### Declaring states

Declare the states as a plain enum and implement `State` with the stored name of each variant and the full list. The list is the allowlist: a value read from the column or from a request that does not name a declared state is refused.

```rust
use rupirate::model_states::State;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum OrderState {
    Pending,
    Paid,
    Shipped,
    Delivered,
    Cancelled,
}

impl State for OrderState {
    fn name(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Paid => "paid",
            Self::Shipped => "shipped",
            Self::Delivered => "delivered",
            Self::Cancelled => "cancelled",
        }
    }

    fn all() -> &'static [Self] {
        &[
            Self::Pending,
            Self::Paid,
            Self::Shipped,
            Self::Delivered,
            Self::Cancelled,
        ]
    }
}
```

State names must be unique, non-empty, at most 128 characters, and made of letters, digits, `_`, `-`, or `.`. A definition that breaks those rules, or leaves the initial state or a transition target out of `all()`, fails validation before any query runs.

### Declaring transitions

`Transitions` is the allowed-move map. Everything you do not declare is refused, including staying in the same state.

```rust
use rupirate::model_states::Transitions;

let transitions = Transitions::new()
    .allow(OrderState::Pending, OrderState::Paid)
    .allow(OrderState::Paid, OrderState::Shipped)
    .allow(OrderState::Shipped, OrderState::Delivered)
    .allow_from(
        &[OrderState::Pending, OrderState::Paid],
        OrderState::Cancelled,
    );
```

| Method | What it allows |
| --- | --- |
| `allow(from, to)` | One move. |
| `allow_to(from, &[to, ...])` | One state to several targets. |
| `allow_from(&[from, ...], to)` | Several states to one target, such as cancelling. |
| `allow_any_to(to)` | Every other declared state to `to`. The self-transition is not included. |
| `can(from, to)` | Whether a move is allowed. |
| `allowed_from(from)` / `allowed_to(to)` | The reachable states, or the states that can arrive. |
| `is_final(state)` | Whether a state has no outgoing moves. |

Allow a self-transition explicitly when re-entering a state should run hooks again, such as resending an invoice: `.allow(InvoiceState::Sent, InvoiceState::Sent)`.

### Wiring the model

Implement `HasStates` with the field definition, and call the two hook helpers from the model's `Hooks`. `states_creating` sets or validates the initial state. `states_updating` checks direct assignments against the map.

```rust
use laravel::model::{model, Changes, Draft, Hooks};
use rupirate::model_states::{HasStates, StateField, Transitions};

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
                .allow(OrderState::Shipped, OrderState::Delivered)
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

Models need no registration beyond the provider. The framework already runs `Hooks` on every single-model create and update.

## Transitioning

Move a model with `transition_to`. It returns a `Transition` record with the state left, the state entered, and whether the stored value changed.

```rust
let transition = order.transition_to(OrderState::Paid).await?;
assert_eq!(transition.from, OrderState::Pending);
assert_eq!(order.state, "paid");
```

An undeclared move is refused and writes nothing. The error names the states that were reachable, so a client working from a stale screen learns what is actually possible:

```rust
// From pending, shipping is not declared:
let refused = order.transition_to(OrderState::Shipped).await;
// Err(InvalidTransition { from: "pending", to: "shipped",
//     allowed: ["paid", "cancelled"] })
```

On any failure the model in memory is left exactly as loaded. On success its state field holds the new state.

### Checking before you move

Read the current state and the reachable next states without writing:

```rust
order.current_state()?;                       // OrderState::Pending
order.is_in_state(OrderState::Pending);       // true
order.can_transition_to(OrderState::Paid)?;   // true
order.allowed_next_states()?;                 // [Paid, Cancelled]
```

`can_transition_to` checks the map only. A guard can still veto, a hook can still fail, and another writer can still win the race, so treat it as a display hint, not a promise. `current_state` fails when the stored value is not a declared state. `is_in_state` answers `false` for such a value instead of failing.

### Querying by state

`where_state` and `where_state_in` return a query you can keep building on. The excluding form, `where_state_not`, lives on the field itself: `Order::state_field().where_state_not(OrderState::Cancelled)`.

```rust
let pending = Order::where_state(OrderState::Pending).get().await?;
let open = Order::where_state_in(&[OrderState::Pending, OrderState::Paid])
    .get()
    .await?;
```

An empty list to `where_state_in` matches no rows.

### Parsing a state from a request

Parse submitted names against the allowlist. Casing, surrounding spaces, and anything undeclared are refused:

```rust
let state = Order::state_field().parse_state(input)?; // "paid" only
```

## Guards and Hooks

Guards and hooks attach to the field definition. They run in a fixed order inside one transition: guards, before hooks, the write, after hooks, then committed hooks after the commit.

### Guards

A guard is a synchronous check that can veto a transition with a reason. It sees the loaded model:

```rust
StateField::new(Order::state, OrderState::Pending, transitions)
    .guard(|order, _from, to| {
        if to == OrderState::Paid && order.total <= 0 {
            Err("an order with no total cannot be paid".to_string())
        } else {
            Ok(())
        }
    })
```

The first rejection stops the transition with `GuardRejected` and nothing is written. For a check that must read fresh database state, use a before hook instead; it runs inside the transaction.

### Before and after hooks

Before hooks run inside the transaction, before the new state is written. After hooks run inside the same transaction, after the write. Returning an error from either rolls the whole transition back, including anything any hook wrote to the same database connection:

```rust
StateField::new(Order::state, OrderState::Pending, transitions)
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
```

An audit row written in an after hook therefore exists exactly when the transition does. This is how you keep transition history; the package does not store it for you.

Hooks receive a copy of the model, before the change for a before hook and after it for an after hook. Mutating the copy changes nothing. Hooks validate and record; they do not edit the model.

**Warning:** Guards and before/after hooks can run more than once when the database retries a deadlocked transaction. Keep them idempotent. Writes to the same connection roll back with a failed attempt; external calls do not, which is what committed hooks are for.

### Committed hooks

Committed hooks run after the transaction commits, through the framework's `after_commit`. Put external side effects here: mail, HTTP calls, queue pushes.

```rust
StateField::new(Order::state, OrderState::Pending, transitions)
    .on_committed(|order, _from, to| {
        Box::pin(async move {
            if to == OrderState::Shipped {
                send_shipping_mail(order.id).await?;
            }
            Ok(())
        })
    })
```

A committed hook failure cannot undo the transition. It is reported as `CommittedHookFailed`, the remaining committed hooks do not run, and the model in memory already holds the new state, so you know not to retry the transition itself. Retry the hook's own work instead.

If you call `transition_to` inside your own outer transaction, the transition runs in a savepoint and committed hooks wait for your commit. If your transaction rolls back, the committed hooks are discarded, but the model in memory was already updated; reload it.

## Creating Models

A create that does not set the state column starts in the initial state. A create that sets it must name the initial state, under the default strict rules:

```rust
let order = create!(Order { total: 100 }).await?; // state = "pending"

let skipped = create!(Order {
    total: 100,
    state: "shipped".to_string()
})
.await; // Err: a new model must start in `pending`
```

This closes the mass-assignment hole where a request sets `state` on create and skips every transition rule. For imports and seeds that legitimately start mid-machine, opt out per field. The allowlist still applies:

```rust
StateField::new(Import::state, OrderState::Pending, transitions)
    .allow_any_initial_state()
```

## Direct Assignments

Assigning the column and saving goes through `Hooks::updating`, where `states_updating` checks the change against the map:

```rust
update!(order { state: "shipped".to_string() }).await?; // refused from pending
update!(order { state: "paid".to_string() }).await?;    // allowed, no hooks run
```

Guards and hooks do not run for a direct assignment. Use `transition_to` when they should.

**Warning:** Writes through a query (`Order::query().filter(..).update(..)`, `insert`, `upsert`) run no hooks in Laravel Rust, so they bypass the machine entirely. Transition through `transition_to`, or treat query writes as an admin path and guard them yourself.

## Racing Transitions

Two requests load the same pending order. One pays it, the other cancels it. The write is a compare-and-swap: the row updates only while it still holds the state the model was loaded in, inside a transaction that retries on deadlock.

```rust
match order.transition_to(OrderState::Cancelled).await {
    Ok(_) => { /* this request won */ }
    Err(ModelStatesError::ConcurrentTransition { actual, .. }) => {
        // Another writer moved it first; `actual` is the state now.
        // Reload and decide again.
    }
    Err(error) => return Err(error.into()),
}
```

Exactly one racer wins. The loser writes nothing, runs no after or committed hooks, and its model still holds the state it loaded. A row deleted in the meantime reports `NotFound` instead.

## Forced Transitions and Repair

`force_transition_to` skips the allowed-transition map and nothing else. Guards, hooks, the allowlist, and the compare-and-swap still apply. It is for admin corrections; name the call site accordingly:

```rust
order.force_transition_to(OrderState::Delivered).await?;
```

Forcing to the current state is a no-op that runs no hooks and reports `changed: false`. An explicitly allowed self-transition is different: it runs hooks and reports `changed: true`.

A stored value that is not a declared state, left by a manual edit, an import, or a removed state, refuses every normal operation with `UnknownState`. Put the row back with `repair_state`, which bypasses the map, guards, and hooks because there is no known state to hand them, but still compare-and-swaps on the exact stored value:

```rust
Order::state_field()
    .repair_state(&mut order, OrderState::Pending)
    .await?;
```

## A Second Machine on One Model

A model implements `HasStates` once, for its main machine. A second machine is a plain `StateField` value with the same methods:

```rust
impl Order {
    fn payment_states() -> StateField<Self, PaymentState> {
        StateField::new(
            Order::payment_state,
            PaymentState::Unpaid,
            Transitions::new().allow(PaymentState::Unpaid, PaymentState::Paid),
        )
    }
}

// In Hooks::creating, alongside states_creating:
Order::payment_states().creating(order)?;

// In Hooks::updating, alongside states_updating:
Order::payment_states().updating(changes)?;

// Moving it:
Order::payment_states()
    .transition_to(&mut order, PaymentState::Paid)
    .await?;
```

## Errors

Every operation returns `ModelStatesError`. Refusals carry a `422` status when they reach a handler with `?`, a lost race carries `409`, a deleted row `404`, and a broken definition or database failure `500`.

| Variant | Meaning |
| --- | --- |
| `UnknownState` | A stored or submitted value is not a declared state. The value is truncated in the error. |
| `InvalidTransition` | The map does not allow the move. Carries the reachable states. |
| `InitialStateNotAllowed` | A create tried to start outside the initial state under strict rules. |
| `GuardRejected` | A guard vetoed the transition, with its reason. |
| `HookFailed` | A before or after hook failed. The transition rolled back. |
| `CommittedHookFailed` | A committed hook failed after the commit. The transition stands. |
| `ConcurrentTransition` | Another writer changed the state first. Reload and decide again. |
| `NotFound` | The model's row no longer exists. |
| `InvalidDefinition` | The state definition is inconsistent. A programming error, caught before any query. |
| `Database` | The query failed. |

Nothing is written when a refusal is returned, apart from the committed-hook case where the transition itself has already committed.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `MODEL_STATES_STRICT_INITIAL` | `true` | Whether fields built by the injected `States` service require new models to start in the initial state. |

The provider registers a `States` service built from this configuration, for code that builds fields at runtime. A model's own `StateField` carries its own settings and does not read this configuration, so two models can differ while the service keeps one application-wide default.

## API Reference

### HasStates

Your model implements `HasStates` once, for its main machine. The trait provides the rest:

| Method | What it does |
|---|---|
| `state_field()` | The field definition you declare |
| `states_creating(draft)` | Call from `Hooks::creating`; sets or validates the initial state |
| `states_updating(changes)` | Call from `Hooks::updating`; checks direct assignments |
| `transition_to(state)` | Move through the map, with guards, hooks, and compare-and-swap |
| `force_transition_to(state)` | Skip the map for an admin correction; guards and hooks still run |
| `current_state()` | The typed state, or `UnknownState` for an undeclared stored value |
| `is_in_state(state)` | Whether the stored value names that state |
| `can_transition_to(state)` | Whether the map allows the move; guards can still veto |
| `allowed_next_states()` | The states reachable from the current one |
| `where_state(state)` | Query scope for one state |
| `where_state_in(&[states])` | Query scope for several states; an empty list matches nothing |

### StateField

A `StateField` binds one column to one machine. A second machine on the same model is a plain `StateField` value with the same operations, taking the model as an argument:

| Method | What it does |
|---|---|
| `StateField::new(column, initial, transitions)` | Declare the machine |
| `allow_any_initial_state()` | Let creates start mid-machine, for imports |
| `guard(closure)` | Veto a transition with a reason |
| `before_transition(hook)` | Run inside the transaction, before the write |
| `after_transition(hook)` | Run inside the transaction, after the write |
| `on_committed(hook)` | Run after the commit, for external side effects |
| `parse_state(name)` | Parse a submitted name against the allowlist |
| `creating(draft)` / `updating(changes)` | The hook helpers for a second machine |
| `transition_to(model, state)` | Move the model through this field |
| `force_transition_to(model, state)` | Skip the map on this field |
| `repair_state(model, state)` | Put an unknown stored value back into the machine |
| `where_state(state)` / `where_state_in(&[states])` / `where_state_not(state)` | Query scopes on this field |
| `validate()` | Check the definition before any query runs |

### Transitions

| Method | What it does |
|---|---|
| `Transitions::new()` | An empty map; everything is refused |
| `allow(from, to)` | Allow one move |
| `allow_to(from, &[targets])` | Allow one state to several targets |
| `allow_from(&[sources], to)` | Allow several states to one target |
| `allow_any_to(to)` | Allow every other declared state to `to` |
| `can(from, to)` | Whether a move is allowed |
| `allowed_from(state)` / `allowed_to(state)` | Reachable states, or states that can arrive |
| `is_final(state)` | Whether a state has no outgoing moves |
| `pairs()` | Every declared move |

The `States` service builds fields with application-wide defaults: `States::new(strict_initial)`, `States::from_config(config)`, `strict_initial()`, and `field(column, initial, transitions)`.

## Limitations

- The state column is a string column holding the state's `name`. There is no per-state class with behaviour methods; behaviour lives in guards, hooks, and your own matches on the enum.
- Writes through a query run no hooks, so they bypass the machine. See Direct Assignments.
- Guards see the loaded model, which another writer may have changed since. The compare-and-swap protects the state itself; a guard that depends on other columns should re-read them in a before hook, inside the transaction.
- Transition history is not stored. Write an audit row from an after hook.
- Database proofs for this package are SQLite only. Row locking and deadlock retry follow the framework's transaction behaviour on PostgreSQL and MySQL but were not exercised live.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-model-states/LICENSE).
