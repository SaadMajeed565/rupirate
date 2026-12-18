use laravel::http::Response;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::validation::{ValidRequest, Validate};
use laravel::Application;
use rupirate_phone::{
    Countries, Country, NumberType, PhoneCast, PhoneError, PhoneFormat, PhoneNumber, PhoneRule,
    PhoneServiceProvider,
};

fn pk() -> Country {
    Country::from_code("PK").unwrap()
}

fn us() -> Country {
    Country::from_code("US").unwrap()
}

#[test]
fn parses_and_formats_a_us_number() {
    let number = PhoneNumber::parse_valid("+1 415-555-0132", None).unwrap();
    assert_eq!(number.to_e164(), "+14155550132");
    assert_eq!(number.format(PhoneFormat::International), "+1 415-555-0132");
    assert_eq!(number.format(PhoneFormat::National), "(415) 555-0132");
    assert_eq!(number.format(PhoneFormat::Rfc3966), "tel:+1-415-555-0132");
    assert_eq!(number.country(), Some(us()));
    assert_eq!(number.calling_code(), 1);
    assert_eq!(number.national_number(), "4155550132");
    assert_eq!(number.number_type(), NumberType::FixedLineOrMobile);
    assert!(number.is_valid());
    assert!(number.is_possible());
}

#[test]
fn parses_a_national_number_in_its_country() {
    let number = PhoneNumber::parse_valid("0300 1234567", Some(pk())).unwrap();
    assert_eq!(number.to_e164(), "+923001234567");
    assert_eq!(number.country(), Some(pk()));
    assert_eq!(number.calling_code(), 92);
    assert_eq!(number.number_type(), NumberType::Mobile);
    assert!(number.is_mobile());
    assert_eq!(number.format(PhoneFormat::National), "0300 1234567");
}

#[test]
fn same_number_same_e164_however_written() {
    let forms = [
        "+92 300 1234567",
        "0092 300 1234567",
        "+92-300-1234567",
        "(+92) 300 1234567",
    ];
    for form in forms {
        assert_eq!(
            PhoneNumber::parse_valid(form, None).unwrap().to_e164(),
            "+923001234567",
            "{form}"
        );
    }
    assert_eq!(
        PhoneNumber::parse_valid("0300 1234567", Some(pk()))
            .unwrap()
            .to_e164(),
        "+923001234567"
    );
}

#[test]
fn detects_country_from_digits_not_claims() {
    // A Canadian number shares calling code 1 with the US; the
    // digits place it in Canada.
    let toronto = PhoneNumber::parse_valid("+1 416-555-0132", None).unwrap();
    assert_eq!(toronto.country(), Country::from_code("CA"));
    assert_eq!(Countries::for_number(&toronto), Country::from_code("CA"));
}

#[test]
fn extension_is_kept_separate() {
    let number = PhoneNumber::parse_valid("+1 415-555-0132 ext. 123", None).unwrap();
    assert_eq!(number.extension().as_deref(), Some("123"));
    assert_eq!(number.to_e164(), "+14155550132");
    assert!(number.format(PhoneFormat::Rfc3966).contains("ext=123"));
}

#[test]
fn invalid_numbers_are_rejected_with_reasons() {
    assert_eq!(PhoneNumber::parse_valid("", None), Err(PhoneError::Empty));
    assert_eq!(
        PhoneNumber::parse_valid("   ", None),
        Err(PhoneError::Empty)
    );
    assert_eq!(
        PhoneNumber::parse_valid("not a number", None),
        Err(PhoneError::Unparseable)
    );
    // National form with no country to read it in.
    assert_eq!(
        PhoneNumber::parse_valid("0300 1234567", None),
        Err(PhoneError::Unparseable)
    );
    // Unknown calling code.
    assert_eq!(
        PhoneNumber::parse_valid("+999 1234567", None),
        Err(PhoneError::InvalidCountryCode)
    );
    // Right shape, prefix Pakistan never assigns to mobiles.
    assert_eq!(
        PhoneNumber::parse_valid("+92 100 1234567", None),
        Err(PhoneError::NotValid)
    );
    // Too short for the country.
    assert_eq!(
        PhoneNumber::parse_valid("+92 300 123", None),
        Err(PhoneError::NotValid)
    );
}

#[test]
fn parse_without_validity_still_reports() {
    let number = PhoneNumber::parse("+92 100 1234567", None).unwrap();
    assert!(!number.is_valid());
    assert_eq!(number.validate(), Err(PhoneError::NotValid));
}

#[test]
fn country_codes_are_strict() {
    assert_eq!(Country::from_code("pk"), Some(pk()));
    assert_eq!(Country::from_code(" PK "), Some(pk()));
    assert_eq!(Country::from_code("USA"), None);
    assert_eq!(Country::from_code("P1"), None);
    assert_eq!(Country::from_code("ZZ"), None);
    assert_eq!(Country::from_code(""), None);
    assert!(Countries::exists("GB"));
    assert!(!Countries::exists("XX"));
    assert_eq!(pk().code(), "PK");
    assert_eq!(pk().to_string(), "PK");
}

