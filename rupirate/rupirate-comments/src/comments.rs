//! Posting, reading, editing, and deleting comments. Moderation
//! lives in [`Moderation`](crate::Moderation) and reactions in
//! [`Reactions`](crate::Reactions); this service is the reader and
//! author side.

use std::collections::HashMap;
use std::sync::Arc;

use laravel::db;

use crate::comment::{validate_body, Author, Comment, CommentNode, CommentStatus, Subject};
use crate::config::CommentsConfig;
use crate::error::{CommentsError, CommentsResult};
use crate::policy::{AllowAllGate, CommentPolicy, GateVerdict, NewComment, SpamGate};
use crate::store;

/// Most rows one [`Comments::thread`] call assembles. A subject
/// with more visible comments than this pages through
/// [`Comments::for_subject`] instead of loading a whole forum into
/// memory to render one page.
pub const MAX_THREAD_ROWS: i64 = 1_000;

/// The comments service: post, reply, list, thread, edit, delete.
///
/// Build it from configuration (the provider does), or directly
/// with [`Comments::new`] and the builder-style setters. Attach a
/// spam/rate gate with [`Comments::with_gate`].
#[derive(Clone)]
pub struct Comments {
    require_approval: bool,
    allow_guests: bool,
    max_body_chars: usize,
    max_depth: i64,
    reapprove_on_edit: bool,
    gate: Arc<dyn SpamGate>,
}

impl Comments {
    /// A service with the safe defaults: approval required, guests
    /// off, 5000-character bodies, replies to depth 5, edits
    /// re-approved, no spam gate.
    pub fn new() -> Self {
        Self {
            require_approval: true,
            allow_guests: false,
            max_body_chars: 5_000,
            max_depth: 5,
            reapprove_on_edit: true,
            gate: Arc::new(AllowAllGate),
        }
    }

    /// Build from the config section, as the provider does.
    /// Out-of-range numbers are clamped to safe bounds rather than
    /// trusted: a `COMMENTS_MAX_DEPTH` of a million must not turn
    /// reply nesting into a memory attack.
    pub fn from_config(config: &CommentsConfig) -> Self {
        Self {
            require_approval: config.require_approval,
            allow_guests: config.allow_guests,
            max_body_chars: config.max_body_chars.clamp(1, 100_000) as usize,
            max_depth: config.max_depth.clamp(0, 32),
            reapprove_on_edit: config.reapprove_on_edit,
            gate: Arc::new(AllowAllGate),
        }
    }

    /// Whether new comments wait for approval.
    pub fn require_approval(mut self, require: bool) -> Self {
        self.require_approval = require;
        self
    }

    /// Whether guests may comment.
    pub fn allow_guests(mut self, allow: bool) -> Self {
        self.allow_guests = allow;
        self
    }

    /// The longest body accepted, in characters (clamped to
    /// `1..=100000`).
    pub fn max_body_chars(mut self, max: usize) -> Self {
        self.max_body_chars = max.clamp(1, 100_000);
        self
    }

    /// The deepest a reply may nest; a root comment is depth 0 and
    /// `0` turns replies off (clamped to `0..=32`).
    pub fn max_depth(mut self, max: i64) -> Self {
        self.max_depth = max.clamp(0, 32);
        self
    }

    /// Whether editing an approved comment re-queues it for
    /// moderation when approval is required.
    pub fn reapprove_on_edit(mut self, reapprove: bool) -> Self {
        self.reapprove_on_edit = reapprove;
        self
    }

    /// Attach the spam/rate gate every new comment passes.
    pub fn with_gate(mut self, gate: Arc<dyn SpamGate>) -> Self {
        self.gate = gate;
        self
    }

    /// Post a root comment on a subject.
    ///
    /// The body is validated (trimmed, non-empty, within the
    /// character cap, no control characters), the gate judges it,
    /// and it stores as approved, pending, or spam under the
    /// approval rules. The returned comment carries its status, so
    /// a handler can tell the author "waiting for review" instead
    /// of pretending the comment appeared.
    pub async fn post(
        &self,
        subject: &Subject,
        author: &Author,
        body: &str,
    ) -> CommentsResult<Comment> {
        self.insert(subject, author, body, None).await
    }

