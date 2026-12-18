# New Packages List — candidates that should exist in rupirate

**Date:** 2026-12-15 · **Framework judged:** installed laravel-rust **0.3.0**
(`~/.cargo/registry/src/index.crates.io-*/laravel-rust*-0.3.0`, 22 crates, 596 `.rs` files)
· **Existing:** 37 packages + facade (+ socialite on crates.io), per
`PACKAGE-NECESSITY-REPORT.md` (2026-12-06, judged against 0.1.4) and `README.md`.

**Guiding principle (user):** "we are here to empower laravel rust framework not to
fight with it" — a package must fill a real framework gap, not duplicate framework
features. Every necessity claim below cites a grep of the installed 0.3.0 source
(pattern + hit count + what the hits actually are), never docs or memory.

**Design directive (user):** every package has clean DX/API with sensible class
separation by concept — no god-classes (example given: rupirate-permission lacking a
`Roles` class was "nonsense"). Each scope sketch therefore names the intended concept
classes / entry points up front, and flags upstream API shapes that should **not** be
copied as-is.

**Excluded:** the Embassy Rust port is **not** a candidate — deferred until the PHP
package succeeds (user ruling).

**Competition context (checked 2026-12-15):** Spatie has official Rust ports
(spatie.be/blog/weve-brought-our-packages-to-rust, 27 crates at 0.1.0; docs index
spatie.be/docs lists the `*-rust` set); rivervo has community ports of sanctum,
passport, cashier, cashier-paddle, horizon, telescope, pulse, excel, data, fortify,
mcp, health, socialite-providers (dev.to 25-packages survey, 2026-12-11;
teneo-be/awesome-laravel-rust, crawled 2026-12-15). An existing port affects
**ranking**, not necessity — rupirate already ships alongside official ports for
permission/activitylog/medialibrary/backup.

