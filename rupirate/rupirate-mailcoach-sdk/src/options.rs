//! Options for list endpoints: page, page size, sort, and filters.
//!
//! List endpoints accept `&ListOptions`; unset values use the server's
//! defaults. Filters use the `filter[name]` convention and are URL-encoded
//! once, exactly as the upstream SDK does.

use url::form_urlencoded;

/// Options for a list endpoint (the `all` methods of the concept
/// accessors, campaign statistics, and list tags).
///
/// ```rust
/// use rupirate_mailcoach_sdk::ListOptions;
///
/// let options = ListOptions::default()
///     .page(2)
///     .per_page(25)
///     .sort("-sent")
///     .filter("status", "sent");
/// ```
#[derive(Debug, Clone, Default)]
pub struct ListOptions {
    page: Option<u32>,
    per_page: Option<u32>,
    sort: Option<String>,
    filters: Vec<(String, String)>,
}

impl ListOptions {
    /// Request this page (1-based; zero clamps to the first page).
    /// Unset uses the server default.
    pub fn page(mut self, page: u32) -> Self {
        self.page = Some(page.max(1));
        self
    }

    /// Request this many items per page, clamped to 1..=1000 so a
    /// typo cannot ask the server for an unbounded page. Unset uses
    /// the server default.
    pub fn per_page(mut self, per_page: u32) -> Self {
        self.per_page = Some(per_page.clamp(1, 1000));
        self
    }

    /// Sort by this field (`-sent` sorts descending). Which fields an
    /// endpoint accepts depends on the endpoint and Mailcoach version.
    pub fn sort(mut self, sort: impl Into<String>) -> Self {
        let sort = sort.into();
        // An empty sort is no sort, not `sort=`.
        self.sort = if sort.trim().is_empty() {
            None
        } else {
            Some(sort)
        };
        self
    }

    /// Add a `filter[name]=value` filter. Values are URL-encoded once when
    /// the query string is built; callers pass the raw value.
    pub fn filter(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        let name = name.into();
        // A filter with no name would send `filter[]=value`, which no
        // endpoint accepts. Drop it instead of spending the request.
        if !name.trim().is_empty() && self.filters.len() < 50 {
            self.filters.push((name, value.into()));
        }
        self
    }

    /// The query string for these options, without a leading `?`.
    /// Empty when no option is set.
    pub fn to_query(&self) -> String {
        let mut pairs: Vec<(String, String)> = Vec::new();
        if let Some(page) = self.page {
            pairs.push(("page".to_string(), page.to_string()));
        }
        if let Some(per_page) = self.per_page {
            pairs.push(("per_page".to_string(), per_page.to_string()));
        }
        if let Some(sort) = &self.sort {
            pairs.push(("sort".to_string(), sort.clone()));
        }
        for (name, value) in &self.filters {
            pairs.push((format!("filter[{name}]"), value.clone()));
        }
        let mut serializer = form_urlencoded::Serializer::new(String::new());
        for (name, value) in pairs {
            serializer.append_pair(&name, &value);
        }
        serializer.finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn options_clamp_and_drop_empties() {
        let query = ListOptions::default()
            .page(0)
            .per_page(0)
            .sort("  ")
            .filter("", "x")
            .filter("status", "sent")
            .to_query();
        assert!(query.contains("page=1"), "{query}");
        assert!(query.contains("per_page=1"), "{query}");
        assert!(!query.contains("sort="), "{query}");
        assert!(query.contains("filter%5Bstatus%5D=sent"), "{query}");
        assert_eq!(
            ListOptions::default().per_page(999_999).to_query(),
            "per_page=1000"
        );
    }
}