    /// Reply to a comment. The parent must belong to the same
    /// subject, be approved, and not be deleted, and the reply
    /// must fit the depth cap; otherwise the reply is refused
    /// rather than stored where no reader will see it.
    pub async fn reply(
        &self,
        subject: &Subject,
        parent_id: i64,
        author: &Author,
        body: &str,
    ) -> CommentsResult<Comment> {
        self.insert(subject, author, body, Some(parent_id)).await
    }

    async fn insert(
        &self,
        subject: &Subject,
        author: &Author,
        body: &str,
        parent_id: Option<i64>,
    ) -> CommentsResult<Comment> {
        author.validate()?;
        if author.is_guest() && !self.allow_guests {
            return Err(CommentsError::GuestsNotAllowed);
        }
        let body = validate_body(body, self.max_body_chars)?;

        let depth = match parent_id {
            None => 0,
            Some(parent_id) => {
                let parent = store::find(parent_id)
                    .await?
                    .ok_or(CommentsError::ParentNotAvailable { parent_id })?;
                // A reply attaches only under a visible parent on
                // the same subject. Replying across subjects would
                // smuggle a comment into a thread it does not
                // belong to; replying under a pending, rejected,
                // spam, or deleted parent strands it invisibly.
                if parent.subject() != *subject || !parent.is_visible() {
                    return Err(CommentsError::ParentNotAvailable { parent_id });
                }
                let depth = parent.depth.checked_add(1).ok_or(CommentsError::TooDeep {
                    depth: i64::MAX,
                    max_depth: self.max_depth,
                })?;
                if depth > self.max_depth {
                    return Err(CommentsError::TooDeep {
                        depth,
                        max_depth: self.max_depth,
                    });
                }
                depth
            }
        };

        let verdict = self.gate.check(&NewComment {
            subject,
            author,
            body: &body,
            parent_id,
        });
        let status = match verdict {
            GateVerdict::Reject(reason) => {
                // The reason reaches the author and possibly a
                // log: bound it and strip control characters, so
                // a buggy or hostile gate cannot forge either.
                let reason: String = reason
                    .chars()
                    .filter(|c| !c.is_control())
                    .take(500)
                    .collect();
                return Err(CommentsError::RejectedByGate { reason });
            }
            GateVerdict::Spam => CommentStatus::Spam,
            GateVerdict::Hold => CommentStatus::Pending,
            GateVerdict::Allow => {
                if self.require_approval {
                    CommentStatus::Pending
                } else {
                    CommentStatus::Approved
                }
            }
        };

        let now = laravel::now().timestamp();
        let approved_at = (status == CommentStatus::Approved).then_some(now);
        let status = status.as_str();
        let (author_type, author_id, author_name) = author.columns();
        let (kind, subject_id) = (subject.kind(), subject.id());
        // Transaction-wrapped: no natural key, so a
        // lost-connection retry of a bare insert would post the
        // comment twice.
        let id: Option<i64> = db::transaction(async |tx| {
            db::query!(
                tx,
                "INSERT INTO comments (commentable_type, commentable_id, author_type, author_id, author_name, parent_id, body, status, depth, approved_at, edited_at, deleted_at, created_at, updated_at) VALUES ({kind}, {subject_id}, {author_type}, {author_id}, {author_name}, {parent_id}, {body}, {status}, {depth}, {approved_at}, NULL, NULL, {now}, {now}) RETURNING id"
            )
            .insert_returning_id()
            .await
        })
        .await?;
        let id = id.ok_or_else(|| laravel::Error::msg("comment insert returned no id"))?;
        store::find(id).await?.ok_or_else(|| {
            CommentsError::Database(laravel::Error::msg("comment row disappeared after insert"))
        })
    }

    /// One comment by id, whatever its status. For moderation and
    /// author screens; readers get [`Comments::find_visible`].
    pub async fn find(&self, id: i64) -> CommentsResult<Option<Comment>> {
        store::find(id).await
    }

