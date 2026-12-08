# rupirate-honeypot — Features Report

Upstream: `spatie/laravel-honeypot` (PHP), cross-checked against Spatie's
own Rust port `spatie_honeypot` (`spatie.be/docs/laravel-honeypot-rust`),
which is the closest upstream for a Rust port. The crate was a minimal
port before this loop: a hidden field, a signed timestamp, a minimum age,
and a `422` middleware. Everything below was missing and is now built,
with tests.

## Features built in this loop

| # | Upstream feature | What was built |
|---|---|---|
| F1 | `randomize_name_field_name` (default true) | `HONEYPOT_RANDOMIZE`. Every render appends a 6-hex-char suffix to the trap name (`extra_email_a3f9b2`). The randomized name is bound into the signed token, so validation is stateless and needs no session. |
| F2 | `valid_from_timestamp` toggle | `HONEYPOT_VALID_FROM_TIMESTAMP` (`check_timing`). When false, only the empty trap is checked; a missing, malformed, or future token is ignored. Rendered fields keep the same shape. |
| F3 | `honeypot_fields_required_for_all_forms` / `required` | `HONEYPOT_FIELDS_REQUIRED` (default true, matching the Rust port). When false, both fields absent passes but a partially supplied pair still fails. New `HoneypotError::MissingField` for a token without its trap. |
| F4 | `scope` (Rust port) | `HONEYPOT_SCOPE` (default `honeypot`) plus `Honeypot::with_scope`. The HMAC covers scope, timestamp, and field name, so a token cannot be replayed on another form. |
| F5 | `respond_to_spam_with` / `SpamResponder` | `SpamResponder` trait plus `BlankPageResponder` (empty 200, the upstream default), `RejectSpam` (422, this crate's default), and `RedirectBackResponder` (303 back, for Inertia). Configurable middleware `protect_against_spam`. |
| F6 | `SpamDetectedEvent` | `SpamDetectedEvent { method, path, reason }` dispatched by the middleware before the responder runs. It never carries the body, the token, or the secret. |
| F7 | Validation rule | `HoneypotRule`, an implicit `ValidationRule` that checks the complete input tree. Null and exactly empty text count as empty; numbers, booleans, arrays, objects, and files cannot stand in for the trap or the token. |
| F8 | Template helper / `Fields` | MiniJinja `honeypot_fields()` helper registered by the provider, and `Honeypot::fields()` returning a serializable `Fields { enabled, name_field, timing_field, token }` for custom templates and Inertia page props. |
| F9 | Maximum form age (Rust port) | Already present (`HONEYPOT_MAX_SECONDS`, 7200). Kept. |

## Deliberate differences from upstream

- The plain `validate_honeypot` middleware keeps answering `422`
  (this crate's previous behavior). Upstream answers with a blank page
  by default; that responder is available as `BlankPageResponder` on
  the configurable middleware.
- Upstream encrypts its timestamp with the app key. This port signs it
  with HMAC-SHA256 under `HONEYPOT_SECRET`. The timestamp is plain text
  in the token and the signature proves it was issued by your server.
  No confidentiality is needed, and key rotation is a plain secret
  change.
- Upstream stores the randomized name in the session. This port binds
  it into the signed token instead, so it needs no session.
- Upstream PHP defaults `honeypot_fields_required_for_all_forms` to
  false; this port defaults `required` to true, matching Spatie's Rust
  port.
- The minimum age defaults to `1` second, matching both upstreams
  (the crate previously used `3`).
- Field name defaults stay `extra_email` / `honeypot_time` (upstream
  uses `my_name` / `valid_from`). Env names follow upstream
  (`HONEYPOT_NAME`, `HONEYPOT_SECONDS`, `HONEYPOT_VALID_FROM`).
- Spatie's Rust port validates that neither field name starts with the
  other's underscore prefix. This port does not enforce that rule: it
  does exact-name lookups only, so prefix collisions cannot confuse
  it. It does enforce identifier shape, 64 bytes max, and different
  names.

## Framework-blocked gaps

- None. Every upstream feature was buildable. Two upstream behaviors
  are shaped by the framework instead of blocked by it: the middleware
  takes its responder as a parameter (`protect_against_spam(...)`)
  because the framework builds middleware from `#[middleware]`
  functions, and the per-form scope applies to manual validation
  because the shared middleware cannot know which scope a form used
  (see Limitations in the completion report).

## Security issues found and fixed

| # | Issue | Fix |
|---|---|---|
| S1 | Per-process secret was time-plus-pid (`rupirate-honeypot-{nanos}-{pid}`), guessable by an attacker who knows roughly when the process started. | 32 random bytes from the OS via `getrandom`. Proven live: two instances built without a secret do not cross-validate, and a token forged with an empty HMAC key is rejected. |
| S2 | A whitespace-only honeypot value passed (`.trim().is_empty()`). Upstream treats any non-empty value as filled. | Only null and exactly empty text count as empty. |
| S3 | Field names were interpolated into HTML unescaped, so a crafted env value could break out of an attribute. | Field names are validated at construction (identifier shape, 64 bytes max, names differ); `Honeypot::new` panics and `try_new` returns `InvalidConfiguration` on a bad name. |
| S4 | The middleware parsed the whole body into `HashMap<String, Option<String>>`, so any JSON submission with a nested field, number, or boolean failed the parse and was rejected as a missing token even with valid honeypot fields. | The middleware reads the body as `HashMap<String, serde_json::Value>` and checks only the two protection fields. Non-string trap/token values are spam, never a whole-body failure. |
| S5 | `render()` rendered fields even when disabled. | Returns an empty string when disabled, matching upstream. |
| S6 | Inline `style="display:none"` breaks a strict Content-Security-Policy. | The wrapper uses the `hidden` attribute plus `aria-hidden="true"`, no inline style. |
| S7 | The middleware rejected `OPTIONS` requests (no body, so always a missing token). | `GET`, `HEAD`, and `OPTIONS` are never checked. |

## New dependency

- `getrandom 0.4`: OS entropy for the per-process secret and the
  randomized field-name suffix. It was already in the workspace lock
  (used by other crates). No other new dependency.
