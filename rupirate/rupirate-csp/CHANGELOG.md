# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-csp` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. Port of `spatie/laravel-csp` for Laravel Rust: `CspPolicy` builder with every directive as an enum, keyword/host/scheme/hash/nonce sources validated at construction so no value can inject another directive, a `basic` preset, a fresh per-request nonce shared with templates through the framework's own nonce storage, report-only mode, `report-uri`/`report-to`/`Reporting-Endpoints` reporting, sandbox and Trusted Types directives, and `add_csp_headers`/`add_csp_policy` middleware. A policy header a handler sets itself wins.
