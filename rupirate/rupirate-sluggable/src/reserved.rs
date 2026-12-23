//! Words a slug may never be, because the application already uses
//! them as routes.

use std::collections::HashSet;

use crate::slugifier::Slugifier;

/// Slugs that are never handed out, because they collide with routes
/// an application commonly owns (`/admin`, `/login`, `/api`, ...).
///
/// A reserved word is treated exactly like a slug another row already
/// has: generation moves on to the suffixed form (`admin-2`). The
/// check runs on the slugified word, so reserving `"Admin Panel"`
/// reserves `admin-panel`.
///
/// The defaults cover the routes most applications have. Add your own
/// with [`ReservedWords::reserve`], or start empty with
/// [`ReservedWords::none`] and reserve only what you need.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReservedWords {
    words: HashSet<String>,
}

/// The route words reserved by default.
const DEFAULTS: &[&str] = &[
    "admin",
    "api",
    "login",
    "logout",
    "register",
    "signup",
    "signin",
    "dashboard",
    "settings",
    "account",
    "profile",
    "search",
    "new",
    "edit",
    "create",
    "delete",
    "index",
    "show",
    "home",
    "about",
    "contact",
    "help",
    "support",
    "terms",
    "privacy",
    "feed",
    "rss",
    "sitemap",
    "robots.txt",
    "favicon.ico",
    "assets",
    "static",
    "public",
    "uploads",
    "storage",
];

impl Default for ReservedWords {
    fn default() -> Self {
        Self::defaults()
    }
}

impl ReservedWords {
    /// The default set: common application routes such as `admin`,
    /// `login`, and `api`.
    #[must_use]
    pub fn defaults() -> Self {
        Self {
            words: DEFAULTS.iter().map(|word| (*word).to_owned()).collect(),
        }
    }

    /// No reserved words at all. Every slug is available, including
    /// `admin`.
    #[must_use]
    pub fn none() -> Self {
        Self {
            words: HashSet::new(),
        }
    }

    /// Reserve `words` on top of the words already reserved. Each
    /// word is slugified with the default slugifier, so
    /// `"Admin Panel"` reserves `admin-panel`; when the words are
    /// used with a different separator they are slugified again
    /// with that separator, so the reserved form always matches
    /// the form generation produces. Words that slugify to nothing
    /// are ignored.
    #[must_use]
    pub fn reserve(mut self, words: impl IntoIterator<Item = impl Into<String>>) -> Self {
        let slugifier = Slugifier::default();
        for word in words {
            if let Ok(slug) = slugifier.slugify(&word.into()) {
                if !slug.is_empty() {
                    self.words.insert(slug);
                }
            }
        }
        self
    }

    /// This set with every word slugified by `slugifier`, so the
    /// reserved forms match the slugs that slugifier produces.
    /// This matters for the dotted defaults (`robots.txt`,
    /// `favicon.ico`) and for any word reserved as user-facing
    /// text: with a `_` separator, `robots.txt` must reserve
    /// `robotstxt`, because that is the slug a post titled
    /// "Robots.txt" would get.
    ///
    /// # Errors
    ///
    /// Fails when the slugifier's separator is invalid.
    pub(crate) fn slugified(&self, slugifier: &Slugifier) -> laravel::Result<Self> {
        let mut words = HashSet::new();
        for word in &self.words {
            // Keep the raw form too: an explicit slug typed as
            // `robots.txt` must be refused exactly like the
            // generated `robotstxt`.
            words.insert(word.to_lowercase());
            let slug = slugifier.slugify(word)?;
            if !slug.is_empty() {
                words.insert(slug);
            }
        }
        Ok(Self { words })
    }

    /// Reserve `words` after slugifying each one with `slugifier`, so
    /// `"Admin Panel"` reserves `admin-panel`. Words that slugify to
    /// nothing are ignored.
    ///
    /// # Errors
    ///
    /// Fails when the slugifier's separator is invalid.
    pub fn reserve_slugified(
        mut self,
        slugifier: &Slugifier,
        words: impl IntoIterator<Item = impl AsRef<str>>,
    ) -> laravel::Result<Self> {
        for word in words {
            let slug = slugifier.slugify(word.as_ref())?;
            if !slug.is_empty() {
                self.words.insert(slug);
            }
        }
        Ok(self)
    }

    /// Stop reserving `word`, for example to hand out `about` as a
    /// page slug after all.
    #[must_use]
    pub fn allow(mut self, word: &str) -> Self {
        self.words.remove(&word.to_lowercase());
        if let Ok(slug) = Slugifier::default().slugify(word) {
            self.words.remove(&slug);
        }
        self
    }

    /// Whether `slug` is reserved. The comparison is
    /// case-insensitive, so a slug set by hand as `ADMIN` is
    /// refused exactly like a generated `admin`: route words do not
    /// stop colliding because of capital letters. Pass the finished
    /// slug, not the source text.
    #[must_use]
    pub fn contains(&self, slug: &str) -> bool {
        self.words.contains(&slug.trim().to_lowercase())
    }

    /// How many words are reserved.
    #[must_use]
    pub fn len(&self) -> usize {
        self.words.len()
    }

    /// Whether nothing is reserved.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.words.is_empty()
    }
}
