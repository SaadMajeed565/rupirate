# Pre-ship fix: rupirate-geoip maxminddb upgrade (RUSTSEC-2025-0132)

Date: 2026-12-17. Nothing was published to crates.io and nothing was
pushed to GitHub. All changes are left uncommitted. The geoip version
stays 0.1.0 (pre-first-publish); `deny.toml`, facade pins, and every
other package are untouched.

## Verdict

Fixed. `rupirate-geoip` no longer depends on a vulnerable maxminddb,
and the workspace advisory gate that was red on this one item is now
green: `cargo deny check advisories` exits 0 (`advisories ok`) and
`cargo audit` exits 0 with 0 vulnerabilities. Geoip's publish gate in
stage N2 of `PRE-SHIP-CHRONO-CASHIER-SHIPPLAN.md` item 8 is cleared on
the maxminddb condition; no waiver is needed.

## Before / after

| | Before | After |
|---|---|---|
| `rupirate-geoip/Cargo.toml` | `maxminddb = { version = "0.24", optional = true }` | `maxminddb = { version = "0.34", optional = true }` |
| Locked maxminddb | 0.24.0 | 0.34.0 |
| Locked ipnetwork (maxminddb's dep) | 0.20.0 | 0.21.1 |
| RUSTSEC-2025-0132 | present, the one remaining deny/audit error | gone |

0.34.0 is the latest stable maxminddb on crates.io (verified
2026-12-17 through the crates.io connector: `max_stable_version`
0.34.0, updated 2026-12-14), well past the >= 0.27 fix line. Its
MSRV is Rust 1.77 and its edition is 2021, so it imposes nothing new
on consumers. The lockfile change is exactly these two packages plus
maxminddb's dependency edges (`log` dropped, `thiserror` added, both
already in the workspace tree); `cargo update -p maxminddb` changed
nothing else. `Cargo.lock` is the one file outside `rupirate-geoip/`
that changed, because the advisory verdict is computed from the lock;
leaving it at 0.24.0 would have kept deny/audit red.

## The advisory, and geoip's actual exposure

