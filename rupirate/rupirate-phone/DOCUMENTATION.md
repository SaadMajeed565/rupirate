# rupirate-phone

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Parsing Numbers](#parsing-numbers)
  - [International and National Forms](#international-and-national-forms)
  - [Validity and Possibility](#validity-and-possibility)
  - [Extensions](#extensions)
- [Formatting Numbers](#formatting-numbers)
- [Countries](#countries)
- [Number Types](#number-types)
- [The Validation Rule](#the-validation-rule)
  - [Country Constraints](#country-constraints)
  - [Type Constraints](#type-constraints)
  - [Lenient Mode](#lenient-mode)
- [Storing Numbers](#storing-numbers)
- [Sending SMS](#sending-sms)
- [Configuration](#configuration)
- [API Reference](#api-reference)
- [Limitations](#limitations)
- [License](#license)

## Introduction

Phone parses, validates, and formats phone numbers against the libphonenumber metadata. The framework's `laravel::sms::PhoneNumber` only checks that a recipient looks sendable. This package is the layer above it: parse a number in whatever form a user typed it, validate it against the metadata, detect its country and line type from its digits, and write it back as E.164, national, international, or an RFC 3966 `tel:` URI.

The package is split by concept. `PhoneNumber` (`src/number.rs`) parses, validates, and formats. `Country` and `Countries` (`src/country.rs`) name and detect regions. `PhoneRule` (`src/rule.rs`) is the framework validation rule. `PhoneCast` (`src/cast.rs`) is the storage side. `PhoneError` (`src/error.rs`) names every rejection.

The running example is a signup form collecting a Pakistani mobile number, stored in E.164 form.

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

The provider registers the configuration so `PhoneRule` can read `PHONE_DEFAULT_COUNTRY` for national numbers. Parsing and formatting work without it. There are no migrations. An unknown `PHONE_DEFAULT_COUNTRY` code fails the boot with a clear message, instead of quietly rejecting every national number.

## Getting Started

Parse what the user typed and store the E.164 form:

```rust
use rupirate::phone::{Country, PhoneNumber};

let pakistan = Country::from_code("PK").unwrap();
let number = PhoneNumber::parse_valid("0300 1234567", Some(pakistan))?;

assert_eq!(number.to_e164(), "+923001234567");
```

The same number written internationally needs no country:

```rust
let number = PhoneNumber::parse_valid("+92 300 1234567", None)?;
assert_eq!(number.to_e164(), "+923001234567");
```

Two inputs for the same number produce the same E.164 string however they were written, which is what makes equality, uniqueness, and lookup by number work.

## Parsing Numbers

### International and National Forms

A number with a leading `+` or `00` carries its own country. A national number such as `0300 1234567` needs the country it is dialled from, and fails without one:

```rust
use rupirate::phone::{Country, PhoneError, PhoneNumber};

let pakistan = Country::from_code("PK").unwrap();
assert!(PhoneNumber::parse_valid("0300 1234567", Some(pakistan)).is_ok());
assert_eq!(
    PhoneNumber::parse_valid("0300 1234567", None),
    Err(PhoneError::Unparseable)
);
```

Input is checked before it reaches the parser. Empty, oversized (over 64 bytes), or control-character-bearing values are rejected outright, so a formatted number can never carry a newline or other injected character into a header, a log, or a page. Error messages never echo the submitted value back.

### Validity and Possibility

Parsing and validity are separate. `parse` accepts anything shaped like a number for its country; `is_valid` then asks the metadata whether the number can actually exist:

```rust
let number = PhoneNumber::parse("+92 100 1234567", None)?;
assert!(!number.is_valid());
```

`parse_valid` does both in one step and names the failure: `PhoneError::InvalidCountryCode` when no country uses the calling code, `PhoneError::NotValid` when the length or prefix is wrong.

`is_possible` is the lenient check. It asks whether the number could exist (known calling code and region, plausible length) without checking that the prefix is assigned:

```rust
let number = PhoneNumber::parse("+92 100 1234567", None)?;
assert!(number.is_possible());
assert!(!number.is_valid());
```

### Extensions

An extension (`ext. 123`, `x123`) is kept separate from the number:

```rust
let number = PhoneNumber::parse_valid("+1 415-555-0132 ext. 123", None)?;
assert_eq!(number.extension().as_deref(), Some("123"));
assert_eq!(number.to_e164(), "+14155550132");
```

## Formatting Numbers

`format` writes a number in one of four forms. The output is built from the parsed digits, so it contains only the characters that form allows, whatever the input held:

```rust
use rupirate::phone::{PhoneFormat, PhoneNumber};

let number = PhoneNumber::parse_valid("+1 415-555-0132", None)?;
assert_eq!(number.format(PhoneFormat::E164), "+14155550132");
assert_eq!(number.format(PhoneFormat::International), "+1 415-555-0132");
assert_eq!(number.format(PhoneFormat::National), "(415) 555-0132");
assert_eq!(number.format(PhoneFormat::Rfc3966), "tel:+1-415-555-0132");
```

| Format | Use it for |
|---|---|
| `E164` | Storage, comparison, SMS providers |
| `International` | Display to a reader abroad |
| `National` | Display inside the number's own country |
| `Rfc3966` | `tel:` links |

`to_e164` is the shortcut for the storage form, and `Display` prints it too.

## Countries

`Country` is a region identified by its two-letter ISO code. It is only constructed from a code the metadata knows:

```rust
use rupirate::phone::{Countries, Country};

assert_eq!(Country::from_code("pk"), Country::from_code("PK"));
assert_eq!(Country::from_code("USA"), None);
assert!(Countries::exists("GB"));
```

`Countries::all` returns every country the metadata knows, sorted by ISO code, for building a country picker. Pair the codes with your own display names; the package does not carry translations.

A number's country is detected from its digits:

```rust
let number = PhoneNumber::parse_valid("+92 300 1234567", None)?;
assert_eq!(number.country(), Country::from_code("PK"));
assert_eq!(number.calling_code(), 92);
assert_eq!(number.national_number(), "3001234567");
```

Detection matters where countries share a calling code. A Toronto number and a San Francisco number both start with `+1`; the digits place one in Canada and the other in the United States:

```rust
let toronto = PhoneNumber::parse_valid("+1 416-555-0132", None)?;
assert_eq!(toronto.country(), Country::from_code("CA"));
```

**Note:** A caller cannot claim a country the digits do not support. That is what makes the country constraint in `PhoneRule` safe to enforce against user input.

## Number Types

`number_type` reports what kind of line a number is, as far as the metadata can tell:

```rust
use rupirate::phone::NumberType;

let mobile = PhoneNumber::parse_valid("+92 300 1234567", None)?;
assert_eq!(mobile.number_type(), NumberType::Mobile);
assert!(mobile.is_mobile());
```

The types are `Mobile`, `FixedLine`, `FixedLineOrMobile`, `TollFree`, `PremiumRate`, `SharedCost`, `Voip`, `PersonalNumber`, `Pager`, `Uan`, `Voicemail`, `Emergency`, `ShortCode`, `StandardRate`, `Carrier`, `NoInternational`, and `Unknown`.

Some countries cannot distinguish mobile from fixed line by the digits alone. Those numbers report `FixedLineOrMobile`, and `is_mobile` returns `false` for them: the digits do not prove it, so the package does not guess.

## The Validation Rule

`PhoneRule` requires a field to be a real phone number. Attach it in a validated request:

```rust
use laravel::validation::Validate;
use rupirate::phone::PhoneRule;

#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Signup {
    #[validate(required, PhoneRule::new())]
    phone: String,
}
```

A value that is not text is rejected. A phone number submitted as a JSON number has already lost its `+` and any leading zero, and accepting it would store a different number from the one the user typed.

Outside the validation pipeline, `check` runs the same rules directly and returns the parsed number:

```rust
let number = PhoneRule::new().check("+92 300 1234567", None)?;
assert_eq!(number.to_e164(), "+923001234567");
```

### Country Constraints

Require the number to belong to named countries. The first named country is also the country national numbers are read in:

```rust
use rupirate::phone::{Country, PhoneRule};

let pakistan = Country::from_code("PK").unwrap();
let rule = PhoneRule::new().country(pakistan);
assert!(rule.check("0300 1234567", None).is_ok());
assert!(rule.check("+1 415-555-0132", None).is_err());
```

Call `country` more than once, or use `countries`, to allow several:

```rust
let rule = PhoneRule::new().countries([
    Country::from_code("PK").unwrap(),
    Country::from_code("US").unwrap(),
]);
```

When a rule names no country, national numbers are read in `PHONE_DEFAULT_COUNTRY`. With neither set, only international numbers pass.

### Type Constraints

Require named line types, with shortcuts for the common two:

```rust
let rule = PhoneRule::new().country(pakistan).mobile();
assert!(rule.check("0300 1234567", None).is_ok());
assert!(rule.check("+92 21 34567890", None).is_err()); // a fixed line
```

`fixed_line` requires a landline, and `types` takes any set of `NumberType` values, such as rejecting premium-rate numbers by allowing everything else you accept.

### Lenient Mode

`lenient` accepts numbers that are possible but not valid. Country and type constraints still apply:

```rust
let rule = PhoneRule::new().lenient();
assert!(rule.check("+92 100 1234567", None).is_ok());
```

Use it only when storing a doubtful number beats rejecting a real one the metadata has not caught up with.

## Storing Numbers

Laravel Rust models hold typed columns, so the cast here is the type itself: `PhoneNumber` serializes as its E.164 string and deserializes by parsing and validating. Use it in a JSON column, a validated request, or any serde boundary:

```rust
let number = PhoneNumber::parse_valid("+44 20 7946 0958", None)?;
assert_eq!(serde_json::to_string(&number).unwrap(), "\"+442079460958\"");
```

A stored value that is not a valid number fails deserialization instead of producing a doubtful object.

For a plain text column, `PhoneCast` is the storage side in one place:

```rust
use rupirate::phone::PhoneCast;

let stored = PhoneCast::to_storage(&number); // "+442079460958"
let back = PhoneCast::from_storage(&stored)?;
assert_eq!(back, number);
```

`from_storage` requires a valid international number. A column written outside this package is rejected rather than silently trusted.

## Sending SMS

Convert to the framework's SMS recipient type when you send:

```rust
let number = PhoneNumber::parse_valid("0300 1234567", Some(pakistan))?;
let recipient = number.to_sms_recipient();
assert_eq!(recipient.as_str(), "+923001234567");
```

The framework checks the recipient again at send time. An E.164 number from this package passes that check by construction.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `PHONE_DEFAULT_COUNTRY` | `` (empty) | Two-letter ISO code, such as `PK`, that national numbers are read in when a rule names no country. Empty rejects national numbers and lets only international numbers pass. |

An unknown code fails the boot with a clear message, so a typo does not quietly reject every national number.

## API Reference

### PhoneNumber

| Method | Returns |
|---|---|
| `PhoneNumber::parse(input, default_country)` | A parsed number, validity not yet checked. |
| `PhoneNumber::parse_valid(input, default_country)` | A parsed and validated number. |
| `is_valid()` / `is_possible()` / `validate()` | Metadata validity, the lenient possible check, and validation as a `Result`. |
| `country()` | The detected `Country`, or `None` when the metadata cannot place the number. |
| `calling_code()` / `national_number()` / `extension()` | The calling code, the national digits, and the extension when present. |
| `number_type()` / `is_mobile()` | The line type, and whether it is provably mobile. |
| `format(PhoneFormat)` / `to_e164()` | E.164, international, national, or RFC 3966 form. `Display` prints E.164. |
| `to_sms_recipient()` | The framework's `laravel::sms::PhoneNumber`. |

Equality and hashing use the E.164 form plus the extension, so two writings of the same number are the same value. Input longer than `MAX_INPUT_BYTES` (64 bytes) is rejected before parsing.

### Country and Countries

| Method | Returns |
|---|---|
| `Country::from_code(code)` | The country for a two-letter ISO code, case-insensitively, or `None`. |
| `country.code()` | The uppercase two-letter code. `Display` prints it, and serde uses it. |
| `Countries::by_code(code)` / `Countries::exists(code)` | Lookup and existence by code. |
| `Countries::for_number(&number)` | The country detected from a number's digits. |
| `Countries::all()` | Every known country, sorted by ISO code, for a country picker. |

### PhoneRule and PhoneCast

| Method | Effect |
|---|---|
| `PhoneRule::new()` | A rule requiring a valid number. |
| `.country(country)` / `.countries(list)` | Require named countries. The first is also the country national numbers are read in. |
| `.types(list)` / `.mobile()` / `.fixed_line()` | Require named line types. |
| `.lenient()` | Accept possible numbers, not only valid ones. Constraints still apply. |
| `.check(value, default_country)` | Run the rule directly. Returns the parsed `PhoneNumber`. |
| `PhoneCast::to_storage(&number)` | The E.164 string to store. |
| `PhoneCast::from_storage(stored)` | Read a stored value back, validated. |

### Errors

Every rejection is a `PhoneError`. Messages never echo the submitted value back.

| Variant | Meaning |
|---|---|
| `Empty` | The input was empty or only whitespace. |
| `TooLong` | The input was over 64 bytes. Rejected before parsing. |
| `InvalidCharacters` | The input held control characters or other characters that never appear in a phone number. |
| `Unparseable` | The input could not be parsed. A national number with no default country lands here. |
| `InvalidCountryCode` | The number parses, but no country uses its calling code. |
| `NotValid` | The number parses, but the length or prefix is wrong for its country. |
| `CountryNotAllowed` | The number is valid, but its detected country is not allowed. |
| `TypeNotAllowed` | The number is valid, but its line type is not allowed. |

## Limitations

- Validity is metadata validity. A valid number can still be unassigned or disconnected; only the carrier knows.
- Some countries cannot distinguish mobile from fixed line by the digits. Those numbers report `FixedLineOrMobile`, and a mobile-only rule rejects them rather than guessing.
- The metadata comes from the `phonenumber` crate. New area codes arrive when that crate updates its metadata, so a brand-new prefix can read as invalid until then.
- The lenient check is possible-length and known-region, not the full possible-number patterns. It is deliberately the weaker check. Strict validation is the default everywhere.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-phone/LICENSE).
