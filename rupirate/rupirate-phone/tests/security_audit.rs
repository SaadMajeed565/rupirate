use rupirate_phone::PhoneNumber;
#[test]
fn hostile_inputs_rejected_not_panicking() {
    for input in [
        "+92 300 1234567\r\nX-Injected: 1",
        "+92\0 3001234567",
        "٩٢٣٠٠١٢٣٤٥٦٧",
        &"+".repeat(10_000),
        "(((+92))) 300 1234567",
        "+999999999999999999",
    ] {
        let _ = PhoneNumber::parse_valid(input, None);
    }
    assert!(PhoneNumber::parse_valid("+92 300 1234567\r\nX: y", None).is_err());
    assert!(PhoneNumber::parse_valid(&"+".repeat(10_000), None).is_err());
}

#[test]
fn extension_survives_serde_and_storage_round_trip() {
    use rupirate_phone::PhoneCast;
    let number = PhoneNumber::parse_valid("+1 415-555-0132 ext. 123", None).unwrap();
    let json = serde_json::to_string(&number).unwrap();
    assert!(json.contains("ext=123"), "{json}");
    let back: PhoneNumber = serde_json::from_str(&json).unwrap();
    assert_eq!(back, number);
    assert_eq!(
        PhoneCast::from_storage(&PhoneCast::to_storage(&number)).unwrap(),
        number
    );
    assert!(PhoneCast::from_storage("+14155550132;ext=abc").is_err());
}
