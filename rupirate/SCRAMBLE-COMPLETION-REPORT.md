# rupirate-scramble: completion report

## Verdict

- Rich featured: YES, against what a Rust port of Dedoc Scramble can do.
  Every upstream behavior that is buildable on laravel-rust 0.2 is built;
  the rest is documented as framework-blocked in
  `SCRAMBLE-FEATURES-REPORT.md`, not faked.
- Production ready: YES, on the loop's bar (full suite green, clippy 0,
  fmt clean, publish dry-run passes, testbed builds).
- Clean docs: YES. README 90 lines, DOCUMENTATION.md 412 lines, both to
  the two-file spec, 0 em-dashes, 0 testbed mentions, all 29 TOC links
  resolve, install snippets say 0.1.0.

## Tests

Before: 9 (5 unit + 4 integration), 3 ignored doctests.
After: 41 passed, 0 failed (20 unit + 9 integration in `tests/package.rs`
+ 10 red-team in `tests/redteam.rs` + 2 in `tests/no_docs.rs`), 5 ignored
doctests (all ````ignore` examples, the crate's established pattern).

## What was built and fixed

- Live docs routes `GET /docs/api.json` and `GET /docs/api` from a
  snapshot (`Scramble::snapshot(&app)` in `main`), with 503 before the
  first snapshot and `SCRAMBLE_SERVE_DOCS=false` to switch them off.
  The UI page embeds the document inline (Scalar `application/json`
  script tag), verified against Scalar's own docs.
- `query_params::<T>()`, `Parameter::header`/`cookie`,
  `request_body_optional::<T>()`, 401/403/404/422 response helpers,
  `requires_security_scheme(name)`.
- Auth-middleware inference (`Authenticate` type names), domain routes as
  per-operation servers with variables, same-path-two-domains server merge.
- Security findings, all proven live with tests:
  - Optional-expansion cap emitted an invalid literal `{id?}` path past
    64 combinations. Fixed to the all-required form.
  - A metadata override could mark a path parameter `required: false`,
    producing an invalid document. The generator now forces it required.
  - A hostile title or schema containing `</script>` could break out of
    the inline docs page. The embedded JSON is now escaped (`<`, `>`,
    `&` to `\u003c` and friends) and the test proves the page keeps
    exactly two `</script>` tags and the embedded JSON still parses.
  - An app route colliding with a docs route fails startup with a
    `registered twice` error naming both handlers (framework behavior,
    proven live via `try_create`).
  - Duplicate custom operation ids now disambiguate instead of colliding.
- Stale version references fixed: `src/lib.rs`, `src/service.rs`, and
  `src/provider.rs` said Laravel Rust 0.1.4 and claimed no live route
  exists. Both are now 0.2.0 with the snapshot flow documented.

## Blocked or deliberately not built

See `SCRAMBLE-FEATURES-REPORT.md`: validation-rule inference (opaque
`Rule` type), return-type/resource inference (no runtime reflection),
per-request live generation (route table not exposed to handlers),
`info.contact`/`license`/`externalDocs`, non-JSON content types, tag
descriptions, YAML export.

## Docs

- README.md: 90 lines, crates.io install snippet `0.1.0` first, then the
  path dependency without the `/rupirate/` segment.
- DOCUMENTATION.md: 412 lines, Laravel-docs style, running users-API
  example used throughout, source files named per section.
- CHANGELOG.md: 0.1.0 entry extended with the loop's additions.

## Verification

- `cargo test -p rupirate-scramble`: 41 passed, 0 failed.
- `cargo clippy -p rupirate-scramble --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-scramble --check`: clean.
- `cargo publish -p rupirate-scramble --dry-run --allow-dirty`: passes,
  17 files packaged.
- `cargo check` on `rupirate-testbed` (uses the provider): passes.
- No new dependencies. Version NOT bumped: stays 0.1.0 for the
  coordinator's publish.

## Caveats (honest)

- The crate has never run in a real app.
- The audit was mine, not independent.
- The design defaults (live routes on by default, snapshot-once semantics,
  server-variable defaults, 422 shape) are mine, not the user's.
- Database proofs are SQLite only; Postgres is gone from this VM. The
  crate itself uses no database.
- Redis was never tested live (the crate does not use Redis).
- NOT published to crates.io and NOT pushed to GitHub by this loop, per
  the task. Local commit only; the coordinator handles the publish.

## Local commits

- `16dc764` — rupirate-scramble 0.1.0 full loop (crate only).
- Second commit below — reports + `PUBLISH-PROGRAM-STATE.md` update (SHA
  filled in after committing).
- `PUBLISH-PROGRAM-STATE.md` updated in the second commit: scramble done,
  og-image remains.
