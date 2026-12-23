# Changelog

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.

## 0.1.8 — 2026-12-21

- Timeout now kills the whole Chrome process group on Unix: Chrome spawns in its own process group and expiry sends SIGKILL to the group, so renderer children cannot survive as orphans. Windows keeps child-only kill, stated as a limit in the docs.
- Docs: new "Using from Tokio" section with a `spawn_blocking` example (the API is synchronous); README limitations state the same.

## 0.1.7 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## [0.1.6] - 2026-12-15

- Docs: a "which one should you use?" note now compares this crate with `rupirate-pdf` (the Laravel-shaped builder on top of it) and `rupirate-dompdf` (no browser, approximate CSS) in the README, guide, and crate docs.
- Live-Chrome proof attempted and still blocked on the development
  machine (egress policy denies downloading Chromium, the platform
  Chromium refuses headless startup, and the sandboxed Chromium
  wrapper writes no file for CLI `--screenshot` capture). The
  stub-only caveat stays, now with the exact blockers recorded in
  README.md and DOCUMENTATION.md. Added `tests/live_chrome.rs`: an
  env-gated live proof (screenshot PNG, PDF, DOM dump) that runs
  when `BROWSERSHOT_TEST_CHROME_BINARY` names a real Chrome binary
  and skips otherwise. No API changes.

## [0.1.5] - 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in the README and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

All notable changes to `rupirate-browsershot` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::browsershot::`); direct-install import paths are noted after Installation.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release.
- Headless-Chrome screenshots and PDFs via the Chrome CLI, with no Node or Puppeteer dependency.
- Fluent builder: viewport, device scale factor, scrollbars, delay, timeout, user agent, proxy, user data dir, sandbox, certificate errors, JavaScript and image toggles, reduced motion, incognito, domain blocking, and extra Chrome arguments.
- Screenshots as PNG or JPEG, PDFs, HTML capture, `save()` by extension, and bytes and base64 output.
- Chrome binary resolution from `BROWSERSHOT_CHROME_BINARY`, `PATH`, and well-known install paths, plus a `chrome_version()` health check.
- Safety guards: SSRF blocking for private hosts and non-standard IP spellings, HTML file-reference and embedded-URL checks, output confinement, and capture-flag protection.
- Full documentation in `DOCUMENTATION.md`.
