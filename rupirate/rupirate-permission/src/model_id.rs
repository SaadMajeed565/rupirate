//! A model's id: an integer primary key, or a string primary key
//! (a UUID, a ULID, or any other string key).
//!
//! The pivot tables carry both forms: `model_id` (integer) and
//! `model_uuid` (string). Exactly one is set on a row, so an integer
//! id and a string id can never collide: model `42` and model `"42"`
//! are different models, and each sees only its own roles and
//! permissions.
//!
//! Every service method that takes a model id accepts
//! `impl Into<ModelId>`, so existing callers passing an `i64` keep
//! working unchanged, and callers with a string id pass the string:
//!
//! ```no_run
//! # async fn example(roles: &rupirate_permission::Roles) -> laravel::Result<()> {
//! roles.give("user", 42, "editor", None).await?;
//! roles
//!     .give("user", "550e8400-e29b-41d4-a716-446655440000", "editor", None)
//!     .await?;
//! # Ok(())
//! # }
//! ```

/// A model's id: an integer primary key, or a string primary key.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ModelId {
    /// An integer primary key, e.g. `42`.
    Int(i64),
    /// A string primary key: a UUID, a ULID, or any other string key.
    /// The string is stored as-is; it is not validated as a UUID,
    /// so ULIDs and other string keys work too.
    Text(String),
}

impl From<i64> for ModelId {
    fn from(id: i64) -> Self {
        ModelId::Int(id)
    }
}

impl From<i32> for ModelId {
    fn from(id: i32) -> Self {
        ModelId::Int(id.into())
    }
}

impl From<u32> for ModelId {
    fn from(id: u32) -> Self {
        ModelId::Int(id.into())
    }
}

impl From<u64> for ModelId {
    fn from(id: u64) -> Self {
        // The scaffold `User` model's id is a `u64`, so the route
        // middleware must accept it. A database bigint key never
        // exceeds `i64::MAX`; a larger value (only reachable from a
        // hand-made id) keeps its exact digits as a text id instead
        // of wrapping or saturating into another model's id.
        match i64::try_from(id) {
            Ok(id) => ModelId::Int(id),
            Err(_) => ModelId::Text(id.to_string()),
        }
    }
}

impl From<usize> for ModelId {
    fn from(id: usize) -> Self {
        ModelId::from(id as u64)
    }
}

impl From<String> for ModelId {
    fn from(id: String) -> Self {
        ModelId::Text(id)
    }
}

impl From<&str> for ModelId {
    fn from(id: &str) -> Self {
        ModelId::Text(id.to_owned())
    }
}

impl From<&String> for ModelId {
    fn from(id: &String) -> Self {
        ModelId::Text(id.clone())
    }
}

impl ModelId {
    /// The integer id, when this is one.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            ModelId::Int(id) => Some(*id),
            ModelId::Text(_) => None,
        }
    }

    /// The string id, when this is one.
    pub fn as_text(&self) -> Option<&str> {
        match self {
            ModelId::Int(_) => None,
            ModelId::Text(id) => Some(id),
        }
    }

    /// The (`model_id`, `model_uuid`) pair to bind in queries: exactly
    /// one is `Some`, the other is `None` (bound as SQL `NULL`).
    pub fn parts(&self) -> (Option<i64>, Option<String>) {
        match self {
            ModelId::Int(id) => (Some(*id), None),
            ModelId::Text(id) => (None, Some(id.clone())),
        }
    }

    /// The id as it appears in log lines and cache keys: the integer
    /// itself, or the string itself.
    pub fn display(&self) -> String {
        match self {
            ModelId::Int(id) => id.to_string(),
            ModelId::Text(id) => id.clone(),
        }
    }

    /// The id as it appears in a cache key. The string form is
    /// prefixed so an integer id and the same digits as a string id
    /// (`42` vs `"42"`) never share a cache entry.
    pub fn cache_key(&self) -> String {
        match self {
            ModelId::Int(id) => id.to_string(),
            ModelId::Text(id) => format!("text:{id}"),
        }
    }
}

impl std::fmt::Display for ModelId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display())
    }
}

#[cfg(test)]
mod tests {
    use super::ModelId;

    #[test]
    fn u64_ids_are_integer_ids() {
        // The scaffold User model id type; the route middleware
        // requires `U::Id: Into<ModelId>`.
        assert_eq!(ModelId::from(42_u64), ModelId::Int(42));
        assert_eq!(ModelId::from(i64::MAX as u64), ModelId::Int(i64::MAX));
    }

    #[test]
    fn u64_ids_past_i64_max_keep_their_digits() {
        let id = i64::MAX as u64 + 1;
        assert_eq!(ModelId::from(id), ModelId::Text(id.to_string()));
    }

    #[test]
    fn usize_ids_are_integer_ids() {
        assert_eq!(ModelId::from(42_usize), ModelId::Int(42));
    }
}
