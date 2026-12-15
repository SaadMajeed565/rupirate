# Changelog

## [0.1.5] - 2026-12-09

- Docs only: README.md and DOCUMENTATION.md links to DOCUMENTATION.md and LICENSE now use absolute GitHub URLs, so they work from crates.io. No code changes.

## [0.1.4] - 2026-12-09

- Docs only: the install docs now point at the rupirate facade 0.3 (laravel-rust 0.3 line); the direct-install snippet now says 0.1.4. No code changes.

## [0.1.3] - 2026-12-08

Docs only, no code changed. README.md and DOCUMENTATION.md examples now use
the facade import paths (`rupirate::robots_txt::`), with the import-path note
flipped and the facade recommendation line added. The direct install snippets
now say 0.1.3.

All notable changes to `rupirate-robots-txt` will be documented in this file.

## [0.1.2] - 2026-12-08

- Docs only, no code changed. DOCUMENTATION.md now shows the facade install instructions first (`cargo add rupirate --features robots_txt`), matching the README. The direct install snippets now say 0.1.2.

## [0.1.1] - 2026-12-08

- Docs only, no code changed. README now shows the facade install
  instructions (`cargo add rupirate --features robots_txt`). The direct
  install snippets now say 0.1.1.

## [0.1.0] - 2026-12-08

- Initial release: robots.txt parsing and generation, URL allow checks,
  crawl delays, sitemaps, robots meta tags, X-Robots-Tag headers, and a
  `Robots` page checker, matching Spatie `robots-txt` (PHP and Rust).
