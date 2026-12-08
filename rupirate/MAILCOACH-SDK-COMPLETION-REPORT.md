# rupirate-mailcoach-sdk — completion report (loop)

Upstream: Spatie `mailcoach-sdk-php` 1.10.0 (source read live from GitHub),
Spatie official Rust SDK `spatie-laravel-mailcoach-sdk` 0.1.1 (docs read live
from spatie.be), and the live Mailcoach API reference. Full gap list in
MAILCOACH-SDK-FEATURES-REPORT.md.

## Verdict

- **Rich featured: YES.** Every method of the PHP SDK 1.10.0 is covered,
  plus the Rust SDK's surface (`ListOptions`, `CreateSubscriber`,
  `CreateCampaign`, custom endpoints, typed errors). No gaps remain against
  either upstream.
- **Production ready: YES.** 33 tests pass, 0 failed; clippy 0 warnings;
  `cargo fmt --check` clean; `cargo publish --dry-run` passes; testbed
  `cargo check` passes with the one updated call site.
- **Clean docs: YES.** README 80 lines (spec: 80-150), DOCUMENTATION.md
  480 lines, both to the two-file spec, 0 em-dashes, 0 testbed mentions,
  install snippets say 0.1.0.

## Tests: 4 before, 33 after (plus 3 doctests, 2 ignored)

Before: 3 integration + 1 unit, 2 ignored doctests. After: 33 tests in
`tests/package.rs` (23 app/fake tests, 10 unit/tokio tests) + 3 passing
doctests. A temporary live test against the mock Mailcoach server on
127.0.0.1:18081 also passed end to end (lists, create list, subscribers,
create subscriber, create campaign, send-test, send, transactional send)
and was deleted after the run; it is not part of the suite.

## What was built

- Templates CRUD, automation mails CRUD, transactional mails (list, get,
  templates list/get, send), campaign statistics (opens, clicks,
  unsubscribes, bounces) with typed resources, `delete_campaign`, list-tag
  CRUD plus list/get tags, `find_by_email`, `unsubscribe_email`,
  `resend_confirmation`, multi-address `send_test_campaign`.
- `ListOptions` (page, per_page, sort, `filter[name]` filters, URL-encoded
  once) on every list method; `next_page`/`previous_page` with `prev_url`,
  `total`, `current_page` on `Paginated`.
- Typed errors (`src/error.rs`): `Error` with `Config`, `Transport`, `Api`,
  `Decode`, `InvalidIdentifier`, `InvalidApiUrl`, `UnsupportedMethod`;
  `ApiError` keeps status, kind, message, field validation errors,
  `Retry-After` (seconds or HTTP-date form), and body; `Display` never
  shows the body.
- Typed request bodies `CreateSubscriber` (builder) and `CreateCampaign`;
  create/update methods accept `impl Serialize`.
- Custom endpoints `get`/`post`/`put`/`patch`/`delete`/`request`.
- `Mailcoach::try_new`/`with_timeout` with eager validation, `endpoint()`
  accessor, `Clone`, `Debug` that redacts the token; endpoint auto-appends
  `/api`; `MAILCOACH_TIMEOUT_SECONDS` config (default 30).
- Richer typed resource fields for `EmailList`, `Subscriber`
  (`is_subscribed()`/`is_unconfirmed()`), `Campaign`, plus new `Tag`,
  `Template`, `AutomationMail`, `TransactionalMail`,
  `TransactionalMailTemplate`, `CampaignOpen`, `CampaignClick`,
  `CampaignUnsubscribe`, `CampaignBounce`; unknown fields still land in
  `extra`.

## Security findings, all proven live with the framework HTTP fake

1. **Wrong tag endpoints (would 404 on a real server).** `add_tags` posted
   `subscribers/{uuid}/add-tags` and `remove_tags` posted
   `subscribers/{uuid}/remove-tags`. The live API docs and the PHP SDK use
   `POST`/`DELETE subscribers/{uuid}/tags`. Fixed; tests assert the exact
   method, URL, and body of both calls.
2. **Pagination-link credential leak.** `next_page` followed `links.next`
   verbatim, so an off-origin link would receive the Bearer token. Links
   are now resolved against the API base and rejected (`InvalidApiUrl`)
   when the scheme, host, port, or API path differs. Proven: a test feeds
   an `https://evil.example/...` next link and asserts no request to it
   is sent and the token never appears in the error.
