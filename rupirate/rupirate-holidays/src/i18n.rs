//! Holiday-name translations.
//!
//! Names ship in English. Five locales have verified translations, taken
//! from the upstream `spatie/holidays` country files: German (`de`),
//! French (`fr`), Dutch (`nl`), Japanese (`ja`), and Greek (`el`).
//! Any other locale falls back to the English name.
//!
//! Lookup is by `(country, key, locale)`: the key is the stable
//! identifier each country table assigns to a holiday (see
//! `countries.rs`), so a translation can never be applied to the wrong
//! holiday. A missing entry means "no translation": the caller keeps
//! the English name.

/// The default locale for a country (the upstream `defaultLocale`).
/// Countries without a translation file default to English.
pub fn default_locale(country: &str) -> &'static str {
    match country {
        "DE" => "de",
        "FR" => "fr",
        "NL" | "BE" => "nl",
        "JP" => "ja",
        "GR" => "el",
        _ => "en",
    }
}

/// Translate a holiday name. Returns `None` when no translation exists
/// for this country, key, and locale (the caller keeps English).
pub fn translate(country: &str, key: &str, locale: &str) -> Option<&'static str> {
    if locale == "en" {
        return None;
    }
    match (country, locale) {
        ("DE", "de") => match key {
            "new-year" => Some("Neujahr"),
            "good-friday" => Some("Karfreitag"),
            "easter-monday" => Some("Ostermontag"),
            "ascension" => Some("Himmelfahrt"),
            "whit-monday" => Some("Pfingstmontag"),
            "labour" => Some("Tag der Arbeit"),
            "unity" => Some("Tag der deutschen Einheit"),
            "repentance" => Some("Buß- und Bettag"),
            "reformation" => Some("Reformationstag"),
            "christmas" => Some("1. Weihnachtstag"),
            "christmas-2" => Some("2. Weihnachtstag"),
            "epiphany" => Some("Heilige Drei Könige"),
            "corpus-christi" => Some("Fronleichnam"),
            "all-saints" => Some("Allerheiligen"),
            "assumption" => Some("Mariä Himmelfahrt"),
            "womens-day" => Some("Internationaler Frauentag"),
            "easter-sunday" => Some("Ostersonntag"),
            "whit-sunday" => Some("Pfingstsonntag"),
            "childrens-day" => Some("Weltkindertag"),
            _ => None,
        },
        ("FR", "fr") => match key {
            "new-year" => Some("Jour de l'An"),
            "easter-monday" => Some("Lundi de Pâques"),
            "labour" => Some("Fête du Travail"),
            "victory" => Some("Victoire 1945"),
            "ascension" => Some("Ascension"),
            "whit-monday" => Some("Lundi de Pentecôte"),
            "bastille" => Some("Fête Nationale"),
            "assumption" => Some("Assomption"),
            "all-saints" => Some("Toussaint"),
            "armistice" => Some("Armistice 1918"),
            "christmas" => Some("Noël"),
            "good-friday" => Some("Vendredi Saint"),
            "st-stephen" => Some("Saint-Étienne"),
            "abolition" => Some("Abolition de l'esclavage"),
            _ => None,
        },
        ("NL", "nl") => match key {
            "new-year" => Some("Nieuwjaarsdag"),
            "good-friday" => Some("Goede Vrijdag"),
            "easter-sunday" => Some("Eerste paasdag"),
            "easter-monday" => Some("Tweede paasdag"),
            "kings-day" => Some("Koningsdag"),
            "ascension" => Some("Hemelvaartsdag"),
            "whit-sunday" => Some("Eerste pinksterdag"),
            "whit-monday" => Some("Tweede pinksterdag"),
            "liberation" => Some("Bevrijdingsdag"),
            "christmas" => Some("Eerste kerstdag"),
            "boxing" => Some("Tweede kerstdag"),
            _ => None,
        },
        ("BE", "nl") => match key {
            "new-year" => Some("Nieuwjaar"),
            "easter-monday" => Some("Paasmaandag"),
            "labour" => Some("Dag van de Arbeid"),
            "ascension" => Some("OLH Hemelvaart"),
            "whit-monday" => Some("Pinkstermaandag"),
            "national-day" => Some("Nationale Feestdag"),
            "assumption" => Some("OLV Hemelvaart"),
            "all-saints" => Some("Allerheiligen"),
            "armistice" => Some("Wapenstilstand"),
            "christmas" => Some("Kerstmis"),
            _ => None,
        },
        ("JP", "ja") => match key {
            "new-year" => Some("元日"),
            "foundation" => Some("建国記念の日"),
            "vernal-equinox" => Some("春分の日"),
            "showa" => Some("昭和の日"),
            "constitution" => Some("憲法記念日"),
            "greenery" => Some("みどりの日"),
            "children" => Some("こどもの日"),
            "autumnal-equinox" => Some("秋分の日"),
            "culture" => Some("文化の日"),
            "labour-thanksgiving" => Some("勤労感謝の日"),
            "emperors-birthday" => Some("天皇誕生日"),
            "mountain" => Some("山の日"),
            "coming-of-age" => Some("成人の日"),
            "respect-aged" => Some("敬老の日"),
            "marine" => Some("海の日"),
            "sports" => Some("スポーツの日"),
            "sports-old" => Some("体育の日"),
            "enthronement" => Some("天皇の即位の日"),
            "enthronement-ceremony" => Some("即位礼正殿の儀の行われる日"),
            "citizens" => Some("国民の休日"),
            "substitute" => Some("振替休日"),
            _ => None,
        },
        ("GR", "el") => match key {
            "new-year" => Some("Πρωτοχρονιά"),
            "epiphany" => Some("Θεοφάνια"),
            "clean-monday" => Some("Καθαρά Δευτέρα"),
            "independence" => Some("25η Μαρτίου"),
            "labour" => Some("Πρωτομαγιά"),
            "good-friday" => Some("Μεγάλη Παρασκευή"),
            "easter-sunday" => Some("Κυριακή του Πάσχα"),
            "easter-monday" => Some("Δευτέρα του Πάσχα"),
            "whit-monday" => Some("Αγίου Πνεύματος"),
            "assumption" => Some("Δεκαπενταύγουστος"),
            "ohi" => Some("28η Οκτωβρίου"),
            "christmas" => Some("Χριστούγεννα"),
            "boxing" => Some("Σύναξη της Θεοτόκου"),
            _ => None,
        },
        _ => None,
    }
}
