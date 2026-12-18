# rupirate-mailbox: completion report

Date: 2026-12-15. Status: built locally, not published, not pushed, no commits. Version 0.1.0.

## Necessity (re-verified against installed laravel-rust 0.3.0)

Grep of the installed framework source: `mailbox|inbound.*mail|inbound.*email` = 0 hits; `newsletter|mailchimp|mailbox` = 4 incidental hits, none inbound. Framework mail is send-only (Resend, SES, log, custom transport). No inbound receiving, webhook verification for mail providers, or routing exists. PASS, per NEW-PACKAGES-LIST #24. Routing, throttling, body limits, and the HTTP client are framework primitives this package builds on. Replies compose with framework mail (`laravel::mail::to(..).send(..)` plus `reply_recipient()` / `reply_subject()`); nothing about sending is duplicated.

One framework constraint shaped the design, verified in source: `Request::content()` returns `None` for multipart bodies (`laravel-rust-http-0.3.0/src/http/request.rs`), because the framework reads multipart into input fields and uploaded files. Mailgun and SendGrid post multipart, so the built-in endpoint accepts JSON and form-encoded deliveries (Postmark, SES, Resend, form-encoded Mailgun) and refuses multipart with a 415; Mailgun and SendGrid deliveries go through an application handler that extracts fields and files and calls `Mailbox::receive` with a `WebhookRequest::form`. Verification runs over the same fields either way. This is documented in the README, the guide, and the endpoint code, not hidden.

## What was built

One crate, feature-gated provider drivers (provider-pattern rule): `mailgun`, `postmark`, `sendgrid`, `ses`, `resend`, all on by default.

Concept classes, no god-class:

- `Mailbox`: routing (`to` exact/domain patterns, `from`, `subject_contains`, `fallback`; first match wins) plus deduplication and limits. Handlers are closures or `MailHandler` implementations.
- `InboundEmail`, `MailAddress`, `Attachment`, `AuthenticationResults` with `AuthVerdict`.
- Drivers: `Mailgun`, `Postmark`, `SendGrid`, `Ses`, `Resend` behind the public `MailboxDriver` trait. A bounded MIME parser (`src/mime.rs`) serves SES raw mail.
- `DedupStore` trait with a bounded `InMemoryDedup` default; `MailboxServiceProvider` registering the mailbox, the configured driver, and a throttled, body-limited `POST /mailbox/inbound` route; `MailboxConfig` env section.

## Hostile coverage

- Verification before parsing, fail-closed, per provider: Mailgun HMAC-SHA256 over timestamp+token with a 15-minute freshness window; Resend Svix HMAC over id+timestamp+body with a 5-minute window; Postmark and SendGrid basic-auth credentials compared in constant time, SendGrid optionally ECDSA-verified over timestamp+raw body (SPKI key converted to the curve point ring expects); SES SNS RSA signature (SHA1 and SHA256 versions) over the canonical fields.
- Empty secrets refused at construction for every driver (tested). Secrets are wrapped, redacted in `Debug`, absent from errors; the config section has no `Debug`.
- SES certificate fetch is the SSRF boundary: the signing-cert URL must be `https://sns.<region>.amazonaws.com/...pem` with no credentials, query, or fragment before anything is fetched; hostile shapes are tested with a fetcher that panics if called. Fetch follows no redirects, is size-capped and cached (bounded). Optional topic ARN pinning, because a valid SNS signature alone proves SNS sent it, not that you subscribed. Auto-confirm is off by default and host-validates the subscribe URL when on.
- Size caps everywhere, shared across drivers: payload (10 MiB default, 25 MiB hard ceiling), body, single and total attachment bytes, attachment count, headers, subject, MIME depth and part count. Base64 attachments are refused by encoded length before decoding.
- Attachment filename traversal: last component only, both separator kinds, no leading dots or hostile characters, bounded, never empty; `save_to` joins the sanitized name and refuses to overwrite (tested with `../../../escape.txt`).
- HTML email XSS: `html_body` is documented as untrusted markup at the type, in the guide, and in the README; `escaped_html_body()` gives inert text; `Debug` on the email and attachments omits bodies and contents so logs do not become a copy of the mail.
- Sender spoofing limits stated honestly: webhook verification proves provider delivery, not sender identity; SPF/DKIM/DMARC verdicts are carried where reported (Mailgun SPF, SendGrid SPF+DKIM, SES all three; Postmark and Resend report none, and `all_passed()` treats missing as not passed). Routing on `from` is documented as convenience, not authorization.
- Dedup and replay: provider delivery id as key (Mailgun token, Postmark message id, SendGrid Message-ID, SNS message id, Resend delivery id), atomic claim, release on handler failure so retries reprocess (tested), bounded in-memory store with the eviction trade-off stated, `DedupStore` trait for database-backed stores. Freshness windows refuse stale replays for the HMAC drivers (tested); SNS has no timestamp check, so SES replay protection rests on dedup.
- Endpoint answers generic messages with the error's status; details are logged, never returned, so a forger learns nothing about which check refused them. The route is throttled and body-limited through framework middleware.

