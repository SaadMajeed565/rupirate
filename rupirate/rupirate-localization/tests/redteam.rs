//! Hostile pass: locale spoofing, open redirects, path traversal,
//! header abuse, and placeholder injection.

use rupirate_localization::{
    Catalog, Locale, LocaleNegotiator, LocalizationError, LocalizedRoutes, Message, Translator,
};

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).unwrap()
}

fn negotiator() -> LocaleNegotiator {
    LocaleNegotiator::new(vec![locale("en"), locale("fr")], locale("en")).unwrap()
}

fn routes() -> LocalizedRoutes {
    LocalizedRoutes::new(vec![locale("en"), locale("fr")], locale("en")).unwrap()
}

#[test]
fn malformed_locale_tags_are_refused() {
    for bad in [
        "",
        "e",
        "english",
        "en-",
        "-en",
        "en--US",
        "en/US",
        "../en",
        "en..",
        "en US",
        "en\nfr",
        "123",
        "en-US-x",
        "en-US-u-ca-buddhist",
        "zh-TW-Hant",
        "en-US-Latn",
        "en-12",
        "en-foo",
    ] {
        assert!(Locale::parse(bad).is_err(), "tag {bad:?} must be refused");
    }
    assert!(Locale::parse(&"e".repeat(36)).is_err());
    // Well-formed tags still parse, including BCP 47 variants
    // (`de-DE-1996`, `en-1234`): stored model translations may
    // carry them, and the one Locale type must read them back.
    for good in [
        "en",
        "pt-BR",
        "zh-Hant-TW",
        "es-419",
        "fil",
        "ckb",
        "de-DE-1996",
        "en-1234",
        "en-Latn-US-extra",
    ] {
        assert!(Locale::parse(good).is_ok(), "tag {good:?} must parse");
    }
}

#[test]
fn unsupported_locales_never_mint_urls() {
    let routes = routes();
    assert!(matches!(
        routes.localize_path("/posts", &locale("de")),
        Err(LocalizationError::UnsupportedLocale { .. })
    ));
    // A language match is not support: fr-CA is not served.
    assert!(matches!(
        routes.switch_locale("/posts", &locale("fr-CA")),
        Err(LocalizationError::UnsupportedLocale { .. })
    ));
}

#[test]
fn hostile_paths_cannot_become_redirects() {
    let routes = routes();
    for bad in [
        "https://evil.example/posts",
        "//evil.example/posts",
        "/\\evil.example",
        "/posts\\@evil.example",
        "/../secret",
        "/posts/../../secret",
        "/%2e%2e/secret",
        "/%2E./secret",
        "/.%2e/secret",
        "/posts%2f..%2fsecret",
        "/posts%5csecret",
        "posts",
        "",
        "/po sts",
        "/posts\nLocation: https://evil.example",
    ] {
        assert!(
            matches!(
                routes.localize_path(bad, &locale("fr")),
                Err(LocalizationError::InvalidPath)
            ),
            "path {bad:?} must be refused"
        );
    }
    // Ordinary paths, including encoded characters that are not
    // traversal, still localize.
    assert_eq!(
        routes.localize_path("/caf%C3%A9", &locale("fr")).unwrap(),
        "/fr/caf%C3%A9"
    );
}

#[test]
fn hostile_base_urls_are_refused() {
    let routes = routes();
    for bad in [
        "evil.example",
        "javascript:alert(1)",
        "https://user:pass@example.com",
        "https://example.com?next=/fr",
        "https://example.com#frag",
        "https://",
        "https:///posts",
        "https://example.com/../secret",
        "https://exa mple.com",
        "https://exa\"mple.com",
        "https://<example.com>",
        "https://example.com:99999",
        "https://example.com:abc",
        "https://example.com:0",
        "https://-example.com",
        "https://exam_ple.com",
        "https://example..com",
    ] {
        assert!(
            matches!(
                routes.alternates("/posts", bad),
                Err(LocalizationError::InvalidBaseUrl)
            ),
            "base {bad:?} must be refused"
        );
    }
    let alternates = routes
        .alternates("/posts", "https://example.com:8443/app/")
        .unwrap();
    assert_eq!(alternates[0].href, "https://example.com:8443/app/en/posts");
}

