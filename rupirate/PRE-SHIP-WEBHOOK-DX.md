# Pre-ship webhook raw-body DX

Scope: request-based webhook receiving for `rupirate-cashier`,
`rupirate-webhook-client`, and `rupirate-mailbox`, so a user with
their own endpoint never has to discover `into_http()` (or
`content()`) themselves. Nothing published or pushed, no version
numbers changed, edits left uncommitted. Changelog entries sit
under the prepared versions (cashier 0.5.0, webhook-client 0.1.0,
mailbox 0.1.0).

Design, consistent across the three: an async `*_request` helper
on the concept class the user already holds, taking
`&mut laravel::http::Request`. It loads the body if the framework
has not (the middleware shape; in a handler the framework already
has), extracts the exact raw bytes and the signature header(s)
internally, and runs the existing byte-slice path unchanged. All
existing byte-slice APIs keep working. The built-in endpoints now
call the same helpers, so the documented path is the shipped path.

## Framework Request API evidence (installed laravel-rust 0.3.0 and 0.4.0)

Verified against the registry sources on this machine, not docs:
`~/.cargo/registry/src/index.crates.io-1949cf8c6b5b557f/laravel-rust-0.3.0`
and `.../laravel-rust-http-0.3.0` (the crate that defines
`Request`; `laravel-rust/src/http.rs:29-34` re-exports it as
`laravel::http::Request`, alongside `HeaderMap`, `HeaderValue`,
and `header`, but no `Body` type). The ship target then moved
to Laravel Rust 0.4.0, so the same surface was re-verified
against `laravel-rust-0.4.0` / `laravel-rust-http-0.4.0` in the
registry: 0.4 adds no `body_bytes()`-style API (grep over
`laravel-rust-http-0.4.0/src/http/`: no `body_bytes` or
`raw_body`), and every accessor the helpers use is unchanged in
signature and semantics: `from_http` (request.rs:200),
`into_http` (:313, loaded bytes replayed, loaded multipart
empty, unread stream handed back), `load_input` (:385),
`header` (:617), `headers` (:622), `content` (:816, same doc
text, `None` until loaded and for multipart), the handler
`FromRequest` load (:918), the `laravel::http` re-export list,
and `pub use axum` (laravel-rust-0.4.0/src/lib.rs:142). The
helpers are therefore designed on the 0.4 surface as-is; no
0.4-only API exists to prefer. Framework versions proven are
listed under Verification.

In `laravel-rust-http-0.3.0/src/http/request.rs`:

- There is no `body_bytes()` or `raw_body()` accessor (grep over
  the file: no matches). The raw-body accessor is
  `content()` at line 763: `pub const fn content(&self) ->
  Option<&Bytes>`, sync, borrowed, documented at lines 744-762
  as "The body exactly as the client sent it. Use it to check a
  signature computed over the original bytes". `Bytes` is
  `bytes::Bytes`; it is not re-exported by `laravel::http`, but
  it derefs to `[u8]`, which is all a verifier needs.
- `content()` returns `None` until the body is loaded, and
  `None` for a multipart body (files go to disk, raw bytes are
  not kept). Loading is `load_input(&mut self)` at line 345,
  async, idempotent, bounded by the route's `LimitBody`
  (2 MB default), failing 413 over the limit and 400 on a body
  malformed for its content type.
- As a handler argument the framework loads the body before the
  handler runs (`FromRequest` impl, lines 837-843), so
  `content()` is populated in handlers and `None` in middleware
  until `load_input()` is called. Consequence, documented in
  each package: a body over the route limit or malformed for
  its content type is refused by the framework before signature
  verification. The bytes that reach verification are still the
  exact bytes sent; input transforms (trimming etc.) apply to
  parsed input, never to `content()`.
- Headers are sync and borrowed: `header(name) -> Option<&str>`
  at line 558 (first value, `None` when missing or not visible
  ASCII) and `headers() -> &HeaderMap` at line 563.
