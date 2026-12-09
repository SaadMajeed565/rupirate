# rupirate build log

Coordinator started 2026-12-02. One line per package: name | status | test result | notes.
Statuses: DONE, BLOCKED, SKIPPED.

| package | status | tests | notes |
|---|---|---|---|
coordinator | STARTED | — | 6 workers spawned 2026-12-02; batches: shortlist-1, shortlist-2, shortlist-3, spatie-1, spatie-2, agnostic
rupirate-period | DONE | 9 passed, 0 failed | half-open date periods: overlap, contains, intersect, union, gap
rupirate-browsershot | DONE | 8 passed, 0 failed | headless-Chrome screenshots/PDF via CLI; Chrome not installed here so live capture untested, command construction + missing-binary errors covered
rupirate-temporary-directory | DONE | 9 passed, 0 failed | managed temp dirs with auto-cleanup on drop, keep/delete/prefix
rupirate-robots-txt | DONE | 8 passed, 0 failed | robots.txt parse/generate, longest-match Allow/Disallow, crawl-delay, sitemaps
rupirate-medialibrary | DONE | 9 passed, 0 failed | MediaLibrary service: attach files, image conversions (thumb/preview), DB rows, media:regenerate/media:clear
rupirate-settings | DONE | 11 passed, 0 failed | DB-backed typed settings (SQLite-tested) + memory driver, cache, 4 console commands
rupirate-permission | DONE | 4 passed, 0 failed | Permissions service: roles/permissions, direct + via-role checks, cached per model, permission:* commands
rupirate-activitylog | DONE | 5 passed, 0 failed | ActivityLogger fluent log + diff, activities_for/by, activitylog:clean
rupirate-scramble | DONE | 9 passed, 0 failed | OpenAPI 3.1 from route table + scramble:export (--ui); no live docs route — framework 0.1.4 does not expose RouteTable to handlers (see README)
rupirate-mailcoach-mailer | DONE | 6 passed, 0 failed | MailcoachTransport (mailcoach driver, POST /api/transactional-mails/send, MailcoachOptions mail_name/fake/store), mailcoach-mailer:send-test
rupirate-calendar-links | DONE | 9 passed, 0 failed | Google/Outlook/Yahoo links + ICS from an event; all-day support
rupirate-url-signer | DONE | 10 passed, 0 failed | HMAC-SHA256 signed URLs with expiry, constant-time verify, custom param names
rupirate-opening-hours | DONE | 9 passed, 0 failed | weekly schedules, split days, overnight ranges, next open/close
rupirate-holidays | DONE | 9 passed, 0 failed | US/GB/DE/FR/NL/CA/AU/JP holidays, computed Easter, US observed-day shifting
rupirate-schema-org | DONE | 8 passed, 0 failed | JSON-LD builders: Article, Organization, Person, Product, Event, BreadcrumbList, generic Thing
rupirate-og-image | DONE | 11 passed, 0 failed | PNG (ab_glyph+image, system-font auto-detect) + SVG rendering, og-image:generate command
rupirate-package-tools | DONE | 8 passed, 0 failed | Fluent Package builder scaffolding full crates; package:make command
rupirate-pdf | DONE | 9 passed, 0 failed | Browsershot-style Pdf builder over headless Chrome CLI; no usable headless browser in this env (only Chrome is policy-locked), so live rendering untested — all non-browser behavior tested
rupirate-query-builder | DONE | 16 passed, 0 failed | Spatie-style filter/sort/include/pagination over collections with query-string parsing
rupirate-response-cache | DONE | 8 passed, 0 failed | cache_response middleware (X-Cache HIT/MISS), ResponseCache service, clear/forget commands
rupirate-schedule-monitor | DONE | 11 passed, 0 failed | Records scheduler events, check() for NeverRan/Overdue/Failed, list/check commands, /schedule-monitor JSON; TaskInfo/events are #[non_exhaustive] so listener wiring is tested via primitive record methods
rupirate-site-search | DONE | 10 passed, 0 failed | In-memory inverted index with title boost, ANDed search, /search JSON route, save/load commands
rupirate-excel | DONE | 12 passed, 0 failed | CSV+XLSX read/write, chunked imports, typed row mapping, downloads
rupirate-scout | DONE | 21 passed, 0 failed | standalone search (collection/Meilisearch/Algolia/Typesense drivers) + Algolia engine for laravel::search; framework already ships DB/Meilisearch/Typesense/Turbopuffer so those were not duplicated
rupirate-mailcoach-sdk | DONE | 4 passed, 0 failed | Mailcoach API client: email lists, subscribers, campaigns, automations, paginated results
rupirate-markdown | DONE | 7 passed, 0 failed | Markdown to HTML via pulldown-cmark, GFM extensions, MarkdownConfig section
rupirate-missing-page-redirector | DONE | 9 passed, 0 failed | Redirector (exact + wildcard rules) + redirect_missing_pages middleware, redirects table migration
rupirate-socialite | DONE | 7 passed, 0 failed | Socialite-style API over framework social login + Facebook driver + auth routes
rupirate-crawler | DONE | 8 passed, 0 failed | breadth/depth/page-limited crawler with Observer trait, tested against a localhost server
rupirate-db-dumper | DONE | 10 passed, 0 failed | mysqldump/pg_dump/sqlite3 dumpers, passwords via env not argv; real sqlite3 dump tested (sqlite3 installed); MySQL/Postgres live dumps untested (no servers here)
rupirate-image-optimizer | DONE | 8 passed, 0 failed | jpegoptim/pngquant/gifsicle/svgo chain, missing tools reported as skipped; no optimizer binaries installed here so real optimization untested
rupirate-lighthouse | DONE | 10 passed, 0 failed | Lighthouse CLI runner + JSON report parsing; live run untested (no lighthouse binary here)
rupirate-pdf-to-text | DONE | 8 passed, 0 failed | lopdf text extraction, per-page and whole-document
rupirate-ray | DONE | 12 passed, 0 failed | Ray client posting JSON to localhost:23517, label/color, disabled mode, tested against a mock server
rupirate-tenancy | DONE | 7 passed, 0 failed | Multi-tenancy: Tenancy service + IdentifyTenant (domain/subdomain/header) + TenantCache/TenantStorage + tenants:* commands; tenant DBs isolated via run_as, SQLite file URLs need ?mode=rwc
rupirate-cashier | DONE | 15 passed, 0 failed | Stripe subscriptions via form-encoded API (customers, subscribe/cancel/resume/swap, Checkout, portal, invoices) + HMAC-verified webhooks dispatching WebhookReceived; Paddle not included (Stripe path only)
rupirate-sitemap | DONE | 12 passed, 0 failed | XML sitemaps + same-host crawler, GET /sitemap.xml, sitemap:generate
rupirate-suspicious-login | DONE | 12 passed, 0 failed | New-device/new-location detection with /24 proxy, SuspiciousLoginDetected event, list/forget commands
rupirate-tags | DONE | 11 passed, 0 failed | TagService attach/detach/sync + any/all scopes, in-memory + SQLite DbTagStore (DB test green), Tag #[model] + migrations
rupirate-translatable | DONE | 10 passed, 0 failed | JSON-column Translations/TranslatableFields with fallback chain, HasTranslations trait, TranslatableService
rupirate-analytics | DONE | 7 passed, 0 failed | Analytics service: GA4 runReport via HTTP client, visitors/page views/referrers, AnalyticsPeriod
rupirate-backup | DONE | 6 passed, 0 failed | Backup service: zip sources + SQLite dump, list/clean, backup:run/backup:clean/backup:list
rupirate-dompdf | DONE | 14 passed, 0 failed | PDFs from HTML via printpdf 0.8, no browser: Dompdf factory + Document (load_html/load_view, set_paper, render/save/download/stream); images not yet supported (see README)
rupirate-feed | DONE | 7 passed, 0 failed | Feed registry + RSS/Atom/JSON rendering, GET /feed/{name} with ?format=
rupirate-health | DONE | 6 passed, 0 failed | Health registry with database/directory/env/HTTP checks, GET /health JSON (200/503), health:check
rupirate-honeypot | DONE | 10 passed, 0 failed | Honeypot service (HMAC time token, render/validate) + validate_honeypot middleware
rupirate-sanctum | DONE | 12 passed, 0 failed | API-token auth (the framework gap): Sanctum service (create/find/revoke/prune, SHA-256 hashed secrets), SanctumGuard RequestGuard, CheckAbilities/CheckAbility middleware, sanctum:prune-expired; SPA cookie auth not built (framework session guard covers it)
rupirate-simple-excel | DONE | 12 passed, 0 failed | CSV + minimal XLSX read/write (calamine read, hand-built zip/XML write), header-row maps
rupirate-spreadsheet-ods | DONE | 9 passed, 0 failed | ODS read/write via zip + quick-xml, repeated-column expansion, entity refs resolved
rupirate-ssl-certificate | DONE | 9 passed, 0 failed, 1 ignored | rustls fetch + x509 parse, validity/domain/wildcard checks; live example.com test ignored (needs network), parsing tested with openssl-generated self-signed cert
rupirate-spatie-image | DONE | 16 passed, 0 failed | fluent image manipulation (resize/fit/crop/blur/grayscale/rotate/flip/brightness/contrast/watermark, JPEG quality) on the image crate
rupirate-passport | DONE | 16 passed, 0 failed | OAuth2 server: auth codes + PKCE, client credentials, refresh rotation, personal tokens, scopes, revoke + introspect, 2 middleware, 3 commands
rupirate-image | DONE | 20 passed, 0 failed | Intervention-style fluent API (resize/cover/crop/watermark/encode, PNG/JPEG/GIF/WebP/BMP) on the image crate, framework-free core + ImageManager service; doctests need TMPDIR on disk (512M /tmp tmpfs overflows the link)
rupirate-ssl-certificate | DONE | 9 passed, 0 failed, 1 ignored | follow-up fix: rustls built with both aws-lc-rs and ring in the shared workspace, so get_default() panicked; now pins aws-lc-rs via builder_with_provider (counts unchanged)
rupirate-data | DONE | 20 passed, 0 failed | spatie-data-style DTOs: Data trait (serde + rules), Laravel-rule validator with dot paths, DataCollection with indexed errors, Transform (only/except/rename), DataService with validate-on-decode; doctests need TMPDIR on disk (512M /tmp tmpfs overflows the link)
coordinator | VERIFIED | full cargo build green (2 warnings) + full cargo test exit 0 | all 54 packages DONE, 0 blocked, 0 skipped; per-package counts sum to ~550 passed (see batch reports); workspace verified by coordinator 2026-12-02
