# rupirate-newsletter: completion report

Date: 2026-12-15. Status: built locally, not published, not pushed, no commits. Version 0.1.0.

## Necessity (re-verified against installed laravel-rust 0.3.0)

Grep of the installed framework source (`~/.cargo/registry/src/*/laravel-rust*-0.3.0/src`): `newsletter|mailchimp|mailbox` = 4 hits, all incidental (a model field example, a signed-route doc example, a utm parameter). Framework mail (`laravel-rust-0.3.0/src/mail.rs`) is transactional send-only through Resend, SES, log, or a custom transport. No list, consent, or unsubscribe layer exists. PASS, per NEW-PACKAGES-LIST #23. The HTTP client, config sections, and container are framework primitives this package builds on, not duplicates.

Composition, not duplication: `rupirate-mailcoach-sdk` covers the full Mailcoach API (campaigns, templates, automations, transactional). The Mailcoach driver here covers only list membership, using the same endpoint paths the SDK uses (`email-lists/{uuid}/subscribers`, `subscribers/{uuid}/unsubscribe|tags`, verified against the SDK source), and the docs point at the SDK for everything else. No dependency on the SDK, so no cycle and no forced install.

## What was built

One crate, feature-gated provider drivers (provider-pattern rule): `mailchimp`, `mailerlite`, `brevo`, `mailcoach`, all on by default.

Concept classes, no god-class:

- `Newsletter`: configured service, default list, short forms (`subscribe`, `subscribe_pending`, `unsubscribe`).
- `Lists`: list discovery. `Subscribers`: subscribe, subscribe_pending, unsubscribe, get, has, add/remove tags, delete, each with named-list forms.
- `SubscribeOptions`: double opt-in, update-existing, names, tags, merge fields.
- Drivers: `Mailchimp`, `MailerLite`, `Brevo`, `Mailcoach` behind the public `NewsletterDriver` trait.
- `NewsletterFake` recording transport, `FrameworkTransport` default, `NewsletterServiceProvider`, `NewsletterConfig` env section.

Operations per driver: subscribe (single and double opt-in), unsubscribe (idempotent, never a delete), get (None only for not-on-list), tags, erasure delete, list discovery (first page).

Provider differences are escape hatches, not silent drops: Brevo and MailerLite tag operations return `Unsupported`; `update_existing(false)` returns `Unsupported` on upsert-only APIs; Brevo double opt-in without a configured template and redirect fails closed as `Configuration`; MailerLite unsubscribe/delete are account-wide and documented as such.

## Hostile coverage

- API keys: header-only, `ApiKey` wrapper with redacted `Debug`, no `Display`, config section has no `Debug`, recorded calls redact credential headers and body. Tests assert the key appears in no `Debug` output, error, or URL.
- Email validation: strict shape (one `@`, dotted domain, alphabetic TLD, no quoted locals, no literals, no CRLF/comma smuggling), normalized lowercase. Hostile names, tags, and merge fields (newlines, markup, oversized lists) are refused before any network call; a test asserts zero calls sent.
- Double opt-in semantics: pending is never reported subscribed; unknown provider statuses become `Unknown`, never upgraded; Brevo double opt-in unconfigured fails closed; Mailcoach always sends `skip_confirmation` explicitly so the account default cannot flip semantics.
- Unsubscribe correctness: status patch/unlink per provider, never delete, idempotent on 404, Mailcoach lookup verifies the returned email matches before acting on a UUID (a stranger is never unsubscribed; tested).
- Provider error mapping: status plus a sanitized machine code only; response bodies are never echoed (tested with a body containing the email and key). Rate limits carry a numeric `Retry-After` only.
- SSRF: Mailchimp, MailerLite, Brevo endpoints are fixed constants; the Mailchimp datacenter suffix is validated before it becomes part of the host (crafted suffixes tested). Mailcoach's configurable base URL requires https (http only for loopback), refuses credentials, query, fragment, traversal segments, and cloud metadata addresses (tested).
- Response caps: 256 KiB, checked in the transport and again in the driver core; oversized and malformed responses fail closed (tested). Redirects never followed, no automatic retries, URL redacted in client logs.
- List ids are path-safe by construction (`[A-Za-z0-9_-]`, bounded); emails in paths are percent-encoded; provider-returned strings are sanitized and capped; a provider answering about a different email is malformed, not handed back.

## Verification

Run in the workspace (`~/workspace/rupirate`), cargo with `-j 2`, `TMPDIR` on disk:

- `cargo test -p rupirate-newsletter`: 19 tests pass (10 package, 9 redteam), 0 failures.
- `cargo clippy -p rupirate-newsletter --all-targets`: zero warnings.
- `cargo fmt --check`: clean.
- Feature builds checked: `--no-default-features`, single-driver (`mailchimp`), and default. Reduced-feature builds compile; a few dead-code warnings remain in no-driver builds only (helpers for gated drivers), none in the default build.
- `cargo publish --dry-run --allow-dirty`: passes; the packaged crate compiles standalone and the upload aborts as a dry run.
- Docs: README 108 lines, DOCUMENTATION.md full guide with TOC anchors matching headings, 0 em-dashes, absolute documentation link, facade-first install.

New dependencies justified: `md-5` and `base64` (optional, only with the `mailchimp` feature) because Mailchimp's member hash is defined as MD5 of the lowercased email and its auth is HTTP Basic. `serde`/`serde_json` for provider JSON, as siblings use.

## Facade wiring spec (not done; facade untouched)

In `rupirate/Cargo.toml` dependencies:

```toml
rupirate-newsletter = { version = "0.1", path = "../rupirate-newsletter", optional = true }
```

In `rupirate/Cargo.toml` features:

```toml
newsletter = ["dep:rupirate-newsletter"]
```

In `rupirate/src/lib.rs`:

```rust
#[cfg(feature = "newsletter")]
pub use rupirate_newsletter as newsletter;
```

Note the facade does not yet carry the other recent packages (smtp, captcha, webhook-client, and so on); this wiring should ride with that batch. The README install snippet already assumes `features = ["newsletter"]`.

## Honest caveats

- Own audit, not independent. Never run in a real application.
- No live provider accounts were available. All provider behavior is verified against offline fakes shaped from the providers' documented APIs. Exact needs from the user for live proof: a Mailchimp API key plus audience id, a MailerLite API key plus group id, a Brevo API key plus list id (and a double opt-in template id for that path), and a Mailcoach token plus list UUID, each on a throwaway list. Env-gated live tests were not added; the fake-based suite is the proof that exists.
- Provider semantics that only a live account can confirm: MailerLite `unconfirmed` status triggering its confirmation email (also depends on the account setting), Brevo resubscribe behavior for blacklisted contacts, Mailcoach create-or-update on an existing subscriber, and each provider's exact error codes.
- Mailchimp tags are applied in a second call after subscribe; a tag failure leaves the subscribe in place. Documented in the guide's limitations.
- Design defaults are mine: strict email shape, lowercase normalization, unsubscribe idempotence, first-page-only list discovery, 10-second default timeout.
