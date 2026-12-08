# rupirate-mailcoach-sdk — features report (loop pass 1)

Upstream: Spatie `mailcoach-sdk-php` 1.10.0 (CHANGELOG + `src/Actions/*`,
`src/Resources/*`, `src/Support/PaginatedResults.php`, `src/MakesHttpRequests.php`,
read live from GitHub 2026-12-08) and Spatie's official Rust SDK
`spatie-laravel-mailcoach-sdk` 0.1.1 docs (`spatie.be/docs/laravel-mailcoach-sdk-rust/v1/`),
plus the live Mailcoach API reference (`mailcoach.app/docs/api/endpoints/subscribers/`).

Baseline before the loop: 4 tests (3 integration + 1 unit), 2 ignored doctests.
Source: 315 (client) + 110 (resources) + 17 (config) + 35 (provider) + 15 (lib) lines.
No DOCUMENTATION.md. README 70 lines, stale (says "Not on crates.io yet", path-only install).

## Bugs proven against the live API docs (fix first)

1. **Wrong tag endpoints (would 404 on a real server).** `add_tags` posts
   `subscribers/{uuid}/add-tags` and `remove_tags` posts
   `subscribers/{uuid}/remove-tags`. The live API docs and the PHP SDK both use
   `POST subscribers/{uuid}/tags` and `DELETE subscribers/{uuid}/tags`
   (with a JSON body). Fix both paths and the method (DELETE with body).
2. **Action endpoints require a JSON body that the API may not send.**
   `confirm/unsubscribe/resubscribe/add_tags/remove_tags` parse the response as
   `Single<Subscriber>`; the real API can answer these with an empty 200/204.
   The official Rust SDK says these "accept empty successful responses". They
   must return `()` and tolerate an empty body.
3. **No timeout, redirects followed.** Requests have no deadline and follow
   redirects (reqwest default). The official Rust SDK uses a 30-second total
   timeout and follows no redirects. Add `with_timeout` + a 30s default and
   disable redirects via `configure_transport`.
4. **Pagination links followed blindly (credential leak).** `next_page` GETs
   `links.next` verbatim, so a server (or a poisoned/misconfigured install)
   returning an off-origin `next` URL would receive the Bearer token. The
   official Rust SDK rejects links outside the configured origin/API path
   before credentials are sent. Add origin + path validation and `previous_page`.
5. **Errors are one opaque string.** Every failure collapses to
   `laravel::Error::msg(e.to_string())`: callers cannot tell 404 from 401 from
   429, validation errors and `Retry-After` are lost. Add a typed `Error` enum
   (`Config` / `Transport` / `Api` / `Decode` / `InvalidIdentifier` /
   `InvalidApiUrl`) with `ApiError { status, kind, message, errors,
   retry_after, body }`, mirroring upstream's `RateLimited` / `InvalidData` /
   `ResourceNotFound` / `Unauthorized` / `ActionFailed`.
6. **Identifiers are interpolated into URLs unchecked.** A UUID containing `/`,
   `?` or `#` escapes its path segment. Validate every identifier
   (non-empty, no `/ ? #`, no whitespace/control) and fail with
   `InvalidIdentifier` before any request is sent.
7. **Endpoint must already end in `/api`.** The testbed notes the SDK 404s
   without the suffix. The official Rust SDK appends `/api` when missing.
   Normalize at construction.

## Missing features vs upstream (all to build)

- Templates CRUD: `templates`, `template`, `create_template`,
  `update_template`, `delete_template` + `Template` resource.
- Automation mails CRUD: `automation_mails`, `automation_mail`,
  `create_automation_mail`, `update_automation_mail`, `delete_automation_mail`
  + `AutomationMail` resource (incl. stats fields).
- Transactional mails: `transactional_mails`, `transactional_mail`,
  `transactional_mail_templates`, `transactional_mail_template`,
  `send_transaction_mail` (POST `transactional-mails/send`) +
  `TransactionalMail` and `TransactionalMailTemplate` resources.
