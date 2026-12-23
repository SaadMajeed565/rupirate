//! The comment row, its moderation status, and the two identities
//! a comment carries: what it comments on ([`Subject`]) and who
//! wrote it ([`Author`]).

use crate::error::{CommentsError, CommentsResult};
use crate::rendering::escape_html;

/// Longest type name or guest name accepted, in characters. These
/// columns are `string` columns (varchar 255 where enforced).
pub const MAX_NAME_CHARS: usize = 255;

/// The moderation state of a comment.
///
/// The state machine is deliberately small:
///
/// - `Pending` may become `Approved`, `Rejected`, or `Spam`.
/// - `Approved` may become `Pending` (unapprove), `Rejected`, or
///   `Spam`.
/// - `Rejected` may become `Pending`, `Approved`, or `Spam`.
/// - `Spam` may become `Pending` only. A comment marked spam must
///   pass review again before it can appear; there is no direct
///   spam-to-approved move for a tired moderator to misclick.
///
/// Asking for the status a comment already has is a no-op, not an
/// error.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommentStatus {
    /// Waiting in the moderation queue. Not visible to readers.
    Pending,
    /// Visible to readers.
    Approved,
    /// Turned away by a moderator. Not visible.
    Rejected,
    /// Marked as spam. Not visible, and held apart from ordinary
    /// rejections so spam patterns stay measurable.
    Spam,
}

impl CommentStatus {
    /// The stored value, such as `approved`.
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Rejected => "rejected",
            Self::Spam => "spam",
        }
    }

    /// Parse a stored value. An unknown value (a hand-edited row, a
    /// future status) is `None`, and every read path treats it as
    /// not visible rather than guessing.
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "pending" => Some(Self::Pending),
            "approved" => Some(Self::Approved),
            "rejected" => Some(Self::Rejected),
            "spam" => Some(Self::Spam),
            _ => None,
        }
    }

    /// Whether the state machine allows moving to `to`.
    pub fn can_transition_to(&self, to: Self) -> bool {
        use CommentStatus::{Approved, Pending, Rejected, Spam};
        if *self == to {
            return true;
        }
        matches!(
            (self, to),
            (Pending, Approved)
                | (Pending, Rejected)
                | (Pending, Spam)
                | (Approved, Pending)
                | (Approved, Rejected)
                | (Approved, Spam)
                | (Rejected, Pending)
                | (Rejected, Approved)
                | (Rejected, Spam)
                | (Spam, Pending)
        )
    }
}

/// What a comment comments on: a polymorphic type and id, such as
/// `("post", 42)`. The type is your own morph name; keep it stable,
/// because stored rows point at it.
///
/// Build a `Subject` from server-side data (the model being shown),
/// never from a type name the request supplied: a request that can
/// name any type and id can comment on anything, including models
/// that were never meant to take comments.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Subject {
    pub(crate) kind: String,
    pub(crate) id: i64,
}

impl Subject {
    /// A subject from its morph type and id.
    pub fn new(kind: impl Into<String>, id: i64) -> CommentsResult<Self> {
        let kind = kind.into().trim().to_owned();
        validate_name("commentable type", &kind)?;
        Ok(Self { kind, id })
    }

    /// The morph type, such as `post`.
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The subject model's id.
    pub fn id(&self) -> i64 {
        self.id
    }
}

/// Who wrote a comment, or who is acting on one.
///
/// A registered author is a polymorphic type and id, such as
/// `("user", 7)`. Build it from the authenticated user on the
/// server, never from request input: a request that can name its
/// author id can post as anyone.
///
/// A guest is only a display name. It proves nothing, so it can
/// never prove ownership later; that is why guest comments cannot
/// be edited or deleted by name.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Author {
    /// A signed-in author: morph type and id.
    Registered {
        /// The author morph type, such as `user`.
        kind: String,
        /// The author model's id.
        id: i64,
    },
    /// A guest with a display name and no account.
    Guest {
        /// The display name shown beside the comment.
        name: String,
    },
}

impl Author {
    /// A registered author from its morph type and id.
    pub fn registered(kind: impl Into<String>, id: i64) -> CommentsResult<Self> {
        let kind = kind.into().trim().to_owned();
        validate_name("author type", &kind)?;
        Ok(Self::Registered { kind, id })
    }

    /// A guest author from a display name. The name is trimmed;
    /// empty, over-long, or control-carrying names are refused.
    pub fn guest(name: impl Into<String>) -> CommentsResult<Self> {
        let name = name.into();
        let name = name.trim().to_owned();
        validate_name("guest name", &name)?;
        Ok(Self::Guest { name })
    }

    /// Re-check the author against the constructor rules. The
    /// enum variants are public, so a hand-built author can carry
    /// an over-long or control-carrying name the constructors
    /// would have refused; every write path runs this first.
    pub(crate) fn validate(&self) -> CommentsResult<()> {
        match self {
            Self::Registered { kind, .. } => validate_name("author type", kind.trim()),
            Self::Guest { name } => validate_name("guest name", name.trim()),
        }
    }

    /// Whether this author is a guest.
    pub fn is_guest(&self) -> bool {
        matches!(self, Self::Guest { .. })
    }

    /// Whether two authors are the same registered identity.
    /// Guests are never the same as anyone, including a guest with
    /// the same name: the name is not proof.
    pub fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Registered { kind: a, id: x }, Self::Registered { kind: b, id: y }) => {
                a.trim() == b.trim() && x == y
            }
            _ => false,
        }
    }

    /// The stored author columns: type, id, guest name.
    pub(crate) fn columns(&self) -> (Option<String>, Option<i64>, Option<String>) {
        // Store the trimmed form validation checked: a hand-built
        // variant must not persist padding the constructors strip.
        match self {
            Self::Registered { kind, id } => (Some(kind.trim().to_owned()), Some(*id), None),
            Self::Guest { name } => (None, None, Some(name.trim().to_owned())),
        }
    }
}

