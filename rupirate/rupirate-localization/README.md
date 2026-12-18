# rupirate-localization

The app in more than one language, for Laravel Rust: app translations, locale negotiation, localized URLs, and per-locale model attributes.

You declare the locales your application serves, and that list is the allowlist everything checks against: the URL segment, the locale cookie, and the `Accept-Language` header can only ever select a locale on it. Message catalogs carry your strings with placeholders and plural forms, paths gain a locale prefix (`/fr/posts`), and every page can advertise its `hreflang` alternates. With the `translatable` feature, models carry per-locale attributes stored as JSON, read and written through an explicit accessor that names the locale every time. One `Locale` type keys all of it, so the locale a request negotiates is the locale catalogs answer in and model fields are read in. It is built in the shape of `mcamara/laravel-localization`, PHP Laravel's `lang/` files, and `spatie/laravel-translatable`, rebuilt natively in Rust. It is not affiliated with Laravel or Spatie.

## Features

- Validated, normalized locale tags (`pt-BR`, `zh-Hant-TW`, `de-DE-1996`) with parents, regions, and text direction.
- Message catalogs with `:name` placeholders, CLDR plural categories, and a fallback chain (`pt-BR`, then `pt`, then the fallback locale).
- Negotiation from URL segment, cookie, and `Accept-Language` with quality values, always against the supported allowlist.
- Localized URL generation and locale switching, with an optional unprefixed default locale.
- `hreflang` alternates for every locale plus `x-default`.
- A `detect_locale` middleware that stores the current locale on the request and answers with `Content-Language`.
- With the `translatable` feature: translated model fields declared with typed columns (only declared attributes are readable or writable, so a request naming `password` is refused), explicit `translations().get("title", "pt-BR")` reads with fallback, atomic batch writes, completeness checks, database query scopes (`where_locale`, `where_translation`, `order_by_translation`), write caps, and stored-data validation. The feature pulls in the framework database layer; a plain install touches no database.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["localization"] }
```

```bash
# Or with cargo:
cargo add rupirate --features localization
```

Examples use the facade paths (`rupirate::localization::`). If you installed the crate directly, use `rupirate_localization::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-localization = "0.2.0"
# With per-locale model attributes:
# rupirate-localization = { version = "0.2.0", features = ["translatable"] }
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-localization = { path = "../rupirate-localization" }
```

Register the provider and declare your locales:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::localization::LocalizationServiceProvider);
})
```

```bash
LOCALIZATION_SUPPORTED=en,fr,pt-BR
LOCALIZATION_DEFAULT=en
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package. Attach the middleware to the routes that serve pages:

```rust
use rupirate::localization::detect_locale;

route.get("/posts", index).middleware(detect_locale);
route.get("/fr/posts", index).middleware(detect_locale);
```

The handler reads the negotiated locale from the request and translates with it:

```rust
use rupirate::localization::{Catalog, CurrentLocale, Locale, Translator};

let mut translator = Translator::new(Locale::parse("en")?);
let mut fr = Catalog::new();
fr.text("welcome", "Bienvenue, :name")?;
translator.add_catalog(Locale::parse("fr")?, fr);

async fn index(request: Request) -> String {
    let locale = &request.extension::<CurrentLocale>().unwrap().0;
    translator.translate(locale, "welcome", &[("name", "Ana")])
}
```

Localized links and alternates come from `LocalizedRoutes`; see the full guide.

With the `translatable` feature, a model declares its translated fields as JSON columns:

```rust
use laravel::db::Json;
use laravel::model::model;
use rupirate::localization::{Translatable, TranslatableOptions, TranslationMap};

#[model]
pub struct Post {
    pub id: i64,
    pub title: Json<TranslationMap>,
    pub body: Json<TranslationMap>,
}

impl Translatable for Post {
    fn translatable_options() -> TranslatableOptions<Self> {
        TranslatableOptions::create()
            .field(Post::title)
            .field(Post::body)
            .fallback_locale("en")
    }
}
```

Add one JSON column per translated field in your migration; the package ships no migrations, because the columns belong to your model. Write translations, save them, and read them back by locale — the negotiated `Locale` from the request works as-is:

```rust
post.translations().set("title", "en", "Hello")?;
post.translations().set("title", "pt", "Ola")?;
post.translations().save().await?;

post.translation("title", "pt-BR")?; // Some("Ola"), through the parent
post.translation("title", "fr")?;    // Some("Hello"), through the fallback

