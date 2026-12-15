# Changelog

## 0.2.1 — 2026-12-09

- Docs only: DOCUMENTATION.md and LICENSE links in README.md and DOCUMENTATION.md are now absolute GitHub URLs so they work from crates.io.

## 0.2.0 — 2026-12-09

- Move to laravel-rust 0.3: sqlx removed, unified database API (framework pin only).

## 0.1.3 — 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::og_image::`) and the docs recommend the facade. No code changes.

## 0.1.2 — 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade-first install (facade recommended, direct install kept as the alternative) with the import-path note. The direct install snippets now say 0.1.2. No code changes.

## 0.1.1 — 2026-12-08

- Docs only: README now shows the facade install instructions (`cargo add rupirate --features og-image`). No code changes.

## 0.1.0 — 2026-12-08

- Initial release.
- `OgImage` builder: title, subtitle (`description` alias), background color or image, sizes, font, alignment, padding.
- PNG, JPEG, and lossless WebP rendering plus SVG rendering (no font needed).
- Content-hash caching: `cache_key`, `cache_file_name`, `generate_cached` (image plus a `<hash>.json` spec for regeneration).
- `GET /og-image/{file}` route serving cached images with immutable caching, regenerating a missing image from its spec; strict filename validation, 64 MiB serve cap.
- Meta-tag helpers: `meta_tags`, `image_url`, `meta_tags_for` (`og:image`, `twitter:image`, `twitter:card`).
- `OgImageConfig` section with `OG_IMAGE_*` env defaults, including format, quality, cache path, and the serve-route toggle.
- `og-image:generate` console command (`--subtitle`, `--output`, `--background`, `--background-image`, `--svg`, `--format`, `--quality`, `--width`, `--height`, `--align`, `--cached`) and `og-image:clear` (removes only the package's own cache files).
- Hardening: explicit font paths fail loudly instead of silently falling back to a system font; font sizes clamped to 8-512px; background images are crop-first so extreme aspect ratios cannot blow up the resize; `..` and NUL paths rejected for font and background paths.