RUSTSEC-2025-0132: `Reader::open_mmap` in maxminddb < 0.27 unsoundly
marked an unsafe memory-map operation as safe. Geoip never called
`open_mmap`: the driver reads the file into memory
(`Reader::open_readfile`, `Reader::from_source`), so the vulnerable
path was not reachable from this crate. The dependency version was
still flagged, correctly, by deny/audit. In 0.34.0 `open_mmap` is an
`unsafe fn` behind the opt-in `mmap` feature; geoip does not enable
that feature (maxminddb's default features are empty), so no
memory-mapping code is compiled in at all.

## Code changes (API adaptation, behavior preserved)

maxminddb changed its API between 0.24 and 0.34 (its bundled
UPGRADING.md, 0.26 to 0.27 through 0.33 to 0.34). Adaptations, all
inside `rupirate-geoip`:

- `src/drivers/maxmind.rs`, `lookup_sync`: `reader.lookup(ip)` now
  returns a `LookupResult`; the record comes from
  `.decode::<geoip2::City>()`, which returns `Option<City>`. A miss
  (`Ok(None)`) is `GeoIpError::NotFound`, exactly as the old
  `AddressNotFoundError` arm was. Every other failure (corrupt
  database, IPv6 query against an IPv4-only database, the decoder's
  new resource limits) still fails closed as `GeoIpError::Database`.
  The all-empty-record check after sanitization is kept.
- `src/drivers/maxmind.rs`, field mapping: nested record sections
  (`country`, `city`, `continent`, `postal`, `location`) are now
  default-empty structs instead of `Option`s, and `subdivisions` is
  a plain `Vec`. The registered-country fallback now triggers when
  the country section `is_empty()` rather than absent; that is the
  same condition the old `Option` expressed, and slightly more
  forgiving of a present-but-empty country section. Leaf fields are
  still `Option`s and map one-to-one as before.
- `src/drivers/maxmind.rs`, `english_name`: localized names are now
  a `geoip2::Names` struct instead of a `BTreeMap`. English first,
  then any other carried language, as before.
- `src/drivers/maxmind.rs` `info()` and `src/updater.rs`
  `verify_database`: `reader.metadata` field became
  `reader.metadata()` method (0.29). Same fields read.
- `CHANGELOG.md`: one bullet added under the unreleased 0.1.0
  noting maxminddb 0.34 and the RUSTSEC-2025-0132 fix line. No
  README/DOCUMENTATION change: neither named a maxminddb version
  (verified by grep), and no public geoip API or behavior changed.

Stricter upstream validation comes with the upgrade and is kept, not
worked around: opening a database now rejects unsupported format/IP
versions and zero-node trees, metadata keys and duplicate description
languages are checked, and record decoding has expansion limits
(65,536 values / 2 MiB per operation, at most 32 subdivisions). A
malformed or hostile `.mmdb` therefore fails earlier and harder than
under 0.24; a valid MaxMind database is unaffected.

## Proof (2026-12-17)

Environment for every cargo command:
`export PATH="$HOME/.cargo/bin:$HOME/.laravel/bin:$PATH"`,
`export TMPDIR=/home/hatch/workspace/.tmpdir`, `-j 2`,
`CARGO_PROFILE_DEV_DEBUG=0` for builds.

- `cargo test -p rupirate-geoip`: **14 passed, 0 failed, 2 ignored**
  (8 package tests including `maxmind_driver_reads_synthetic_database`
  against the byte-built synthetic MMDB, 6 redteam tests including
  both updater tests; ignored: 1 live-provider test, 1 doc-test).
- `cargo clippy -p rupirate-geoip --all-targets -- -D warnings`:
  clean, exit 0.
- `cargo fmt -p rupirate-geoip -- --check`: clean, exit 0.
- Feature-combination checks (`--no-default-features`, and
  maxmind-only) were attempted but not completed: they sat behind
  sibling pre-ship tracks' build/package locks for over twelve
  minutes and were stopped. The changed code is entirely inside the
  default-on `maxmind` feature, which the test and clippy runs
  above compile; re-run the two combinations in Stage 0.
- `cargo tree -i maxminddb`: `maxminddb v0.34.0` with the single
  parent `rupirate-geoip v0.1.0`. No other workspace crate pulls it.
- `cargo deny check advisories` (full workspace): exit 0,
  `advisories ok`. The RUSTSEC-2025-0132 error is gone; the two
  chrono/chrono-tz ignores from item 6 are untouched and still the
  only ignores. Full `cargo deny check` (bans/licenses/sources) was
  not re-run in this pass; item 6 already had those three green and
  this change adds no new crate names to the tree.
- `cargo audit` (full workspace, 794 crate dependencies scanned):
  exit 0, **0 vulnerabilities**, 15 allowed warnings (the same
  unmaintained/unsound warnings as item 6, chrono and chrono-tz
  among them; no maxminddb entry). Caveat, same as item 6: the
  yanked-check part failed with 724 registry timeouts (direct
  crates.io egress from this VM is unreliable), so audit's verdict
  covers the advisory database, and yanked state rests on deny.

## The 4 yanked warnings and geoip

`cargo deny check advisories` still reports the same 4 yanked
warnings as item 6: `owned_ttf_parser`, `serde`, `serde_core`,
`serde_derive`. They are warnings, not errors; advisories pass.

- `owned_ttf_parser` 0.25.1: **not in geoip's dependency tree**
  (it enters through other workspace crates).
- `serde` / `serde_core` / `serde_derive` 1.0.229: **in geoip's
  tree** — geoip directly depends on `serde` with `derive`, which
  pulls `serde_derive`, and `serde_core` underlies both. But this
  is not geoip-specific: 1.0.229 is the single workspace-locked
  serde line used across the tree. A consumer resolving
  `rupirate-geoip` fresh from crates.io will not select a yanked
  serde; only this workspace's `Cargo.lock` pins it. Clearing it is
  a workspace lockfile update (`cargo update -p serde` and friends)
  owned by whoever holds the lock for the ship, deliberately not
  done here: this pass was scoped to geoip, and other pre-ship
  tracks are running against the same lock.

## Remaining blockers

- For geoip itself: none from this advisory. The N2 gate condition
  (maxminddb past RUSTSEC-2025-0132, deny/audit re-run clean of it)
  is met.
- Not proven here, unchanged from before: no live MaxMind database
  was read (that needs a license key; the synthetic-MMDB tests prove
  format handling against the real maxminddb parser, and the ignored
  live test covers production data). The crate has never run in a
  real app, and this audit was Panda's own, not independent.
- Workspace-level, outside this scope: the 4 yanked warnings above,
  and the item-6 chrono/chrono-tz ignores with their 2027-03-17
  review date.

## Changed files (uncommitted)

- `rupirate-geoip/Cargo.toml` (maxminddb 0.24 to 0.34)
- `rupirate-geoip/src/drivers/maxmind.rs` (lookup/decode, field
  mapping, `english_name`, `metadata()`)
- `rupirate-geoip/src/updater.rs` (`metadata()`)
- `rupirate-geoip/CHANGELOG.md` (one bullet under 0.1.0)
- `Cargo.lock` (maxminddb 0.24.0 to 0.34.0, ipnetwork 0.20.0 to
  0.21.1, maxminddb dependency edges; nothing else)
- `PRE-SHIP-GEOIP-MAXMINDDB.md` (this report)
