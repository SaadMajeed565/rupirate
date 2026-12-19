# Changelog

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

All notable changes to `rupirate-sluggable` will be documented in this file.

## 0.1.0 — 2026-12-15

- First release. Port of `spatie/laravel-sluggable` for Laravel Rust: slugs generated in model `Hooks` from source columns or a callback, uniqueness with numeric suffixes (optionally scoped per tenant/category/locale), reserved route words, regenerate-on-update and prevent-overwrite options, transliteration, maximum length including the suffix, `find_by_slug`, and a `Slugs` service. Updates keep the slug stable by default.
