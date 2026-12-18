# rupirate-scramble — completion report (Phase A batch E, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only). Facade constraint updated 0.2 -> 0.3.

## API before/after
- Before: generate + export + live routes; no document self-check; TRACE dropped.
- After: `OpenApi::validate()`, `PathItem::operations()` (incl. `trace`), `Scramble::register_operations`/`remove_operation`.

## Defects fixed
- `$defs` hoisting missed definitions nested inside other definitions, and `#/$defs/...` references inside hoisted schemas were never rewritten (broken refs in the shipped document). Both fixed with a regression test.
- Operation-id disambiguation could collide with an existing suffixed id (`x`, `x__2`, `x`).
- Configured server URLs with `javascript:`/`data:` schemes passed into the document; route domains like `expected@evil.example` became server URLs. Both dropped.
- Auth-middleware detection matched any `Authenticate*` type; now exact `Authenticate`/`AuthenticateVia`.
- Live docs routes had no cache/sniffing/frame headers; docs paths could duplicate or lack a leading slash; schema inlining could recurse without bound; export wrote non-atomically; Scalar CDN was unpinned (now 1.x line; no SRI hash available offline).

## Features
- Added above. Blocked: upstream-style inference of validation rules/return types from handler code. Rust has no runtime reflection over handlers and laravel-rust 0.3 exposes no `Rule` introspection, so schemas remain the `schemars` types registered per handler. `info.contact`/`license`/`externalDocs` and non-JSON content types remain unsupported.

## Tests
44 passed (23 unit, 2 no_docs, 9 package, 10 redteam, 0 doc + 5 ignored). Facade feature `scramble` compiles (check).

## Caveats
- Live docs routes are public by default (`SCRAMBLE_SERVE_DOCS=true`): documented with a warning; put behind auth or disable.
- Audit was my own; not run in a real app. No database used (SQLite-only note in docs is about the build machine).
