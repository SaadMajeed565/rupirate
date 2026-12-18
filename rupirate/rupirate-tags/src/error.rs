//! The typed error every tag operation returns.

use std::fmt;

/// Why a tag operation refused to run, or failed.
///
/// Refusals carry a `422` status when the error reaches a handler
/// with `?`, because they describe input the caller can fix: an
/// empty or oversized tag name, a malformed tag type, too many tags
/// for one subject. `TagNotFound` is `404`, `SlugTaken` is `409`,
/// and `Database` is `500`.
///
/// Nothing is written when a refusal variant is returned. A batch
/// validates every name before it attaches any of them.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum TagsError {
    /// The tag name is empty after trimming, carries control
    /// characters, or slugifies to nothing (punctuation or emoji
    /// only), so it has no stable identity to store.
    #[status(422)]
    InvalidName,

    /// The tag name is longer than the configured character cap.
    #[status(422)]
    NameTooLong {
        /// How many characters the caller gave, after trimming.
        given: usize,
        /// The cap.
        max: usize,
    },

    /// The tag type is not a short lowercase token such as
    /// `category` or `skill-level`. Types are namespaces; a type
    /// carrying spaces, quotes, or SQL never reaches a query.
    #[status(422)]
    InvalidType,

    /// The subject (taggable type or id) is malformed: an empty or
    /// oversized type name, control characters, or a non-positive
    /// id.
    #[status(422)]
    InvalidSubject,

    /// The write would put more tags of one type on one subject
    /// than the cap allows.
    #[status(422)]
    TooManyTags {
        /// How many tags the subject would hold in that type.
        given: usize,
        /// The cap.
        max: usize,
    },

    /// A subject lookup matched more ids than one call returns.
    /// Page the application query instead of widening the filter.
    #[status(422)]
    TooManyResults {
        /// The cap.
        max: usize,
    },

    /// No tag with this id exists.
    #[status(404)]
    TagNotFound {
        /// The id the caller named.
        id: i64,
    },

    /// Renaming a tag would collide with another tag of the same
    /// type: the new name slugifies to a slug already taken there.
    /// Merge the tags explicitly instead of renaming into one.
    #[status(409)]
    SlugTaken {
        /// The slug that is already taken in that type.
        slug: String,
    },

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl fmt::Display for TagsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(formatter, "the tag name is invalid"),
            Self::NameTooLong { given, max } => write!(
                formatter,
                "the tag name is {given} characters; at most {max} are allowed"
            ),
            Self::InvalidType => write!(
                formatter,
                "a tag type is a short lowercase token such as `category`"
            ),
            Self::InvalidSubject => write!(formatter, "the tagged subject is invalid"),
            Self::TooManyTags { given, max } => write!(
                formatter,
                "the subject would hold {given} tags of this type; at most {max} are allowed"
            ),
            Self::TooManyResults { max } => write!(
                formatter,
                "the lookup matched more than {max} subjects; narrow it or page instead"
            ),
            Self::TagNotFound { id } => write!(formatter, "tag {id} does not exist"),
            Self::SlugTaken { slug } => {
                write!(
                    formatter,
                    "a tag with slug `{slug}` already exists in this type"
                )
            }
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for TagsError {}

impl From<laravel::Error> for TagsError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of a tag operation.
pub type TagsResult<T> = Result<T, TagsError>;
