use rupirate_localization::{Catalog, Locale, Translator};
#[test]
fn replacement_amplification_bounded() {
    let mut cat = Catalog::new();
    cat.text("k", ":name ".repeat(1_000)).unwrap();
    let mut tr = Translator::new(Locale::parse("en").unwrap());
    tr.add_catalog(Locale::parse("en").unwrap(), cat);
    let out = tr.translate(
        &Locale::parse("en").unwrap(),
        "k",
        &[("name", &"x".repeat(100_000))],
    );
    assert!(out.len() <= 200_000, "{}", out.len());
}

#[test]
fn trans_choice_huge_replacement_bounded() {
    use rupirate_localization::Message;
    let mut cat = Catalog::new();
    cat.insert("k", Message::plural(":name one", ":name many"))
        .unwrap();
    let mut tr = Translator::new(Locale::parse("en").unwrap());
    tr.add_catalog(Locale::parse("en").unwrap(), cat);
    let huge = "x".repeat(5_000_000);
    let out = tr.trans_choice(&Locale::parse("en").unwrap(), "k", 5, &[("name", &huge)]);
    assert!(out.len() <= 100_000, "{}", out.len());
}
