use laravel::http::Request;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_localization::{
    detect_locale, Catalog, CurrentLocale, Locale, LocaleNegotiator, LocaleSource, Localization,
    LocalizationServiceProvider, LocalizedRoutes, Message, PluralCategory, Plurals, Translator,
};

fn locale(tag: &str) -> Locale {
    Locale::parse(tag).unwrap()
}

fn supported() -> Vec<Locale> {
    vec![locale("en"), locale("fr"), locale("pt-BR")]
}

#[test]
fn locale_parsing_normalizes_and_validates() {
    assert_eq!(locale("PT_br").as_str(), "pt-BR");
    assert_eq!(locale("zh-hant-tw").as_str(), "zh-Hant-TW");
    assert_eq!(locale("es-419").region(), Some("419"));
    assert_eq!(locale("pt-BR").language(), "pt");
    assert_eq!(locale("pt-BR").parent(), Some(locale("pt")));
    assert_eq!(locale("zh-Hant-TW").parent(), Some(locale("zh-Hant")));
    assert_eq!(locale("en").parent(), None);
    assert!(locale("ar").is_rtl());
    assert_eq!(locale("he-IL").direction(), "rtl");
    assert_eq!(locale("en").direction(), "ltr");
}

#[test]
fn translator_fallback_chain_and_placeholders() {
    let mut translator = Translator::new(locale("en"));
    let mut en = Catalog::new();
    en.text("welcome", "Welcome, :name").unwrap();
    en.text("only.english", "Only in English").unwrap();
    translator.add_catalog(locale("en"), en);
    let mut pt = Catalog::new();
    pt.text("welcome", "Bem-vindo, :name").unwrap();
    translator.add_catalog(locale("pt"), pt);

    // pt-BR has no catalog; its parent pt answers.
    assert_eq!(
        translator.translate(&locale("pt-BR"), "welcome", &[("name", "Ana")]),
        "Bem-vindo, Ana"
    );
    // A key only English holds falls back to English.
    assert_eq!(
        translator.translate(&locale("fr"), "only.english", &[]),
        "Only in English"
    );
    // A missing key returns itself; try_translate detects it.
    assert_eq!(
        translator.translate(&locale("fr"), "no.such.key", &[]),
        "no.such.key"
    );
    assert_eq!(
        translator.try_translate(&locale("fr"), "no.such.key", &[]),
        None
    );
    assert!(translator.has(&locale("pt-BR"), "welcome"));
    assert!(!translator.has(&locale("fr"), "no.such.key"));
}

#[test]
fn plural_forms_follow_the_answering_locale() {
    let mut translator = Translator::new(locale("en"));
    let mut en = Catalog::new();
    en.insert("apples", Message::plural(":count apple", ":count apples"))
        .unwrap();
    translator.add_catalog(locale("en"), en);
    let mut ru = Catalog::new();
    ru.insert(
        "apples",
        Message::plural(":count яблоко", ":count яблок").few(":count яблока"),
    )
    .unwrap();
    translator.add_catalog(locale("ru"), ru);

    assert_eq!(
        translator.trans_choice(&locale("en"), "apples", 1, &[]),
        "1 apple"
    );
    assert_eq!(
        translator.trans_choice(&locale("en"), "apples", 5, &[]),
        "5 apples"
    );
    assert_eq!(
        translator.trans_choice(&locale("ru"), "apples", 1, &[]),
        "1 яблоко"
    );
    assert_eq!(
        translator.trans_choice(&locale("ru"), "apples", 3, &[]),
        "3 яблока"
    );
    assert_eq!(
        translator.trans_choice(&locale("ru"), "apples", 5, &[]),
        "5 яблок"
    );
    assert_eq!(
        translator.trans_choice(&locale("ru"), "apples", 21, &[]),
        "21 яблоко"
    );

    assert_eq!(Plurals::category(&locale("ar"), 0), PluralCategory::Zero);
    assert_eq!(Plurals::category(&locale("ar"), 2), PluralCategory::Two);
    assert_eq!(Plurals::category(&locale("ar"), 5), PluralCategory::Few);
    assert_eq!(Plurals::category(&locale("ar"), 20), PluralCategory::Many);
    assert_eq!(Plurals::category(&locale("ja"), 1), PluralCategory::Other);
    assert_eq!(Plurals::category(&locale("fr"), 0), PluralCategory::One);
}

#[test]
fn negotiation_priority_and_matching() {
    let negotiator = LocaleNegotiator::new(supported(), locale("en")).unwrap();

    // Path beats cookie beats header.
    let negotiated = negotiator.negotiate(Some("/fr/posts"), Some("en"), Some("en"));
    assert_eq!(negotiated.locale, locale("fr"));
    assert_eq!(negotiated.source, LocaleSource::Path);

    let negotiated = negotiator.negotiate(Some("/posts"), Some("fr"), Some("en"));
    assert_eq!(negotiated.locale, locale("fr"));
    assert_eq!(negotiated.source, LocaleSource::Cookie);

    let negotiated = negotiator.negotiate(Some("/posts"), None, Some("fr-CA, en;q=0.5"));
    assert_eq!(negotiated.locale, locale("fr"));
    assert_eq!(negotiated.source, LocaleSource::AcceptLanguage);

    let negotiated = negotiator.negotiate(Some("/posts"), None, Some("de"));
    assert_eq!(negotiated.locale, locale("en"));
    assert_eq!(negotiated.source, LocaleSource::Default);

    // Quality order, language matching, and exact path segments.
    assert_eq!(
        negotiator.from_accept_language(Some("en;q=0.5, pt;q=0.9")),
        Some(locale("pt-BR"))
    );
    assert_eq!(
        negotiator.from_path("/pt-BR/posts"),
        Some((locale("pt-BR"), "/posts".to_owned()))
    );
    assert_eq!(negotiator.from_path("/pt/posts"), None);
    assert_eq!(
        negotiator.from_path("/fr"),
        Some((locale("fr"), "/".to_owned()))
    );
}