#[test]
fn spoofed_cookie_and_path_are_ignored() {
    let negotiator = negotiator();
    for spoof in ["../../etc", "de", "fr\nSet-Cookie: x", "", "fr; Path=/"] {
        assert_eq!(
            negotiator.from_cookie(Some(spoof)),
            None,
            "cookie {spoof:?}"
        );
    }
    assert_eq!(negotiator.from_cookie(Some(" fr ")), Some(locale("fr")));
    // An unsupported path segment is not a locale, even a
    // well-formed one, and a traversal segment never matches.
    assert_eq!(negotiator.from_path("/de/posts"), None);
    assert_eq!(negotiator.from_path("/../posts"), None);
    assert_eq!(negotiator.from_path("//fr/posts"), None);
    // Negotiation falls through to the default, not to the spoof.
    let negotiated = negotiator.negotiate(Some("/de/posts"), Some("../../etc"), Some("de"));
    assert_eq!(negotiated.locale, locale("en"));
}

#[test]
fn accept_language_abuse_is_bounded() {
    let negotiator = negotiator();
    // q=0 is a refusal, including for the wildcard.
    assert_eq!(
        negotiator.from_accept_language(Some("fr;q=0, en;q=0.5")),
        Some(locale("en"))
    );
    assert_eq!(
        negotiator.from_accept_language(Some("fr;q=0, *;q=0.5")),
        Some(locale("en"))
    );
    assert_eq!(negotiator.from_accept_language(Some("*;q=0")), None);
    assert_eq!(
        negotiator.from_accept_language(Some("*")),
        Some(locale("en"))
    );
    // Malformed entries are skipped; later valid ones still count.
    assert_eq!(
        negotiator.from_accept_language(Some(";;;, fr;q=banana, en")),
        Some(locale("en"))
    );
    assert_eq!(
        negotiator.from_accept_language(Some("not a locale, fr")),
        Some(locale("fr"))
    );
    // An oversized header is ignored whole.
    let huge = format!("fr, {}", "en;q=0.1, ".repeat(300));
    assert_eq!(negotiator.from_accept_language(Some(&huge)), None);
    // Ranges past the cap are not read: fr hiding at position 40
    // behind refused ranges does not win.
    let mut header = String::new();
    for _ in 0..40 {
        header.push_str("de;q=0.9, ");
    }
    header.push_str("fr");
    assert_eq!(negotiator.from_accept_language(Some(&header)), None);
    // NaN and infinite qualities do not poison the sort.
    assert_eq!(
        negotiator.from_accept_language(Some("fr;q=NaN, en")),
        Some(locale("en"))
    );
}

#[test]
fn placeholder_values_cannot_reach_other_placeholders() {
    let mut translator = Translator::new(locale("en"));
    let mut en = Catalog::new();
    en.text("greeting", "Hello :name, you have :count messages")
        .unwrap();
    translator.add_catalog(locale("en"), en);

    // A value carrying a placeholder inserts literally.
    let rendered = translator.translate(
        &locale("en"),
        "greeting",
        &[("name", ":count"), ("count", "5")],
    );
    assert_eq!(rendered, "Hello :count, you have 5 messages");

    // A placeholder with no replacement stays visible.
    let rendered = translator.translate(&locale("en"), "greeting", &[("name", "Ana")]);
    assert_eq!(rendered, "Hello Ana, you have :count messages");
}

#[test]
fn catalog_entries_are_bounded() {
    let mut catalog = Catalog::new();
    assert!(catalog.text("", "x").is_err());
    assert!(catalog.text("has space", "x").is_err());
    assert!(catalog.text("key", "").is_err());
    assert!(catalog.text("key", "bad\u{1b}escape").is_err());
    assert!(catalog.insert("key", Message::plural("one", "")).is_err());
    assert!(catalog.text("k".repeat(256), "x").is_err());
    assert!(catalog.text("fine.key", "Fine").is_ok());
}

#[test]
fn configuration_errors_are_caught_at_build() {
    // Default outside the supported list.
    assert!(LocaleNegotiator::new(vec![locale("fr")], locale("en")).is_err());
    assert!(LocalizedRoutes::new(vec![], locale("en")).is_err());
    // Duplicates collapse instead of duplicating alternates.
    let routes =
        LocalizedRoutes::new(vec![locale("en"), locale("en"), locale("fr")], locale("en")).unwrap();
    assert_eq!(routes.supported().len(), 2);
    assert_eq!(
        routes
            .alternates("/posts", "https://example.com")
            .unwrap()
            .len(),
        3
    );
}
