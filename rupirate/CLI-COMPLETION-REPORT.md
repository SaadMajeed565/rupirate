# CLI completion report — facade wiring + `cargo rupirate` dependency manager

Phase C, 2026-12-15. Build only: nothing published, nothing pushed, no
commits. Facade prepared at 0.4.0 (was 0.3.1 live).

## What shipped in tree

### Part 1 — facade wiring + DX pass (`rupirate/`)

- **68 packages wired**, each: optional dep (version + sibling path,
  socialite crates.io-only), one feature, one cfg-gated module
  re-export. The 38 existing plus 30 new: captcha, codes, comments,
  csp, ffmpeg, fortify, geoip, health, horizon, impersonate,
  localization, mailbox, markdown, model-states, money, nestedset,
  newsletter, passkeys, phone, pulse, push-notifications,
  query-builder, sluggable, smtp, socialite-providers, sortable, tags,
  translatable, webhook-client, webhook-server.
- **1 pending: `mcp`.** Its crate exists in the tree
  (`rupirate-mcp/` 0.1.0) but is not a workspace member, so the facade
  cannot path-depend on it without breaking workspace coherence. It is
  in the registry as `Status::Pending`: `list` shows it pending,
  `info mcp` explains, `add mcp` refuses with the reason. Integration
  flips one registry field and adds the dep/feature/module the drift
  test asks for.
- Pins verified against every package's prepared version in tree; all
  existing facade requirements already matched the sweep bumps
  (tenancy 0.6, sanctum/cashier/permission 0.5,
  medialibrary/passport 0.4, ten packages 0.3, socialite frozen
  0.2.2, rest 0.2/0.1 lines). New packages pin `0.1`.
- Naming consistency: every package feature/module is the package name
  with `-` → `_` (`query_builder`, `model_states`,
  `socialite_providers`, `push_notifications`, ...). This overrides
  two wiring specs that proposed hyphenated features
  (`model-states`, `socialite-providers`) for consistency with the
  existing 38. Legacy hyphenated forwarding features
  (`cashier-paddle`, `settings-redis`, `tenancy-redis`) keep working;
  underscore aliases added (`cashier_paddle`, ...) plus per-provider
  `socialite_providers_<provider>` forwarding (facebook, discord,
  gitlab, linkedin, spotify, twitch, bitbucket) per that package's
  wiring spec.
- `default = []` unchanged, no `all` feature. docs.rs metadata added
  (`all-features = true`) — it was claimed in the docs but absent from
  Cargo.toml.
- Docs version lists/table rewritten to prepared versions; absolute
  GitHub URLs kept in the required pattern; facade-first install
  presentation kept. Version 0.4.0 prepared in Cargo.toml, CHANGELOG,
  README, DOCUMENTATION, and registry constants. Not published.

### Part 2 — the CLI

**Naming decision: `cargo-rupirate` binary, run as `cargo rupirate`.**
Cargo's subcommand convention means one install gives the natural
`cargo rupirate add sanctum` UX inside any project, and the binary
also works directly as `cargo-rupirate ...` (the leading `rupirate`
argument Cargo passes is stripped). A plain `rupirate` binary would
read worse next to `cargo add`/`cargo install` habits and lose the
discoverability of `cargo --list`. Install:
`cargo install rupirate --features cli`. The binary target has
`required-features = ["cli"]`; library users never compile clap,
toml_edit, or ureq.

Commands (aliases `install`/`uninstall`; global `--manifest-path`,
`--offline`, `--dry-run`, `--json`; exit codes 0/1/2):

| Command | Behavior |
|---|---|
| `list [--installed]` | All 69 registry packages: module, feature, crate, version, installed state (facade/direct/both/-/pending) |
| `add <pkg>... [--direct]` | Enable facade features (creating the facade dep if absent), or standalone crates with `--direct`; warns on direct+facade duplication; idempotent |
| `remove <pkg>... [--direct]` | Disable features / remove crates; facade dep itself stays, noted when empty; removing absent package errors |
| `update` | Bump facade + direct rupirate requirements to latest compatible lines; features preserved; exotic requirements left alone and named |
| `outdated` | Installed requirements behind latest, with source named |
| `info <pkg>` | Module/feature/crate/version/status/installed/docs + both install forms |
| `search <term>` | Substring over name/module/crate/description, suggestions on no hit |
| `doctor` | Registry self-consistency, unknown features, pending enabled, duplicate installs, stale requirements, renamed facade, target deps; problems exit 1 |
| `init [pkg...]` | Add facade to project; creates a minimal Cargo.toml when none exists |

