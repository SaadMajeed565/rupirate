use std::sync::Arc;

use laravel::Application;
use rupirate_comments::{
    Author, CommentStatus, Comments, CommentsError, CommentsServiceProvider, GateVerdict,
    Moderation, NewComment, OwnerOnlyPolicy, ReactionOutcome, Reactions, SpamGate, Subject,
};

fn create_app() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("DATABASE_URL", "sqlite::memory:")
        .refresh_database()
        .with_providers(|providers| {
            providers.add(CommentsServiceProvider);
        })
        .create()
}

fn post_subject() -> Subject {
    Subject::new("post", 42).unwrap()
}

fn alice() -> Author {
    Author::registered("user", 7).unwrap()
}

fn bob() -> Author {
    Author::registered("user", 8).unwrap()
}

/// Approval off, so comments appear at once unless a test says
/// otherwise.
fn open_comments() -> Comments {
    Comments::new().require_approval(false)
}

#[laravel::test(app = create_app)]
async fn post_list_thread_and_count(app: Application) {
    let _ = app;
    let comments = open_comments();
    let subject = post_subject();

    let root = comments.post(&subject, &alice(), "First!").await.unwrap();
    assert_eq!(root.status(), Some(CommentStatus::Approved));
    assert_eq!(root.depth, 0);
    assert!(root.approved_at.is_some());

    let reply = comments
        .reply(&subject, root.id, &bob(), "Agreed")
        .await
        .unwrap();
    assert_eq!(reply.depth, 1);
    assert_eq!(reply.parent_id, Some(root.id));

    let nested = comments
        .reply(&subject, reply.id, &alice(), "Thanks")
        .await
        .unwrap();
    assert_eq!(nested.depth, 2);

    let other = comments
        .post(&Subject::new("post", 43).unwrap(), &alice(), "Elsewhere")
        .await
        .unwrap();
    assert_ne!(other.id, root.id);

    let listed = comments.for_subject(&subject, 100, 0).await.unwrap();
    assert_eq!(listed.len(), 3);
    assert_eq!(comments.count_for_subject(&subject).await.unwrap(), 3);

    let thread = comments.thread(&subject).await.unwrap();
    assert_eq!(thread.len(), 1);
    assert_eq!(thread[0].comment.body, "First!");
    assert_eq!(thread[0].replies.len(), 1);
    assert_eq!(thread[0].replies[0].comment.body, "Agreed");
    assert_eq!(thread[0].replies[0].replies[0].comment.body, "Thanks");

    let replies = comments.replies(root.id, 100, 0).await.unwrap();
    assert_eq!(replies.len(), 1);
}

#[laravel::test(app = create_app)]
async fn approval_queue_and_moderation_flow(app: Application) {
    let _ = app;
    // Default service: approval required.
    let comments = Comments::new();
    let moderation = Moderation::new();
    let subject = post_subject();

    let pending = comments.post(&subject, &alice(), "Hello").await.unwrap();
    assert_eq!(pending.status(), Some(CommentStatus::Pending));
    assert!(comments
        .for_subject(&subject, 100, 0)
        .await
        .unwrap()
        .is_empty());
    assert!(comments.find_visible(pending.id).await.unwrap().is_none());
    assert_eq!(moderation.pending_count().await.unwrap(), 1);
    assert_eq!(moderation.queue(100, 0).await.unwrap().len(), 1);

    assert!(moderation.approve(pending.id).await.unwrap());
    // Approving again changes nothing and is not an error.
    assert!(!moderation.approve(pending.id).await.unwrap());
    assert_eq!(
        comments.for_subject(&subject, 100, 0).await.unwrap().len(),
        1
    );

    assert!(moderation.send_to_review(pending.id).await.unwrap());
    assert!(comments
        .for_subject(&subject, 100, 0)
        .await
        .unwrap()
        .is_empty());
    assert!(moderation.reject(pending.id).await.unwrap());
    assert!(moderation.approve(pending.id).await.unwrap());

    assert!(moderation.mark_spam(pending.id).await.unwrap());
    // Spam cannot jump straight to approved; review comes first.
    let error = moderation.approve(pending.id).await.unwrap_err();
    assert!(matches!(
        error,
        CommentsError::InvalidTransition {
            from: CommentStatus::Spam,
            to: CommentStatus::Approved
        }
    ));
    assert!(moderation.send_to_review(pending.id).await.unwrap());
    assert!(moderation.approve(pending.id).await.unwrap());
}

