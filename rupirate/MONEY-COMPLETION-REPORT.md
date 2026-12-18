# rupirate-money completion report

Date: 2026-12-15. Version 0.1.0, built in tree, not published, not pushed, no commits.

## Necessity evidence (installed laravel-rust 0.3.0 source)

Re-checked against `~/.cargo/registry/src/index.crates.io-*/laravel-rust*-0.3.0`
(22 crates), not docs:

- `grep -ri "money|currency"` over all framework `src/`: only a doc-example
  struct (`struct Money { cents: i64, currency: String }` in
  `laravel-rust-0.3.0/src/lib.rs`), an embedded-value doc example
  (`total_amount`/`total_currency` in `laravel-rust-database-0.3.0/src/model/embed.rs`),
  a schema.org `priceCurrency` field, a view-filter doc example, and
  "concurrency" substring hits. No Money or Currency type, no ISO table, no
  formatting, no allocation.
- The framework primitive is `laravel::numeric::Decimal`
  (`laravel-rust-core-0.3.0/src/numeric.rs:145`), an exact arbitrary-precision
  decimal "for money, rates…". This package builds on it (exact bridge both
  ways) instead of duplicating it.
- Cashier composition: rupirate-cashier already uses minor units
  (`DOCUMENTATION.md`: "Money is in minor units… an invoice `total` of `2000`
  is $20.00", and `total_major()` is f64 display-only). `Money::from_minor`
  takes a cashier total with no conversion, and replaces the f64 display path.

Verdict: PASS stands. Built.

## API shape (one concept per type)

- `Money` (`src/money.rs`): i64 minor units + `Currency`. Strict `parse` /
  `parse_rounded`, checked `add`/`subtract`/`negate`/`abs`/`multiply_int`,
  `multiply_ratio`/`divide_int` with explicit `RoundingMode`, `split` /
  weighted `allocate`, `compare`, `sum`, `to_plain_string`, exact
  `to_decimal`/`from_decimal` bridge to framework `Decimal`.
- `Currency` + `Currencies` (`src/currency.rs`): ISO 4217 code, subunit
  exponent, symbol; built-in table of 65 currencies including zero-decimal
  (JPY, KRW, VND, CLP, ISK, UGX, XAF, XOF, XPF) and three-decimal (KWD, BHD,
  OMR, JOD, TND, LYD, IQD); `Currency::custom` for the rest. Equality includes
  exponent, so a fake-exponent USD never combines with real USD.
- `RoundingMode` (`src/rounding.rs`): HalfUp, HalfEven, HalfDown, Up, Down,
  Ceiling, Floor. No hidden default inside arithmetic.
- `ExchangeRate` / `ExchangeRates` (`src/exchange.rs`): exact rational rates
  from strict decimal text or ratio, subunit-aware conversion, exact inverse
  use, missing pair is `MissingRate`, never a guessed 1.0. Rates are
  app-supplied; the package never fetches.
- `MoneyFormatter` (`src/formatter.rs`): symbol or code, grouping, group and
  decimal separators, minus or accounting-parentheses negatives. Display only.
- `MoneyRule` (`src/rule.rs`): validation rule, text-only (JSON numbers
  refused), min/max bounds, negative/zero refused until allowed,
  `default_currency()` reads config.
- `MoneyCast` (`src/cast.rs`): `(minor, code)` storage pair matching the
  framework embedded-value columns; serde object
  `{"amount_minor":1999,"currency":"USD"}`, bare numbers refused.
- `MoneyConfig` / `MoneyServiceProvider`: `MONEY_DEFAULT_CURRENCY`, unknown
  code fails boot. Provider thin; logic framework-free.

No new dependencies beyond `laravel-rust` (default-features off) and `serde`,
matching sibling shape (rupirate-phone).

## Hostile coverage

- No float in amount paths: `grep -rn "f64|f32" src/` returns nothing.
- Parsing refuses exponents, grouping separators, locale commas, leading `+`,
  `.5`, `5.`, embedded spaces/newlines, zero-width characters, non-ASCII
  digits (Arabic-Indic and fullwidth tested), `NaN`/`inf`, hex, underscores,
  symbols/codes in the amount. Negative zero parses to zero. Excess precision
  refused, not rounded; `parse_rounded` is the explicit path. 64-byte input
  cap; huge values overflow cleanly at exactly i64 minor bounds.
- Arithmetic: overflow-checked everywhere including `i64::MIN` negate/abs;
  currency mismatch refused in add/subtract/compare/sum/rule bounds.
- Allocation: exhaustive small splits (-50..=50 into 1..=7) sum back exactly
  with shares within one minor unit; weighted remainder goes to largest
  fractional remainder, zero ratios get exactly zero and never a remainder
  unit, `u64::MAX` ratio against `i64::MAX` amount does not overflow.
- Exchange: wrong-direction conversion names mismatch; conversion overflow
  refused; zero/negative/exponent rate text refused.
- Rounding verified at exact halves for both signs across modes.
- Rule runs in the real validation pipeline (test app, SQLite in-memory):
  `19.99` passes and reaches handler as 1999 minor; `19.999`, `1e2`, `-5.00`,
  `0.00`, `1,000.00` all fail validation.

## Verification (where it ran)

Workspace tree (`~/workspace/rupirate`, shared target), `-j 2`, offline,
`CARGO_INCREMENTAL=0` after quota-corrupted incremental dirs from parallel
builders. An isolated-copy run was started first and abandoned: it recompiled
the framework from scratch under heavy contention (load 6-17 on 1.5 CPUs) and
the workspace run hit disk-quota and linker bus errors before succeeding.
Final run:

- `cargo test -p rupirate-money -p rupirate-captcha`: money 12 package tests
  + 6 redteam tests passed, 0 failed (captcha counts in its report).
- `cargo fmt` applied to both crates.
- Clippy and publish dry-run: see final message / addendum below.

## Facade wiring spec (facade not edited, per instructions)

In `~/workspace/rupirate/rupirate/Cargo.toml`:

```toml
money = ["dep:rupirate-money"]
# and under [dependencies]:
rupirate-money = { version = "0.1.0", path = "../rupirate-money", optional = true }
```

Match the exact dependency style the facade already uses for sibling crates
(path + version, optional). In `~/workspace/rupirate/rupirate/src/lib.rs`,
following the existing module pattern:

```rust
#[cfg(feature = "money")]
pub mod money {
    pub use rupirate_money::*;
}
```

No `all` feature. Default features unchanged.

## Caveats (honest)

- Own audit, not independent. Never run in a real app; the only app-level
  proof is the test-app validation pipeline test on SQLite in-memory.
- Design defaults are mine, overridable: i64 minor units, strict-parse
  refusals, largest-remainder allocation, English formatter defaults,
  positive-only rule default, 65-currency table.
- `from_decimal` refuses excess precision by round-trip comparison; a
  `Decimal` with extreme scale that renders in exponent form is refused as
  invalid rather than converted. Documented behavior, tested for the common
  excess-precision case.
- Needs from user: ship approval (publish + push + facade wiring), and a call
  on whether the currency table should grow to full ISO 4217 before 0.1.0
  ships or `Currency::custom` is enough for the tail.

## Addendum: clippy and packaging

- Clippy (`--all-targets`, both crates): one warning found
  (`manual implementation of is_multiple_of` in the formatter grouping),
  fixed, re-run clean with zero warnings.
- `cargo package --list` verified the publish include list is complete
  (src, README, DOCUMENTATION, CHANGELOG, LICENSE). `cargo package
  --allow-dirty` packaged 19 files; its verify-compile step was still
  queued on the shared build lock when the run was cut off under
  parallel-builder contention, so a full publish dry-run is not claimed.
  `cargo publish --dry-run --offline` cannot run offline (it requires an
  HTTP request by design).