    /// One comment by id only when readers may see it (approved,
    /// not deleted). A pending or deleted comment reads as absent,
    /// so a guessed id leaks nothing about the moderation queue.
    pub async fn find_visible(&self, id: i64) -> CommentsResult<Option<Comment>> {
        Ok(store::find(id)
            .await?
            .filter(|comment| comment.is_visible()))
    }

    /// Visible comments on a subject, oldest first, paged. The
    /// limit is clamped to `1..=1000`.
    pub async fn for_subject(
        &self,
        subject: &Subject,
        limit: i64,
        offset: i64,
    ) -> CommentsResult<Vec<Comment>> {
        let (kind, subject_id) = (subject.kind(), subject.id());
        let (limit, offset) = (store::clamp_limit(limit), store::clamp_offset(offset));
        Ok(db::query!(
            "SELECT id, commentable_type, commentable_id, author_type, author_id, author_name, parent_id, body, status, depth, approved_at, edited_at, deleted_at, created_at, updated_at FROM comments WHERE commentable_type = {kind} AND commentable_id = {subject_id} AND status = 'approved' AND deleted_at IS NULL ORDER BY id ASC LIMIT {limit} OFFSET {offset}"
        )
        .select_as::<Comment>()
        .await?)
    }

    /// The visible conversation on a subject as a tree, oldest
    /// first at every level, assembling at most
    /// [`MAX_THREAD_ROWS`] rows.
    ///
    /// A visible reply whose parent is not visible (deleted or
    /// unapproved after the reply landed) is promoted to the root
    /// rather than dropped: the conversation keeps the reply, and
    /// its stored depth still records where it was written.
    pub async fn thread(&self, subject: &Subject) -> CommentsResult<Vec<CommentNode>> {
        let rows = self.for_subject(subject, MAX_THREAD_ROWS, 0).await?;
        Ok(build_thread(rows))
    }

    /// How many visible comments a subject has.
    pub async fn count_for_subject(&self, subject: &Subject) -> CommentsResult<i64> {
        let (kind, subject_id) = (subject.kind(), subject.id());
        let rows: Vec<(i64,)> = db::query!(
            "SELECT COUNT(*) FROM comments WHERE commentable_type = {kind} AND commentable_id = {subject_id} AND status = 'approved' AND deleted_at IS NULL"
        )
        .select_as::<(i64,)>()
        .await?;
        Ok(rows.first().map(|row| row.0).unwrap_or(0))
    }

    /// Visible replies directly under one comment, oldest first.
    pub async fn replies(
        &self,
        parent_id: i64,
        limit: i64,
        offset: i64,
    ) -> CommentsResult<Vec<Comment>> {
        let (limit, offset) = (store::clamp_limit(limit), store::clamp_offset(offset));
        Ok(db::query!(
            "SELECT id, commentable_type, commentable_id, author_type, author_id, author_name, parent_id, body, status, depth, approved_at, edited_at, deleted_at, created_at, updated_at FROM comments WHERE parent_id = {parent_id} AND status = 'approved' AND deleted_at IS NULL ORDER BY id ASC LIMIT {limit} OFFSET {offset}"
        )
        .select_as::<Comment>()
        .await?)
    }

