//! The typed error every comment operation returns.

use std::fmt;

use crate::comment::CommentStatus;

/// Why a comment operation refused to run, or failed.
///
/// Refusals carry the status a handler should answer with: `422`
/// for input the caller can fix, `403` when the policy refuses the
/// actor, `404` for a comment that does not exist, `409` for a
/// state conflict such as an illegal moderation transition. A
/// database failure keeps its `500`.
///
/// Nothing is written when a refusal variant is returned.
#[derive(Debug, Clone, laravel::errors::Status)]
pub enum CommentsError {
    /// The body is empty after trimming, or only whitespace.
    #[status(422)]
    EmptyBody,

    /// The body is longer than the configured cap, in characters.
    #[status(422)]
    BodyTooLong {
        /// How many characters the caller gave.
        given: usize,
        /// The configured cap.
        max: usize,
    },

    /// The body carries control characters other than tab and
    /// newlines. Escape sequences forge terminal and log output,
    /// so they never store.
    #[status(422)]
    BodyControlCharacters,

    /// A type name (commentable or author) or a guest name is
    /// empty, too long, or carries control characters.
    #[status(422)]
    InvalidName {
        /// Which name was refused, such as `author type`.
        label: &'static str,
    },

    /// Guest comments are disabled and the author is a guest.
    #[status(403)]
    GuestsNotAllowed,

    /// Reactions are disabled in configuration.
    #[status(403)]
    ReactionsDisabled,

    /// The reaction name is not a short lowercase token such as
    /// `like` or `heart`.
    #[status(422)]
    InvalidReaction,

    /// One author already holds the maximum distinct reactions on
    /// this comment.
    #[status(422)]
    TooManyReactions {
        /// The per-author, per-comment cap.
        max: usize,
    },

    /// No comment with this id exists.
    #[status(404)]
    NotFound {
        /// The id the caller asked for.
        id: i64,
    },

    /// The parent comment cannot take replies: it belongs to a
    /// different subject, is not approved, or is deleted. The
    /// reply is refused rather than attached somewhere the reader
    /// cannot see it.
    #[status(422)]
    ParentNotAvailable {
        /// The parent id the caller named.
        parent_id: i64,
    },

    /// The reply would nest deeper than the configured cap.
    #[status(422)]
    TooDeep {
        /// The depth the reply would sit at. A root comment is 0.
        depth: i64,
        /// The configured cap.
        max_depth: i64,
    },

    /// The spam or rate gate refused the comment outright.
    #[status(422)]
    RejectedByGate {
        /// The gate's reason, safe to show the author.
        reason: String,
    },

    /// The policy refused this actor for this comment.
    #[status(403)]
    Forbidden,

    /// The moderation state machine does not allow this move,
    /// such as approving a comment marked spam without sending it
    /// back through review first.
    #[status(409)]
    InvalidTransition {
        /// The status the comment is in.
        from: CommentStatus,
        /// The status the caller asked for.
        to: CommentStatus,
    },

    /// The comment is already soft-deleted.
    #[status(409)]
    AlreadyDeleted {
        /// The comment id.
        id: i64,
    },

    /// The comment is not soft-deleted, so it cannot be restored.
    #[status(409)]
    NotDeleted {
        /// The comment id.
        id: i64,
    },

    /// The database query failed.
    #[status(500)]
    Database(laravel::Error),
}

impl fmt::Display for CommentsError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyBody => write!(formatter, "the comment body must not be empty"),
            Self::BodyTooLong { given, max } => write!(
                formatter,
                "the comment body is {given} characters; at most {max} are allowed"
            ),
            Self::BodyControlCharacters => {
                write!(
                    formatter,
                    "the comment body must not contain control characters"
                )
            }
            Self::InvalidName { label } => write!(formatter, "the {label} is invalid"),
            Self::GuestsNotAllowed => write!(formatter, "guest comments are not allowed"),
            Self::ReactionsDisabled => write!(formatter, "reactions are disabled"),
            Self::InvalidReaction => write!(
                formatter,
                "a reaction is a short lowercase token such as `like`"
            ),
            Self::TooManyReactions { max } => write!(
                formatter,
                "one author may hold at most {max} reactions on a comment"
            ),
            Self::NotFound { id } => write!(formatter, "comment {id} does not exist"),
            Self::ParentNotAvailable { parent_id } => {
                write!(formatter, "comment {parent_id} cannot take replies here")
            }
            Self::TooDeep { depth, max_depth } => write!(
                formatter,
                "a reply at depth {depth} exceeds the maximum depth {max_depth}"
            ),
            Self::RejectedByGate { reason } => write!(formatter, "{reason}"),
            Self::Forbidden => write!(formatter, "you may not do that to this comment"),
            Self::InvalidTransition { from, to } => write!(
                formatter,
                "a {} comment cannot become {} directly",
                from.as_str(),
                to.as_str()
            ),
            Self::AlreadyDeleted { id } => write!(formatter, "comment {id} is already deleted"),
            Self::NotDeleted { id } => write!(formatter, "comment {id} is not deleted"),
            Self::Database(error) => write!(formatter, "{error}"),
        }
    }
}

impl std::error::Error for CommentsError {}

impl From<laravel::Error> for CommentsError {
    fn from(error: laravel::Error) -> Self {
        Self::Database(error)
    }
}

/// The result of a comment operation.
pub type CommentsResult<T> = Result<T, CommentsError>;