**Registry sync mechanism.** `src/registry.rs` (`PACKAGES`, 69 rows:
name/module/feature/crate/version/req/one-liner/local/status) is the
single source of truth. `tests/registry_drift.rs` parses Cargo.toml,
src/lib.rs, and DOCUMENTATION.md and fails on any drift: missing or
changed dep/feature/module, unregistered wiring, pending package wired
early, naming-rule breaks, stale docs table, facade version mismatch,
`default`/`all`/docs.rs regressions. The CLI reads only the registry,
so it cannot offer an unwired package or miss a wired one. Adding a
package is one registry row plus what the test demands.

**Manifest editing.** `toml_edit` 0.22 — the same crate Cargo itself
uses, chosen over hand-rolled text editing (unsafe) and `toml`
(reformats everything): comments, ordering, and formatting outside the
edited entry survive. Handles string/inline-table/table dep forms,
renamed deps (`package = "rupirate"`), existing feature lists,
workspace roots (`[workspace.dependencies]`), atomic write via temp
file + rename, malformed TOML refused untouched, 8 MiB size guard,
`--manifest-path` must name a real `Cargo.toml`. Target-specific deps
are reported by doctor, never edited.

**Version data.** `update`/`outdated` query
`https://crates.io/api/v1/crates/<crate>` (ureq 3, rustls, 5s
timeout, descriptive UA) and fall back to registry versions offline,
on failure, or with `--offline`/`RUPIRATE_OFFLINE`; the fallback is
always printed, never silent. `max_stable_version` extraction is a
small validated parser (digits/dots only) instead of a JSON dep;
unexpected shapes degrade to fallback, never garbage.

**Code layout** (no god module): `src/cli/mod.rs` (clap surface +
dispatch), `commands/{query,mutate,doctor}.rs`, `manifest.rs`,
`project.rs`, `crates_io.rs`, `version.rs`, `suggest.rs` (Levenshtein
"did you mean"), `error.rs`. Binary is a 20-line shim.

## Verification (shared workspace target, `-j 2`, debug=0)

- `cargo test -p rupirate --features cli`: **28 passed** (3 unit,
  20 CLI integration, 5 registry-drift), 0 failed. Covers round-trip
  comment preservation, dry-run, direct/facade conflicts, workspace
  manifests, renamed/string/table dep forms, malformed manifest
  refusal, unknown-name suggestions, pending refusal, offline
  outdated/update, fake-lookup crates.io path, doctor exit codes,
  init creation, manifest-path traversal refusal, JSON, cargo argv
  form, help/usage exit codes.
- `cargo check -p rupirate` (no features): clean.
- `cargo check` with 17 features together (cli, sanctum, socialite,
  cashier_paddle, health, pulse, query_builder, model_states,
  socialite_providers_discord, tags, translatable, webhook_server,
  money, fortify, geoip, passkeys, nestedset): clean.
- `cargo fmt -p rupirate --check`: clean.
- `cargo clippy -p rupirate --all-targets --features cli`: clean,
  zero warnings. Built binary smoke-tested directly
  (`cargo-rupirate rupirate add/doctor/outdated` in a temp project,
  including the typo-suggestion path).

## Caveats (honest)

- **Live crates.io lookup not proven on this VM.** Direct egress to
  crates.io is blocked here; the HTTP code is real and the parse +
  fallback paths are unit/integration tested with a fake lookup, but
  no live response was observed. First real run should be
  `cargo rupirate outdated` on a networked machine.
- **Facade publish dry-run cannot pass yet**: 30 wired packages are
  not on crates.io at 0.1, so packaging verification would fail on
  missing registry deps. It becomes meaningful after the new packages
  publish. Nothing was published or pushed; Cargo.lock changed as
  expected (clap/toml_edit/ureq added), uncommitted.
- Disk quota + parallel builders repeatedly interrupted builds
  (os error 122); verification above ran in the shared workspace
  target after freeing regenerable artifacts (own iso target,
  incremental caches). All-features compile (docs.rs shape) was not
  run: 68 packages at once under current quota/contention was not
  feasible; a 17-feature combo including the newest packages was.
- CLI has never run against a real user project; proofs are the temp-
  project integration suite. `init`'s created manifest is minimal by
  design. `update` only rewrites simple caret requirements.
- Design defaults are mine, overridable: binary naming, underscore
  feature names over two hyphenated specs, pending-mcp handling,
  remove-keeps-facade, exit-code contract.

## Needs from user / integration

1. Approve ship order: new packages publish first, then facade 0.4.0
   (its deps must exist on crates.io), then `cargo install rupirate
   --features cli` becomes real for users.
2. Land `rupirate-mcp` in workspace members; flip its registry status
   and wire (drift test will guide).
3. Decide whether hyphenated legacy forwarding features get deprecated
   in a later major, now that underscore aliases exist.
