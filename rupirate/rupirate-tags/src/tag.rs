//! The [`Tag`] row, the [`Subject`] it attaches to, and the
//! normalization that gives a tag its identity: a display name and
//! a slug, unique within its type.

use laravel::str::Str;

use crate::error::{TagsError, TagsResult};

/// The longest tag type accepted, in characters.
pub const MAX_TYPE_CHARS: usize = 64;

/// The longest subject (taggable) type accepted, in characters.
/// These columns are `string` columns (varchar 255 where enforced).
pub const MAX_SUBJECT_TYPE_CHARS: usize = 255;

/// One tag: a name, its slug, and the type namespace it lives in.
///
/// Identity is `(tag_type, slug)`, enforced by a unique index, so
/// `Rust Lang`, `rust-lang`, and `RUST  LANG` are one tag within a
/// type, and the first display name written wins. The same slug in
/// two types is two tags: a `category` named `rust` and a `skill`
/// named `rust` never leak into each other. The untyped namespace
/// is the empty string, stored as a value rather than NULL so the
/// unique index holds on every database.
#[derive(
    Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, laravel::db::FromRow,
)]
pub struct Tag {
    /// The tag id.
    pub id: i64,
    /// The display name, as first written (trimmed, whitespace
    /// collapsed).
    pub name: String,
    /// The normalized slug: the identity within the type.
    pub slug: String,
    /// The type namespace, or empty for untyped tags.
    pub tag_type: String,
    /// Display order among tags of the same type. Lower first;
    /// ties break by slug.
    pub order_column: i64,
    /// Creation time.
    pub created_at: laravel::time::Timestamp,
    /// Last update time.
    pub updated_at: laravel::time::Timestamp,
}

/// What a tag attaches to: a polymorphic type and id, such as
/// `("post", 42)`.
///
/// Build a `Subject` from server-side data (the model being shown),
/// never from a type name the request supplied: a request that can
/// name any type and id can tag anything, including models that
/// were never meant to take tags.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Subject {
    kind: String,
    id: i64,
}

impl Subject {
    /// A subject from its morph type and id. The type is your own
    /// stable morph name; the id must be positive.
    ///
    /// # Errors
    ///
    /// Fails with [`InvalidSubject`](TagsError::InvalidSubject) on
    /// an empty, oversized, or control-carrying type, or a
    /// non-positive id.
    pub fn new(kind: impl Into<String>, id: i64) -> TagsResult<Self> {
        let kind = kind.into();
        let valid_kind = !kind.is_empty()
            && kind.chars().count() <= MAX_SUBJECT_TYPE_CHARS
            && kind
                .chars()
                .all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '\\' | '/' | ':'));
        if !valid_kind || id <= 0 {
            return Err(TagsError::InvalidSubject);
        }
        Ok(Self { kind, id })
    }

    /// The morph type, such as `post`.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// The subject model's id.
    #[must_use]
    pub fn id(&self) -> i64 {
        self.id
    }
}

/// Normalize a tag name for storage: trim, collapse runs of
/// whitespace to one space, refuse control characters and empty
/// names, and enforce the character cap.
///
/// # Errors
///
/// Fails with [`InvalidName`](TagsError::InvalidName) or
/// [`NameTooLong`](TagsError::NameTooLong).
pub fn normalize_name(raw: &str, max_chars: usize) -> TagsResult<String> {
    if raw.len() > 4096 + max_chars.saturating_mul(8) {
        return Err(TagsError::NameTooLong {
            given: raw.chars().count(),
            max: max_chars,
        });
    }
    if raw.chars().any(|c| c.is_control() && !c.is_whitespace()) {
        return Err(TagsError::InvalidName);
    }
    // Display names render beside content: markup is refused and
    // bidi/zero-width formatting characters are stripped, so a tag
    // cannot spoof another name or break out of its element.
    if raw.contains(['<', '>']) {
        return Err(TagsError::InvalidName);
    }
    let stripped: String = raw
        .chars()
        .filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}' | '\u{061c}'))
        .collect();
    let name = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(TagsError::InvalidName);
    }
    let given = name.chars().count();
    if given > max_chars {
        return Err(TagsError::NameTooLong {
            given,
            max: max_chars,
        });
    }
    let slug = slugify(&name);
    // Transliteration can expand a name (`ß` becomes `ss`), and
    // the slug column is a string column: a slug past 255
    // characters is refused here instead of failing at insert on
    // databases that enforce varchar length.
    if slug.is_empty() || slug.chars().count() > 255 {
        return Err(TagsError::InvalidName);
    }
    Ok(name)
}

