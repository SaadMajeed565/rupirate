# rupirate-localization - Completion Report

**Date:** 2026-12-15 · **Version:** 0.1.0 (not published, not pushed, no commits, per instructions)
**Necessity:** PASS #16 in `NEW-PACKAGES-LIST.md`. Re-verified against the
installed laravel-rust 0.3.0 source before building: grep for `locale`,
`accept-language`, and `i18n` over the main, core, and http crates finds no
localization system. The only hits are head primitives (`og_locale`,
`alternate` hreflang links in `laravel-rust-http-0.3.0/src/head/mod.rs`), a
testing doc example, and a validation example. This package composes with
the head primitives (its `Alternate` values feed `Head::alternate`) rather
than duplicating them. Upstream: mcamara/laravel-localization plus PHP
Laravel's `lang/` files. Community `laravel-localization` and
`laravel-rust-i18n` exist; ranking cost noted in the list.

Boundary with rupirate-translatable (built in parallel, read before
building): translatable is per-locale model attributes stored as JSON with
its own `Locale`/`FallbackChain` for JSON keys. This package is
application-message catalogs, locale negotiation, and URL handling. It does
not read or write model fields. The two compose through the negotiated
current locale, and both docs say so. The duplicated concept is only the
validated tag type, which each package needs standalone; neither depends
on the other.

## Framework integration (verified against installed 0.3.0 source)

- Configuration is a `Section` (`LocalizationConfig`, `LOCALIZATION_*` env
  vars); the provider builds the `Localization` service at register time
  and panics with a clear message on a bad list, the csp shape.
- The middleware uses the framework `#[middleware]` attribute, `Inject`,
  request extensions, `request.cookie`, `request.header`, and
  `response.with_header`, the same surface rupirate-csp uses.
- No database, no extra features: `laravel-rust` with default features
  off, plus `serde` derive for `Locale`/`Alternate` serialization.

## Concept classes / API shape

One concept per type, no god-class:

- `Locale` - validated, normalized tag (language[-script][-region]),
  `language()`, `region()`, `parent()`, `is_rtl()`/`direction()`.
- `Catalog` + `Message` (Text / Plural forms) - one locale's strings.
- `Translator` - translate, try_translate, has, trans_choice; fallback
  chain locale, parents, fallback, fallback parents.
- `Plurals` + `PluralCategory` - CLDR category rules by language family.
- `LocaleNegotiator` - from_path, from_cookie, from_accept_language,
  negotiate, match_supported; `Negotiated` + `LocaleSource`.
- `LocalizedRoutes` - localize_path, switch_locale, strip_locale,
  alternates, hide_default_locale; `Alternate` for hreflang.
- `Localization` - assembles negotiator, routes, and translator over one
  allowlist so they cannot drift; `from_config` for the provider.
- `detect_locale` / `detect_locale_with` middleware + `CurrentLocale`
  request extension.
- `LocalizationError` - typed refusals (invalid/unsupported locale,
  invalid path/base URL/message, configuration).

Design defaults (mine, overridable): supported `en`, default `en`,
fallback defaults to the default locale, default locale prefixed unless
hide-default is set, cookie name `locale` with one-year life set only when
the URL named the locale, missing translation key returns the key (PHP
Laravel behavior).

## Hostile pass

Covered with tests in `tests/redteam.rs` (plus `tests/package.rs`):

- Locale segment validation: malformed tags refused (slashes, dots,
  whitespace, control characters, over-long, bad subtag shapes); path
  segment must match a supported tag exactly, never by language;
  unsupported locales cannot mint URLs, including language relatives
  (`fr-CA` when only `fr` is served).
- Open redirect / traversal: absolute and protocol-relative URLs,
  backslashes, control characters, spaces, plain and percent-encoded
  `..` segments, and encoded slash/backslash in a segment are all refused
  by `localize_path`; query/fragment suffixes get the same
  control-character refusal (header injection). Base URLs for alternates
  must be http/https origins with no credentials, query, or fragment.
- Accept-Language bounds: over 2048 bytes ignored whole, at most 32
  ranges read, malformed entries skipped, `q=0` refusals honored
  including against the wildcard, NaN quality cannot poison the sort.
- Cookie/header spoofing: cookie values only select an allowlisted tag;
  traversal or unsupported values are ignored and negotiation falls
  through. The middleware replaces any existing `CurrentLocale`
  extension and writes only the allowlisted tag into the cookie, with
  `Secure` on HTTPS requests.
- URL generation correctness: segment replacement never stacks, root
  path, query/fragment preservation, hide-default switching both ways,
  encoded non-traversal characters preserved.
- Fallback chain: parent before fallback, answering locale decides plural
  rules, missing key visible, `try_translate` detects misses.
- Hreflang/alternate correctness: one entry per supported locale in
  configured order (duplicates collapsed) plus `x-default` at the default
  locale's URL; base path prefix and port preserved.
- Placeholder injection: substitution is single-pass, so a value
  containing `:count` inserts literally; missing replacements stay
  visible; replacement count capped.
- Catalog bounds: key/message/entry caps, control characters refused.
- Cache correctness: response `Vary` merges with a handler-set value
  instead of replacing it.

Findings fixed during the pass: query/fragment suffix not validated
(newline could ride into a redirect target), plural category setters
silently dropping forms on a plain `Message::text`, middleware replacing
a handler's `Vary`, locale cookie missing `Secure` on HTTPS.

## Verification

- `cargo test --offline -j 1 -p rupirate-localization`: **16 passed,
  0 failed** (7 in `tests/package.rs` including a real test-application
  middleware test, 9 in `tests/redteam.rs`, 3 doctests ignored), exit 0.
- `cargo clippy --offline --all-targets` for both crates: **zero warnings** (two localization warnings found in the first run were fixed and clippy rerun clean; localization tests rerun after the fix, still 16 passed).
- `cargo fmt --check` clean for both crates.
- `cargo publish --dry-run` needs crates.io network access, which is connector-only in this environment, so it was not run. Instead `cargo package --offline --allow-dirty --list` verified the publish include list is complete for both crates (sources, migration and build.rs for comments, README, DOCUMENTATION, CHANGELOG, LICENSE).

Run in the shared workspace (`~/workspace/rupirate`), one crate at a time
with `-j 1`, under heavy parallel-builder contention: long file-lock
waits, and one disk-quota linker failure in the shared target directory
that cleared after deleting this assignment's own regenerable build
artifacts. The middleware
test boots a real test application with the provider and routes; the rest
are pure-function tests. No database is involved.

## Facade wiring spec (not applied; facade untouched)

In `rupirate/Cargo.toml`:

```toml
# [dependencies]
rupirate-localization = { version = "0.1", path = "../rupirate-localization", optional = true }
# [features]
localization = ["dep:rupirate-localization"]
```

In `rupirate/src/lib.rs`:

```rust
#[cfg(feature = "localization")]
pub use rupirate_localization as localization;
```

Publish `rupirate-localization` 0.1.0 before or with the facade release
that enables the feature, since the facade dependency resolves from
crates.io when publishing.

## Caveats

- Own audit, not independent. Never run in a real app.
- Catalogs are built in code; no `lang/` directory loader. Loading files
  is the application's choice, and a loader can be added without breaking
  the API.
- Locale tags cover language, script, and region only; variants and
  extensions are refused. Plural rules cover the listed CLDR families;
  unlisted languages use one/other.
- Date, number, and currency formatting are out of scope. The middleware
  does not redirect unprefixed URLs; that policy belongs to the app.
- Design defaults above are mine, not the user's, and are overridable.
