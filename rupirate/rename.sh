#!/usr/bin/env bash
# rename.sh — rename the rupirate workspace brand prefix to a new prefix.
#
# Usage:
#   ./rename.sh <new-prefix> [--dry-run]   # --dry-run is the DEFAULT: prints what would change, changes nothing
#   ./rename.sh <new-prefix> --run         # actually perform the rename
#
# Scope (what gets renamed):
#   - package directories:  rupirate-<suffix>/  ->  <new>-<suffix>/   (all 55 crates)
#   - Cargo.toml package names:  rupirate-<suffix>  ->  <new>-<suffix>
#   - lib names:  rupirate_<suffix>  ->  <new>_<suffix>  (hyphens become underscores)
#   - use paths / doc references:  rupirate_<suffix>::...  ->  <new>_<suffix>::...
#   - docs: README.md / CHANGELOG.md, workspace README.md, BUILD-LOG.md, scripts/
#   - workspace members list in the root Cargo.toml
#   - bare word "rupirate" (workspace name in prose / [rupirate](...) links) -> <new>
#     (also capitalised variants Rupirate / RUPIRATE where they occur in in-scope files)
#
# Deliberately NOT touched (history / logs / generated files):
#   - EVALUATION-REPORT.md (historical report — it documents the rupirate name as it was)
#   - QA-LOG.md and qa-phase6-notes.md (append-only QA logs)
#   - Cargo.lock (regenerate with `cargo build` / `cargo update` after the rename)
#   - .git/, target/, .tmpdir/, this script itself
#   - Cargo.toml `keywords` / `description` text that merely *mentions* other
#     projects (e.g. "spatie/laravel-settings for Rust") is descriptive and is left alone,
#     except where it contains the literal string "rupirate".
#
# Safety:
#   - Refuses prefixes starting with "laravel" (Laravel trademark policy:
#     https://laravel.com/legal/trademark — any verbal mark starting with the
#     letters "Laravel" needs permission) and prefixes containing "spatie".
#   - Refuses to run for real inside the original workspace
#     (~/workspace/rupirate) unless RENAME_CONFIRM_REAL=1 is set in the
#     environment. Verify a rename in a scratch copy first.
#   - Dry-run is the default. Nothing is changed unless --run is passed.
#
# After a real rename, run:
#   cargo build          # regenerates Cargo.lock with the new names
#   cargo test           # TMPDIR must be on disk: TMPDIR=$PWD/.tmpdir cargo test
#
# Phase 6 QA note (2026-12-02): verified dry-run-only on the real workspace;
# real rename verified only in ~/workspace/rupirate-rename-scratch/.

set -u
OLD="rupirate"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
NEW="${1:-}"
MODE="dry-run"

for arg in "$@"; do
    case "$arg" in
        --dry-run) MODE="dry-run" ;;
        --run)     MODE="run" ;;
        --help|-h)
            sed -n '2,40p' "${BASH_SOURCE[0]}"
            exit 0 ;;
        "$NEW") ;;
        *) echo "error: unknown argument: $arg" >&2; exit 2 ;;
    esac
done

if [ -z "$NEW" ]; then
    echo "usage: $0 <new-prefix> [--dry-run|--run]   (--dry-run is the default)" >&2
    exit 2
fi
if ! printf '%s' "$NEW" | grep -Eq '^[a-z][a-z0-9]*(-[a-z0-9]+)*$'; then
    echo "error: prefix '$NEW' must be lowercase alphanumeric with single hyphens, e.g. laroxide" >&2
    exit 2
fi
if [ "$NEW" = "$OLD" ]; then
    echo "error: new prefix is the same as the old one ($OLD)" >&2
    exit 2
fi
case "$NEW" in
    laravel*) echo "error: prefix '$NEW' starts with 'laravel' — the Laravel trademark policy (https://laravel.com/legal/trademark) requires permission for any verbal mark starting with the letters 'Laravel'. Pick a different brand." >&2; exit 2 ;;
    *spatie*) echo "error: prefix '$NEW' contains 'spatie' — do not use Spatie's brand in our crate names." >&2; exit 2 ;;
esac

NEW_UNDERSCORE="$(printf '%s' "$NEW" | tr '-' '_')"
NEW_CAP="$(printf '%s' "$NEW" | sed -E 's/(^|-)([a-z])/\U\2/g')"   # laroxide -> Laroxide; rust-sail -> RustSail
NEW_UPPER="$(printf '%s' "$NEW" | tr '[:lower:]' '[:upper:]')"

