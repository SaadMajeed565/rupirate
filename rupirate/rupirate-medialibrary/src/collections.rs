//! Collection definitions: rules for one named collection of a model,
//! like Spatie's `registerMediaCollections`.
//!
//! A `Collection` is registered on the library with
//! [`crate::MediaLibrary::with_collections`] and enforced in
//! `add_media`. Collections that are never registered behave exactly
//! as before: any file, any MIME type, no fallback URL.

/// Rules for one media collection.
#[derive(Debug, Clone, Default)]
pub struct Collection {
    /// Collection name, e.g. `"images"` or `"avatar"`.
    pub name: String,
    /// When true, adding a media to this collection deletes the
    /// model's existing media in the collection first (only the
    /// other rows — the new media is stored first, then the old ones
    /// are removed best-effort).
    pub single_file: bool,
    /// MIME types accepted in this collection. Empty means any type.
    /// Entries may be exact (`"image/png"`) or a wildcard
    /// (`"image/*"`).
    pub accepts_mime_types: Vec<String>,
    /// URL returned when a model has no media in this collection.
    pub fallback_url: Option<String>,
}

impl Collection {
    /// A collection with no rules (any file, any MIME type).
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Default::default()
        }
    }

    /// Only one file per model in this collection: a new upload
    /// replaces the previous one.
    pub fn single_file(mut self) -> Self {
        self.single_file = true;
        self
    }

    /// Only the listed MIME types may be added (exact matches and
    /// `type/*` wildcards).
    pub fn accepts_mime_types(
        mut self,
        mime_types: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.accepts_mime_types = mime_types.into_iter().map(|m| m.into()).collect();
        self
    }

    /// URL to return when a model has no media in this collection.
    pub fn fallback_url(mut self, url: impl Into<String>) -> Self {
        self.fallback_url = Some(url.into());
        self
    }

    /// Whether `mime` may be added to this collection. An empty
    /// allow-list accepts everything; a `None` MIME (unknown type)
    /// is accepted only by an empty allow-list.
    pub fn accepts(&self, mime: Option<&str>) -> bool {
        if self.accepts_mime_types.is_empty() {
            return true;
        }
        let Some(mime) = mime else {
            return false;
        };
        let mime = mime
            .split(';')
            .next()
            .unwrap_or("")
            .trim()
            .to_ascii_lowercase();
        self.accepts_mime_types.iter().any(|allowed| {
            let allowed = allowed.trim().to_ascii_lowercase();
            if let Some(prefix) = allowed.strip_suffix("/*") {
                mime.starts_with(prefix) && mime[prefix.len()..].starts_with('/')
            } else {
                allowed == mime
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collection_accepts_mime_rules() {
        let any = Collection::new("docs");
        assert!(any.accepts(Some("image/png")));
        assert!(any.accepts(None));

        let images = Collection::new("images").accepts_mime_types(["image/*"]);
        assert!(images.accepts(Some("image/jpeg")));
        assert!(images.accepts(Some("image/png; charset=binary")));
        assert!(!images.accepts(Some("application/pdf")));
        assert!(!images.accepts(None));

        let exact = Collection::new("pdfs").accepts_mime_types(["application/pdf"]);
        assert!(exact.accepts(Some("application/pdf")));
        assert!(!exact.accepts(Some("application/pdfx")));
    }
}
