//! Hostile inputs: oversized, injected, spoofed, and malformed
//! values must be rejected, and nothing hostile may survive into a
//! formatted number.

use rupirate_phone::{Country, PhoneError, PhoneFormat, PhoneNumber, PhoneRule, MAX_INPUT_BYTES};

fn pk() -> Country {
    Country::from_code("PK").unwrap()
}

#[test]
fn oversized_input_is_rejected_before_parsing() {
    let huge = "9".repeat(100_000);
    assert_eq!(PhoneNumber::parse(&huge, None), Err(PhoneError::TooLong));
    let just_over = format!("+{}", "9".repeat(MAX_INPUT_BYTES));
    assert_eq!(
        PhoneNumber::parse(&just_over, None),
        Err(PhoneError::TooLong)
    );
    // A long extension cannot smuggle length past the cap either.
    let long_ext = format!("+14155550132 ext. {}", "1".repeat(100));
    assert_eq!(
        PhoneNumber::parse(&long_ext, None),
        Err(PhoneError::TooLong)
    );
}

#[test]
fn control_characters_never_reach_the_parser() {
    for hostile in [
        "+14155550132\r\nX-Injected: yes",
        "+14155550132\n",
        "\u{0}+14155550132",
        "+1\t4155550132",
        "+14155550132\u{7f}",
    ] {
        // Trailing whitespace is trimmed; embedded control
        // characters are rejected. Either way nothing hostile is
        // accepted as part of a number.
        match PhoneNumber::parse_valid(hostile, None) {
            Ok(number) => {
                assert_eq!(number.to_e164(), "+14155550132", "{hostile:?}");
                assert!(!number
                    .format(PhoneFormat::International)
                    .chars()
                    .any(|c| c.is_control()));
            }
            Err(error) => assert_eq!(error, PhoneError::InvalidCharacters, "{hostile:?}"),
        }
    }
}

#[test]
fn formatted_output_contains_only_safe_characters() {
    let inputs = [
        "+1 (415) 555-0132",
        "+92 300 1234567",
        "+44 20 7946 0958",
        "+1 800 356 9377",
    ];
    for input in inputs {
        let number = PhoneNumber::parse_valid(input, None).unwrap();
        for format in [
            PhoneFormat::E164,
            PhoneFormat::International,
            PhoneFormat::National,
            PhoneFormat::Rfc3966,
        ] {
            let out = number.format(format);
            assert!(
                out.chars()
                    .all(|c| c.is_ascii_alphanumeric() || "+-().:;= ".contains(c)),
                "{input} {format:?} -> {out:?}"
            );
        }
        assert!(number
            .to_e164()
            .chars()
            .all(|c| c == '+' || c.is_ascii_digit()));
    }
}

#[test]
fn country_spoofing_fails() {
    let rule = PhoneRule::new().country(pk());
    // Digits say US, whatever the caller hoped.
    assert_eq!(
        rule.check("+1 415-555-0132", None),
        Err(PhoneError::CountryNotAllowed)
    );
    // A Pakistani-looking national number read in the US is not
    // quietly reinterpreted as Pakistani.
    let us_rule = PhoneRule::new().country(Country::from_code("US").unwrap());
    assert!(us_rule.check("0300 1234567", None).is_err());
    // Prefix tricks: 0092 is Pakistan, and only Pakistan.
    assert!(rule.check("0092 300 1234567", None).is_ok());
    assert_eq!(
        us_rule.check("0092 300 1234567", None),
        Err(PhoneError::CountryNotAllowed)
    );
    // A calling code shared by many countries does not satisfy a
    // specific one: Toronto is not the US.
    assert_eq!(
        us_rule.check("+1 416-555-0132", None),
        Err(PhoneError::CountryNotAllowed)
    );
}

#[test]
fn malformed_inputs_are_rejected_not_panicked() {
    for hostile in [
        "+",
        "++14155550132",
        "+-14155550132",
        "((((",
        "+1 415 555 0132 9999 9999",
        "ext. 123",
        "+0 1234567",
        "٠١٢٣٤٥٦٧٨٩", // Arabic-Indic digits alone
        "+٩٢ ٣٠٠ ١٢٣٤٥٦٧",
        "１２３４５６７８９０", // fullwidth digits
        "+14155550132;ext=abc",
        "tel:+14155550132",
        "<script>alert(1)</script>",
        "+14155550132' OR '1'='1",
    ] {
        let result = PhoneNumber::parse_valid(hostile, None);
        if let Ok(number) = &result {
            // Anything accepted must normalize to plain E.164.
            assert!(
                number
                    .to_e164()
                    .chars()
                    .all(|c| c == '+' || c.is_ascii_digit()),
                "{hostile:?} -> {}",
                number.to_e164()
            );
            assert!(number.is_valid());
        }
    }
}

#[test]
fn error_messages_do_not_echo_input() {
    let hostile = "<script>alert(1)</script>";
    let error = PhoneNumber::parse_valid(hostile, None).unwrap_err();
    assert!(!error.to_string().contains("script"));
    assert!(!format!("{error:?}").contains("script"));
}

#[test]
fn vanity_letters_do_not_create_a_different_country() {
    // libphonenumber converts vanity letters to digits. Whatever
    // it accepts must still be a valid number in the country its
    // digits claim, and a country rule must still hold.
    let rule = PhoneRule::new().country(pk());
    if let Ok(number) = PhoneNumber::parse_valid("+1 800 FLOWERS", None) {
        assert_eq!(number.country(), Country::from_code("US"));
        assert_eq!(
            rule.check("+1 800 FLOWERS", None),
            Err(PhoneError::CountryNotAllowed)
        );
    }
}

#[test]
fn premium_and_toll_free_are_typed_not_mobile() {
    let toll_free = PhoneNumber::parse_valid("+1 800 356 9377", None).unwrap();
    assert!(!toll_free.is_mobile());
    let mobile_rule = PhoneRule::new().mobile();
    assert!(mobile_rule.check("+1 800 356 9377", None).is_err());
}