3. **Action endpoints required a JSON body the API may not send.**
   `confirm`/`unsubscribe`/`resubscribe`/tag calls parsed the response
   as a subscriber; an empty 200 would have failed the call. They now
   return `()` and tolerate empty bodies. Proven with empty-body fakes.
4. **No timeout, redirects followed.** Requests now have a 30-second
   total timeout (configurable, zero rejected, sub-millisecond values
   clamp to 1ms instead of silently becoming unlimited) and follow no
   redirects. Proven: a 301 with a `Location` to an off-origin host
   returns an `Api` error and sends exactly one request.
5. **Identifiers interpolated unchecked.** A UUID containing `/`, `\`,
   `?`, `#`, whitespace, or control characters could reach a different
   endpoint. All identifiers are validated before any request is sent.
   Proven for 7 hostile values, with no request sent.
6. **Errors collapsed to one string.** Callers could not tell 404 from
   401 from 429, and validation errors and `Retry-After` were lost. Typed
   errors now preserve all of it. Proven for 404, 401, 422 (field errors
   kept), 429 (seconds and HTTP-date `Retry-After`), and 500.
7. **Wrong typed field name.** `EmailList.default_reply_to_email` did not
   match the API: the upstream SDK's `defaultReplyToMail` proves the API
   key is `default_reply_to_mail`. Fixed and covered by a test.

## Deliberately not built

- PHP-style mutable resources with `save()`/`delete()` on the resource.
  The official Rust SDK returns plain data; saves go through client
  update methods. Same choice here.
- Retries. The official Rust SDK does not retry; a timed-out write has
  an unknown server-side outcome, so blind retry could double-send.
- Webhooks, segments, suppressions, subscriber imports: not in either
  SDK; covered by the custom endpoints.
- The testbed mock server was not extended: it only implements lists,
  subscribers, campaigns, and transactional send. New endpoints are
  proven with the framework HTTP fake, not the mock.

## New dependencies (justified)

- `url = "2"`: endpoint normalization, pagination-link safety, filter
  encoding. Already in the tree.
- `thiserror = "2"`: the typed `Error` enum. Standard in sibling crates.
- `httpdate = "1"`: parse `Retry-After` HTTP-date form. Already in the
  tree.
- `cargo audit` on the workspace reports 9 pre-existing vulnerabilities
  (calamine, lopdf, rsa, zip, rand) in other crates' trees. None is in
  this crate's dependency tree, and this loop added none.

## Pre-publish API decisions (crate not on crates.io yet; no external consumers)

- Public methods return `Result<T, Error>` (crate error type) instead of
  `laravel::Result<T>`; `Error` converts into `laravel::Error` through
  the framework's blanket `From<E: Into<anyhow::Error>>` impl, so `?`
  keeps working in handlers. The testbed's one call site
  (`/admin/mailcoach`) was updated to `email_lists(&ListOptions::default())`
  in the same loop.
- List methods take `&ListOptions` (was no-arg); `send_test_campaign`
  takes `&[&str]` (was one `&str`); action methods return `()` (was
  `Subscriber` for confirm/unsubscribe/resubscribe/add/remove tags).

## Docs

- README.md: 80 lines. DOCUMENTATION.md: 480 lines. Install snippets
  say `0.1.0` in both files and in the CHANGELOG 0.1.0 entry.
- Running example in DOCUMENTATION.md: the Newsletter list, John
  (`john@example.com`), the November newsletter campaign.
- Behaviors the author was unsure about are listed at the end of
  DOCUMENTATION.md ("Behaviors to verify").

## Caveats (honest)

- Never run in a real app or against a real Mailcoach install. Proofs
  are the framework HTTP fake plus one live run against the local mock
  server, which only implements a subset of endpoints.
- The audit is the author's own, not independent. Design defaults are
  the author's, not the user's (listed above and in the features report).
- No live Redis, no Postgres (SQLite-only proofs where a database is
  involved; this crate uses no database).
- The testbed mock only covers lists, subscribers, campaigns, and
  transactional send, so templates, automation mails, tags, and campaign
  statistics are proven against fakes only.
