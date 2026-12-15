# Changelog

## 0.3.1

- Docs links fixed: the README and DOCUMENTATION.md now link to the real GitHub files with absolute URLs instead of relative links, which 404 on crates.io. Module version table and version lists updated to the current patch versions (sanctum, cashier and permission 0.4.1, tenancy 0.5.1, passport and medialibrary 0.3.1, eighteen packages 0.2.1, the rest 0.1.5, spreadsheet-ods 0.1.6).

## 0.3.0

- Facade for the laravel-rust 0.3 line. All 38 modules re-pinned: sanctum, cashier and permission to 0.4, tenancy to 0.5, passport and medialibrary to 0.3, eighteen packages to 0.2, and the rest to 0.1.4 (spreadsheet-ods 0.1.5); socialite unchanged at 0.2.2.

## 0.2.1

- Added `socialite` as the 38th module: the facade now re-exports `rupirate-socialite` 0.2.2 as `rupirate::socialite` behind the `socialite` feature. Socialite is not a workspace member, so this feature resolves from crates.io rather than from a local path.

## 0.2.0

- The crate is now the facade for the whole ecosystem: it re-exports all 37 rupirate packages as modules (`rupirate::sanctum`, `rupirate::passport`, and so on), each behind its own feature. Nothing is enabled by default and there is no `all` feature.

## 0.1.0

- Initial info crate reserving the `rupirate` name on crates.io. It contains no code; it describes the rupirate ecosystem and points at the real packages.
