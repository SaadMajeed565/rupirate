//! Hostile pass: spoofing, XSS, depth and size abuse, cross-subject
//! smuggling, state-machine escapes, and reaction abuse.

use laravel::Application;
use rupirate_comments::{
    escape_html, Author, CommentStatus, Comments, CommentsError, CommentsServiceProvider,
    Moderation, OwnerOnlyPolicy, Reactions, Subject,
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

fn subject() -> Subject {
    Subject::new("post", 1).unwrap()
}

fn alice() -> Author {
    Author::registered("user", 7).unwrap()
}

fn open_comments() -> Comments {
    Comments::new().require_approval(false)
}

#[laravel::test(app = create_app)]
async fn xss_body_stores_raw_and_renders_escaped(app: Application) {
    let _ = app;
    let comments = open_comments();
    let payload = "<script>alert(\"x\")</script> & 'quotes'\nsecond line";
    let comment = comments.post(&subject(), &alice(), payload).await.unwrap();
    // Stored exactly as written...
    assert_eq!(comment.body, payload);
    // ...and inert when rendered.
    let html = comment.body_html();
    assert!(!html.contains("<script>"));
    assert!(html.contains("&lt;script&gt;"));
    assert!(html.contains("&amp;"));
    assert!(html.contains("&quot;x&quot;"));
    assert!(html.contains("&#39;quotes&#39;"));
    assert!(html.contains("<br>"));
    assert_eq!(
        escape_html("<a href=\"x\">"),
        "&lt;a href=&quot;x&quot;&gt;"
    );
}

#[laravel::test(app = create_app)]
async fn body_bounds_and_control_characters(app: Application) {
    let _ = app;
    let comments = open_comments().max_body_chars(10);
    assert!(matches!(
        comments.post(&subject(), &alice(), "   ").await,
        Err(CommentsError::EmptyBody)
    ));
    assert!(matches!(
        comments.post(&subject(), &alice(), "12345678901").await,
        Err(CommentsError::BodyTooLong { given: 11, max: 10 })
    ));
    // Characters, not bytes: ten multibyte characters fit.
    assert!(comments
        .post(&subject(), &alice(), "éééééééééé")
        .await
        .is_ok());
    assert!(matches!(
        comments.post(&subject(), &alice(), "bad\u{1b}red").await,
        Err(CommentsError::BodyControlCharacters)
    ));
    // Tab and newline are legitimate.
    assert!(comments.post(&subject(), &alice(), "a\tb\nc").await.is_ok());
}

#[laravel::test(app = create_app)]
async fn reply_depth_is_capped(app: Application) {
    let _ = app;
    let comments = open_comments().max_depth(2);
    let root = comments.post(&subject(), &alice(), "root").await.unwrap();
    let one = comments
        .reply(&subject(), root.id, &alice(), "one")
        .await
        .unwrap();
    let two = comments
        .reply(&subject(), one.id, &alice(), "two")
        .await
        .unwrap();
    assert!(matches!(
        comments.reply(&subject(), two.id, &alice(), "three").await,
        Err(CommentsError::TooDeep {
            depth: 3,
            max_depth: 2
        })
    ));

    // Depth 0 turns replies off entirely.
    let flat = open_comments().max_depth(0);
    assert!(matches!(
        flat.reply(&subject(), root.id, &alice(), "no").await,
        Err(CommentsError::TooDeep { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn replies_cannot_cross_subjects_or_hide_under_invisible_parents(app: Application) {
    let _ = app;
    let comments = open_comments();
    let moderation = Moderation::new();
    let root = comments.post(&subject(), &alice(), "root").await.unwrap();

    // Same parent, different subject: smuggling refused.
    let other = Subject::new("page", 1).unwrap();
    assert!(matches!(
        comments.reply(&other, root.id, &alice(), "smuggled").await,
        Err(CommentsError::ParentNotAvailable { .. })
    ));
    // Nonexistent parent.
    assert!(matches!(
        comments
            .reply(&subject(), 999_999, &alice(), "orphan")
            .await,
        Err(CommentsError::ParentNotAvailable { .. })
    ));
    // Parent unapproved after the fact.
    moderation.send_to_review(root.id).await.unwrap();
    assert!(matches!(
        comments
            .reply(&subject(), root.id, &alice(), "under pending")
            .await,
        Err(CommentsError::ParentNotAvailable { .. })
    ));
    moderation.approve(root.id).await.unwrap();
    // Parent soft-deleted.
    comments
        .delete(root.id, &alice(), &OwnerOnlyPolicy)
        .await
        .unwrap();
    assert!(matches!(
        comments
            .reply(&subject(), root.id, &alice(), "under deleted")
            .await,
        Err(CommentsError::ParentNotAvailable { .. })
    ));
}

#[laravel::test(app = create_app)]
async fn guest_name_never_proves_ownership(app: Application) {
    let _ = app;
    let comments = open_comments().allow_guests(true);
    let guest = Author::guest("Alice").unwrap();
    let comment = comments
        .post(&subject(), &guest, "guest words")
        .await
        .unwrap();

    // A second guest with the same name, and a registered user
    // named alike, both fail the owner check.
    let impostor = Author::guest("Alice").unwrap();
    assert!(!impostor.is_same(&comment.author()));
    assert!(matches!(
        comments
            .edit(comment.id, &impostor, "taken over", &OwnerOnlyPolicy)
            .await,
        Err(CommentsError::Forbidden)
    ));
    assert!(matches!(
        comments
            .delete(comment.id, &impostor, &OwnerOnlyPolicy)
            .await,
        Err(CommentsError::Forbidden)
    ));
    // Guests cannot react either: one person, a hundred names.
    assert!(matches!(
        Reactions::new().toggle(comment.id, &impostor, "like").await,
        Err(CommentsError::GuestsNotAllowed)
    ));
}

#[laravel::test(app = create_app)]
async fn invalid_names_are_refused(app: Application) {
    let _ = app;
    assert!(Subject::new("", 1).is_err());
    assert!(Subject::new("post\nforged", 1).is_err());
    assert!(Subject::new("x".repeat(256), 1).is_err());
    assert!(Author::registered("", 1).is_err());
    assert!(Author::guest("   ").is_err());
    assert!(Author::guest("name\u{7}bell").is_err());
}

#[laravel::test(app = create_app)]
async fn reaction_abuse_is_bounded(app: Application) {
    let _ = app;
    let comments = open_comments();
    let reactions = Reactions::new();
    let comment = comments.post(&subject(), &alice(), "hi").await.unwrap();

    // Reaction text is a token, not a second comment channel.
    for bad in ["", "Like", "like!", "<b>like</b>", "9lives", "a b"] {
        assert!(
            matches!(
                reactions.toggle(comment.id, &alice(), bad).await,
                Err(CommentsError::InvalidReaction)
            ),
            "reaction {bad:?} must be refused"
        );
    }
    assert!(matches!(
        reactions
            .toggle(comment.id, &alice(), &"a".repeat(33))
            .await,
        Err(CommentsError::InvalidReaction)
    ));

    // Distinct reactions per author are capped.
    for i in 0..10 {
        reactions
            .toggle(comment.id, &alice(), &format!("r{i}"))
            .await
            .unwrap();
    }
    assert!(matches!(
        reactions.toggle(comment.id, &alice(), "one-more").await,
        Err(CommentsError::TooManyReactions { max: 10 })
    ));

    // Reacting to a deleted or unknown comment reads as absent.
    comments
        .delete(comment.id, &alice(), &OwnerOnlyPolicy)
        .await
        .unwrap();
    assert!(matches!(
        reactions.toggle(comment.id, &alice(), "like").await,
        Err(CommentsError::NotFound { .. })
    ));
    assert!(matches!(
        reactions.toggle(999_999, &alice(), "like").await,
        Err(CommentsError::NotFound { .. })
    ));

    // Disabled reactions refuse cleanly.
    assert!(matches!(
        Reactions::new()
            .enabled(false)
            .toggle(comment.id, &alice(), "like")
            .await,
        Err(CommentsError::ReactionsDisabled)
    ));
}

#[laravel::test(app = create_app)]
async fn deleted_parent_promotes_replies_in_thread(app: Application) {
    let _ = app;
    let comments = open_comments();
    let root = comments.post(&subject(), &alice(), "root").await.unwrap();
    let reply = comments
        .reply(&subject(), root.id, &alice(), "still here")
        .await
        .unwrap();
    comments
        .delete(root.id, &alice(), &OwnerOnlyPolicy)
        .await
        .unwrap();

    let thread = comments.thread(&subject()).await.unwrap();
    assert_eq!(thread.len(), 1);
    assert_eq!(thread[0].comment.id, reply.id);
}

#[laravel::test(app = create_app)]
async fn purge_removes_comment_and_reactions(app: Application) {
    let _ = app;
    let comments = open_comments();
    let reactions = Reactions::new();
    let moderation = Moderation::new();
    let comment = comments
        .post(&subject(), &alice(), "erase me")
        .await
        .unwrap();
    reactions
        .toggle(comment.id, &alice(), "like")
        .await
        .unwrap();

    assert!(moderation.purge(comment.id).await.unwrap());
    assert!(comments.find(comment.id).await.unwrap().is_none());
    assert!(reactions.summary(comment.id).await.is_err());
    assert!(!moderation.purge(comment.id).await.unwrap());
}

#[laravel::test(app = create_app)]
async fn moderation_of_deleted_or_missing_comment(app: Application) {
    let _ = app;
    let comments = open_comments();
    let moderation = Moderation::new();
    assert!(matches!(
        moderation.approve(999_999).await,
        Err(CommentsError::NotFound { .. })
    ));
    let comment = comments.post(&subject(), &alice(), "hi").await.unwrap();
    assert!(matches!(
        moderation.restore(comment.id).await,
        Err(CommentsError::NotDeleted { .. })
    ));
    comments
        .delete(comment.id, &alice(), &OwnerOnlyPolicy)
        .await
        .unwrap();
    // A deleted comment cannot be moderated until restored.
    assert!(matches!(
        moderation.mark_spam(comment.id).await,
        Err(CommentsError::AlreadyDeleted { .. })
    ));
    moderation.restore(comment.id).await.unwrap();
    assert!(moderation.mark_spam(comment.id).await.unwrap());
    assert_eq!(
        comments.find(comment.id).await.unwrap().unwrap().status(),
        Some(CommentStatus::Spam)
    );
}

#[test]
fn status_machine_table_is_exact() {
    use CommentStatus::{Approved, Pending, Rejected, Spam};
    let allowed = [
        (Pending, Approved),
        (Pending, Rejected),
        (Pending, Spam),
        (Approved, Pending),
        (Approved, Rejected),
        (Approved, Spam),
        (Rejected, Pending),
        (Rejected, Approved),
        (Rejected, Spam),
        (Spam, Pending),
    ];
    for from in [Pending, Approved, Rejected, Spam] {
        for to in [Pending, Approved, Rejected, Spam] {
            let expected = from == to || allowed.contains(&(from, to));
            assert_eq!(from.can_transition_to(to), expected, "{from:?} -> {to:?}");
        }
    }
    assert_eq!(CommentStatus::parse("bogus"), None);
}

// --- Security audit 2026-12-23 (group G) ---

#[laravel::test(app = create_app)]
async fn audit_hand_built_author_variants_are_revalidated(app: Application) {
    let _ = app;
    let comments = open_comments().allow_guests(true);
    // The enum variants are pub, so the validating constructors can
    // be bypassed; insert must re-check.
    let evil_guest = Author::Guest {
        name: "<script>alert(1)</script>\u{1b}[31m".to_string(),
    };
    assert!(comments.post(&subject(), &evil_guest, "hi").await.is_err());
    let huge_guest = Author::Guest {
        name: "x".repeat(100_000),
    };
    assert!(comments.post(&subject(), &huge_guest, "hi").await.is_err());
    let evil_registered = Author::Registered {
        kind: "user\nforged".to_string(),
        id: 7,
    };
    assert!(comments
        .post(&subject(), &evil_registered, "hi")
        .await
        .is_err());
}
