# rupirate-mailcoach-mailer — features report (loop pass 1)

Upstream: Spatie `spatie/laravel-mailcoach-mailer` (PHP), Spatie's official
Rust mailer `spatie-laravel-mailcoach-mailer` 0.1.x (docs
`spatie.be/docs/laravel-mailcoach-mailer-rust/v1/usage`, read live
2026-12-08), and the live Mailcoach transactional-mail API reference
(`mailcoach.app/docs/api/endpoints/transactional-mails/`, read live
2026-12-08). Sibling: `rupirate-mailcoach-sdk` 0.1.0 (just published);
the mailer stays a standalone transport and does NOT depend on the SDK,
exactly like Spatie's official Rust mailer, which has its own transport.

Baseline before the loop: 6 tests (4 unit + 2 integration), 2 ignored
doctests. Source: 264 (transport) + 47 (provider) + 24 (commands) +
22 (config) + 15 (lib) lines. No DOCUMENTATION.md. README 60 lines,
stale (says "Not on crates.io yet", path-only install).

## Bugs proven live with throwaway red-team tests (tests/redteam_probe.rs)

All seven probes printed the broken behaviour before any fix:

1. **204 empty body fails an accepted send.** With `store: false`,
   Mailcoach answers 204 with an empty body. The transport calls
   `response.json::<Value>()` on it and returns Err even though the
   request was sent and accepted (`sent=1`). A caller that retries
   on that error double-sends. The live API docs confirm 204-empty
   is the success shape for `store: false`.
2. **Display names with commas/quotes are not quoted.**
   `format_address` builds `Doe, John <a@example.com>`; the
   framework's `Address` Display builds `"Doe, John" <a@example.com>`
   (quoted + escaped). Mailcoach sees two recipients where there is
   one.
3. **A domain configured with a scheme builds a broken URL.**
   `MAILCOACH_DOMAIN=https://my-app.mailcoach.app` yields
   `https://https://my-app.mailcoach.app/api/transactional-mails/send`.
4. **Custom headers are silently dropped.** A message with
   `.header("X-Campaign", "launch")` sends successfully and the
   payload has no trace of the header. The official Rust mailer
   rejects this with `DeliveryError::UnsupportedMetadata`.
5. **Attachments are silently dropped.** A message with a bytes
   attachment sends successfully and the payload has no
   `attachments` key. The invoice never arrives and nothing says so.
6. **API errors are a raw JSON blob.** A 422 comes back as
   `returned 422 ...: {"message":...,"errors":...}`. Readable, but
   the message and field errors are not extracted, and the
   permanent-vs-retryable policy is incidental (it happens to work
   through the client error's `is_permanent`, not through an explicit
   rejection). The official docs require an Api error with the full
   body and a framework HTTP error source, and 4xx other than 408,
   409, 429 treated as permanent rejection.
7. **An empty subject is sent as `""` with a saved template.**
   The live API docs' saved-template example omits `subject`
   entirely so Mailcoach supplies the template's subject. Sending
   `"subject": ""` risks overriding it with empty.

## Bugs found by reading (no timeout, redirect follows token)

8. **No timeout, redirects followed.** The request builder sets no
   timeout and follows up to 10 redirects, carrying the Bearer
   token to the redirect target. Same shape the SDK loop fixed with
   a 30-second total timeout and `Policy::none()`. Proven by
   construction: the builder chain has no `timeout`/`total_timeout`
   or `configure_transport` call, and the framework client defaults
   to no timeout with redirects on.
9. **No token validation.** A token with whitespace or control
   characters reaches the Authorization header and fails opaquely.
   The SDK validates tokens before sending; the mailer does not.

## Missing features vs upstream (all to build)

- `replacements` on `MailcoachOptions`: template placeholders are
  the main reason to name a saved template, and the field does not
  exist. The live API docs show `"replacements": {"first_name":
  "Jane"}`. Add the field plus the official builder API
  (`Options::new(name).replacement(k, v).mailer(..).fake(..).store(..)`).
- Attachments: bytes, path, storage, and URL attachments,
  base64-encoded as `{name, content, content_type, content_id?}`;
  inline images via `Message::embed(cid, attachment)`; combined
  25 MiB limit including URL downloads. The framework already reads
  local/storage files and downloads URL attachments through
  `Attachment::bytes()` (HTTPS-only, 30-second download timeout,
  per-attachment 25 MiB cap); the transport only has to call it and
  enforce the combined limit.
- `MAILCOACH_TIMEOUT_SECONDS` config (default 30, zero rejected),
  mirroring the SDK's `MAILCOACH_TIMEOUT_SECONDS`.
- `send-test` command to the official shape: `--mailer`, `--from`,
  `--to` options; prompts for `--to` when omitted using the sender
  as the default answer; validates the named mailer exists and is a
  `mailcoach` driver; sends a short HTML + text mail through the
  ordinary mail API; confirms only after the send succeeds.
