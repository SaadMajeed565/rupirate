use laravel::config::Section;

/// Configuration for the localization package.
///
/// These settings build the injected
/// [`Localization`](crate::Localization) service the
/// [`detect_locale`](crate::detect_locale) middleware uses, and —
/// with the `translatable` feature — the
/// `TranslationDefaults` service for per-locale model attributes.
/// Read from the environment when the provider's `config` hook
/// runs. Applications override it in `src/config/` like any other
/// section. A bad locale list fails the boot with a clear message
/// instead of breaking redirects later.
#[derive(Clone, Section)]
pub struct LocalizationConfig {
    /// The supported locales, comma-separated, such as
    /// `en,fr,pt-BR`. This list is the allowlist every path
    /// segment, cookie, and header is checked against. Empty
    /// inherits the framework app locale (`APP_LOCALE`, Laravel
    /// Rust 0.5) as the only supported locale.
    #[env("LOCALIZATION_SUPPORTED", default = "")]
    pub supported: String,

    /// The default locale, used when nothing matches. It must be
    /// one of the supported locales. Empty inherits the framework
    /// app locale (`APP_LOCALE`).
    #[env("LOCALIZATION_DEFAULT", default = "")]
    pub default: String,

    /// The fallback locale for message lookup. Empty inherits
    /// the framework fallback locale (`APP_FALLBACK_LOCALE`),
    /// then the default locale. It does not need to be supported; a
    /// catalog can exist for a locale no URL serves.
    #[env("LOCALIZATION_FALLBACK", default = "")]
    pub fallback: String,

    /// Serve the default locale without a URL prefix: `/posts`
    /// is the default language, `/fr/posts` is French.
    #[env("LOCALIZATION_HIDE_DEFAULT", default = false)]
    pub hide_default_locale: bool,

    /// The cookie that remembers a visitor's locale. The
    /// middleware reads it during negotiation and sets it when
    /// the URL names a locale. Empty disables the cookie source.
    #[env("LOCALIZATION_COOKIE", default = "locale")]
    pub cookie: String,

    /// The locale a translatable model read falls back to when
    /// the requested locale (and its parents) has no translation,
    /// for options built by the `TranslationDefaults` service. An
    /// empty value means no fallback locale: parents still apply.
    /// A model's own options carry their own settings and do not
    /// read this. Only used with the `translatable` feature.
    #[env("LOCALIZATION_TRANSLATABLE_FALLBACK", default = "en")]
    pub translatable_fallback_locale: String,

    /// The largest translation value, in bytes, one write may
    /// store, for service-built options. The cap bounds what a
    /// single request can push into a JSON column. Only used
    /// with the `translatable` feature.
    #[env("LOCALIZATION_TRANSLATABLE_MAX_VALUE_BYTES", default = 65536)]
    pub translatable_max_value_bytes: usize,

    /// The most locales one translated field may hold, for
    /// service-built options. The cap bounds the size of a
    /// translated column no matter how many locales a request
    /// names. Only used with the `translatable` feature.
    #[env("LOCALIZATION_TRANSLATABLE_MAX_LOCALES", default = 100)]
    pub translatable_max_locales: usize,
}
