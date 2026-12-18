# Changelog

## 0.1.0

- First release. `PhoneNumber` parsing, metadata validation, and E.164, international, national, and RFC 3966 formatting on the Rust port of libphonenumber, with country and line-type detection from the digits.
- `PhoneRule` validation rule with country and type constraints and a lenient mode, reading `PHONE_DEFAULT_COUNTRY` for national numbers.
- `PhoneCast` storage helpers and serde as the E.164 string, plus conversion to the framework's SMS recipient type.
