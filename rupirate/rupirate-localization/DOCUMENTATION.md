# rupirate-localization

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Locales](#locales)
- [Catalogs and Translation](#catalogs-and-translation)
- [Plurals](#plurals)
- [Negotiation](#negotiation)
- [Localized URLs](#localized-urls)
- [Alternates](#alternates)
- [The Middleware](#the-middleware)
- [Per-Locale Model Attributes](#per-locale-model-attributes)
  - [Fallback Chains](#fallback-chains)
  - [Reading Translations](#reading-translations)
  - [Writing Translations](#writing-translations)
  - [Query Scopes](#query-scopes)
  - [Caps and Validation](#caps-and-validation)
  - [The TranslationDefaults Service](#the-translationdefaults-service)
- [Configuration](#configuration)
- [Migrating from rupirate-translatable](#migrating-from-rupirate-translatable)
- [API Reference](#api-reference)
  - [Locale and catalogs](#locale-and-catalogs)
  - [Negotiation, URLs, and the service](#negotiation-urls-and-the-service)
  - [Translatable (the `translatable` feature)](#translatable-the-translatable-feature)
- [Limitations](#limitations)
- [License](#license)

## Introduction

You declare the locales your application serves. That list is the allowlist for everything: the URL segment, the locale cookie, and the `Accept-Language` header can only ever select a locale on it, and URL generation refuses any locale off it.

Three concept services share the allowlist through `Localization`. `LocaleNegotiator` chooses the current locale. `LocalizedRoutes` builds localized URLs and `hreflang` alternates. `Translator` reads message catalogs with placeholders, plurals, and fallback.

The running example is a blog serving English, French, and Brazilian Portuguese, with English as the default.

This package translates application messages from catalogs you build in code, and, behind the `translatable` feature, gives models per-locale attributes stored as JSON. One `Locale` type keys both halves: the locale negotiation chooses is the locale catalogs answer in and model fields are read in, with no re-parsing between them.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.7.0", features = ["localization"] }
```

```bash
# Or with cargo:
cargo add rupirate --features localization
```

For per-locale model attributes, enable the translatable feature instead: `features = ["localization_translatable"]` on the facade.

Or install the crate directly:

```toml
[dependencies]
rupirate-localization = "0.4.0"
```

With per-locale model attributes, the direct install is `rupirate-localization = { version = "0.4.0", features = ["translatable"] }`. A plain install touches no database.

Examples use the facade paths (`rupirate::localization::...`). If you installed the crate directly, use `rupirate_localization::...` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-localization = "0.4.0"
# With per-locale model attributes:
# rupirate-localization = { version = "0.4.0", features = ["translatable"] }
```


Register the provider in your application:

```rust
use laravel::Application;
use rupirate::localization::LocalizationServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(LocalizationServiceProvider);
});
```

Declare your locales in the environment:

```bash
LOCALIZATION_SUPPORTED=en,fr,pt-BR
LOCALIZATION_DEFAULT=en
```

A bad list, or a default outside the list, fails the boot with a clear message instead of breaking redirects later. There are no migrations from this package; catalogs live in memory, and translated model fields use JSON columns your own migration creates. With the `translatable` feature the same provider also registers the `TranslationDefaults` service.

## Getting Started

You attach the middleware to the routes that serve pages:

```rust
use rupirate::localization::detect_locale;

route.get("/posts", index).middleware(detect_locale);
route.get("/fr/posts", index).middleware(detect_locale);
route.get("/pt-BR/posts", index).middleware(detect_locale);
```

The handler reads the negotiated locale from the request extension:

```rust
use laravel::http::Request;
use rupirate::localization::CurrentLocale;

async fn index(request: Request) -> String {
    let locale = request
        .extension::<CurrentLocale>()
        .map(|current| current.locale().as_str().to_owned())
        .unwrap_or_else(|| "en".to_owned());
    format!("Serving in {locale}")
}
```

A visit to `/fr/posts` serves French and sets the locale cookie. A visit to `/posts` negotiates from the cookie, then `Accept-Language`, then the default. The response carries `Content-Language` either way.

You build catalogs in code and translate with the current locale:

```rust
use rupirate::localization::{Catalog, Locale, LocalizationResult, Translator};

fn greeting() -> LocalizationResult<String> {
    let mut translator = Translator::new(Locale::parse("en")?);
    let mut fr = Catalog::new();
    fr.text("welcome", "Bienvenue, :name")?;
    translator.add_catalog(Locale::parse("fr")?, fr);
    Ok(translator.translate(&Locale::parse("fr")?, "welcome", &[("name", "Ana")]))
}
// greeting() is "Bienvenue, Ana".
```

## Locales

`Locale` in `src/locale.rs` is a validated, normalized tag: a language, an optional script, an optional region, and optional variants (`de-DE-1996`).

```rust
let locale = Locale::parse("PT_br")?;
assert_eq!(locale.as_str(), "pt-BR");
assert_eq!(locale.language(), "pt");
assert_eq!(locale.region(), Some("BR"));
assert_eq!(locale.parent(), Some(Locale::parse("pt")?));
```

Parsing accepts `-` or `_` and any case, and normalizes to BCP 47 casing, so `PT_br` and `pt-BR` are the same locale. Subtags must arrive in BCP 47 order, language, script, region, variants, and extensions and private use (`en-US-u-ca-buddhist`, `en-x-private`) are refused. Validation is strict because a locale becomes a URL segment, a cookie value, a catalog key, and a JSON key and path segment: slashes, dots, whitespace, quotes, and over-long parts are refused, so a tag can never carry a path traversal or break out of a query. `ancestors` gives the locale and each parent, most specific first; `Locale` serializes as its tag and deserializes through the same validation.

`parent` drops the last subtag structurally. Fallback (`ancestors`, catalogs, negotiation) is script-aware for Chinese: `zh-TW`, `zh-HK`, and `zh-MO` fall back to `zh-Hant`, and `zh-Hant` never falls back to bare `zh`, because `zh` is Simplified Chinese. `zh-Hans-CN` falls back to `zh-Hans`, then `zh`. Do not set a configured fallback of `zh` if Traditional readers must never see Simplified strings. `is_rtl` and `direction` report text direction by language, for the `dir` attribute:

```rust
let dir = Locale::parse("ar")?.direction(); // "rtl"
```

## Catalogs and Translation

A `Catalog` in `src/catalog.rs` holds one locale's messages by dotted key. A `Translator` holds the catalogs and a fallback locale:

```rust
let mut translator = Translator::new(Locale::parse("en")?);
let mut en = Catalog::new();
en.text("welcome", "Welcome, :name")?;
en.text("auth.failed", "These credentials do not match.")?;
translator.add_catalog(Locale::parse("en")?, en);
```

Lookup walks a chain: the requested locale, its parents, the fallback, and the fallback's parents. A `pt-BR` reader gets the `pt` catalog's strings where no `pt-BR` catalog exists, and English where Portuguese has no entry.

```rust
let text = translator.translate(&locale, "welcome", &[("name", "Ana")]);
```

Placeholders are `:name` tokens, substituted in one pass. A replacement value that itself contains `:count` inserts literally and never reaches another placeholder, so user input cannot expand into the message. A placeholder with no replacement stays as written, visible instead of blank.

A missing key returns the key itself, so an untranslated string shows in the interface instead of vanishing. `try_translate` returns `None` when you need to detect the miss, and `has` checks without translating.

**Warning:** Replacement values insert raw. Escape the translated result for HTML the way you escape any string containing user input. The catalog text is yours; the values may not be.

Catalog keys and messages are bounded: keys are at most 255 characters with no whitespace, messages at most 10,000 characters, and a catalog at most 100,000 entries.

## Plurals

A plural message carries a form per CLDR category. `trans_choice` picks the form for a count, in the locale whose catalog answered, and substitutes `:count` for you:

```rust
use rupirate::localization::Message;

let mut en = Catalog::new();
en.insert("apples", Message::plural(":count apple", ":count apples"))?;

let text = translator.trans_choice(&locale, "apples", 5, &[]); // "5 apples"
```

Languages with more forms add them with setters:

```rust
let mut ru = Catalog::new();
ru.insert(
    "apples",
    Message::plural(":count яблоко", ":count яблок").few(":count яблока"),
)?;
```

`Plurals::category` in `src/plurals.rs` implements the CLDR rules for the no-distinction languages (Japanese, Chinese, Korean, and relatives), the zero-and-one languages (French, Portuguese, and relatives), Arabic's six categories, the Slavic one/few/many families, Irish, and Slovenian. Every other language uses the one/other rule. The `other` form is required and answers whenever the chosen category has no form.

## Negotiation

`LocaleNegotiator` in `src/negotiator.rs` chooses a locale from three untrusted sources, in priority order: the first URL path segment, the locale cookie, then `Accept-Language`. The default answers when nothing matches.

```rust
let negotiator = LocaleNegotiator::new(
    vec![Locale::parse("en")?, Locale::parse("fr")?, Locale::parse("pt-BR")?],
    Locale::parse("en")?,
)?;
let negotiated = negotiator.negotiate(
    Some(request.path()),
    request.cookie("locale").as_deref(),
    request.header("accept-language"),
);
```

Every source is checked against the allowlist. A path segment must match a supported tag exactly after normalization: `/fr-CA/posts` does not silently serve `fr` under a URL you never minted. A cookie naming an unsupported or malformed value is ignored, not honored and not an error.

`Accept-Language` ranges are read in quality order. A range with `q=0` is a refusal and is never chosen, `*` accepts the default unless it was refused, and malformed entries are skipped. Matching tries the exact tag, then its fallback parents, then any supported locale with the same language, so `fr-CA` finds `fr`. Chinese matching is script-aware: `zh-TW` finds `zh-Hant`, never bare `zh`. The header is bounded: over 2048 bytes it is ignored whole, and at most 32 ranges are read.

`negotiate` also reports where the locale came from (`LocaleSource`), for logging and for deciding whether to set the cookie.

## Localized URLs

`LocalizedRoutes` in `src/routes.rs` prefixes paths with their locale:

```rust
let routes = LocalizedRoutes::new(supported, Locale::parse("en")?)?;
routes.localize_path("/posts", &Locale::parse("fr")?)?; // "/fr/posts"
routes.switch_locale("/en/posts", &Locale::parse("fr")?)?; // "/fr/posts"
routes.strip_locale("/fr/posts"); // Some((fr, "/posts"))
```

Localizing an already-localized path replaces the segment, so segments never stack. Query and fragment ride along unchanged. The locale must be supported; a URL is never minted for a locale you do not serve.

With `hide_default_locale(true)`, the default locale serves without a prefix: `/posts` is English and `/fr/posts` is French, and switching to English removes the segment. Set it with `LOCALIZATION_HIDE_DEFAULT` when the provider builds the service.

Paths are validated before a segment is added. An absolute URL, a protocol-relative `//host` path, backslashes, control characters, and `..` segments in plain or percent-encoded form are refused:

```rust
routes.localize_path("//evil.example/posts", &fr); // Err(InvalidPath)
routes.localize_path("/%2e%2e/secret", &fr); // Err(InvalidPath)
```

A localized redirect target is therefore always an internal path, rebuilt from validated parts. Build language-switcher links and switch redirects with `switch_locale`, never by concatenating a locale from the request onto a path from the request.

## Alternates

`alternates` builds the `hreflang` set for a page, one entry per supported locale plus `x-default`:

```rust
for alternate in routes.alternates("/posts", "https://example.com")? {
    // <link rel="alternate" hreflang="fr" href="https://example.com/fr/posts">
    println!("{} {}", alternate.hreflang, alternate.href);
}
```

Hand each entry to the framework head builder's `alternate` method, or render the link tags yourself. The base URL must be an `http` or `https` origin with no credentials, query, or fragment; a path prefix such as `https://example.com/app` is kept. Anything else is refused rather than baked into every alternate.

## The Middleware

`detect_locale` in `src/middleware.rs` runs negotiation for a request and stores the result as a `CurrentLocale` extension, replacing anything already there, so a value the client sent can never pose as the detected locale.

The response carries `Content-Language` with the negotiated tag and `Vary: Accept-Language, Cookie`, so caches key on the inputs that chose the language. When the URL named the locale, the middleware sets the locale cookie to remember it. The cookie value is the allowlisted tag itself, never raw client input.

For a service built in code instead of configuration, `detect_locale_with` takes it directly:

```rust
use std::sync::Arc;
use rupirate::localization::{detect_locale_with, Locale, Localization};

let localization = Localization::new(
    vec![Locale::parse("en")?, Locale::parse("fr")?],
    Locale::parse("en")?,
)?;
route.get("/posts", index)
    .middleware(detect_locale_with(Arc::new(localization)));
```

The middleware detects and reports; it does not redirect. Whether `/posts` should redirect to `/en/posts`, serve the negotiated locale in place, or 404 is your routing policy.

## Per-Locale Model Attributes

With the `translatable` feature, `src/translatable/mod.rs` holds the `Translatable` trait, and `src/translatable/options.rs` holds `TranslatableOptions`, the per-model rules. Each translated field is one JSON column holding a locale-to-text object. Add one JSON column per translated field in your migration (`table.json("title");`); the package ships no migrations, because the columns belong to your model. Declare the fields as `Json<TranslationMap>` and implement the trait:

```rust
use laravel::db::Json;
use laravel::model::model;
use rupirate::localization::{Translatable, TranslatableOptions, TranslationMap};

#[model]
pub struct Post {
    pub id: i64,
    pub slug: String,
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

The field list is an allowlist. Only declared attributes can be read or written through this package, by name or otherwise, so a request naming `slug`, `id`, or `password` is refused with `UnknownAttribute` instead of reaching a column. A password-like field name is refused even when declared, so a credential column cannot become translatable by a copy and paste mistake.

Write translations through the accessor, then save:

```rust
post.translations().set("title", "en", "Hello")?;
post.translations().set("title", "pt", "Ola")?;
post.translations().save().await?;
```

Writes are in memory until `save`, which writes only the declared JSON columns, by key, in one update. Persisting the model through the normal update API also works and writes the columns as they stand.

### Fallback Chains

`src/locale.rs` also holds `FallbackChain`, the order locales are tried in when a translation is missing, the same chain message catalogs resolve through. A read for `pt-BR` with a fallback of `en` tries `pt-BR`, then its parent `pt`, then `en`.

Declare one fallback locale on the options, several with an explicit chain, or none:

```rust
// One fallback locale:
TranslatableOptions::create().field(Post::title).fallback_locale("en")

// Several, tried in order:
let chain = FallbackChain::new().with_fallbacks(["es", "en"])?;
TranslatableOptions::create().field(Post::title).fallback_chain(chain)

// Exact locale only, not even the parent:
TranslatableOptions::create().field(Post::title).without_fallback()
```

An empty stored string counts as missing during fallback, so a blank translation falls through to the next locale instead of rendering blank. Exact reads return the stored value as it stands, empty string included.

### Reading Translations

`src/translatable/translations.rs` holds the `Translations` accessor. The trait carries the common reads directly:

```rust
post.translation("title", "fr")?;        // fallback chain applies
post.translation_exact("title", "fr")?;  // exactly fr, or None
post.has_translation("title", "fr")?;    // reachable through the chain
```

Every read names its locale. There is no magic attribute access and no ambient current locale, so which language answered is never a guess. The negotiated `Locale` from the request extension works as-is: `post.translation("title", current.locale().as_str())`.

The accessor carries the wider reads:

```rust
let mut translations = post.translations();
translations.get_or("title", "fr", "Untitled")?;
translations.all("title")?;              // every locale, normalized keys
translations.locales("title")?;          // [en, pt]
translations.missing_locales("title", &["en", "fr", "es"])?;
post.translations_for_locale("fr")?;     // every attribute, resolved
```

`missing_locales` is the completeness check behind a translation dashboard. Fallback does not count there: a `pt-BR` reader served by `pt` still shows `pt-BR` as missing, which is the point of the report.

`translations_for_locale` returns every declared attribute resolved for one locale, with `None` where the chain finds nothing. That is the shape an API response or a template wants.

### Writing Translations

```rust
let mut translations = post.translations();
translations.set("title", "fr", "Bonjour")?;
translations.set_many("title", [("de", "Hallo"), ("es", "Hola")])?;
translations.replace("title", [("en", "Only English now")])?;
translations.save().await?;
```

`set_many` and `replace` are atomic: every entry validates before any applies, so a batch with one bad locale writes nothing. A locale named twice in one batch, under any casing, is refused.

Removing translations:

```rust
translations.forget("title", "fr")?;   // one locale, one field
translations.forget_all("title")?;     // every locale, one field
translations.forget_locale("fr")?;     // one locale, every field
translations.save().await?;
```

`forget_locale` is how you retire a language from a row. Each removal returns whether, or how much, was stored.

**Warning:** `save` refuses when the row no longer exists, and when the stored data is invalid. A row deleted behind the model's back, or JSON written around this package, surfaces as an error instead of a silent success.

### Query Scopes

`src/translatable/query.rs` holds `TranslatedQuery`, the database scopes. Start from `Post::translated()`:

```rust
let translated = Post::translated().where_locale("title", "pt")?.get().await?;
let queue = Post::translated().where_missing_locale("title", "pt")?.get().await?;
let either = Post::translated().where_locales("title", &["pt", "fr"])?.get().await?;
let exact = Post::translated()
    .where_translation("title", "en", "Hello")?
    .get()
    .await?;
let search = Post::translated()
    .where_translation_contains("title", "en", "hello")?
    .get()
    .await?;
let ordered = Post::translated()
    .order_by_translation("title", "en")?
    .get()
    .await?;
```

| Scope | Matches |
| --- | --- |
| `where_locale(attribute, locale)` | A non-empty translation for exactly that locale |
| `where_locales(attribute, locales)` | A non-empty translation for any of the locales |
| `where_missing_locale(attribute, locale)` | No translation, or an empty one, for that locale |
| `where_translation(attribute, locale, value)` | The translation equals the value |
| `where_translation_contains(attribute, locale, needle)` | The translation contains the needle as a substring |
| `order_by_translation(attribute, locale)` | Orders by that locale's translation, ascending |
| `order_by_translation_desc(attribute, locale)` | Orders by that locale's translation, descending |

Scopes match the exact stored locale. Fallback is a read policy for one row, and a scope that silently matched fallback locales would return rows you did not ask for. Query each locale you mean.

The attribute is checked against the declared allowlist and the locale against the strict locale shape before a JSON path is built, and the compared value is always a bound parameter. In `where_translation_contains`, the needle is escaped before it becomes a `LIKE` pattern, so `%` and `_` match literally. Case sensitivity follows your database's `LIKE`.

Scopes compose with the framework builder through `into_builder`, so pagination, further filters, and aggregates keep working:

```rust
let posts = Post::translated()
    .where_locale("title", "en")?
    .into_builder()
    .filter(Post::slug.eq("hello".to_string()))
    .get()
    .await?;
```

### Caps and Validation

Two caps bound what a write can store. Both are options on the model, with defaults that fit an article body and a long language list:

```rust
TranslatableOptions::create()
    .field(Post::title)
    .max_value_bytes(65_536)       // one translation value, in bytes
    .max_locales_per_field(100)    // locales one field may hold
```

A value over the cap, a value carrying a NUL byte, or a write that would pass the locale cap is refused before anything changes. Rewriting an existing locale at the cap is fine. Batches are bounded while they are read, scope locale lists hold at most 100 locales, and a search value longer than the write cap is refused, so one call cannot push unbounded work into memory or a query.

Stored data can bypass this package: a query update, an import, a manual edit. Reads tolerate it, matching keys by parsed locale so a stored `EN` answers a read for `en`, and ignoring keys that are not locales. Validation reports it:

```rust
post.validate_translations()?;
```

Call that from an `updating` hook to refuse rows whose JSON was written around the accessor. `save` runs the same check, so invalid stored data cannot be laundered into canonical form silently; fix it explicitly with `replace` first.

One locale stored under two keys (`en` and `EN`) is invalid stored data too: validation reports it instead of silently merging on save. Options themselves validate too. No fields, a duplicated field, the key column, a timestamp column, a password-like field, a zero cap, or an invalid fallback locale each fail with `InvalidConfiguration` on first use. Call `validate` on the options in a test to catch a bad declaration early.

### The TranslationDefaults Service

Code that builds options at runtime, such as an admin screen editing several models the same way, injects `TranslationDefaults` instead of repeating configuration:

```rust
let options = defaults.options::<Post>()?.field(Post::title);
```

The provider registers the service from the `translatable_*` fields of `LocalizationConfig`. An invalid configured fallback locale fails when options are built, so a configuration typo surfaces instead of silently changing reads. Models do not use this service: their options carry their own settings, so two models can fall back differently.

## Configuration

| Environment variable | Default | What it does |
| --- | --- | --- |
| `LOCALIZATION_SUPPORTED` | `en` | Supported locales, comma-separated. The allowlist for every source. |
| `LOCALIZATION_DEFAULT` | `en` | Locale used when nothing matches. Must be supported. |
| `LOCALIZATION_FALLBACK` | (default locale) | Fallback locale for message lookup. |
| `LOCALIZATION_HIDE_DEFAULT` | `false` | Serve the default locale without a URL prefix. |
| `LOCALIZATION_COOKIE` | `locale` | Cookie that remembers the locale. Empty disables it. |
| `LOCALIZATION_TRANSLATABLE_FALLBACK` | `en` | Fallback locale for translatable options built by the injected `TranslationDefaults` service. Empty means no fallback locale; parents still apply. `translatable` feature only. |
| `LOCALIZATION_TRANSLATABLE_MAX_VALUE_BYTES` | `65536` | Largest translation value one write may store, for service-built options. `translatable` feature only. |
| `LOCALIZATION_TRANSLATABLE_MAX_LOCALES` | `100` | Most locales one field may hold, for service-built options. `translatable` feature only. |

Configuration names locales; it does not carry translations. Catalogs are added in code with `Localization::add_catalog` or on a `Translator` of your own. A model's own `TranslatableOptions` carry their own settings and do not read this configuration; only options built through `TranslationDefaults` use the `LOCALIZATION_TRANSLATABLE_*` values.

## Migrating from rupirate-translatable

`rupirate-translatable` folded into this crate as the `translatable` feature in 0.2.0. There is one `Locale`, one error type, one config, and one provider now. Model columns and the stored JSON shape are unchanged, and stored keys that are real locale tags, variants such as `de-DE-1996` included, keep working.

| Before | After |
| --- | --- |
| `rupirate-translatable = "0.1"` | `rupirate-localization = { version = "0.4.0", features = ["translatable"] }` |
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

## API Reference

### Locale and catalogs

| Type or method | What it does |
|---|---|
| `Locale::parse(tag)` | Validate and normalize a tag. `as_str`, `language`, `region`, `parent`, `ancestors`, `is_rtl`, and `direction` read it back. |
| `FallbackChain::to(locale)` / `with_fallbacks([...])` / `disabled()` | The order locales are tried in when a translation is missing. |
| `Catalog::new()` / `text(key, value)` / `insert(key, message)` | Build one locale's messages. |
| `Message::text(..)` / `Message::plural(one, other)` | A plain message, or a plural message with `zero`, `two`, `few`, and `many` setters. |
| `Translator::new(fallback)` / `add_catalog(locale, catalog)` | Hold the catalogs and the fallback locale. |
| `translate(locale, key, replacements)` / `try_translate(..)` / `has(locale, key)` | Look a message up, with `:name` placeholders. |
| `trans_choice(locale, key, count, replacements)` | Pick the plural form for a count. |
| `Plurals::category(locale, count)` | The CLDR plural category for a count. |

### Negotiation, URLs, and the service

| Type or method | What it does |
|---|---|
| `LocaleNegotiator::new(supported, default)` / `negotiate(path, cookie, header)` | Choose the current locale from the three sources. |
| `LocalizedRoutes::new(supported, default)` | Build localized URLs over the same allowlist. |
| `localize_path(path, locale)` / `switch_locale(path, locale)` / `strip_locale(path)` | Prefix, switch, and strip the locale segment. |
| `alternates(path, base_url)` | The `hreflang` set, plus `x-default`. |
| `Localization::new(supported, default)` / `from_config(&config)` | The assembled service: `negotiator()`, `routes()`, `translator()`, `add_catalog(..)`. |
| `detect_locale` / `detect_locale_with(service)` | Middleware storing a `CurrentLocale` extension. |
| `LocalizationConfig` / `LocalizationError` | The `LOCALIZATION_*` section and the error type. |

### Translatable (the `translatable` feature)

| Type or method | What it does |
|---|---|
| `Translatable` | The model trait: `translatable_options()`, `translations()`, `translation(..)`, `translation_exact(..)`, `has_translation(..)`, `translations_for_locale(..)`, `validate_translations()`, `translated()`. |
| `TranslatableOptions::create().field(column)` | Declare fields, fallback, and write caps. |
| `Translations` | The accessor: `get`, `get_exact`, `get_or`, `has`, `all`, `locales`, `missing_locales`, `set`, `set_many`, `replace`, `forget`, `forget_all`, `forget_locale`, `validate`, `save`. |
| `TranslatedQuery` | The scopes: `where_locale`, `where_locales`, `where_missing_locale`, `where_translation`, `where_translation_contains`, `order_by_translation`, `order_by_translation_desc`, `into_builder`, `get`, `first`. |
| `TranslationDefaults` | Service-built options from configuration. |
| `TranslationMap` | The stored shape: a locale-to-text map in a JSON column. |

## Limitations

- Catalogs are built in code. There is no `lang/` directory loader; load your files however you like and hand the entries to a `Catalog`.
- Locale tags cover language, script, region, and variants. Extensions and private use (`en-US-u-ca-buddhist`, `en-x-private`) are refused.
- Translated values are text. Numbers, dates, and structured values per locale are your own columns, not translations.
- Query scopes match the exact stored locale, never a fallback locale.
- Writes through a query (`update`, `insert`, `upsert`) write the JSON columns as given and run no validation from this package.
- `save` writes the whole JSON column, so two writers saving the same row race last-writer-wins. Reload before saving when editors overlap.
- Ordering by a translation puts rows without that locale wherever your database puts NULL values.
- Plural rules cover the CLDR categories for the listed language families; unlisted languages use the one/other rule.
- The middleware detects and reports the locale. It does not redirect unprefixed URLs to prefixed ones; that policy belongs to your routes.
- Date, number, and currency formatting are not included. This package decides and carries the locale; formatting belongs to the code that renders.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-localization/LICENSE).