/// The slug for a normalized name, through the framework's own
/// slug conversion so a tag slug reads the same as a slug anywhere
/// else in Laravel Rust. Accents transliterate first (`café`
/// becomes `cafe`), and emoji are dropped before transliteration
/// so an emoji-only name slugifies to nothing instead of to the
/// emoji's spoken name.
#[must_use]
pub fn slugify(name: &str) -> String {
    let stripped: String = name
        .chars()
        .take(4096)
        .filter(|c| {
            !matches!(*c,
                '\u{1f000}'..='\u{1faff}'
                | '\u{2600}'..='\u{27bf}'
                | '\u{fe0f}'
                | '\u{200d}')
        })
        .collect();
    stripped.ascii().slug_with("-")
}

/// Normalize a tag type: trimmed, lowercased, a short token of
/// letters, digits, hyphens, and underscores starting with a
/// letter or digit. The empty string is the untyped namespace.
///
/// # Errors
///
/// Fails with [`InvalidType`](TagsError::InvalidType).
pub fn normalize_type(raw: &str) -> TagsResult<String> {
    let tag_type = raw.trim().to_ascii_lowercase();
    if tag_type.is_empty() {
        return Ok(tag_type);
    }
    let valid = tag_type.chars().count() <= MAX_TYPE_CHARS
        && tag_type
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_alphanumeric())
        && tag_type
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !valid {
        return Err(TagsError::InvalidType);
    }
    Ok(tag_type)
}

/// Parse a comma-separated tag list, the shape a tag input field
/// submits: `"rust, Laravel Rust,, rust"` becomes
/// `["rust", "Laravel Rust"]`. Entries are normalized, empties
/// dropped, and duplicates removed by slug, first spelling wins.
///
/// # Errors
///
/// Fails on the first invalid or oversized entry, and when the
/// list holds more than `max_tags` distinct tags.
pub fn parse_tag_list(
    raw: &str,
    max_name_chars: usize,
    max_tags: usize,
) -> TagsResult<Vec<String>> {
    if raw.len() > 65_536 {
        return Err(TagsError::TooManyTags {
            given: max_tags + 1,
            max: max_tags,
        });
    }
    let mut names: Vec<String> = Vec::new();
    let mut slugs: Vec<String> = Vec::new();
    for (index, entry) in raw.split(',').enumerate() {
        if entry.trim().is_empty() {
            continue;
        }
        if index >= 10_000 {
            // Never silently truncate the list: entries past the
            // scan cap are an error the caller can see.
            return Err(TagsError::TooManyTags {
                given: index + 1,
                max: 10_000,
            });
        }
        let name = normalize_name(entry, max_name_chars)?;
        let slug = slugify(&name);
        if slugs.contains(&slug) {
            continue;
        }
        if names.len() >= max_tags {
            return Err(TagsError::TooManyTags {
                given: names.len() + 1,
                max: max_tags,
            });
        }
        slugs.push(slug);
        names.push(name);
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_normalize_and_slugify() {
        assert_eq!(normalize_name("  Rust   Lang ", 100).unwrap(), "Rust Lang");
        assert_eq!(slugify("Rust Lang"), "rust-lang");
        assert_eq!(slugify("café"), "cafe");
        assert_eq!(slugify("C++"), "c");
        assert!(normalize_name("", 100).is_err());
        assert!(normalize_name("   ", 100).is_err());
        assert!(normalize_name("!!!", 100).is_err());
        assert!(normalize_name("\u{1f600}", 100).is_err());
        assert!(normalize_name("a\0b", 100).is_err());
        assert!(matches!(
            normalize_name("abcdef", 5),
            Err(TagsError::NameTooLong { .. })
        ));
    }

    #[test]
    fn types_are_tokens() {
        assert_eq!(normalize_type(" Category ").unwrap(), "category");
        assert_eq!(normalize_type("").unwrap(), "");
        assert_eq!(normalize_type("skill-level_2").unwrap(), "skill-level_2");
        for raw in ["a b", "a'b", "-lead", "a/b", "café"] {
            assert!(normalize_type(raw).is_err(), "{raw:?} must be refused");
        }
        assert!(normalize_type(&"a".repeat(65)).is_err());
    }

    #[test]
    fn subjects_validate() {
        assert!(Subject::new("post", 42).is_ok());
        assert!(Subject::new("App\\Models\\Post", 42).is_ok());
        assert!(Subject::new("", 42).is_err());
        assert!(Subject::new("post", 0).is_err());
        assert!(Subject::new("post", -1).is_err());
        assert!(Subject::new("post'; DROP", 42).is_err());
    }

    #[test]
    fn tag_lists_parse_and_dedupe_by_slug() {
        assert_eq!(
            parse_tag_list("rust, Laravel Rust,, RUST, rust-lang", 100, 10).unwrap(),
            vec![
                "rust".to_string(),
                "Laravel Rust".to_string(),
                "rust-lang".to_string()
            ]
        );
        assert!(parse_tag_list("a,b,c", 100, 2).is_err());
        assert!(parse_tag_list(&"a,".repeat(10_001), 100, 10).is_err());
        assert!(normalize_name("<b>rust</b>", 100).is_err());
        assert_eq!(normalize_name("ru\u{202e}st", 100).unwrap(), "rust");
    }
}
