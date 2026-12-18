# rupirate-phone

libphonenumber-grade phone number parsing, validation, and formatting for Laravel Rust.

Laravel Rust's `laravel::sms::PhoneNumber` only checks that an SMS recipient looks sendable. This package is the layer above it: parse a number in whatever form a user typed it, validate it against the libphonenumber metadata, detect its country and line type from its digits, and write it back as E.164, national, international, or an RFC 3966 `tel:` URI. It is a port of `propaganistas/laravel-phone` for Laravel PHP, rebuilt natively in Rust on the Rust port of Google's libphonenumber. It is not affiliated with Propaganistas, Google, or Laravel.

## Features

- Parse international (`+92 300 1234567`, `0092...`) and national (`0300 1234567` with its country) numbers, extensions included.
- Validate against the real metadata: known calling code, right length, assigned prefix, with a lenient possible-only check when you want it.
- Format as E.164 for storage, international and national for display, and RFC 3966 for `tel:` links.
- Detect the country and line type (mobile, fixed line, toll free, and the rest) from the digits, never from a caller's claim.
- A `PhoneRule` validation rule with country and type constraints, such as Pakistani mobiles only.
- A storage cast: `PhoneNumber` serializes as its E.164 string and deserializes by parsing and validating, and converts to the framework's SMS recipient type.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["phone"] }
```

```bash
# Or with cargo:
cargo add rupirate --features phone
```

Examples use the facade paths (`rupirate::phone::`). If you installed the crate directly, use `rupirate_phone::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-phone = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-phone = { path = "../rupirate-phone" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::phone::PhoneServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Parse what the user typed, store the E.164 form:

```rust
use rupirate::phone::{Country, PhoneFormat, PhoneNumber};

let pakistan = Country::from_code("PK").unwrap();
let number = PhoneNumber::parse_valid("0300 1234567", Some(pakistan))?;

assert_eq!(number.to_e164(), "+923001234567");
assert_eq!(number.format(PhoneFormat::National), "0300 1234567");
assert!(number.is_mobile());
```

Require a Pakistani mobile on a signup form:

```rust
use laravel::validation::Validate;
use rupirate::phone::{Country, PhoneRule};

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Signup {
    #[validate(required, PhoneRule::new().country(Country::from_code("PK").unwrap()).mobile())]
    phone: String,
}
```

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `PHONE_DEFAULT_COUNTRY` | _(empty)_ | Two-letter ISO code national numbers are read in when a rule names no country; empty rejects national numbers |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-phone/DOCUMENTATION.md) for the full guide: parsing, formatting, country and type detection, the validation rule, and storage.

## Limitations

- Validity is metadata validity. A valid number can still be unassigned or disconnected; only the carrier knows.
- Some countries cannot distinguish mobile from fixed line by the digits (the United States is the usual example). Those numbers report `FixedLineOrMobile`, and a mobile-only rule rejects them rather than guessing.
- The metadata comes from the `phonenumber` crate, the Rust port of libphonenumber. New area codes arrive when that crate updates its metadata.

## License

MIT
