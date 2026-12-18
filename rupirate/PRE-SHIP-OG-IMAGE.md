# Pre-ship og-image report

Date: 2026-12-17. Crate: `rupirate-og-image` 0.3.0 (prepared, not
published, not pushed).

## What changed since 0.2.1

- Breaking (pre-ship semver pass, hence 0.3.0 not 0.2.2): the
  `laravel-rust` requirement moves from the 0.3 line to 0.4, so
  framework 0.3 applications cannot take this release. The public
  API is otherwise unchanged.
- Dependency floor: `ab_glyph` now requires 0.2.33 or later.
  Earlier `ab_glyph` releases resolve `owned_ttf_parser` 0.25.1,
  which is yanked on crates.io, so a fresh resolution could fail;
  `ab_glyph` 0.2.33 requires `owned_ttf_parser` 0.25.3. No
  rendering behavior change.
- Packaging: `DOCUMENTATION.md` added to the crate `include` list
  (it was missing, so the published crate would not have carried
  the guide the README links to).

## Verified

- Tests on the frozen Phase 2 tree: 43 passed, 0 failed, 3 ignored,
  3 suites (same count as the Phase 2 baseline).
- Facade registry drift test passes with og-image at 0.3.0
  (registry row, Cargo.toml dep/feature, module re-export, and the
  documentation table all agree).
- `cargo publish --dry-run -p rupirate-og-image` passes: 14 files
  packaged, verification build clean, upload aborted as a dry run.
- Install snippets in README and DOCUMENTATION.md say 0.3.0.

## Not verified

- The Browsershot rendering path has still not run against a live
  Chrome (blocked on this machine; documented in the crate). The
  native renderer is the tested path.
- Nothing published or pushed; 0.3.0 ships only on the user's go,
  in the existing-crates stage of the staged ship plan.