- `from_http(http::Request<Body>)` at line 175 and the consuming
  `into_http(self) -> http::Request<Body>` at line 274 are the
  escape hatches. `into_http()` replays the exact loaded bytes
  for a non-multipart body (line 283), returns an empty body
  for a loaded multipart body (line 284), and hands back the
  unread body stream when nothing was loaded. So the external
  report's "raw bytes only via `into_http()`" is not quite the
  whole story on 0.3: `content()` exists and is the intended
  signature-check accessor, but nothing in our packages pointed
  users at it, and the byte-slice APIs forced them to find some
  extraction path themselves. That gap is what this item closes.

## rupirate-cashier (Stripe + Paddle)

Before: `cashier.webhooks().handle(payload: &[u8], signature:
&str)`, `handle_paddle(payload, signature)`,
`verify_and_parse(payload, header, secret, tolerance)`,
`verify_and_parse_paddle(...)`. A user with their own endpoint
had to extract raw bytes and the `Stripe-Signature` /
`Paddle-Signature` header themselves; the docs named the
byte-slice functions as the own-endpoint path and showed no
extraction at all.

After (byte APIs unchanged):

- `cashier.webhooks().handle_request(&mut request)` and
  `handle_paddle_request(&mut request)`: extract raw bytes +
  signature header, then the existing verify / parse / dedup /
  dispatch path with the configured secret.
- `verify_and_parse_request(&mut request, secret, tolerance)`
  and `verify_and_parse_paddle_request(...)`: verify-only forms.
- `STRIPE_SIGNATURE_HEADER` / `PADDLE_SIGNATURE_HEADER`
  constants, exported from the crate root.
- Missing signature header or no raw body: 400, same messages
  as the built-in routes had. Multipart: refused 400 before
  reading anything (Stripe and Paddle post JSON; multipart has
  no raw bytes to verify).
- `src/http.rs` built-in handlers now call `handle_request` /
  `handle_paddle_request`; the shared loader
  (`load_webhook_body`, crate-private) holds the multipart
  refusal and the load step.

Tests: new `tests/request_webhook.rs`, 6 tests (3 Stripe, 3
Paddle; Paddle behind its feature). Each provider proves:
valid signature over a pretty-printed, key-reordered payload
verifies and parses through the request helper (including the
pre-loaded handler shape for Stripe); the same signature over
the re-serialized body is rejected, proving verification runs
over the exact arrived bytes; a tampered payload is rejected;
a missing signature header is a 400; a malformed header is
rejected; and `handle_request` / `handle_paddle_request`
dispatch and reject through a real application.

Docs: `DOCUMENTATION.md` Webhooks section gained "Your own
endpoint" with the request path first, the byte-slice forms
second, and a complete `into_http()` handler example as the
consuming escape hatch. README has no webhook quick-start
handler (config only), so it is unchanged. CHANGELOG entry
under 0.5.0.

## rupirate-webhook-client

Before: `receiver.receive(RawDelivery { payload, signature, id,
event })`. A user mounting their own route (the documented
multi-sender shape) had to build the `RawDelivery` from the
framework request themselves, including knowing which header
the validator reads.

After (byte API unchanged):

- `receiver.receive_request(&mut request)`: extracts the exact
  raw bytes plus the signature header named by the configured
  validator and the `x-webhook-id` / `x-webhook-event` headers,
  then the existing cap / verify / store / dedup / process
  order. A body refused by the route limit while reading maps
  to `PayloadTooLarge` with the receiver's cap.
- `RawDelivery::from_request(&mut request, signature_header)`:
  extraction without receiving, for routes that inspect or
  forward deliveries.
- Missing or malformed signature header: the same generic
  `InvalidSignature` 400 as a wrong secret. Multipart:
  `MalformedPayload`, refused before reading.
- `src/http.rs` built-in endpoint now calls `receive_request`.

Tests: new `tests/request_webhook.rs`, 4 tests: valid
signature over a pretty-printed, key-reordered payload
receives, processes, and stores the exact arrived bytes; the
same signature over the re-serialized body is
`InvalidSignature`; tampered payload, missing header, and
malformed header are all `InvalidSignature` with nothing
processed; `RawDelivery::from_request` carries exact bytes and
headers (pre-loaded handler shape); multipart is refused.

