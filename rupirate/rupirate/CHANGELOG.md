# Changelog

## 0.2.0

- The crate is now the facade for the whole ecosystem: it re-exports all 37 rupirate packages as modules (`rupirate::sanctum`, `rupirate::passport`, and so on), each behind its own feature. Nothing is enabled by default and there is no `all` feature.

## 0.1.0

- Initial info crate reserving the `rupirate` name on crates.io. It contains no code; it describes the rupirate ecosystem and points at the real packages.