## Verification

Run in the workspace (`~/workspace/rupirate`), cargo with `-j 2`, `TMPDIR` on disk:

- `cargo test -p rupirate-mailbox`: 19 tests pass (8 package, 11 redteam), 0 failures. The SES test signs a fake SNS delivery with a throwaway RSA keypair generated for the tests and verifies through the real driver, including certificate extraction and MIME parsing.
- `cargo clippy -p rupirate-mailbox --all-targets`: zero warnings.
- `cargo fmt --check`: clean.
- Feature builds checked: `--no-default-features`, single-driver (`ses`, `mailgun`), and default. Reduced-feature builds compile; a few dead-code warnings remain in no-driver builds only, none in the default build.
- `cargo publish --dry-run --allow-dirty`: passes; the packaged crate compiles standalone and the upload aborts as a dry run.
- Docs: README 108 lines, DOCUMENTATION.md full guide with TOC anchors matching headings, 0 em-dashes, absolute documentation link, facade-first install.

New dependencies justified: `hmac` + `sha2` (Mailgun/Resend signatures; the framework's HMAC helper is doc-hidden in 0.3, same construction as rupirate-webhook-client), `ring` (SES RSA and SendGrid ECDSA verification), `base64` (attachments, signatures, credentials), `log` (endpoint logging, as webhook-client), `serde`/`serde_json`. Provider-specific dependencies are optional and tied to their driver features.

## Facade wiring spec (not done; facade untouched)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-mailbox = { version = "0.1", path = "../rupirate-mailbox", optional = true }
```

In `rupirate/Cargo.toml` features:

```toml
mailbox = ["dep:rupirate-mailbox"]
```

In `rupirate/src/lib.rs`:

```rust
#[cfg(feature = "mailbox")]
pub use rupirate_mailbox as mailbox;
```

Note the facade does not yet carry the other recent packages (smtp, captcha, webhook-client, and so on); this wiring should ride with that batch. The README install snippet already assumes `features = ["mailbox"]`.

## Honest caveats

- Own audit, not independent. Never run in a real application; the built-in endpoint has not been exercised through a booted framework app, only the driver, routing, and dedup layers through tests.
- No live provider accounts were available. Verification schemes are implemented from the providers' documented formats and tested with locally signed fixtures. Exact needs from the user for live proof: a Mailgun route plus webhook signing key, a Postmark inbound stream, a SendGrid Inbound Parse setup, an SES receipt rule with an SNS topic, and a Resend receiving domain with a webhook secret, each pointed at a reachable test endpoint.
- Provider details only a live account can confirm: exact field spellings on real deliveries (for example Mailgun's SPF field casing, SendGrid's `dkim` field shape), Resend's received-email payload beyond the documented metadata, and SES content encoding choices per receipt-rule configuration.
- Resend's webhook carries metadata only; bodies and attachment contents require its receiving API. SES S3-action rules likewise carry metadata only. Both are documented, not faked.
- The MIME parser is deliberately small (bounded depth and parts, base64 and quoted-printable, encoded-word subjects); exotic messages may lose parts it cannot shape.
- Design defaults are mine: 15-minute and 5-minute freshness windows, 10 MiB caps, 10,000-entry dedup store, auto-confirm off, no-route mail accepted and dropped.