- Campaign statistics: `campaign_opens`, `campaign_clicks`,
  `campaign_unsubscribes`, `campaign_bounces` + `CampaignOpen`,
  `CampaignClick`, `CampaignUnsubscribe`, `CampaignBounce` resources.
- `delete_campaign` (upstream has it; the crate does not).
- List tags: `add_tag_to_email_list`, `update_tag_on_email_list`,
  `delete_tag_from_email_list` + `Tag` resource; plus `email_list_tags` /
  `email_list_tag` (the API exposes GET list/get tag).
- `find_by_email(list_uuid, email)` (URL-encodes the email once, `+` stays
  `%2B`; `None` only on an empty successful result).
- `unsubscribe_email(list_uuid, email)` (POST `email-lists/{uuid}/unsubscribe`).
- `resend_confirmation(subscriber_uuid)`.
- `send_test_campaign` takes several addresses (upstream joins them with a
  comma into one `email` field).
- List filters / paging / sorting everywhere: `ListOptions` with `page`,
  `per_page`, `sort`, `filter(name, value)` using the `filter[name]` convention,
  URL-encoded once. All list methods take `&ListOptions`.
- `previous_page` + `Paginated::prev_url`, `total`, `current_page`.
- Typed request bodies: `CreateSubscriber` (builder: names, tags, extra
  attributes, `strict`, `skip_confirmation`) and `CreateCampaign` (subject,
  from, template, `fields`, `html`); create/update methods accept
  `impl Serialize` so JSON values and application structs both work.
- Custom endpoints: `get` / `post` / `put` / `patch` / `delete` /
  `request(method, uri, payload)` returning JSON values (strings for non-JSON
  and empty bodies), with the same origin/path guard for absolute URIs.
- Richer typed resource fields (upstream resource classes), keeping the
  `extra` flatten map for unknown fields: EmailList (active subscriber count,
  mailers, redirects, confirmation mail, report settings, timestamps),
  Subscriber (`email_list_uuid`, `extra_attributes`, `subscribed_at`,
  `unsubscribed_at`, timestamps, `is_subscribed()` / `is_unconfirmed()`),
  Campaign (sender, html, template, segment, open/click/unsubscribe/bounce
  counts and rates, sent/scheduled/statistics timestamps, webview html).
- `MAILCOACH_TIMEOUT_SECONDS` config (default 30; zero rejected).
- `Mailcoach::try_new` / `with_timeout` constructors that validate eagerly;
  `Mailcoach::new` stays infallible for compatibility; `endpoint()` accessor;
  `Clone`; manual `Debug` that redacts the token.

## Deliberately not built

- PHP-style mutable resources with `save()` / `delete()` on the resource
  itself. The official Rust SDK returns serializable data, not active records;
  saves go through the client update methods. Same choice here.
- Retries. The official Rust SDK does not retry; a timed-out write has an
  unknown server-side outcome, so blind retry could double-send. No retry.
- Webhooks / segments / suppressions / subscriber imports. These exist in the
  Mailcoach API but are not part of either SDK (PHP or Rust); the custom
  `get`/`post`/`put`/`patch`/`delete` endpoints cover them.

## New dependencies (justified)

- `url = "2"` — endpoint normalization, pagination-link resolution, filter
  encoding. Already in the tree (laravel-rust-client).
- `thiserror = "2"` — the typed `Error` enum. Standard in sibling crates.
- `httpdate = "1"` — parse `Retry-After` HTTP-date form. Already in the tree
  (reqwest/http).

## Pre-publish API decisions (crate not on crates.io yet; no external consumers)

- Public methods return `Result<T, Error>` (crate error type) instead of
  `laravel::Result<T>`; `From<Error> for laravel::Error` keeps `?` working in
  handlers, and the testbed call site is updated in the same loop.
- List methods take `&ListOptions` (was no-arg); `send_test_campaign` takes
  `&[&str]` (was one `&str`); action methods return `()` (was `Subscriber`
  for confirm/unsubscribe/resubscribe/add/remove tags).
