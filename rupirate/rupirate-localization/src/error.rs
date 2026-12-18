//! The typed error localization operations return.

use std::fmt;

/// Why a localization operation refused to run, or failed.
///
/// One error type for the whole package: catalogs, negotiation,
/// URLs, and (with the `translatable` feature) per-locale model
/// attributes. The refusal variants carry a `422` status when the
/// error reaches a handler with `?`, because they describe input
/// the caller can fix: a malformed locale, an attribute the model
/// never declared translatable, a value over the size cap.
/// `InvalidConfiguration` and `Database` are `500`: programming or
/// infrastructure failures, not request failures. These refusals
/// are caught when a locale, catalog, URL, or translation is
/// built, not at render time: a bad supported-locale list fails at
/// startup instead of sending a broken redirect later.
///
/// Nothing is written when a refusal variant is returned. A batch
/// translation write validates every entry before it applies any
/// of them.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum LocalizationError {
    /// The value is not a well-formed locale tag such as `en`,
    /// `pt-BR`, or `zh-Hant-TW`. Locales become URL segments,
    /// cookie values, JSON object keys, and JSON path segments in
    /// queries, so they are validated strictly: a locale carrying
    /// quotes, arrows, dots, or SQL never reaches a query.
    #[status(422)]
    InvalidLocale {
        /// The refused value, truncated for display.
        value: String,
    },

    /// The locale is well-formed but not in the supported list.
    /// URL generation refuses it rather than minting a link to a
    /// locale the application does not serve.
    #[status(422)]
    UnsupportedLocale {
        /// The refused locale tag.
        value: String,
    },

    /// The configuration or declared options are inconsistent: the
    /// supported list is empty, the default locale is not in it, a
    /// model declares no translatable fields or declares one
    /// twice, the key column is declared translatable, a
    /// password-like field name, or a zero cap. A programming
    /// error, caught before any query.
    #[status(500)]
    InvalidConfiguration(String),

    /// A catalog key or message is empty, over-long, or carries
    /// control characters.
    #[status(422)]
    InvalidMessage {
        /// Which part was refused, such as `catalog key`.
        label: &'static str,
    },

    /// A path cannot be localized: it is an absolute URL, a
    /// protocol-relative `//host` path, carries backslashes or
    /// control characters, or contains a `..` segment. Localizing
    /// it could mint an open redirect or escape the site root.
    #[status(422)]
    InvalidPath,

    /// A base URL for alternates is not an `http` or `https`
    /// origin, or carries credentials, a query, or a fragment.
    #[status(422)]
    InvalidBaseUrl,

    /// The attribute is not in the model's declared translatable
    /// fields. Only declared fields are readable or writable
    /// through this package, so a request naming `password` or any
    /// other column is refused instead of translated.
    #[status(422)]
    UnknownAttribute {
        /// The attribute the caller asked for.
        attribute: String,
    },

    /// A translation value is over the byte cap, or contains a NUL
    /// byte. The cap bounds what one request can push into a JSON
    /// column.
    #[status(422)]
    ValueTooLarge {
        /// The attribute being written.
        attribute: String,
        /// How many bytes the value carries.
        bytes: usize,
        /// The cap.
        max: usize,
    },

    /// The write would put more locales on one field than the cap
    /// allows.
    #[status(422)]
    TooManyLocales {
        /// The attribute being written.
        attribute: String,
        /// How many locales the field would hold.
        given: usize,
        /// The cap.
        max: usize,
    },

    /// A batch write named the same locale twice (after
    /// normalization, so `en` and `EN` collide).
    #[status(422)]
    DuplicateLocale {
        /// The duplicated locale, normalized.
        locale: String,
    },

    /// The row being saved no longer exists. `save_translations`
    /// updates by key and refuses to report success for a row that
    /// was deleted behind the model's back.
    #[status(422)]
    RowMissing {
        /// The model key, as text.
        key: String,
    },

    /// Stored data failed validation: a JSON key that is not a
    /// locale, an oversized stored value. This is data that
    /// bypassed this package on its way in.
    #[status(422)]
    InvalidStoredData(String),

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl fmt::Display for LocalizationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidLocale { value } => {
                write!(formatter, "`{value}` is not a valid locale tag")
            }
            Self::UnsupportedLocale { value } => {
                write!(formatter, "locale `{value}` is not supported")
            }
            Self::InvalidConfiguration(message) => {
                write!(formatter, "invalid localization configuration: {message}")
            }
            Self::InvalidMessage { label } => write!(formatter, "the {label} is invalid"),
            Self::InvalidPath => write!(formatter, "the path cannot be localized"),
            Self::InvalidBaseUrl => write!(formatter, "the base URL is invalid"),
            Self::UnknownAttribute { attribute } => write!(
                formatter,
                "`{attribute}` is not a declared translatable attribute"
            ),
            Self::ValueTooLarge {
                attribute,
                bytes,
                max,
            } => write!(
                formatter,
                "the translation for `{attribute}` is {bytes} bytes; at most {max} are allowed"
            ),
            Self::TooManyLocales {
                attribute,
                given,
                max,
            } => write!(
                formatter,
                "`{attribute}` would hold {given} locales; at most {max} are allowed"
            ),
            Self::DuplicateLocale { locale } => {
                write!(
                    formatter,
                    "the write names locale `{locale}` more than once"
                )
            }
            Self::RowMissing { key } => {
                write!(formatter, "row `{key}` no longer exists")
            }
            Self::InvalidStoredData(message) => {
                write!(formatter, "stored translation data is invalid: {message}")
            }
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for LocalizationError {}

impl From<laravel::Error> for LocalizationError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of a localization operation.
pub type LocalizationResult<T> = Result<T, LocalizationError>;

/// Truncate a refused value for an error message, so a megabyte
/// of hostile header cannot ride into a log line whole.
pub(crate) fn truncate(value: &str) -> String {
    const MAX: usize = 64;
    if value.chars().count() <= MAX {
        value.to_owned()
    } else {
        let mut truncated: String = value.chars().take(MAX).collect();
        truncated.push_str("...");
        truncated
    }
}