Docs: `DOCUMENTATION.md` gained "Your Own Endpoint" (table of
contents updated) with the request path first, the `RawDelivery`
byte form second, a complete `into_http()` example, and an
absolute GitHub link to the cashier webhook docs for
Stripe/Paddle senders. The Custom Validators section now points
multi-sender routes at `receive_request`. README's quick start
is the built-in endpoint plus processors, not an own-handler
path, so it is unchanged. CHANGELOG entry under 0.1.0.

## rupirate-mailbox

Before: `mailbox.receive(&driver, WebhookRequest::raw(headers,
body))` or `WebhookRequest::form(headers, fields, files)`. A
user with their own endpoint had to copy headers and raw bytes
out of the framework request themselves; the built-in endpoint
had a private header allowlist doing exactly that.

After (raw/form constructors unchanged):

- `mailbox.receive_request(&driver, &mut request)`: extracts
  the exact raw bytes and every header (bounded at 256 headers;
  non-ASCII values dropped, failing verification closed), then
  the existing verify / parse / dedup / route path. A
  form-encoded body is also parsed into fields with the raw
  body kept, as the built-in endpoint did.
- `WebhookRequest::from_request(&mut request)`: extraction
  without receiving. Carrying every header means a custom
  driver's own signature header survives, which the old
  allowlist would have dropped.
- Missing or invalid signature header: the driver's
  `VerificationFailed` before parsing, unchanged.
- `src/http.rs` built-in endpoint now calls `receive_request`,
  keeping its 415 refusal for multipart deliveries.

Infeasibility, partial and documented: Mailgun and SendGrid
post `multipart/form-data`. On laravel-rust 0.3 and 0.4 a multipart
body has no raw bytes to read back (`content()` is `None`,
`into_http()` replays an empty body once loaded), and the
framework exposes form fields and files only through a typed
`parse::<T>()` / validated struct with known field names, so
there is no generic extraction a helper could do. A multipart
delivery to `receive_request` / `from_request` is therefore
refused with a `MalformedPayload` naming the way through:
extract fields and files in the handler, build
`WebhookRequest::form`, call `Mailbox::receive`. SendGrid's
signed webhooks sign the raw multipart body, which a handler's
framework request no longer holds; the docs say to pass it via
`with_body` only when the handler genuinely has those bytes
from elsewhere. JSON and form-encoded providers (Postmark,
SES, Resend, and form-encoded Mailgun) are fully covered by
the request helper.

Tests: new `tests/request_webhook.rs`, 6 tests: Resend (Svix
signature over the raw body) valid pretty-printed payload
receives and routes; the same signature over the re-serialized
body is `VerificationFailed`; tampered payload, missing
`svix-signature`, and malformed signature are all
`VerificationFailed` with no handler run; Postmark carries the
`Authorization` header through and refuses missing
credentials; a form-encoded Mailgun delivery verifies over its
parsed fields; `from_request` carries exact bytes and every
header including a custom one; multipart is refused with the
`WebhookRequest::form` pointer.

Docs: `DOCUMENTATION.md` gained "Your Own Endpoint" (table of
contents updated) with the request path first, the multipart
infeasibility and the form path, the raw/form byte forms, and
a complete `into_http()` example; the Mailgun section and the
Configuration section now point at it. README's own-handler
note and limitation line updated, with an absolute GitHub link
to the new section. CHANGELOG entry under 0.1.0.

## Verification

All runs with `-j 2` and `CARGO_PROFILE_DEV_DEBUG=0`, while
other pre-ship tracks were also building (long lock waits; the
counts are the results, not the wall time).

Framework versions proven: the full suites first ran against
laravel-rust 0.3.0 (the pins when this item started). Mid-item
the ship target moved to Laravel Rust 0.4.0 and the move track
bumped the three packages' pins to 0.4 in the tree (not this
item's edit). The full suites, clippy, and fmt were then
re-run against laravel-rust 0.4.0 (the build log shows
`Compiling laravel-rust v0.4.0`); the counts below are the
0.4.0 results, identical to the 0.3.0 counts. No 0.4 breakage
was found in the webhook helper code, tests, or docs, so no
0.4 fix was needed. The 0.4 source re-verification is in the
evidence section above. (The shared workspace target hit
disk-quota and concurrent-track artifact churn during the
re-run, so the 0.4.0 suites ran in an isolated
`CARGO_TARGET_DIR` under `workspace/.tmpdir`; cashier clippy
ran in the shared target. Same tree, same pins either way.)

