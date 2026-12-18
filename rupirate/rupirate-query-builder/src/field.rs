//! `AllowedField`: one field a sparse fieldset may ask for.

use laravel::model::{Column, Model};

/// One field an endpoint allows in `fields[table]=id,title`.
///
/// ```ignore
/// AllowedField::field(Post::title)
/// AllowedField::alias("headline", Post::title)
/// AllowedField::relation_field("author", "name")
/// ```
///
/// A model query in Laravel Rust always reads every column, because
/// a model needs them all to hydrate. Sparse fields therefore do
/// the two things that are safe and useful here: they are validated
/// against the allow-list (an unlisted field is a `400`, never a
/// selected identifier), and the resolved list is handed back
/// through [`QueryBuilder::requested_fields`](crate::QueryBuilder::requested_fields)
/// so your serializer shapes the response with exactly the fields
/// the client asked for. See the documentation for the full story.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AllowedField {
    table: Option<String>,
    name: String,
    column: String,
}

impl AllowedField {
    /// Allow a model column under its own name.
    #[must_use]
    pub fn field<M: Model, T>(column: Column<M, T>) -> Self {
        Self {
            table: None,
            name: column.name().to_string(),
            column: column.name().to_string(),
        }
    }

    /// Allow a model column under a public alias, so renaming a
    /// column does not change your API.
    #[must_use]
    pub fn alias<M: Model, T>(name: impl Into<String>, column: Column<M, T>) -> Self {
        Self {
            table: None,
            name: name.into(),
            column: column.name().to_string(),
        }
    }

    /// Allow a field of a related table, addressed as
    /// `fields[author]=name`. The field is validated and reported
    /// back for shaping the included relation; the relation itself
    /// still loads whole, for the same hydration reason.
    #[must_use]
    pub fn relation_field(table: impl Into<String>, name: impl Into<String>) -> Self {
        let name = name.into();
        Self {
            table: Some(table.into()),
            column: name.clone(),
            name,
        }
    }

    /// The public name a client sends.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The column the name resolves to.
    #[must_use]
    pub fn column(&self) -> &str {
        &self.column
    }

    /// The table the field belongs to: `None` for the model's own
    /// table, the relation name for a related field.
    #[must_use]
    pub fn table(&self) -> Option<&str> {
        self.table.as_deref()
    }
}