- Empty-subject omission (see bug 7) and a readable rejection
  (see bug 6): non-2xx becomes a `Rejection` carrying the server's
  `message` plus field errors, marked refused for 4xx other than
  408, 409, 429.

## Deliberately not built

- No dependency on `rupirate-mailcoach-sdk`. The SDK's
  `send_transaction_mail` returns `()` and ignores the response
  body; the mailer needs the send UUID and rejection semantics the
  SDK does not expose, and Spatie's official Rust mailer is likewise
  a standalone transport. The two crates share only conventions
  (timeout default, redirect policy, token checks), not code.
- No transport-level retries and no idempotency key. The live API
  docs say not to retry a send after a timeout because it may
  already have been accepted, and the endpoint takes no idempotency
  field. The official Rust mailer documents the same.
- No typed `DeliveryError` enum. `Transport::send` returns
  `laravel::Result<SentMessage>`, so errors are built as
  `laravel::Error` directly, mirroring the framework's own Resend
  transport (`Rejection` for API failures, `Refused` for messages
  that can never be delivered).
- No webhook handling, template CRUD, or send-log reads. Those are
  the SDK's job (`rupirate-mailcoach-sdk` 0.1.0), not the mailer's.

## New dependencies (justified)

- `base64 = "0.22"` — encode attachment bytes. Same major version
  the framework's Resend transport uses; already in the lockfile.
- `url = "2"` — validate the configured base URL / domain.
  Already in the tree (used by the SDK and the framework client).

## Fixes applied (loop passes 1-2)

All 7 pass-1 probes and all 6 pass-2 probes were re-run after the
fixes; every one shows the fixed behaviour, and each is now a
permanent regression test in `tests/package.rs` (plus unit tests in
`src/transport.rs`).

- 204 empty body: the send returns `SentMessage::default()` instead
  of failing on the empty body. A 200 with an empty body means the
  same. A 200 with a non-JSON body still fails, deliberately: the
  API promises JSON, so a different body means a proxy or broken
  server answered and acceptance cannot be assumed.
- Address formatting delegates to the framework's `Address` Display,
  so names with commas or quotes are quoted and escaped.
- The domain is normalized (scheme and path stripped, host
  validated); a base URL must be an absolute http(s) URL with a host
  and no credentials, query, or fragment, and is never echoed back
  in an error.
- Headers and tags fail the send before anything is posted, with a
  plain error naming the problem.
- Attachments are read with `Attachment::bytes()` and sent as
  `{name, content, content_type, content_id?}`; inline images keep
  their content ID; the combined size is capped at 25 MiB; an
  attachment with no file name is rejected (pass-2 probe finding).
- `replacements` added to `MailcoachOptions` with the official
  builder API (`new`, `replacement`, `mailer`, `fake`, `store`).
- An empty subject is omitted from the payload so a saved template
  supplies its own; an explicit subject or body is still sent and
  overrides the template, matching the official mailer docs.
- API failures keep the framework HTTP error as the source (so the
  queue treats 4xx other than 408, 409, 429 as permanent) and attach
  the server's `message` plus field errors as readable context.
- Token validation (empty, whitespace, control characters) and a
  zero-timeout check run before any request is posted.
- Requests use `Accept: application/json`, a 30-second total timeout
  (`MAILCOACH_TIMEOUT_SECONDS`, default 30), and no redirects.
- `send-test` rebuilt to the official shape (`--mailer`, `--from`,
  `--to`; prompts for `--to` with the sender as default; validates
  the mailer exists and is `mailcoach`-driven). Proven end to end
  in the testbed against the local mock Mailcoach server: the
  command printed "Test mail sent to john@example.com through
  Mailcoach." A missing mailer and a non-mailcoach default mailer
  both fail with clear errors.
- `Debug` for the transport redacts the token.
- Docs rewritten to the two-file spec: README 86 lines,
  DOCUMENTATION.md 341 lines, install snippets at 0.1.0.
- New tests: 10 unit + 16 integration + 1 doctest (was 4 + 2 + 0,
  2 ignored). Full suite passes, clippy 0 warnings, `cargo fmt
  --check` clean, `cargo publish --dry-run` passes, testbed
  `cargo check` passes.

## Framework limitation found (documented, not worked around)

- `laravel::queue::delivery::{Rejection, Refused}` are not publicly
  exported by `laravel-rust` 0.2 (`laravel-rust-queue` is marked
  internal: "applications depend on [laravel-rust]"). A third-party
  transport therefore cannot mark an error permanent the way the
  framework's own Resend transport does. The mailer keeps the
  framework HTTP error as its source instead, which the queue's
  `refused()` check already treats as permanent for the same
  statuses; validation failures surface as plain errors. This is
  recorded in DOCUMENTATION.md under Limitations. Depending on the
  internal queue crate directly was rejected: it would fight the
  framework's stated public API.