#[test]
fn traditional_chinese_never_matches_simplified() {
    // Catalog: a key only in Simplified `zh` must not answer zh-TW.
    let mut translator = Translator::new(locale("en"));
    let mut zh = Catalog::new();
    zh.text("welcome", "simplified").unwrap();
    translator.add_catalog(locale("zh"), zh);
    let mut hant = Catalog::new();
    hant.text("hello", "traditional").unwrap();
    translator.add_catalog(locale("zh-Hant"), hant);
    assert_eq!(
        translator.try_translate(&locale("zh-TW"), "welcome", &[]),
        None
    );
    assert_eq!(
        translator.translate(&locale("zh-TW"), "hello", &[]),
        "traditional"
    );
    assert_eq!(
        translator.translate(&locale("zh-CN"), "welcome", &[]),
        "simplified"
    );

    // Negotiation: zh-TW matches zh-Hant, never bare zh; reverse too.
    let simplified_only =
        LocaleNegotiator::new(vec![locale("en"), locale("zh")], locale("en")).unwrap();
    assert_eq!(simplified_only.match_supported(&locale("zh-TW")), None);
    let traditional =
        LocaleNegotiator::new(vec![locale("en"), locale("zh-Hant")], locale("en")).unwrap();
    assert_eq!(
        traditional.match_supported(&locale("zh-TW")),
        Some(locale("zh-Hant"))
    );
    assert_eq!(traditional.match_supported(&locale("zh-CN")), None);
    assert_eq!(
        traditional.from_accept_language(Some("zh-TW, zh;q=0.9")),
        Some(locale("zh-Hant"))
    );
}

#[test]
fn localized_paths_and_alternates() {
    let routes = LocalizedRoutes::new(supported(), locale("en")).unwrap();
    assert_eq!(
        routes.localize_path("/posts", &locale("fr")).unwrap(),
        "/fr/posts"
    );
    assert_eq!(routes.localize_path("/", &locale("fr")).unwrap(), "/fr");
    assert_eq!(
        routes
            .localize_path("/posts?page=2#top", &locale("fr"))
            .unwrap(),
        "/fr/posts?page=2#top"
    );
    // Localizing an already-localized path replaces the segment.
    assert_eq!(
        routes.switch_locale("/en/posts", &locale("fr")).unwrap(),
        "/fr/posts"
    );
    assert_eq!(
        routes.switch_locale("/posts", &locale("fr")).unwrap(),
        "/fr/posts"
    );
    assert_eq!(
        routes.strip_locale("/fr/posts"),
        Some((locale("fr"), "/posts".to_owned()))
    );

    let hidden = LocalizedRoutes::new(supported(), locale("en"))
        .unwrap()
        .hide_default_locale(true);
    assert_eq!(
        hidden.localize_path("/posts", &locale("en")).unwrap(),
        "/posts"
    );
    assert_eq!(
        hidden.switch_locale("/fr/posts", &locale("en")).unwrap(),
        "/posts"
    );
    assert_eq!(
        hidden.localize_path("/posts", &locale("fr")).unwrap(),
        "/fr/posts"
    );

    let alternates = routes.alternates("/posts", "https://example.com").unwrap();
    assert_eq!(alternates.len(), 4);
    assert_eq!(alternates[0].hreflang, "en");
    assert_eq!(alternates[0].href, "https://example.com/en/posts");
    assert_eq!(alternates[1].href, "https://example.com/fr/posts");
    assert_eq!(alternates[3].hreflang, "x-default");
    assert_eq!(alternates[3].href, "https://example.com/en/posts");
}

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("LOCALIZATION_SUPPORTED", "en,fr,pt-BR")
        .with_env("LOCALIZATION_DEFAULT", "en")
        .with_providers(|providers| {
            providers.add(LocalizationServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/posts", page).middleware(detect_locale);
                route.get("/fr/posts", page).middleware(detect_locale);
            });
        })
        .create()
}

async fn page(request: Request) -> String {
    request
        .extension::<CurrentLocale>()
        .map(|current| current.locale().as_str().to_owned())
        .unwrap_or_default()
}

#[laravel::test(app = create_app)]
async fn middleware_detects_and_reports_the_locale(app: Application) {
    let response = app.get("/fr/posts").await;
    response.assert_status(200);
    assert_eq!(response.text(), "fr");
    response.assert_header("content-language", "fr");
    let cookie = response.header("set-cookie").unwrap().to_owned();
    assert!(cookie.starts_with("locale=fr;"), "cookie was {cookie}");

    let response = app
        .get("/posts")
        .header("accept-language", "pt-BR, en;q=0.5")
        .await;
    assert_eq!(response.text(), "pt-BR");
    response.assert_header("content-language", "pt-BR");
    response.assert_header_missing("set-cookie");

    let response = app.get("/posts").await;
    assert_eq!(response.text(), "en");
}

#[test]
fn localization_service_shares_one_allowlist() {
    let mut localization = Localization::new(supported(), locale("en")).unwrap();
    let mut fr = Catalog::new();
    fr.text("welcome", "Bienvenue").unwrap();
    localization.add_catalog(locale("fr"), fr);
    assert_eq!(localization.supported().len(), 3);
    assert_eq!(
        localization
            .translator()
            .translate(&locale("fr"), "welcome", &[]),
        "Bienvenue"
    );
    assert_eq!(
        localization
            .routes()
            .localize_path("/posts", &locale("fr"))
            .unwrap(),
        "/fr/posts"
    );
}