#[laravel::test(app = create_app)]
async fn edit_and_delete_follow_the_policy(app: Application) {
    let _ = app;
    let comments = open_comments();
    let subject = post_subject();
    let policy = OwnerOnlyPolicy;

    let comment = comments.post(&subject, &alice(), "Mine").await.unwrap();

    // Bob cannot edit or delete Alice's comment.
    assert!(matches!(
        comments.edit(comment.id, &bob(), "Hijacked", &policy).await,
        Err(CommentsError::Forbidden)
    ));
    assert!(matches!(
        comments.delete(comment.id, &bob(), &policy).await,
        Err(CommentsError::Forbidden)
    ));

    let edited = comments
        .edit(comment.id, &alice(), "Mine, fixed", &policy)
        .await
        .unwrap();
    assert_eq!(edited.body, "Mine, fixed");
    assert!(edited.edited_at.is_some());

    let deleted = comments
        .delete(comment.id, &alice(), &policy)
        .await
        .unwrap();
    assert!(deleted.is_deleted());
    assert_eq!(deleted.body_html(), "");
    assert!(comments.find_visible(comment.id).await.unwrap().is_none());
    assert!(matches!(
        comments.delete(comment.id, &alice(), &policy).await,
        Err(CommentsError::AlreadyDeleted { .. })
    ));

    let restored = Moderation::new().restore(comment.id).await.unwrap();
    assert!(!restored.is_deleted());
    assert!(comments.find_visible(comment.id).await.unwrap().is_some());
}

#[laravel::test(app = create_app)]
async fn edit_requeues_for_moderation_by_default(app: Application) {
    let _ = app;
    let comments = Comments::new(); // approval required
    let moderation = Moderation::new();
    let subject = post_subject();
    let policy = OwnerOnlyPolicy;

    let comment = comments.post(&subject, &alice(), "Clean").await.unwrap();
    moderation.approve(comment.id).await.unwrap();
    let edited = comments
        .edit(comment.id, &alice(), "Now with spam links", &policy)
        .await
        .unwrap();
    assert_eq!(edited.status(), Some(CommentStatus::Pending));
    assert!(comments
        .for_subject(&subject, 100, 0)
        .await
        .unwrap()
        .is_empty());
}

#[laravel::test(app = create_app)]
async fn reactions_toggle_and_summarize(app: Application) {
    let _ = app;
    let comments = open_comments();
    let reactions = Reactions::new();
    let subject = post_subject();
    let comment = comments.post(&subject, &alice(), "Nice").await.unwrap();

    assert_eq!(
        reactions.toggle(comment.id, &bob(), "like").await.unwrap(),
        ReactionOutcome::Added
    );
    assert_eq!(
        reactions
            .toggle(comment.id, &alice(), "like")
            .await
            .unwrap(),
        ReactionOutcome::Added
    );
    assert_eq!(
        reactions.toggle(comment.id, &bob(), "heart").await.unwrap(),
        ReactionOutcome::Added
    );
    let summary = reactions.summary(comment.id).await.unwrap();
    assert_eq!(summary.len(), 2);
    assert_eq!(summary[0].reaction, "like");
    assert_eq!(summary[0].count, 2);
    assert!(reactions.has(comment.id, &bob(), "like").await.unwrap());

    assert_eq!(
        reactions.toggle(comment.id, &bob(), "like").await.unwrap(),
        ReactionOutcome::Removed
    );
    assert!(!reactions.has(comment.id, &bob(), "like").await.unwrap());
    assert!(reactions
        .remove(comment.id, &alice(), "like")
        .await
        .unwrap());
    assert!(!reactions
        .remove(comment.id, &alice(), "like")
        .await
        .unwrap());
}

struct WordGate;

impl SpamGate for WordGate {
    fn check(&self, comment: &NewComment<'_>) -> GateVerdict {
        if comment.body.contains("buy-now") {
            GateVerdict::Spam
        } else if comment.body.contains("maybe") {
            GateVerdict::Hold
        } else if comment.body.contains("banned") {
            GateVerdict::Reject("that word is not allowed here".to_owned())
        } else {
            GateVerdict::Allow
        }
    }
}

#[laravel::test(app = create_app)]
async fn spam_gate_verdicts_are_honored(app: Application) {
    let _ = app;
    let comments = open_comments().with_gate(Arc::new(WordGate));
    let subject = post_subject();

    let spam = comments
        .post(&subject, &alice(), "buy-now cheap")
        .await
        .unwrap();
    assert_eq!(spam.status(), Some(CommentStatus::Spam));

    let held = comments
        .post(&subject, &alice(), "maybe later")
        .await
        .unwrap();
    assert_eq!(held.status(), Some(CommentStatus::Pending));

    let error = comments
        .post(&subject, &alice(), "banned word")
        .await
        .unwrap_err();
    assert!(matches!(error, CommentsError::RejectedByGate { .. }));

    let fine = comments.post(&subject, &alice(), "all good").await.unwrap();
    assert_eq!(fine.status(), Some(CommentStatus::Approved));
    // Only the fine one is visible.
    assert_eq!(comments.count_for_subject(&subject).await.unwrap(), 1);
}

#[laravel::test(app = create_app)]
async fn guests_comment_only_when_allowed(app: Application) {
    let _ = app;
    let subject = post_subject();
    let guest = Author::guest("  Visitor  ").unwrap();

    let closed = open_comments();
    assert!(matches!(
        closed.post(&subject, &guest, "hi").await,
        Err(CommentsError::GuestsNotAllowed)
    ));

    let open = open_comments().allow_guests(true);
    let comment = open.post(&subject, &guest, "hi").await.unwrap();
    assert_eq!(comment.author_name.as_deref(), Some("Visitor"));
    assert!(comment.author().is_guest());
}