// Rows still missing a Portuguese title:
let queue = Post::translated()
    .where_missing_locale("title", "pt")?
    .get()
    .await?;
```

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `LOCALIZATION_SUPPORTED` | `en` | Supported locales, comma-separated. The allowlist for every source. |
| `LOCALIZATION_DEFAULT` | `en` | Locale used when nothing matches. Must be supported. |
| `LOCALIZATION_FALLBACK` | (default locale) | Fallback locale for message lookup. |
| `LOCALIZATION_HIDE_DEFAULT` | `false` | Serve the default locale without a URL prefix. |
| `LOCALIZATION_COOKIE` | `locale` | Cookie that remembers the locale. Empty disables it. |
| `LOCALIZATION_TRANSLATABLE_FALLBACK` | `en` | Fallback locale for translatable options built by the injected `TranslationDefaults` service. Empty means no fallback locale. `translatable` feature only. |
| `LOCALIZATION_TRANSLATABLE_MAX_VALUE_BYTES` | `65536` | Largest translation value one write may store, for service-built options. `translatable` feature only. |
| `LOCALIZATION_TRANSLATABLE_MAX_LOCALES` | `100` | Most locales one field may hold, for service-built options. `translatable` feature only. |

A model's own `TranslatableOptions` carry their own settings and do not read this configuration.

## Migrating from rupirate-translatable

`rupirate-translatable` folded into this crate as the `translatable` feature in 0.2.0; there is one `Locale`, one error type, one config, and one provider now. Model columns and the stored JSON shape are unchanged, and stored keys that are real locale tags — variants such as `de-DE-1996` included — keep working.

| Before | After |
| --- | --- |
| `rupirate-translatable = "0.1"` | `rupirate-localization = { version = "0.2", features = ["translatable"] }` |
| `rupirate_translatable::` imports | `rupirate_localization::` |
| `TranslatableError` / `TranslatableResult` | `LocalizationError` / `LocalizationResult` |
| `InvalidOptions(..)` | `InvalidConfiguration(..)` |
| `InvalidLocale { locale }` | `InvalidLocale { value }` |
| `TranslatableServiceProvider` | `LocalizationServiceProvider` (registers `TranslationDefaults` too) |
| `TranslatableConfig` | `LocalizationConfig` (`TranslationDefaults::from_config` takes it) |
| `TRANSLATABLE_FALLBACK_LOCALE` | `LOCALIZATION_TRANSLATABLE_FALLBACK` |
| `TRANSLATABLE_MAX_VALUE_BYTES` | `LOCALIZATION_TRANSLATABLE_MAX_VALUE_BYTES` |
| `TRANSLATABLE_MAX_LOCALES` | `LOCALIZATION_TRANSLATABLE_MAX_LOCALES` |

One stored-data note: locale keys must now be well-formed BCP 47 in subtag order (language, script, region, variants). Nonsense keys the old permissive parser accepted, such as `en-foo` or `en-US-Latn`, fail validation as `InvalidStoredData`; rename them before upgrading.

Localization users upgrading from 0.1: `Locale` now accepts variant subtags, `LocalizationError` gained the translatable variants (exhaustive matches need the new arms) and no longer implements `PartialEq`/`Eq`, and `LocalizationConfig` gained the `translatable_*` fields.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-localization/DOCUMENTATION.md) for the full guide: locales, catalogs and plurals, negotiation, localized URLs, alternates, the middleware, and per-locale model attributes.

## Limitations

- Catalogs are built in code. There is no `lang/` directory loader; load your files however you like and hand the entries to a `Catalog`.
- Locale tags cover language, script, region, and variants. Extensions and private use (`en-US-u-ca-buddhist`, `en-x-private`) are refused.
- Plural rules cover the CLDR categories for the listed language families; unlisted languages use the one/other rule.
- The middleware detects and reports the locale. It does not redirect unprefixed URLs to prefixed ones; that policy belongs to your routes.
- Translated values are text. Numbers, dates, and structured values per locale are your own columns, not translations.
- Query scopes match the exact stored locale. Fallback is a read policy for one row, so a scope never silently matches a fallback locale.
- Writes through a query (`update`, `insert`, `upsert`) write the JSON columns as given and run no validation from this package. Call `validate_translations` from an `updating` hook when that matters.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-localization/LICENSE).