/// One stored comment.
///
/// `body` is stored exactly as written (trimmed), never escaped
/// and never rendered: escaping is a rendering decision, and a
/// body escaped at write time is wrong in every non-HTML context
/// (email, API, search index) and double-escapes in HTML. Render
/// it with [`Comment::body_html`] or your template engine's
/// escaping; never insert `body` into HTML raw.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, laravel::db::FromRow)]
pub struct Comment {
    /// The comment id.
    pub id: i64,
    /// Morph type of the subject, such as `post`.
    pub commentable_type: String,
    /// Id of the subject.
    pub commentable_id: i64,
    /// Morph type of a registered author; `None` for a guest.
    pub author_type: Option<String>,
    /// Id of a registered author; `None` for a guest.
    pub author_id: Option<i64>,
    /// Display name of a guest author; `None` for a registered one.
    pub author_name: Option<String>,
    /// The comment this one replies to, or `None` at the root.
    pub parent_id: Option<i64>,
    /// The body as written, trimmed. Raw text: escape on render.
    pub body: String,
    /// The stored moderation status. Read it with
    /// [`Comment::status`].
    pub status: String,
    /// Nesting depth. A root comment is 0.
    pub depth: i64,
    /// When the comment was last approved.
    pub approved_at: Option<laravel::time::Timestamp>,
    /// When the body was last edited.
    pub edited_at: Option<laravel::time::Timestamp>,
    /// When the comment was soft-deleted, if it was.
    pub deleted_at: Option<laravel::time::Timestamp>,
    /// When the comment was written.
    pub created_at: laravel::time::Timestamp,
    /// When the row last changed.
    pub updated_at: laravel::time::Timestamp,
}

impl Comment {
    /// The moderation status, or `None` for a stored value this
    /// version does not know. Treat `None` as not visible.
    pub fn status(&self) -> Option<CommentStatus> {
        CommentStatus::parse(&self.status)
    }

    /// Whether readers may see this comment: approved and not
    /// soft-deleted.
    pub fn is_visible(&self) -> bool {
        self.status() == Some(CommentStatus::Approved) && self.deleted_at.is_none()
    }

    /// Whether the comment is soft-deleted.
    pub fn is_deleted(&self) -> bool {
        self.deleted_at.is_some()
    }

    /// The author identity, rebuilt from the stored columns.
    pub fn author(&self) -> Author {
        match (&self.author_type, self.author_id, &self.author_name) {
            (Some(kind), Some(id), _) => Author::Registered {
                kind: kind.clone(),
                id,
            },
            (_, _, Some(name)) => Author::Guest { name: name.clone() },
            // A hand-edited row with no author at all reads as a
            // guest with an empty name, which owns nothing.
            _ => Author::Guest {
                name: String::new(),
            },
        }
    }

    /// The subject this comment belongs to.
    pub fn subject(&self) -> Subject {
        Subject {
            kind: self.commentable_type.clone(),
            id: self.commentable_id,
        }
    }

    /// The body escaped for HTML, with newlines as `<br>`. A
    /// soft-deleted comment renders as an empty string here; show
    /// your own "deleted" placeholder based on
    /// [`Comment::is_deleted`] when you keep deleted comments in a
    /// thread for context.
    pub fn body_html(&self) -> String {
        if self.is_deleted() {
            return String::new();
        }
        escape_html(&self.body).replace('\n', "<br>\n")
    }
}

/// A comment with its replies nested under it, as
/// [`Comments::thread`](crate::Comments::thread) returns.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct CommentNode {
    /// The comment itself.
    pub comment: Comment,
    /// Its visible replies, oldest first, each with their own.
    pub replies: Vec<CommentNode>,
}

/// Validate a type name or guest name: non-empty once trimmed, at
/// most [`MAX_NAME_CHARS`] characters, no control characters.
pub(crate) fn validate_name(label: &'static str, value: &str) -> CommentsResult<()> {
    if value.trim().is_empty()
        || value.chars().count() > MAX_NAME_CHARS
        || value.chars().any(|c| {
            c.is_control()
                || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{061c}')
        })
    {
        return Err(CommentsError::InvalidName { label });
    }
    Ok(())
}

/// Validate and normalize a body: trimmed, non-empty, within the
/// character cap, and free of control characters other than tab
/// and newlines. Returns the body to store.
pub(crate) fn validate_body(body: &str, max_chars: usize) -> CommentsResult<String> {
    let body = body.trim();
    if body.is_empty() {
        return Err(CommentsError::EmptyBody);
    }
    let given = body.chars().count();
    if given > max_chars {
        return Err(CommentsError::BodyTooLong {
            given,
            max: max_chars,
        });
    }
    if body
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\t' | '\n' | '\r'))
    {
        return Err(CommentsError::BodyControlCharacters);
    }
    Ok(body.replace("\r\n", "\n").replace('\r', "\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hand_built_authors_store_trimmed_and_bidi_names_refuse() {
        let guest = Author::Guest {
            name: "  Visitor  ".to_owned(),
        };
        assert_eq!(guest.columns().2.as_deref(), Some("Visitor"));
        let registered = Author::Registered {
            kind: "  user ".to_owned(),
            id: 7,
        };
        assert_eq!(registered.columns().0.as_deref(), Some("user"));
        for name in ["Ada\u{202e}evil", "Ada\u{200b}", "\u{feff}Ada"] {
            assert!(Author::guest(name).is_err(), "{name:?}");
        }
    }
}
