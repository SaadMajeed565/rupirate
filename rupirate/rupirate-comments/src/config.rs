use laravel::config::Section;

/// Configuration for the comments package.
///
/// These settings build the injected
/// [`Comments`](crate::Comments), [`Moderation`](crate::Moderation),
/// and [`Reactions`](crate::Reactions) services. Read from the
/// environment when the provider's `config` hook runs. Applications
/// override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct CommentsConfig {
    /// Whether a new comment waits in the moderation queue instead
    /// of appearing at once. On by default: a public comment form
    /// that publishes instantly is a spam invitation. Turn it off
    /// for trusted, signed-in communities.
    #[env("COMMENTS_REQUIRE_APPROVAL", default = true)]
    pub require_approval: bool,

    /// Whether a guest (a display name, no account) may comment.
    /// Off by default. A guest name proves nothing, so guest
    /// comments can never be edited or deleted by name; see
    /// [`OwnerOnlyPolicy`](crate::OwnerOnlyPolicy).
    #[env("COMMENTS_ALLOW_GUESTS", default = false)]
    pub allow_guests: bool,

    /// The longest body accepted, in characters. Values outside
    /// `1..=100000` are clamped when the service is built.
    #[env("COMMENTS_MAX_BODY_CHARS", default = 5000)]
    pub max_body_chars: i64,

    /// The deepest a reply may nest. A root comment is depth 0, so
    /// the default allows five levels of replies under it. `0`
    /// turns replies off. Values outside `0..=32` are clamped.
    #[env("COMMENTS_MAX_DEPTH", default = 5)]
    pub max_depth: i64,

    /// Whether reactions (`like`, `heart`, and friends) are on.
    #[env("COMMENTS_REACTIONS", default = true)]
    pub reactions: bool,

    /// Whether editing an approved comment sends it back through
    /// moderation. Only matters when `require_approval` is on.
    /// On by default, so an approved comment cannot be swapped for
    /// spam after a moderator has seen it.
    #[env("COMMENTS_REAPPROVE_ON_EDIT", default = true)]
    pub reapprove_on_edit: bool,
}