#[test]
fn rule_enforces_country_and_type() {
    let rule = PhoneRule::new().country(pk()).mobile();
    assert!(rule.check("0300 1234567", None).is_ok());
    assert!(rule.check("+92 300 1234567", None).is_ok());
    // A valid US number is not a Pakistani mobile.
    assert_eq!(
        rule.check("+1 415-555-0132", None),
        Err(PhoneError::CountryNotAllowed)
    );
    // A Pakistani fixed line is not a mobile.
    assert_eq!(
        rule.check("+92 21 34567890", None),
        Err(PhoneError::TypeNotAllowed)
    );
}

#[test]
fn rule_allows_several_countries() {
    let rule = PhoneRule::new().countries([pk(), us()]);
    assert!(rule.check("+92 300 1234567", None).is_ok());
    assert!(rule.check("+1 415-555-0132", None).is_ok());
    assert_eq!(
        rule.check("+44 20 7946 0958", None),
        Err(PhoneError::CountryNotAllowed)
    );
}

#[test]
fn rule_lenient_accepts_possible_but_not_valid() {
    let strict = PhoneRule::new();
    let lenient = PhoneRule::new().lenient();
    assert!(strict.check("+92 100 1234567", None).is_err());
    assert!(lenient.check("+92 100 1234567", None).is_ok());
    // Lenient still rejects what cannot exist at all.
    assert!(lenient.check("+999 1234567", None).is_err());
    assert!(lenient.check("hello", None).is_err());
}

#[test]
fn cast_round_trips_through_storage() {
    let number = PhoneNumber::parse_valid("0300 1234567", Some(pk())).unwrap();
    let stored = PhoneCast::to_storage(&number);
    assert_eq!(stored, "+923001234567");
    assert_eq!(PhoneCast::from_storage(&stored).unwrap(), number);
    // Stored values written outside the package are not trusted.
    assert!(PhoneCast::from_storage("0300 1234567").is_err());
    assert!(PhoneCast::from_storage("+92 100 1234567").is_err());
}

#[test]
fn serde_round_trips_as_e164() {
    let number = PhoneNumber::parse_valid("+44 20 7946 0958", None).unwrap();
    let json = serde_json::to_string(&number).unwrap();
    assert_eq!(json, "\"+442079460958\"");
    let back: PhoneNumber = serde_json::from_str(&json).unwrap();
    assert_eq!(back, number);
    // Invalid stored JSON fails instead of producing a number.
    assert!(serde_json::from_str::<PhoneNumber>("\"+9991234567\"").is_err());
    assert!(serde_json::from_str::<PhoneNumber>("12345").is_err());
}

#[test]
fn from_str_requires_international_valid() {
    let number: PhoneNumber = "+14155550132".parse().unwrap();
    assert_eq!(number.country(), Some(us()));
    assert!("4155550132".parse::<PhoneNumber>().is_err());
}

#[test]
fn sms_recipient_carries_e164() {
    let number = PhoneNumber::parse_valid("0300 1234567", Some(pk())).unwrap();
    assert_eq!(number.to_sms_recipient().as_str(), "+923001234567");
}

/// The running example: a signup form with a Pakistani mobile.
#[derive(serde::Deserialize, Validate)]
#[validate(anyone)]
struct Signup {
    #[validate(required, PhoneRule::new().country(Country::from_code("PK").unwrap()).mobile())]
    phone: String,
}

async fn signup(input: ValidRequest<Signup>) -> Response {
    let number = PhoneNumber::parse_valid(&input.phone, Some(pk())).unwrap();
    Response::new(number.to_e164())
}

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(PhoneServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.web(|routes: &mut Router| {
                routes.post("/signup", signup);
            });
        })
        .create()
}

#[laravel::test(app = create_app)]
async fn rule_runs_in_the_validation_pipeline(app: Application) {
    let ok = app.post("/signup").form([("phone", "0300 1234567")]).await;
    ok.assert_ok();
    assert_eq!(ok.text(), "+923001234567");

    // A US number does not pass a Pakistani-mobile rule.
    app.post("/signup")
        .from("/signup")
        .form([("phone", "+1 415-555-0132")])
        .await
        .assert_redirect_back_with_errors(&["phone"]);

    // Garbage does not pass either.
    app.post("/signup")
        .from("/signup")
        .form([("phone", "call me maybe")])
        .await
        .assert_redirect_back_with_errors(&["phone"]);
}

#[test]
fn countries_all_lists_known_regions() {
    let all = Countries::all();
    assert!(all.len() > 200, "got {}", all.len());
    assert!(all.contains(&pk()));
    assert!(all.contains(&us()));
    let codes: Vec<&str> = all.iter().map(|country| country.code()).collect();
    let mut sorted = codes.clone();
    sorted.sort_unstable();
    assert_eq!(codes, sorted);
}

#[test]
fn equality_ignores_how_the_number_was_written() {
    let national = PhoneNumber::parse_valid("0300 1234567", Some(pk())).unwrap();
    let international = PhoneNumber::parse_valid("+92 300 1234567", None).unwrap();
    assert_eq!(national, international);
    let with_ext = PhoneNumber::parse_valid("+92 300 1234567 ext. 9", None).unwrap();
    assert_ne!(national, with_ext);
}
