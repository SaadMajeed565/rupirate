# rupirate-phone

[![crates.io](https://img.shields.io/crates/v/rupirate-phone.svg)](https://crates.io/crates/rupirate-phone)
[![downloads](https://img.shields.io/crates/d/rupirate-phone.svg)](https://crates.io/crates/rupirate-phone)
[![license](https://img.shields.io/crates/l/rupirate-phone.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-phone/LICENSE)
[![docs.rs](https://docs.rs/rupirate-phone/badge.svg)](https://docs.rs/rupirate-phone)

Phone parses, validates, and formats phone numbers for your Laravel Rust application, against the libphonenumber metadata. The framework's SMS recipient type only checks that a number looks sendable. This package is the layer above it: parse a number in whatever form a user typed it, validate it, detect its country and line type from its digits, and write it back as E.164, national, international, or an RFC 3966 `tel:` URI. Store the E.164 form and every lookup, uniqueness check, and SMS send agrees on what the number is.

## Features

- Parse international (`+92 300 1234567`, `0092...`) and national (`0300 1234567` with its country) numbers, extensions included.
- Validate against the real metadata: known calling code, right length, assigned prefix, with a lenient possible-only check when you want it.
- Format as E.164 for storage, international and national for display, and RFC 3966 for `tel:` links.
- Detect the country and line type (mobile, fixed line, toll free, and the rest) from the digits, never from a caller's claim.
- A `PhoneRule` validation rule with country and type constraints, such as Pakistani mobiles only.
- A storage cast: `PhoneNumber` serializes as its E.164 string and deserializes by parsing and validating.
- Conversion to the framework's SMS recipient type for sending.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["phone"] }
```

```bash
cargo add rupirate --features phone
```

Or install the crate directly:

```toml
[dependencies]
rupirate-phone = "0.1.1"
```

Examples use the facade paths (`rupirate::phone::`). If you installed the crate directly, use `rupirate_phone::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::phone::PhoneServiceProvider);
});
```

The provider registers the configuration so `PhoneRule` can read `PHONE_DEFAULT_COUNTRY` for national numbers. Parsing and formatting work without it. There are no migrations.

## Quick Start

Parse what the user typed and store the E.164 form:

```rust
use rupirate::phone::{Country, PhoneError, PhoneFormat, PhoneNumber};

fn main() -> Result<(), PhoneError> {
    let pakistan = Country::from_code("PK").unwrap();
    let number = PhoneNumber::parse_valid("0300 1234567", Some(pakistan))?;

    assert_eq!(number.to_e164(), "+923001234567");
    assert_eq!(number.format(PhoneFormat::National), "0300 1234567");
    assert!(number.is_mobile());
    println!("store {}", number.to_e164());
    Ok(())
}
```

The same number written internationally needs no country, and produces the same E.164 string. That is what makes equality, uniqueness, and lookup by number work.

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

A national number on that form is read as Pakistani, because the first named country is also the country national numbers are read in. A number from another country, or a Pakistani fixed line, is rejected.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PHONE_DEFAULT_COUNTRY` | `` (empty) | Two-letter ISO code, such as `PK`, that national numbers are read in when a rule names no country. Empty rejects national numbers. |

An unknown code fails the boot with a clear message, so a typo does not quietly reject every national number.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-phone/DOCUMENTATION.md) for the full guide: parsing, formatting, countries, number types, the validation rule, storage, SMS, configuration, and the API reference.

## Limitations

- Validity is metadata validity. A valid number can still be unassigned or disconnected. Only the carrier knows.
- Some countries cannot distinguish mobile from fixed line by the digits. Those numbers report `FixedLineOrMobile`, and a mobile-only rule rejects them rather than guessing.
- The metadata comes from the `phonenumber` crate. New area codes arrive when that crate updates its metadata, so a brand-new prefix can read as invalid until then.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-phone/LICENSE).
