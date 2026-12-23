# Changelog

## 0.2.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.

## 0.1.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.1.0

- First release. `PhoneNumber` parsing, metadata validation, and E.164, international, national, and RFC 3966 formatting on the Rust port of libphonenumber, with country and line-type detection from the digits.
- `PhoneRule` validation rule with country and type constraints and a lenient mode, reading `PHONE_DEFAULT_COUNTRY` for national numbers.
- `PhoneCast` storage helpers and serde as the E.164 string, plus conversion to the framework's SMS recipient type.