    /// Edit a comment's body. The policy decides whether `actor`
    /// may; the new body passes the same validation as a new
    /// comment. Editing an approved comment re-queues it for
    /// moderation when approval is required and
    /// `reapprove_on_edit` is on, so approved text cannot be
    /// swapped after review. A deleted, rejected, or spam comment
    /// cannot be edited back to life; moderation moves it first.
    pub async fn edit(
        &self,
        id: i64,
        actor: &Author,
        new_body: &str,
        policy: &dyn CommentPolicy,
    ) -> CommentsResult<Comment> {
        let comment = store::find(id)
            .await?
            .ok_or(CommentsError::NotFound { id })?;
        if !policy.can_edit(actor, &comment) {
            return Err(CommentsError::Forbidden);
        }
        if comment.is_deleted() {
            return Err(CommentsError::AlreadyDeleted { id });
        }
        match comment.status() {
            Some(CommentStatus::Approved | CommentStatus::Pending) => {}
            Some(from) => {
                return Err(CommentsError::InvalidTransition {
                    from,
                    to: CommentStatus::Pending,
                });
            }
            None => {
                return Err(CommentsError::Database(laravel::Error::msg(
                    "comment has an unknown status",
                )));
            }
        }
        let body = validate_body(new_body, self.max_body_chars)?;
        let now = laravel::now().timestamp();
        let requeue = self.require_approval
            && self.reapprove_on_edit
            && comment.status() == Some(CommentStatus::Approved);
        // The status/deleted guard rides in the UPDATE itself: a
        // moderator moving the comment to spam/rejected, or a
        // delete landing between the read above and this write,
        // must not let the edit resurrect it.
        let updated = if requeue {
            db::query!(
                "UPDATE comments SET body = {body}, status = 'pending', approved_at = NULL, edited_at = {now}, updated_at = {now} WHERE id = {id} AND status = 'approved' AND deleted_at IS NULL"
            )
            .update()
            .await?
        } else {
            db::query!(
                "UPDATE comments SET body = {body}, edited_at = {now}, updated_at = {now} WHERE id = {id} AND status IN ('approved', 'pending') AND deleted_at IS NULL"
            )
            .update()
            .await?
        };
        if updated == 0 {
            return Err(match store::find(id).await? {
                None => CommentsError::NotFound { id },
                Some(current) if current.is_deleted() => CommentsError::AlreadyDeleted { id },
                Some(current) => CommentsError::InvalidTransition {
                    from: current.status().unwrap_or(CommentStatus::Spam),
                    to: CommentStatus::Pending,
                },
            });
        }
        store::find(id).await?.ok_or(CommentsError::NotFound { id })
    }

    /// Soft-delete a comment: it stops being visible, its replies
    /// stay (promoted in thread reads), and a moderator can
    /// restore it. The body stays in the row for moderation and
    /// abuse handling; [`Comment::body_html`] renders nothing for
    /// a deleted comment. Hard removal is
    /// [`Moderation::purge`](crate::Moderation::purge).
    pub async fn delete(
        &self,
        id: i64,
        actor: &Author,
        policy: &dyn CommentPolicy,
    ) -> CommentsResult<Comment> {
        let comment = store::find(id)
            .await?
            .ok_or(CommentsError::NotFound { id })?;
        if !policy.can_delete(actor, &comment) {
            return Err(CommentsError::Forbidden);
        }
        if comment.is_deleted() {
            return Err(CommentsError::AlreadyDeleted { id });
        }
        let now = laravel::now().timestamp();
        db::query!(
            "UPDATE comments SET deleted_at = {now}, updated_at = {now} WHERE id = {id} AND deleted_at IS NULL"
        )
        .update()
        .await?;
        store::find(id).await?.ok_or(CommentsError::NotFound { id })
    }
}

impl Default for Comments {
    fn default() -> Self {
        Self::new()
    }
}

/// Assemble flat visible rows (oldest first) into a tree. Rows
/// whose parent is absent from the set become roots, in order.
fn build_thread(rows: Vec<Comment>) -> Vec<CommentNode> {
    let present: std::collections::HashSet<i64> = rows.iter().map(|row| row.id).collect();
    let mut children: HashMap<i64, Vec<Comment>> = HashMap::new();
    let mut roots: Vec<Comment> = Vec::new();
    for row in rows {
        match row.parent_id {
            Some(parent_id) if present.contains(&parent_id) => {
                children.entry(parent_id).or_default().push(row);
            }
            _ => roots.push(row),
        }
    }
    fn node(comment: Comment, children: &mut HashMap<i64, Vec<Comment>>) -> CommentNode {
        let replies = children
            .remove(&comment.id)
            .unwrap_or_default()
            .into_iter()
            .map(|child| node(child, children))
            .collect();
        CommentNode { comment, replies }
    }
    roots
        .into_iter()
        .map(|root| node(root, &mut children))
        .collect()
}
