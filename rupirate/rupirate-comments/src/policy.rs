//! Who may edit or delete a comment, and the spam/rate gate a new
//! comment passes before it stores.

use crate::comment::{Author, Comment, Subject};

/// Authorization for editing and deleting comments.
///
/// The package cannot know your roles, so it asks. The default,
/// [`OwnerOnlyPolicy`], lets a registered author manage their own
/// comments and nobody else's. An application with moderators
/// implements this trait and checks its own roles:
///
/// ```ignore
/// struct ModeratorPolicy;
/// impl CommentPolicy for ModeratorPolicy {
///     fn can_edit(&self, actor: &Author, comment: &Comment) -> bool {
///         actor.is_same(&comment.author()) || is_moderator(actor)
///     }
///     fn can_delete(&self, actor: &Author, comment: &Comment) -> bool {
///         actor.is_same(&comment.author()) || is_moderator(actor)
///     }
/// }
/// ```
///
/// Build `actor` from the authenticated user on the server. A
/// policy check against an actor the request named is no check at
/// all.
pub trait CommentPolicy: Send + Sync {
    /// Whether `actor` may edit `comment`.
    fn can_edit(&self, actor: &Author, comment: &Comment) -> bool;
    /// Whether `actor` may delete `comment`.
    fn can_delete(&self, actor: &Author, comment: &Comment) -> bool;
}

/// The default policy: a registered author manages their own
/// comments; everyone else, including a guest with the same
/// display name, is refused. A guest name is not proof of
/// identity, so guest comments are manageable by moderators only,
/// through a policy of your own.
#[derive(Debug, Clone, Copy, Default)]
pub struct OwnerOnlyPolicy;

impl CommentPolicy for OwnerOnlyPolicy {
    fn can_edit(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author())
    }

    fn can_delete(&self, actor: &Author, comment: &Comment) -> bool {
        actor.is_same(&comment.author())
    }
}

/// What the spam/rate gate decided about a new comment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateVerdict {
    /// Store it under the normal approval rules.
    Allow,
    /// Store it, but hold it in the moderation queue even when
    /// approval is not normally required.
    Hold,
    /// Store it marked as spam. It never appears, and it stays
    /// countable for tuning the gate.
    Spam,
    /// Refuse it outright and store nothing. The reason is shown
    /// to the author, so keep it free of internal detail.
    Reject(String),
}

/// A comment about to be stored, as the gate sees it.
#[derive(Debug, Clone)]
pub struct NewComment<'a> {
    /// What the comment comments on.
    pub subject: &'a Subject,
    /// Who is writing it.
    pub author: &'a Author,
    /// The validated, trimmed body.
    pub body: &'a str,
    /// The parent comment id for a reply.
    pub parent_id: Option<i64>,
}

/// The spam and rate hook. Implement it over whatever you run:
/// a honeypot check, a rate limiter keyed by author, a word list,
/// an external spam service. The package calls it once per new
/// comment, after validation and before storing, and honors the
/// verdict. Pair it with `rupirate-honeypot` for the invisible
/// trap; this gate is where its result lands.
///
/// The gate is synchronous: do slow work (an HTTP call to a spam
/// service) before calling `post`, or cache the decision, rather
/// than blocking here.
pub trait SpamGate: Send + Sync {
    /// Judge one new comment.
    fn check(&self, comment: &NewComment<'_>) -> GateVerdict;
}

/// A gate that allows everything. The default when no gate is set.
#[derive(Debug, Clone, Copy, Default)]
pub struct AllowAllGate;

impl SpamGate for AllowAllGate {
    fn check(&self, _comment: &NewComment<'_>) -> GateVerdict {
        GateVerdict::Allow
    }
}