**Counts: PASS 33 · FAIL 15 · BORDERLINE 18.** (Was PASS 34; cashier-paddle merged into rupirate-cashier as a provider/driver by user decision 2026-12-15 — see #18. Same concept + different provider = one package with drivers, not separate packages.)

Sizes: S ≈ days, M ≈ 1–3 weeks, L ≈ month+ (incl. tests/docs/hardening loop).

---

## (a) PASS necessity — build these, ranked

### 1. rupirate-query-builder — M
- **Upstream:** spatie/laravel-query-builder (41M installs).
- **Does:** allow-listed `?filter[]/&sort/&include/&fields` API params → model queries.
- **Evidence:** grep `allowed_filter|AllowedFilter|allowed_sort` over all 22 framework
  crates = **0 hits**. Framework has the fluent DB builder + paginator (the engine),
  but no request-param parsing/allow-listing layer. The removed 0.1.4-era crate failed
  because it filtered in memory after `get()`; a DB-level implementation passes.
- **Scope / concept classes:** `QueryBuilder` (entry), `AllowedFilter`, `AllowedSort`,
  `AllowedInclude`, `AllowedField` — one class per param concept, mirroring upstream's
  separation (that part is worth copying). Filters/sorts/includes/sparse fields,
  exact/partial/operator/scope filters, invalid-param errors.
- **Competition:** official `spatie-laravel-query-builder` exists — ranking cost, but
  this is the most-installed missing API package; rupirate's DB-level correctness is
  the differentiator to prove.

### 2. rupirate-fortify — L
- **Upstream:** laravel/fortify (+ starter-kit auth backend).
- **Does:** headless auth routes/controllers: register, login, password reset, email
  verification, password confirmation/update, two-factor (TOTP + recovery codes).
- **Evidence:** framework auth (`laravel-rust-0.3.0/src/auth/mod.rs`) provides session
  guard, `Passwords`, `EmailVerification`, policies, social login — primitives only.
  Grep `fortify` = 0, `totp|two.factor|mfa` = 0 real hits (6 substring false
  positives), no registration flow in `src/auth/`. Every app currently hand-wires
  these routes.
- **Scope / concept classes:** `Fortify` (route registration), `RegisteredUsers` /
  `LoginAttempts` (flows), `TwoFactor` (enroll/confirm/challenge), `RecoveryCodes`,
  `PasswordConfirmation`. Do **not** copy upstream's god-trait `TwoFactorAuthenticatable`
  + action-class sprawl; keep flows as separate concept classes.
- **Competition:** rivervo `laravel-fortify` exists; community `laravel-two-factor-rust`
  covers TOTP only.

### 3. rupirate-smtp — S
- **Upstream:** framework mail transports in PHP Laravel (SMTP is core there).
- **Does:** SMTP mail transport for the framework `Transport` trait.
- **Evidence:** `src/mail.rs:1` — "Send email through Resend, Amazon SES, or a
  transport of your own." Grep `smtp` across framework = **1 hit**. No SMTP, Mailgun,
  Postmark, or SendGrid driver ships; apps with any other mail server are stuck.
- **Scope / concept classes:** `SmtpTransport`, `SmtpConfig` (host/port/TLS/auth),
  `SmtpMailer` registration helper. TLS modes, auth, connection reuse, fake for tests.
- **Competition:** community `smtp-for-laravel` (teneo-be) and `laravel-mailers`
  (Mandrill/Mailjet/MailerSend/Mailtrap) exist. Small, basic, high-demand — build early.
  (Sibling drivers mailgun/postmark/sendgrid can follow as `rupirate-mailers` if wanted.)

### 4. rupirate-horizon — M
- **Upstream:** laravel/horizon (132M installs).
- **Does:** queue dashboard + supervisor config: throughput, wait times, failed jobs,
  retries, worker pools.
- **Evidence:** grep `horizon` = **0**. Framework queue emits `JobProcessed`/`JobFailed`
  events (`laravel-rust-queue-0.3.0/src/queue/events.rs`) and stores failed jobs, but
  has no metrics store, dashboard, or supervisor balancing.
- **Scope / concept classes:** `Horizon` (dashboard routes), `Metrics` (throughput/
  runtime/wait recorders), `Supervisors` (pool config), `FailedJobs` (inspect/retry).
  Do not copy upstream's Redis-only assumption — framework queues are multi-driver.
- **Competition:** rivervo `laravel-horizon`; community `laravel-queue-dashboard`.

### 5. rupirate-translatable — M
- **Upstream:** spatie/laravel-translatable (36M installs).
- **Does:** per-field JSON model translations with locale fallback and translated queries.
- **Evidence:** grep `translatable` = 0, `i18n` = 0, `locale` in main+core crates = 0.
  Only primitive is the generic `db::Json` column. Re-verified from BORDERLINE (0.1.4)
  → PASS: the layer is the whole feature, like permission over policies.
- **Scope / concept classes:** `Translations` (get/set per locale), `Locale` +
  `FallbackChain`, `Translatable` trait, `TranslatedQuery` scopes. Do not copy
  upstream's magic `__get` attribute access — explicit `translations().get("title", locale)`.
- **Competition:** official `spatie-laravel-translatable` exists.

### 6. rupirate-tags — M
- **Upstream:** spatie/laravel-tags.
- **Does:** attach/sync typed, translated tags to any model; query by tags.
- **Evidence:** framework provides polymorphic relations only (`morph_many`/`morphs`,
  73 hits — primitives). No tag model, slug, type/namespace, or attach-by-name API.
  Re-verified BORDERLINE → PASS on the same reasoning as translatable.
- **Scope / concept classes:** `Tags` (attach/detach/sync), `Tag` model, `TagTypes`
  (namespaces), `TaggedQuery` scopes. `Tags` as its own class is exactly the
  permission/`Roles` lesson — no god-trait doing everything.
- **Competition:** official `spatie-laravel-tags` exists.

### 7. rupirate-markdown — S
- **Upstream:** spatie/laravel-markdown.
- **Does:** Markdown → HTML rendering service (GFM, heading anchors, code highlighting,
  front matter, sanitization).
- **Evidence:** the 0.1.4 report claimed framework `markdown::to_html` existed; the
  later correction said markdown was a real gap. **0.3.0 source confirms the
  correction:** grep `markdown` in `laravel-rust-0.3.0/src` finds only Slack mrkdwn
  (`src/slack.rs`); `laravel-rust-http` view engine shows a *stub example*
  (`fn markdown_to_html(...)` in a doc comment, `view/engine.rs:20`) — the app must
  supply its own renderer. No pulldown/commonmark anywhere. PASS, definitively.
- **Scope / concept classes:** `Markdown` (renderer), `MarkdownOptions` (GFM toggles),
  `FrontMatter`, `Sanitizer` policy. View-engine registration for `.md` views.
- **Competition:** official `spatie-laravel-markdown` exists.

### 8. rupirate-webhook-server — M
- **Upstream:** spatie/laravel-webhook-server (13.7M installs).
- **Does:** send signed webhooks with retries, backoff, signing secrets, delivery log.
- **Evidence:** grep `webhook` = 92 hits, all Slack/notification-channel plumbing —
  no generic outbound webhook sender, signer, or retry/delivery store.
- **Scope / concept classes:** `Webhooks` (dispatch entry), `WebhookCall` (payload/
  headers/signing), `Signer`, `DeliveryLog` + retry policy. Do not copy upstream's
  single fluent `WebhookCall` god-builder doing dispatch+signing+logging.
- **Competition:** official `spatie-laravel-webhook-server` exists.

### 9. rupirate-webhook-client — M
- **Upstream:** spatie/laravel-webhook-client (17.6M installs).
- **Does:** receive webhooks: signature verification, store-then-process, replay safety.
- **Evidence:** same grep as above — no inbound webhook verification/storage layer;
  cashier verifies Stripe's specifically, nothing generic.
- **Scope / concept classes:** `WebhookReceiver` (route), `SignatureValidator` trait
  (+ per-provider validators), `StoredWebhooks` (persistence/replay), `WebhookProcessor`.
- **Competition:** official `spatie-laravel-webhook-client` exists.

### 10. rupirate-health — M
- **Upstream:** spatie/laravel-health.
- **Does:** pluggable health checks (DB, cache, queue, disk, env, HTTP, custom),
  stored results, dashboard/JSON, failure notifications.
- **Evidence:** framework health route is liveness-only — `foundation/kernel.rs:756`
  `health()` checks the app boots; grep `health` = 42 hits, none are checks/results.
  Re-verified BORDERLINE → PASS: checks+history+alerting is a distinct layer.
- **Scope / concept classes:** `Health` (registry), `Checks` (built-in check classes,
  one per concept: `DatabaseCheck`, `QueueCheck`, …), `Results` (store/history),
  `HealthReport` (JSON/dashboard). Not upstream's single `Health` facade + check trait
  doing registry+storage+notification.
- **Competition:** official `spatie-laravel-health` **and** rivervo `laravel-health`.

### 11. rupirate-sluggable — S
- **Upstream:** spatie/laravel-sluggable (17M installs) / cviebrock/eloquent-sluggable.
- **Does:** auto-generate unique slugs from model fields on save, with suffixing,
  regeneration rules, route binding by slug.
- **Evidence:** framework has only the string helper — `Str::slug()` /
  `slug_with()` (`laravel-rust-core-0.3.0/src/str/mod.rs:57-62`) and a `slug`
  validation rule. No model hook, uniqueness, or collision handling.
- **Scope / concept classes:** `Slugs` (generate/ensure-unique), `SlugOptions`
  (source fields, separator, regenerate-on-update), `Sluggable` trait.
- **Competition:** official `spatie-laravel-sluggable` exists.

### 12. rupirate-csp — S
- **Upstream:** spatie/laravel-csp (15M installs).
- **Does:** Content-Security-Policy headers: directives, nonces, report-only, reporting.
- **Evidence:** framework security middleware adds only two headers
  (`laravel-rust-http-0.3.0/src/http/middleware/security.rs`: X-Frame-Options +
  nosniff) and exposes a CSP *nonce* for templates (`view/mod.rs:509 csp_nonce`) —
  but nothing emits a `Content-Security-Policy` header or builds directives.
- **Scope / concept classes:** `CspPolicy` (directive builder), `Directives`
  (per-directive concept), `CspMiddleware`, `Nonce`. Reuse framework nonce, don't fork it.
- **Competition:** official `spatie-laravel-csp` exists.

### 13. rupirate-model-states — M
- **Upstream:** spatie/laravel-model-states (10.3M installs).
- **Does:** typed state classes per model field, allowed transitions, transition hooks.
- **Evidence:** grep `model.state|state.machine` = **0**. Framework has plain enums
  (713 `Enum` hits are the derive/cast machinery) — no transition rules or state behavior.
- **Scope / concept classes:** `States` (registry per field), `State` trait,
  `Transitions` (allowed-transition map), `TransitionHooks`. Do not copy upstream's
  stringly-typed state class names in config — Rust enums + trait objects.
- **Competition:** no official/community Rust port found in the Dec 15 directories.

### 14. rupirate-nestedset — M
- **Upstream:** kalnoy/nestedset (laravel-nestedset).
- **Does:** nested-set trees (categories/menus): ancestors/descendants/siblings queries,
  move/reorder, integrity fix.
- **Evidence:** grep `nested.set|sortable|order_column` = no tree implementation
  (hits are search `sortable` marks). Framework relations are plain parent/child only.
- **Scope / concept classes:** `Tree` (query scopes), `Node` operations
  (append/prepend/move), `TreeIntegrity` (check/fix), `NestedSet` trait.
- **Competition:** no Rust port found.

### 15. rupirate-sortable — S
- **Upstream:** spatie/eloquent-sortable.
- **Does:** ordered models: order column maintenance, move up/down/to position,
  scoped ordering (per parent/category).
- **Evidence:** same grep as nestedset — no ordering-column behavior in framework.
- **Scope / concept classes:** `Sortable` trait, `Ordering` (move operations),
  `OrderScope`. Keep separate from nestedset (different concept, different upstream).
- **Competition:** no Rust port found.

### 16. rupirate-localization — M
- **Upstream:** mcamara/laravel-localization + framework lang files (PHP).
- **Does:** app translations: message catalogs, pluralization, locale detection/
  negotiation, localized routes/URLs, translated validation messages.
- **Evidence:** grep `locale` (main+core) = 0, `i18n` = 0, `translat*` = no system.
  Framework has **no** localization at all — validation messages, dates, routes are
  single-language. (Distinct from #5 translatable = model-field translations.)
- **Scope / concept classes:** `Translator` (catalog lookup), `Plurals` (CLDR rules),
  `LocaleNegotiator` (Accept-Language/session/URL), `LocalizedRoutes`.
- **Competition:** community `laravel-localization` and `laravel-rust-i18n` exist.

### 17. rupirate-comments — M
- **Upstream:** spatie/laravel-comments (paid) / beyondcode comments.
- **Does:** polymorphic comments on any model: threads/replies, reactions, moderation,
  notifications, spam hooks (pairs with rupirate-honeypot).
- **Evidence:** grep `comment` = 231 hits, all doc-comments/route examples — no comment
  model or threading. Morph relations are the only primitive.
- **Scope / concept classes:** `Comments` (post/list/moderate), `Comment` model,
  `Reactions`, `Moderation` (approve/reject/spam states via model-states pattern).
- **Competition:** no Rust port found. Headless API, not upstream's Livewire component.

### 18. ~~rupirate-cashier-paddle~~ — MERGED into rupirate-cashier (user decision 2026-12-15)
- **Decision:** no separate package. Paddle support is added inside the existing
  rupirate-cashier as a feature-gated provider/driver (`paddle` feature), one billing
  API (Billable, Subscriptions, Checkout, Webhooks, Invoices) with provider-specific
  escape hatches where Paddle's merchant-of-record model genuinely differs from
  Stripe. Ranks below shift up by one. Original entry kept for the record:
- **Upstream:** laravel/cashier-paddle.
- **Does:** Paddle Billing subscriptions/checkout/webhooks — the merchant-of-record
  alternative to rupirate-cashier (Stripe).
- **Evidence:** grep `paddle` = **0**; framework has no billing at all (stripe hits are
  config-doc examples). Cashier-Stripe does not cover Paddle's MoR/tax model.
- **Scope / concept classes:** mirror cashier's separation: `Billable`, `Subscriptions`,
  `Checkout`, `Webhooks`, `Invoices` — reuse cashier's concept layout, not a fork of
  its code.
- **Competition:** rivervo `laravel-cashier-paddle` exists.

### 19. rupirate-money — M
- **Upstream:** akaunting/laravel-money / brick/money.
- **Does:** currency-safe Money type: minor units, arithmetic, allocation, formatting,
  exchange rates, model column + validation.
- **Evidence:** grep `money|currency` = 14 hits — only an exact `Decimal` primitive
  (`laravel-rust-core/src/numeric.rs:125`, "for money, rates…") and a doc example.
  No Money/Currency type, no ISO currency table, no formatting.
- **Scope / concept classes:** `Money`, `Currency` (ISO table), `ExchangeRates`,
  `MoneyFormatter`, model cast. Do not copy akaunting's float-based amounts.
- **Competition:** community `laravel-money` and `laravel-currency` exist.

### 20. rupirate-phone — S
- **Upstream:** propaganistas/laravel-phone.
- **Does:** libphonenumber-grade phone validation/formatting (E.164, national,
  international), country detection, validation rule + model cast.
- **Evidence:** grep `phone.*valid|libphonenumber` = 1 hit; framework `PhoneNumber`
  (sms module) only checks a sendable recipient. No formatting/country logic.
- **Scope / concept classes:** `PhoneNumber` (parse/format), `Countries`,
  `PhoneRule` validation, cast.
- **Competition:** community `laravel-phone-rust` exists.

### 21. rupirate-captcha — M
- **Upstream:** anhskohbo/no-captcha, biscolab/laravel-recaptcha (+ Turnstile/hCaptcha).
- **Does:** bot-check verification (reCAPTCHA v2/v3, Turnstile, hCaptcha) as validation
  rule + middleware, score thresholds.
- **Evidence:** grep `captcha|recaptcha|turnstile` = **0**. Honeypot (already shipped)
  is a different, invisible trap; explicit challenges are uncovered.
- **Scope / concept classes:** `Captcha` (verify entry), `Providers`
  (`Recaptcha`, `Turnstile`, `Hcaptcha` — one class each), `CaptchaRule`.
- **Competition:** no Rust port found in directories checked.

### 22. rupirate-codes — S
- **Upstream:** simplesoftwareio/simple-qrcode + milon/barcode.
- **Does:** QR codes and 1D/2D barcodes as SVG/PNG, signed/route-served images.
- **Evidence:** grep `qr.?code|barcode` = **0** (12 loose `qr|barcode` hits are
  substrings). No code generation anywhere.
- **Scope / concept classes:** `QrCode`, `Barcode` (per-symbology), `CodeImage`
  rendering options. Two concepts, two classes — not one `Codes` god-class.
- **Competition:** no Rust port found.

### 23. rupirate-newsletter — M
- **Upstream:** spatie/laravel-newsletter (7.4M installs).
- **Does:** mailing-list management across Mailchimp/MailerLite/Brevo/Mailcoach:
  subscribe/unsubscribe, lists, tags, double opt-in.
- **Evidence:** grep `newsletter|mailchimp` = 4 incidental hits; framework mail is
  transactional only. (rupirate-mailcoach-sdk covers Mailcoach's API; this is the
  provider-agnostic list layer above it.)
- **Scope / concept classes:** `Newsletter` (entry), `Lists`, `Subscribers`,
  `Drivers` (one per provider).
- **Competition:** official `spatie-laravel-newsletter` exists.

### 24. rupirate-mailbox — M
- **Upstream:** beyondcode/laravel-mailbox.
- **Does:** inbound email: receive via Mailgun/Postmark/SES/SendGrid/Resend webhooks,
  route by address/subject to handlers.
- **Evidence:** grep `mailbox|inbound.*mail|inbound.*email` = **0**. Framework mail is
  send-only.
- **Scope / concept classes:** `Mailbox` (routing), `InboundEmail`, `Drivers`
  (per-provider webhook parsers/verifiers), `MailHandlers`.
- **Competition:** community `laravel-mailbox` exists.

### 25. rupirate-socialite-providers — S
- **Upstream:** laravel/socialite + SocialiteProviders pack.
- **Does:** extra social-login drivers (Facebook, Apple, GitLab, Discord, …) for the
  framework's built-in social login — **drivers only**, no duplicated core.
- **Evidence:** framework registers exactly Google/GitHub/Microsoft
  (`src/auth/social/drivers.rs:127-129`), grep `facebook` = 0, and exposes a `Driver`
  trait for additions (`src/auth/social/mod.rs:74-91`). This fills the gap *through*
  the framework extension point — empowering, not fighting.
- **Scope / concept classes:** one class per provider (`FacebookDriver`,
  `AppleDriver`, …) + `Providers` registration helper.
- **Competition:** rivervo `laravel-socialite-providers`; community apple/bitbucket crates.

### 26. rupirate-passkeys — M
- **Upstream:** laravel/passkeys / spatie/laravel-passkeys.
- **Does:** WebAuthn/passkey registration + passwordless login, credential management.
- **Evidence:** grep `webauthn|passkey` = **0**. Framework auth is password/session/
  social only.
- **Scope / concept classes:** `Passkeys` (register/authenticate ceremonies),
  `Credentials` (stored credential management), `PasskeyLogin` route helpers.
  Separate from fortify (different concept, different upstream) — fortify can consume it.
- **Competition:** community `laravel-passkeys-rust` / `laravel-passkey` exist.

### 27. rupirate-impersonate — S
- **Upstream:** lab404/laravel-impersonate.
- **Does:** admin "log in as user" with leave-impersonation, guards, audit hooks.
- **Evidence:** grep `impersonat` = **0**. Session auth has no impersonation state.
- **Scope / concept classes:** `Impersonation` (start/stop/current), `ImpersonateGuard`
  checks, audit event. Must integrate with activitylog, not reimplement it.
- **Competition:** no Rust port found.

### 28. rupirate-geoip — M
- **Upstream:** torann/laravel-geoip.
- **Does:** IP → country/city/timezone lookup (MaxMind DB + API drivers), request helper.
- **Evidence:** grep `geocode|geolocation` = **0**; no IP-location capability
  (suspicious-login does its own narrow check).
- **Scope / concept classes:** `GeoIp` (lookup), `Location`, `Drivers`
  (`MaxMind`, api drivers), database updater command.
- **Competition:** no Rust port found.

### 29. rupirate-ffmpeg — M
- **Upstream:** pbmedia/laravel-ffmpeg (protonemedia).
- **Does:** video/audio transcoding, thumbnails, HLS, probing via FFmpeg/FFprobe,
  storage-disk aware, queued exports.
- **Evidence:** grep `ffmpeg|video.*transcod` = 1 incidental hit. Framework media
  handling stops at uploads/storage; medialibrary conversions are images only.
- **Scope / concept classes:** `Ffmpeg` (entry), `MediaProbe`, `Transcoder`
  (formats/HLS), `Thumbnails`. Do not copy upstream's single fluent god-builder.
- **Competition:** community `laravel-ffmpeg` (protonemedia) exists.

### 30. rupirate-pulse — M
- **Upstream:** laravel/pulse.
- **Does:** production performance dashboard: slow routes/queries/jobs, exceptions,
  usage, queue/cache stats — aggregated, low-overhead.
- **Evidence:** grep `pulse` hits are doc examples only; framework has OpenTelemetry
  export (`foundation/opentelemetry.rs`) and tracing, but no in-app aggregated
  metrics store or dashboard. Distinct from horizon (#4, queues) and telescope
  (dev debug, BORDERLINE).
- **Scope / concept classes:** `Pulse` (dashboard), `Recorders` (one per signal:
  `SlowQueries`, `SlowRoutes`, `Exceptions`, …), `Aggregates` store.
- **Competition:** rivervo `laravel-pulse` exists.

### 31. rupirate-push-notifications — M
- **Upstream:** laravel-notification-channels (webpush/fcm/apns).
- **Does:** Web Push (VAPID), FCM, APNs as framework notification channels +
  subscription management.
- **Evidence:** grep `push.notification|fcm|apns` = 0, `web.push|vapid` = 0.
  Framework channels are mail/SMS/Slack + custom `Channel` trait
  (`src/notification.rs:1-6`) — this plugs into that trait.
- **Scope / concept classes:** `PushChannel`, `Subscriptions` (device tokens),
  `Providers` (`WebPush`, `Fcm`, `Apns`).
- **Competition:** community `inertiaui-notifications` (Inertia-specific toasts/push),
  `laravel-sns-channel` (SNS). No generic channel pack found.

### 32. rupirate-mcp — M
- **Upstream:** laravel/mcp.
- **Does:** Model Context Protocol servers for the app: tools/resources/prompts over
  stdio + HTTP, auth via sanctum/passport.
- **Evidence:** grep `mcp|model.context.protocol` = **0**. No agent-tooling surface in
  framework (scramble covers OpenAPI only).
- **Scope / concept classes:** `McpServer`, `Tools`, `Resources`, `Prompts` —
  one registry class per MCP concept.
- **Competition:** rivervo `laravel-mcp` exists.

### 33. rupirate-graphql — L
- **Upstream:** nuwave/lighthouse.
- **Does:** GraphQL server: schema from types, resolvers, directives, auth/pagination
  integration, subscriptions via broadcasting.
- **Evidence:** grep `graphql` = **0**. Framework is REST/Inertia only; scramble
  documents REST, nothing serves GraphQL.
- **Scope / concept classes:** `Graphql` (endpoint), `Schema` builder, `Resolvers`,
  `Directives`. Do not copy Lighthouse's SDL-first directive sprawl; code-first Rust types.
- **Competition:** no Laravel-Rust GraphQL port found (generic async-graphql exists
  outside the framework — integration is the package).

### 34. rupirate-admin — L
- **Upstream:** filament/filament (56M installs) / laravel/nova.
- **Does:** admin panel: CRUD resources from models, tables/forms/filters/actions,
  dashboard widgets, role-gated (via rupirate-permission).
- **Evidence:** grep `filament|admin.panel|crud` = 1 doc-example hit. Framework has
  no admin UI at all. Necessity is clear; size is why it ranks last.
- **Scope / concept classes:** `AdminPanel`, `Resources` (per-model CRUD),
  `Tables`, `Forms`, `Widgets`, `Actions` — Filament's concept separation is the
  model; its Livewire coupling is not.
- **Competition:** `halogen` and `laravel-rust-admin` exist. Build only on explicit
  user go — this is a product, not a package-sized job.


---

## (b) FAIL — framework already provides it (or fails necessity outright)

Re-checked against 0.3.0 source; several gaps from the 0.1.4 era have since been
filled by the framework itself.

- **rupirate-scout** (laravel/scout) — **FAIL, framework grew into it.** 0.3.0 ships
  full model search: `src/search.rs` (`#[model(searchable)]`, `Searchable`,
  `Post::search(..)` with filters/pagination), engines **database / Meilisearch
  (90 hits) / Typesense (65) / Turbopuffer (59)** in `laravel-rust-search-0.3.0`,
  index sync on writes, `search:import`/`search:flush` commands, even embedding/
  vector search (`db::Vector`, Meilisearch embedders). Only Algolia is absent, and
  the framework documents a custom-engine path with an Algolia example
  (`search/config.rs:477`). A scout clone would fight the framework; at most an
  Algolia *driver* micro-package could be argued (see BORDERLINE note). This
  confirms the earlier "scout is borderline because framework search exists"
  correction — in 0.3 it is stronger than borderline.
- **rupirate-schema-org** (spatie/schema-org) — **FAIL.** `laravel::head::schema`
  (`laravel-rust-http-0.3.0/src/head/schema.rs`) ships Article/BlogPosting/Product/
  Offer/Breadcrumbs/etc. plus generic `Thing::new("Event")` for any other type.
  Official `schema-org-rust` exists anyway.
- **rupirate-url-signer** (spatie/url-signer) — **FAIL.** Framework signed URLs in
  full: `url::signed_route` / `temporary_signed_route` (25 hits),
  `ValidateSignature` middleware (18 hits).
- **rupirate-seo** (artesaos/seotools) — **FAIL.** `laravel::head::Head`
  (`src/head.rs`) covers title/description/canonical/robots/OpenGraph/Twitter/
  alternates/JSON-LD with layered merging. Sitemap/robots/og-image already shipped.
- **rupirate-pennant** (laravel/pennant) — **FAIL.** Framework feature flags ship
  in-tree: `laravel-rust-feature-0.3.0` ("Part of Laravel for Rust: feature flags"),
  `#[flag]` macro, database flag store.
- **rupirate-reverb / websockets** (laravel/reverb, beyondcode/laravel-websockets) —
  **FAIL.** Broadcasting with Reverb ships in framework
  (`laravel-rust-events-0.3.0/src/broadcast.rs`, `pub mod reverb`).
- **rupirate-inertia** — **FAIL.** Inertia protocol is framework/official
  (`inertia-laravel-rust`, 363 `inertia` hits in framework crates).
- **rupirate-cors** (spatie/laravel-cors) — **FAIL.** CORS middleware is framework
  (73 `cors` hits in http crate).
- **rupirate-uuid / hashids-style IDs** — **FAIL for uuid/ulid** (framework
  validation + generation, 342 hits). Hashids specifically: 0 hits, but trivial —
  fold into a utility only if demanded (BORDERLINE-adjacent, not listed separately).
- **rupirate-inspire** — **FAIL (junk).** Dev toy/template by its own README; no
  production capability. Unchanged from 0.1.4 verdict.
- **rupirate-lighthouse** — **FAIL (dev-only).** Grep `lighthouse` = 0, but it is a
  shell-out audit tool with no runtime value; official `lighthouse-rust` exists.
- **rupirate-temporary-directory** — **FAIL (trivial).** Drop-guard temp dir;
  `std::env::temp_dir` + the `tempfile` crate already do this. Official port exists.
- **rupirate-package-tools** (spatie/laravel-package-tools) — **FAIL (dev scaffolding).**
  Grep for package scaffolding = 0, but zero runtime value for apps; official
  `spatie-laravel-package-tools` exists, and rupirate's own facade CLI program
  (dependency-manager commands) is the place for rupirate-flavored tooling.
- **rupirate-ide-helper / pint / larastan equivalents** — **FAIL (wrong layer).**
  Rust's type system + rustfmt/clippy cover what these PHP tools patch; no package
  should reimplement them.
- **rupirate-socialite (full clone)** — **FAIL as a clone.** Framework social login
  covers Google/GitHub/Microsoft + custom `Driver` trait; only the extra-provider
  drivers pass (PASS #25). The published rupirate-socialite 0.2.2 remains the one
  shipped package that does not clear necessity, as already recorded.

---

## (c) BORDERLINE — judgment call for the user, both sides

- **rupirate-data** (spatie/laravel-data, 54M installs; rivervo port exists) —
  *For:* DTO transforms, lazy props, typed collections are a real DX layer.
  *Against:* framework `Valid<T>` validated request structs
  (`validation/mod.rs:2737`) + serde already give validated typed data; much of
  upstream exists to patch PHP's weak typing, which Rust doesn't have. Concept
  classes if built: `Data` derive, `Transformers`, `DataCollection` — do not copy
  upstream's magic property hooks.
- **rupirate-calendar-links** (spatie/calendar-links; official Rust port) —
  *For:* zero framework equivalent (grep `calendar|icalendar` = 33 incidental hits).
  *Against:* standalone it only formats 4 URLs — trivial. Better as part of a
  `rupirate-calendar` (iCalendar feeds, invites, add-to-calendar links; community
  `laravel-calendar` exists) than its own crate. Classes: `CalendarEvent`,
  `CalendarLinks`, `IcalendarFeed`, `Invites`.
- **rupirate-missing-page-redirector** (spatie; official Rust port) — *For:*
  DB/config-driven 404 redirect rules with logging are genuinely absent.
  *Against:* framework `route.redirect`/`permanent_redirect` (364 `redirect` hits)
  covers static rules; the distinct layer is thin. Classes: `RedirectRules`,
  `MissingPageMiddleware`, `RedirectLog`.
- **rupirate-schedule-monitor** (spatie; official Rust port) — *For:* run history,
  overdue/failed detection, alerting. *Against:* framework scheduler emits lifecycle
  events (`src/schedule.rs` events) and documents the DIY listener path; thin layer.
  Classes: `ScheduleMonitor`, `TaskRuns`, `MonitorChecks`.
- **rupirate-ray** (spatie/ray; official Rust port) — *For:* real dev tool, no
  framework equivalent. *Against:* dev-only, zero production value; framework
  tracing/logging covers the underlying need.
- **rupirate-telescope** (laravel/telescope; rivervo port) — *For:* browsable
  request/query/job/mail inspector is beloved locally. *Against:* framework
  OpenTelemetry export + structured logging already capture the data; dev-only.
  Pulse (PASS #30) is the production-facing half. Classes: `Telescope`,
  `Watchers` (one per signal), `Entries`.
- **rupirate-debugbar** (barryvdh/laravel-debugbar; official Rust port + community) —
  *For:* in-page query/timeline bar. *Against:* dev-only; overlaps telescope/pulse;
  Inertia SPA model makes injection awkward.
- **rupirate-event-sourcing** (spatie/laravel-event-sourcing; community
  `laravel-rust-event-sourcing`) — *For:* aggregates/projectors/reactors are absent
  (grep `event.sourc` hits are generic event system). *Against:* framework durable
  **workflows** (`src/workflow.rs`) cover part of the motivation; niche audience;
  L-sized. Classes: `Aggregates`, `EventStore`, `Projectors`, `Reactors`.
- **rupirate-fractal** (spatie/laravel-fractal) — *For:* grep `transformer|fractal`
  = 0, no API-resource layer. *Against:* serde structs + query-builder includes
  cover most cases in Rust; upstream patches PHP array-shaping pain. Classes:
  `Transformers`, `Includes`, `Serializers`.
- **rupirate-schemaless-attributes** (spatie; community port) — *For:* grep
  `schemaless` = 0; dot-path JSON attributes are handy. *Against:* framework
  `db::Json` + serde_json gets you most of it in a few lines. Classes:
  `SchemalessAttributes`, `DotPaths`.
- **rupirate-menu / navigation** (spatie/laravel-menu, laravel-navigation) —
  *For:* grep `navigation|menu.*builder` = 2 incidental hits; active-state menus
  are hand-rolled today. *Against:* frontend-framework dependent (Inertia apps
  build menus client-side); breadcrumbs already in `head::schema`. Classes:
  `Menus`, `MenuItems`, `ActiveState`.
- **rupirate-cookie-consent** (spatie/laravel-cookie-consent) — *For:* grep
  `cookie.consent` = 0; GDPR banner is a recurring need. *Against:* S-trivial,
  mostly frontend; a snippet may beat a crate. Classes: `Consent`, `ConsentBanner`.
- **rupirate-plans** (rinvex/subscriptions, plan limits/usage) — *For:* plan
  features/quotas/usage metering sit above cashier and are absent. *Against:*
  overlaps cashier subscriptions; many apps model plans as plain enums. Classes:
  `Plans`, `PlanFeatures`, `Usage` (metering), `Quotas`.
- **rupirate-invoices** (community `laravel-invoices`) — *For:* gap-free numbering,
  tax lines, credit notes, immutable PDF. *Against:* cashier covers Stripe
  invoices; generic invoicing is domain logic many apps own. Classes: `Invoices`,
  `InvoiceNumbering`, `TaxLines`, `CreditNotes`.
- **rupirate-datatables** (yajra/laravel-datatables) — *For:* grep `datatable` = 0
  real hits; server-side table protocol is a known need. *Against:* query-builder
  (PASS #1) + pagination covers the data half; the rest is frontend protocol.
  Classes: `DataTables`, `Columns`, `TableQuery`.
- **rupirate-ziggy / wayfinder** (tightenco/ziggy, laravel/wayfinder; community
  `laravel-rust-ziggy`) — *For:* grep `ziggy|wayfinder` = 0; typed `route()` in JS
  for Inertia apps is real DX. *Against:* build-tooling flavor; framework may
  grow it. Classes: `RouteManifest`, `TypeGenerator`.
- **rupirate-ai** (laravel/ai SDK) — *For:* grep `anthropic` = 0, `openai` hits are
  only Meilisearch embedder config — no chat/agent/tool-calling layer. *Against:*
  fast-moving surface, generic Rust AI crates exist; MCP (PASS #32) may matter
  more. Classes: `Agents`, `Providers`, `Tools`, `Embeddings` (reuse framework
  vector search, don't duplicate it).
- **rupirate-algolia-driver** (scout's missing engine) — *For:* the one search
  engine framework lacks. *Against:* framework custom-engine path already
  documents exactly this; a driver-only crate is S but very narrow. Classes:
  `AlgoliaEngine`, `AlgoliaIndex`. Only if user demand appears.

---

## Recommended build order (PASS set)

Sequenced by demand × gap-clarity ÷ size, with official-port competition as a
tiebreaker against, and quick wins first to grow the catalogue visibly:

1. **Wave 1 — quick, clear gaps (S/M):** smtp → markdown → sluggable → csp →
   socialite-providers → codes → phone → impersonate → sortable
2. **Wave 2 — core API/auth/ops (M):** query-builder → fortify → horizon →
   webhook-server → webhook-client → health → pulse
3. **Wave 3 — model layer (M):** translatable → tags → model-states → nestedset →
   comments → localization
4. **Wave 4 — integrations (M):** money → captcha → newsletter →
   mailbox → passkeys → geoip → ffmpeg → push-notifications → mcp
5. **Wave 5 — large, on explicit go (L):** graphql → admin

Provider-pattern review (user principle, 2026-12-15: same concept + different
provider = one package with drivers): captcha (reCAPTCHA/Turnstile/hCaptcha),
push-notifications (FCM/APNs/WebPush), geoip (MaxMind/IP-API/…), and newsletter
(Mailchimp/…) must each be ONE package with provider drivers, feature-gated.
socialite-providers and smtp already have the driver shape. Judgment calls flagged:
webhook-server vs webhook-client (same family, opposite directions — kept separate
per upstream) and passkeys vs fortify (credential type vs auth flows — kept separate
per upstream; merging passkeys into fortify as an auth method is defensible).

Notes: fortify/passkeys and horizon/pulse/telescope boundaries are drawn so no two
packages own the same concept; admin and graphql are products, not packages, and
should not start without a direct user decision. Nothing in this list is built yet —
this file is the list only.
