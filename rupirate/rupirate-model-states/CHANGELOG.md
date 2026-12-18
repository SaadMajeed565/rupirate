# Changelog

All notable changes to `rupirate-model-states` will be documented in this file.

## 0.1.0 - 2026-12-15

- First release. Port of `spatie/laravel-model-states` for Laravel Rust: typed state enums with an allowlist, an allowed-transition map, strict initial states on create, direct-assignment checks in model hooks, compare-and-swap transitions inside a transaction, guards, before/after hooks that roll back with the transition, committed hooks for external side effects, forced transitions, repair of unknown stored values, and state query scopes.
