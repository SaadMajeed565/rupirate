# Changelog

## 0.4.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.
- Traditional Chinese fallback aligns with Laravel Rust 0.6/0.7: `zh-TW`, `zh-HK`, and `zh-MO` fall back to `zh-Hant`, and `zh-Hant` no longer falls back to bare `zh` (Simplified Chinese). Add `zh-Hant` translations for Traditional Chinese readers; `zh-Hans` still falls back to `zh`.

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-localization` will be documented in this file.

## 0.2.0 - 2026-12-18

- Unified localization: `rupirate-translatable` folds into this crate as the opt-in `translatable` feature (per-locale model attributes stored as JSON: `Translatable` trait, `Translations` accessor, `TranslatedQuery` scopes, write caps, stored-data validation). One package for the app in more than one language, and one vocabulary: one `Locale` (negotiation, catalogs, URLs, and model attributes all key by it), one `FallbackChain` (catalog lookup now resolves through it), one error (`LocalizationError`), one config (`LocalizationConfig`), one provider (`LocalizationServiceProvider`, which also registers `TranslationDefaults` with the feature). A plain install is unchanged — catalogs, negotiation, routes, middleware, no database; the feature pulls in the framework database layer and is never a default.
- Breaking: `Locale` now accepts BCP 47 variant subtags in order (`de-DE-1996`) and gains `ancestors()` and `Deserialize`; extensions and private use stay refused. `LocalizationError` gained the translatable variants (`UnknownAttribute`, `ValueTooLarge`, `TooManyLocales`, `DuplicateLocale`, `RowMissing`, `InvalidStoredData`, `Database`) and no longer implements `PartialEq`/`Eq`. `LocalizationConfig` gained `translatable_fallback_locale`, `translatable_max_value_bytes`, and `translatable_max_locales` fields.
- From translatable: depend on `rupirate-localization = { version = "0.2", features = ["translatable"] }` and import from `rupirate_localization::`; `TranslatableError`/`TranslatableResult` become `LocalizationError`/`LocalizationResult`, `InvalidOptions` becomes `InvalidConfiguration`, `InvalidLocale { locale }` becomes `{ value }`, `TranslatableServiceProvider`/`TranslatableConfig` are gone (see above), and `TRANSLATABLE_*` env vars become `LOCALIZATION_TRANSLATABLE_*`. Model columns and the stored JSON shape are unchanged; stored keys that are real tags, variants included, keep working. Nonsense keys the old permissive parser accepted (`en-foo`, `en-US-Latn`) now fail validation as `InvalidStoredData` — rename them before upgrading. Full migration table in README/DOCUMENTATION.

## 0.1.0 - 2026-12-15

- First release. Localization for Laravel Rust in the shape of `mcamara/laravel-localization` and PHP Laravel's `lang/` files: validated locale tags, message catalogs with `:name` placeholders, CLDR plural categories, and a parent-then-fallback lookup chain; locale negotiation from URL segment, cookie, and `Accept-Language` against a supported allowlist; localized URL generation with locale switching, hide-default mode, and `hreflang` alternates including `x-default`; and a `detect_locale` middleware that stores the current locale as a request extension and reports it with `Content-Language`. Model-attribute translation stays in `rupirate-translatable`; the two compose through the negotiated locale.