- rupirate-cashier `--all-features` full suite (0.4.0): 96
  passed, 0 failed, 6 ignored (env-gated sandbox/live tests).
  Includes the 6 new request-helper tests. Clippy
  `--all-features --all-targets -D warnings`: clean (0.4.0).
  Paddle-only and stripe-only `--all-targets` checks: clean
  (0.4.0; paddle-only shows a pre-existing unused-`rand`
  manifest warning, not an error). `fmt --check`: clean except
  three diffs in the pre-existing untracked
  `tests/sandbox.rs` (lines 226, 239, 418; below), which is
  another track's file and was left as-is.
- rupirate-webhook-client full suite (0.4.0): 22 passed, 0
  failed, 3 ignored (doc tests). Includes the 4 new
  request-helper tests. Clippy `--all-targets -D warnings`:
  clean (0.4.0). `fmt --check`: clean.
- rupirate-mailbox full suite (0.4.0): 25 passed, 0 failed, 2
  ignored (doc tests). Includes the 6 new request-helper
  tests. Clippy `--all-targets -D warnings`: clean (0.4.0).
  `fmt --check`: clean.

Mailbox `--no-default-features`: this combination previously
failed to compile because the pre-existing `tests/package.rs`
and `tests/redteam.rs` import every driver unguarded (E0432).
Fixed in this item: both files now carry a whole-file
`#![cfg(all(feature = "mailgun", feature = "postmark",
feature = "sendgrid", feature = "ses", feature = "resend"))]`
guard with an explanatory comment (every test in
`package.rs` drives a real driver, and `redteam.rs` imports
all five, so a partial-feature build compiles those files to
no tests instead of failing), and `tests/request_webhook.rs`
gained matching cfg guards on its driver-only helpers and
imports so it stays warning-free with no drivers on. Result
on 0.4.0: `cargo test -p rupirate-mailbox
--no-default-features` passes, 2 passed, 0 failed, 2 ignored
(the two driver-free `from_request` tests; `package.rs` and
`redteam.rs` contribute 0), and clippy
`--no-default-features --all-targets -D warnings` is clean.
Default-feature counts are unchanged (25 above).

Known pre-existing or other-track state, not from this item:
cashier `tests/sandbox.rs` and `SANDBOX-TESTING.md` are
untracked and `tests/sandbox.rs` is not rustfmt-clean, so
`cargo fmt -p rupirate-cashier -- --check` reports diffs in
that file only; every file this item touched is fmt-clean.
Working-tree changes by other tracks during this item (the
0.4 pin bumps in the three `Cargo.toml` files, cashier and
webhook-client `README.md`, webhook-client `src/hmac.rs`, and
the cashier `Cargo.toml` include-list change) were not touched
by this item and are not in the changed-files list below.

## Changed files

- rupirate-cashier: `src/cashier.rs`, `src/http.rs`,
  `src/lib.rs`, `src/paddle.rs`, `src/webhook.rs`,
  `tests/request_webhook.rs` (new), `DOCUMENTATION.md`,
  `CHANGELOG.md`.
- rupirate-webhook-client: `src/receiver.rs`, `src/http.rs`,
  `src/lib.rs`, `tests/request_webhook.rs` (new),
  `DOCUMENTATION.md`, `CHANGELOG.md`.
- rupirate-mailbox: `src/request.rs`, `src/mailbox.rs`,
  `src/http.rs`, `src/lib.rs`, `tests/request_webhook.rs`
  (new), `tests/package.rs` and `tests/redteam.rs`
  (whole-file driver-feature guards, see Verification),
  `DOCUMENTATION.md`, `README.md`, `CHANGELOG.md`.
- This report: `PRE-SHIP-WEBHOOK-DX.md`.

Left uncommitted. No version, facade pin, `deny.toml`,
permission, impersonate, or geoip changes.