REAL_WS="/home/hatch/workspace/rupirate"
if [ "$MODE" = "run" ] && [ "$ROOT" = "$REAL_WS" ] && [ "${RENAME_CONFIRM_REAL:-}" != "1" ]; then
    echo "error: refusing to rename the REAL workspace ($REAL_WS) for real." >&2
    echo "Verify in a scratch copy first (cp -r $REAL_WS ~/workspace/rupirate-rename-scratch, excluding target/)." >&2
    echo "If you really mean it, re-run with RENAME_CONFIRM_REAL=1 ./rename.sh $NEW --run" >&2
    exit 3
fi

# --- collect in-scope files containing the old brand (excluding history/logs/generated) ---
mapfile -t FILES < <(
    grep -rl --exclude-dir=.git --exclude-dir=target --exclude-dir=.tmpdir \
        --exclude=Cargo.lock --exclude=EVALUATION-REPORT.md --exclude=QA-LOG.md \
        --exclude=qa-phase6-notes.md --exclude=rename.sh \
        -e "$OLD" -e "Rupirate" -e "RUPIRATE" "$ROOT" 2>/dev/null | sort
)
mapfile -t DIRS < <(
    find "$ROOT" -mindepth 1 -maxdepth 1 -type d -name "${OLD}-*" | sort
)

TOTAL_OCC="$(grep -rho --exclude-dir=.git --exclude-dir=target --exclude-dir=.tmpdir \
    --exclude=Cargo.lock --exclude=EVALUATION-REPORT.md --exclude=QA-LOG.md \
    --exclude=qa-phase6-notes.md --exclude=rename.sh \
    -e "$OLD" "$ROOT" 2>/dev/null | wc -l)"

echo "rename: ${OLD} -> ${NEW}  (root: ${ROOT})  mode: ${MODE}"
echo "directories to rename: ${#DIRS[@]}"
for d in "${DIRS[@]}"; do
    echo "  dir:  $(basename "$d")/  ->  ${NEW}-$(basename "$d" | sed "s/^${OLD}-//")/"
done
echo "files with occurrences: ${#FILES[@]}  (total '${OLD}' occurrences: ${TOTAL_OCC})"
for f in "${FILES[@]}"; do
    n="$(grep -c -e "$OLD" -e "Rupirate" -e "RUPIRATE" "$f" 2>/dev/null || true)"
    echo "  file: ${f#$ROOT/}  (${n} matching lines)"
done

if [ "$MODE" = "dry-run" ]; then
    echo "DRY RUN — nothing changed. Re-run with --run to apply (in a scratch copy first)."
    exit 0
fi

# --- real run ---
echo "Applying rename..."
for d in "${DIRS[@]}"; do
    base="$(basename "$d")"
    suffix="${base#$OLD-}"
    mv "$d" "$ROOT/${NEW}-${suffix}"
done
for f in "${FILES[@]}"; do
    # Path may have changed if the file lives under a renamed dir. Only the
    # FIRST path component (the package dir) can have changed — never do a
    # global replace on the full path, the workspace root itself may contain
    # the old brand (e.g. .../rupirate-rename-scratch/).
    rel="${f#$ROOT/}"
    newrel="$(printf '%s' "$rel" | sed "s|^${OLD}-|${NEW}-|")"
    newpath="$ROOT/$newrel"
    [ -f "$newpath" ] || { echo "warning: expected file missing after dir rename: $newpath" >&2; continue; }
    sed -i \
        -e "s/${OLD}-/${NEW}-/g" \
        -e "s/${OLD}_/${NEW_UNDERSCORE}_/g" \
        -e "s/\b${OLD}\b/${NEW}/g" \
        -e "s/Rupirate/${NEW_CAP}/g" \
        -e "s/RUPIRATE/${NEW_UPPER}/g" \
        "$newpath"
done
REMAINING="$(grep -rl --exclude-dir=.git --exclude-dir=target --exclude-dir=.tmpdir \
    --exclude=Cargo.lock --exclude=EVALUATION-REPORT.md --exclude=QA-LOG.md \
    --exclude=qa-phase6-notes.md --exclude=rename.sh \
    -e "$OLD" "$ROOT" 2>/dev/null | wc -l)"
echo "Done. Files still mentioning '${OLD}' in scope: ${REMAINING} (expect 0)."
echo "Next: cargo build   (regenerates Cargo.lock)  and  TMPDIR=\$PWD/.tmpdir cargo test"
