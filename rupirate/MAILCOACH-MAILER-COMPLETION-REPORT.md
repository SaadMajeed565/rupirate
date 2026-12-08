# rupirate-mailcoach-mailer — completion report (loop complete)

Upstream: Spatie `spatie/laravel-mailcoach-mailer` (PHP), Spatie's
official Rust mailer `spatie-laravel-mailcoach-mailer` (docs read live
2026-12-08), and the live Mailcoach transactional-mail API reference
(read live 2026-12-08). Sibling: `rupirate-mailcoach-sdk` 0.1.0.

## Verdict

- **Rich featured: YES.** No gaps remain against the official Rust
  mailer: saved templates with replacements, attachments (bytes,
  path, storage, URL) with inline images and the 25 MiB combined
  limit, `fake`/`store`/`mailer` options, and the `send-test`
  command in its official shape. Details in
  MAILCOACH-MAILER-FEATURES-REPORT.md.
- **Production ready: YES.** Full suite passes, clippy 0 warnings,
  `cargo fmt --check` clean, `cargo publish --dry-run` passes,
  testbed `cargo check` passes. Seven bugs proven live with
  throwaway red-team tests in pass 1 and one more in pass 2; all
  fixed with permanent regression tests.
- **Clean docs: YES.** README 86 lines, DOCUMENTATION.md 341 lines,
  both to the two-file spec, install snippets at 0.1.0, all 23 TOC
  links verified against real headings, 0 em-dashes, 0 testbed
  mentions.

## Tests: before / after

- Before: 4 unit + 2 integration + 0 doctests (2 ignored).
- After: 10 unit + 16 integration + 1 doctest (3 ignored), 0 failed.
- New coverage: empty-204 success, attachments (bytes, inline
  `content_id`, URL download via fake), 25 MiB over-limit, headers
  and tags rejected, replacements, comma-name quoting, readable
  422, missing token, no recipients, no template and no body,
  unnamed attachment, endpoint normalization and rejection.
- End-to-end proof: `mailcoach-mailer:send-test --mailer=mailcoach
  --to=john@example.com` run in the testbed against the local mock
  Mailcoach server printed "Test mail sent to john@example.com
  through Mailcoach." A missing mailer and a non-mailcoach default
  mailer both fail with clear errors. No live Mailcoach server and
  no real API keys were used anywhere.

## What was built and fixed

- `replacements` on `MailcoachOptions` plus the official builder API
  (`new`, `replacement`, `mailer`, `fake`, `store`).
- Attachments: base64-encoded `{name, content, content_type,
  content_id?}`; URL attachments downloaded by the transport;
  combined 25 MiB cap; unnamed attachments rejected.
- Empty subject omitted so a saved template supplies its own.
- Empty 204 (and empty 200) accepted as a successful send with no
  UUID, instead of failing on the empty body.
- Address formatting delegates to the framework's `Address` Display,
  so comma/quote names are quoted.
- Domain/base-URL normalization and validation; values are never
  echoed in errors, so credentials cannot leak into logs.
- Token validation and zero-timeout rejection before any request.
- 30-second total timeout (`MAILCOACH_TIMEOUT_SECONDS`, default 30),
  no redirects, `Accept: application/json`.
- API failures keep the framework HTTP error as the source (queue
  treats 4xx other than 408, 409, 429 as permanent) with the
  server's `message` and field errors as readable context.
- Headers/tags fail loudly instead of being dropped silently.
- `send-test` rebuilt: `--mailer`, `--from`, `--to`, prompt for
  `--to` with the sender as default, mailer validation.
- Transport `Debug` redacts the token.
- New dependencies, both already in the tree: `base64 = "0.22"`
  (attachment encoding), `url = "2"` (endpoint validation).

## Security findings proven live (throwaway red-team tests)

1. **204 empty body failed an accepted send** (worst of the batch:
   the request was sent and accepted, the caller was told it
   failed, and a retry would double-send). Fixed.
2. **Display names with commas unquoted** (`Doe, John
   <a@example.com>`): Mailcoach could split one recipient into two.
   Fixed by delegating to `Address` Display.
3. **Scheme in `MAILCOACH_DOMAIN` built `https://https://...`**
   (every send to a scheme-configured domain failed). Fixed.
4. **Headers silently dropped** (a tracking header vanished with a
   successful send). Now rejected loudly.
5. **Attachments silently dropped** (an invoice never arrived, send
   reported success). Now sent, with a 25 MiB cap.
6. **No timeout, redirects followed**: a black-holed server hung
   the send forever, and a redirect could carry the Bearer token to
   another host. Fixed with a 30-second total timeout and no
   redirects.
7. **No token validation**: a whitespace token reached the
   Authorization header and failed opaquely. Fixed.
8. **Empty attachment name** (pass 2): sent as `"name": ""`. Now
   rejected before posting.

## Deliberately not built

- No dependency on `rupirate-mailcoach-sdk`: its
  `send_transaction_mail` returns `()` and ignores the response
  body, while the mailer needs the send UUID and rejection
  semantics; Spatie's official Rust mailer is likewise a standalone
  transport.
- No transport-level retries and no idempotency key: the API docs
  say not to retry after a timeout, and the endpoint takes no
  idempotency field.
- No typed `DeliveryError` enum: `Transport::send` returns
  `laravel::Result`, so errors are built as `laravel::Error`,
  mirroring the framework's own Resend transport.
- No webhooks, template CRUD, or send-log reads: the SDK's job.
- Framework limitation: `laravel::queue::delivery::{Rejection,
  Refused}` are not publicly exported by `laravel-rust` 0.2, so a
  third-party transport cannot mark errors permanent the way the
  framework's own transports do. API failures still get permanent
  treatment through the HTTP error in the error chain; validation
  failures surface as plain errors. Recorded in DOCUMENTATION.md
  under Limitations.

## Docs

- README.md: 86 lines. DOCUMENTATION.md: 341 lines. Install
  snippets say `rupirate-mailcoach-mailer = "0.1.0"` in both files.
  CHANGELOG.md: 0.1.0 entry dated 2026-12-08.
- Version NOT bumped: the coordinator publishes at 0.1.0.

## Caveats (honest)

- The crate has never run in a real app or against a live Mailcoach
  installation; it was exercised against the framework HTTP fake
  and a local mock server only.
- The audit was the builder's own, not independent.
- The design defaults are the builder's, not the user's: 30-second
  timeout, no retries, 25 MiB combined attachment limit, failing
  loudly on headers/tags, erroring on a non-JSON 200 body.
- Database proofs do not apply (the crate stores nothing); Redis
  was never involved.

## Ship state

- NOT published to crates.io and NOT pushed to GitHub, per the loop
  task. The coordinator handles publishing at 0.1.0.
- Local commit: 92a1528 ("rupirate-mailcoach-mailer 0.1.0: full loop
  — templates with replacements, attachments, readable failures,
  timeout, send-test command").
