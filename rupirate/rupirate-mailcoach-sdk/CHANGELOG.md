# Changelog

## 0.6.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Framework mail queue retries (`MAIL_TRIES`/`MAIL_BACKOFF`) and `queue::Refused` permanent-failure handling arrived in Laravel Rust 0.6; check queued-mail retry settings do not double-retry.

## 0.5.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- The legacy `MAILCOACH_DOMAIN` / `MAILCOACH_API_BASE_URL` endpoint forms and the `MailcoachSdkConfig` / `MailcoachSdkServiceProvider` aliases still work in this release; they remain deprecated and will be removed in a future release. Prefer `MAILCOACH_URL`.

## 0.4.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-mailcoach-sdk` will be documented in this file.

## 0.4.0 — 2026-12-18

- Merge: `rupirate-mailcoach-mailer` is merged into this crate behind the non-default `mailer` feature (`features = ["mailer"]`): the `mailcoach` mail transport (`MailcoachTransport`), `MailcoachOptions`, `PayloadParts`/`build_payload_from`/`format_address`, the attachment/address/replacement caps, and the `mailcoach-mailer:send-test` command. One package, one configuration section, one provider, one HTTP core for one Mailcoach account; a plain install compiles no mail-transport code and adds no dependencies. The transport sends through the same internal client primitive as `transactional_api().send(..)`, keeping its message-UUID/204 semantics and queue error classification (framework HTTP error as source, readable server message as context).
- Breaking: the 50 flat resource methods on `Mailcoach` are removed. The concept accessors (`lists_api()`, `subscribers_api()`, `campaigns_api()`, `templates_api()`, `automation_mails_api()`, `automations_api()`, `transactional_api()`) are the one method vocabulary; construction, custom-endpoint verbs, and pagination stay on `Mailcoach`. See the migration table in DOCUMENTATION.md.
- Breaking: `MailcoachSdkConfig` is renamed `MailcoachConfig` and `MailcoachSdkServiceProvider` is renamed `MailcoachServiceProvider` (old names kept as deprecated aliases for this release, removed in 0.5.0). The unified config also reads the legacy mailer endpoint forms: endpoint precedence is `MAILCOACH_API_BASE_URL` over `MAILCOACH_URL` over `MAILCOACH_DOMAIN`, so existing SDK and mailer deployments keep working unchanged; the legacy forms are deprecated and removed in 0.5.0. `MailcoachMailerConfig`/`MailcoachMailerServiceProvider` do not carry over — register `MailcoachServiceProvider` and import the mailer types from this crate.
- Breaking (mailer migrants): the deprecated nine-argument `build_payload` is not carried over; use `build_payload_from` with `PayloadParts`. An `api_base_url` already ending in `/api` is no longer doubled to `/api/api`.
- New: `DEFAULT_TIMEOUT` is public (the one 30-second default for client and transport; `MAX_TIMEOUT` remains the 600-second clamp). Config error messages name all three endpoint settings and the timeout setting.

## 0.3.0 — 2026-12-15

- Quality sweep. Breaking: `ConfigError::InvalidEndpoint` no longer carries the rejected URL (it usually contains the embedded credentials that caused the rejection); error `Display` no longer echoes identifiers or unsafe URLs.
- New: concept accessors grouping the flat upstream-shaped methods by resource — `lists_api()`, `subscribers_api()`, `campaigns_api()`, `templates_api()`, `automation_mails_api()`, `automations_api()`, `transactional_api()` — plus `CreateSubscriber::validate`, `CreateCampaign::validate` and its missing builder setters, `MAX_TIMEOUT` (600s clamp).
- Security: identifiers reject `%`, `.`, and `..` (encoded traversal) and cap at 255 bytes; pagination/custom links with embedded credentials are refused; tag/subscriber/email list arguments are validated (a comma in a test-send address can no longer smuggle extra recipients); API error bodies/messages are capped and control-stripped; responses over 16 MiB are rejected; `ListOptions` clamps page/per_page and drops empty sorts/filters; config redacts the token in `Debug`.

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::mailcoach_sdk::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install first, matching the README. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features mailcoach-sdk`). No code changes.

## 0.1.0 — 2026-12-08

- Initial release. Full Mailcoach API client: email lists, list tags, subscribers, campaigns, campaign statistics, templates, automation mails, automations, and transactional mail, with typed errors, list options, pagination, custom endpoints, and a 30-second timeout.
