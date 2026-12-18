use laravel::config::Section;

/// Configuration for the tags package.
///
/// These settings build the injected [`Tags`](crate::Tags),
/// [`TagTypes`](crate::TagTypes), and
/// [`TaggedQuery`](crate::TaggedQuery) services. Read from the
/// environment when the provider's `config` hook runs. Applications
/// override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct TagsConfig {
    /// The longest tag name accepted, in characters. Values
    /// outside `1..=255` are clamped when the service is built.
    #[env("TAGS_MAX_NAME_CHARS", default = 100)]
    pub max_name_chars: i64,

    /// The most tags of one type one subject may hold. Values
    /// outside `1..=1000` are clamped when the service is built.
    #[env("TAGS_MAX_PER_SUBJECT", default = 100)]
    pub max_tags_per_subject: i64,

    /// The type used when a call names no type. Empty means the
    /// untyped namespace. An invalid value is refused when a call
    /// relies on it, so a configuration typo surfaces instead of
    /// silently tagging into the wrong namespace.
    #[env("TAGS_DEFAULT_TYPE", default = "")]
    pub default_type: String,
}
