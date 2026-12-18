//! Parsing the query string into the five parameter kinds.
//!
//! The parser is deliberately small and strict about shape: percent
//! decoding, `filter[name]=value`, `filter[name][]=value`,
//! `fields[table]=a,b`, and plain `sort` / `include` / `append`. Anything else
//! with a reserved parameter name is malformed, and every other
//! parameter (`page`, `per_page`, your own) is ignored, the way
//! upstream leaves pagination parameters to the paginator.

use crate::error::{QueryBuilderError, QueryBuilderResult};

/// The names of the five query parameters. Rename them when `filter`
/// or `sort` already means something else in your API.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterNames {
    /// The filter parameter, `filter` by default.
    pub filter: String,
    /// The sort parameter, `sort` by default.
    pub sort: String,
    /// The include parameter, `include` by default.
    pub include: String,
    /// The fields parameter, `fields` by default.
    pub fields: String,
    /// The append parameter, `append` by default.
    pub append: String,
}

impl Default for ParameterNames {
    fn default() -> Self {
        Self {
            filter: "filter".to_string(),
            sort: "sort".to_string(),
            include: "include".to_string(),
            fields: "fields".to_string(),
            append: "append".to_string(),
        }
    }
}

/// The limits one request is held to. Every limit exists so a client
/// cannot turn one request into an unbounded query: a huge `IN`
/// list, a hundred eager loads, a query string that takes longer to
/// parse than to answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// The most values one filter may carry.
    pub max_filter_values: usize,
    /// The most filters one request may carry.
    pub max_filters: usize,
    /// The most sorts one request may carry.
    pub max_sorts: usize,
    /// The most include paths one request may carry.
    pub max_includes: usize,
    /// The most appends one request may carry.
    pub max_appends: usize,
    /// The most sparse fields one request may carry, across every
    /// fieldset.
    pub max_fields: usize,
    /// The most `key=value` pairs in the whole query string.
    pub max_parameters: usize,
    /// The longest query string, in bytes.
    pub max_query_length: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_filter_values: 100,
            max_filters: 50,
            max_sorts: 10,
            max_includes: 20,
            max_appends: 20,
            max_fields: 100,
            max_parameters: 100,
            max_query_length: 16_384,
        }
    }
}

/// One request's parsed parameters, before any allow-list is applied.
///
/// Filters keep every value they were sent with: `filter[name][]=a`
/// and `filter[name][]=b` collect into two values, and a repeated
/// `filter[name]=a&filter[name]=b` keeps the last, the way PHP array
/// parameters behave upstream.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueryParams {
    filters: Vec<(String, Vec<String>)>,
    sort: Option<String>,
    include: Option<String>,
    fields: Vec<(Option<String>, String)>,
    append: Option<String>,
}

impl QueryParams {
    /// Parse a query string, with or without its leading `?`.
    ///
    /// # Errors
    ///
    /// Fails with [`MalformedQuery`](QueryBuilderError::MalformedQuery)
    /// on bad percent encoding, a reserved parameter in the wrong
    /// shape, or a repeated `sort` / `include`; and with
    /// [`TooManyParameters`](QueryBuilderError::TooManyParameters)
    /// past the pair and length limits.
    pub fn parse(query: &str, names: &ParameterNames, limits: &Limits) -> QueryBuilderResult<Self> {
        if query.len() > limits.max_query_length {
            return Err(QueryBuilderError::TooManyParameters {
                parameter: "query".to_string(),
                count: query.len(),
                max: limits.max_query_length,
            });
        }
        let query = query.strip_prefix('?').unwrap_or(query);
        let mut params = Self::default();
        if query.is_empty() {
            return Ok(params);
        }
        let pairs: Vec<&str> = query.split('&').filter(|pair| !pair.is_empty()).collect();
        if pairs.len() > limits.max_parameters {
            return Err(QueryBuilderError::TooManyParameters {
                parameter: "query".to_string(),
                count: pairs.len(),
                max: limits.max_parameters,
            });
        }
        for pair in pairs {
            let (raw_key, raw_value) = match pair.split_once('=') {
                Some((key, value)) => (key, value),
                None => (pair, ""),
            };
            let key = percent_decode(raw_key)?;
            let value = percent_decode(raw_value)?;
            params.push(&key, value, names)?;
        }
        Ok(params)
    }

    fn push(&mut self, key: &str, value: String, names: &ParameterNames) -> QueryBuilderResult<()> {
        if key == names.sort {
            if self.sort.is_some() {
                return Err(malformed(format!(
                    "the `{}` parameter was sent more than once",
                    names.sort
                )));
            }
            self.sort = Some(value);
            return Ok(());
        }
        if key == names.include {
            if self.include.is_some() {
                return Err(malformed(format!(
                    "the `{}` parameter was sent more than once",
                    names.include
                )));
            }
            self.include = Some(value);
            return Ok(());
        }
        if let Some(rest) = bracketed(key, &names.filter) {
            let (name, array) = parse_filter_key(rest, &names.filter)?;
            self.push_filter(name, value, array);
            return Ok(());
        }
        if key == names.filter {
            return Err(malformed(format!(
                "the `{}` parameter needs a filter name, such as `{}[name]=value`",
                names.filter, names.filter
            )));
        }
        if key == names.append {
            if self.append.is_some() {
                return Err(malformed(format!(
                    "the `{}` parameter was sent more than once",
                    names.append
                )));
            }
            self.append = Some(value);
            return Ok(());
        }
        if key == names.fields {
            self.fields.push((None, value));
            return Ok(());
        }
        if let Some(rest) = bracketed(key, &names.fields) {
            let table = parse_fields_key(rest, &names.fields)?;
            self.fields.push((Some(table), value));
            return Ok(());
        }
        // Any other parameter belongs to the endpoint or the
        // paginator, not to this package.
        Ok(())
    }

    fn push_filter(&mut self, name: String, value: String, array: bool) {
        if let Some((_, values)) = self
            .filters
            .iter_mut()
            .find(|(existing, _)| *existing == name)
        {
            if array {
                values.push(value);
            } else {
                *values = vec![value];
            }
        } else {
            self.filters.push((name, vec![value]));
        }
    }

    /// The filters that were sent, in order, each with its values.
    #[must_use]
    pub fn filters(&self) -> &[(String, Vec<String>)] {
        &self.filters
    }

    /// The raw `sort` value, if sent.
    #[must_use]
    pub fn sort(&self) -> Option<&str> {
        self.sort.as_deref()
    }

    /// The raw `include` value, if sent.
    #[must_use]
    pub fn include(&self) -> Option<&str> {
        self.include.as_deref()
    }

    /// The sparse fieldsets that were sent: an optional table name
    /// and the raw comma-separated field list.
    #[must_use]
    pub fn fields(&self) -> &[(Option<String>, String)] {
        &self.fields
    }

    /// The raw `append` value, if sent.
    #[must_use]
    pub fn append(&self) -> Option<&str> {
        self.append.as_deref()
    }

    /// Whether no parameter this package owns was sent.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.filters.is_empty()
            && self.sort.is_none()
            && self.include.is_none()
            && self.fields.is_empty()
            && self.append.is_none()
    }
}

fn malformed(reason: String) -> QueryBuilderError {
    QueryBuilderError::MalformedQuery { reason }
}

/// `key` is `name[...]`; returns the bracketed rest.
fn bracketed<'a>(key: &'a str, name: &str) -> Option<&'a str> {
    key.strip_prefix(name)?.strip_prefix('[')
}

/// Parse `name]`, `name][]`, refusing anything deeper or emptier.
fn parse_filter_key(rest: &str, parameter: &str) -> QueryBuilderResult<(String, bool)> {
    let (name, tail) = rest
        .split_once(']')
        .ok_or_else(|| malformed(format!("the `{parameter}` parameter is missing a `]`")))?;
    if name.is_empty() {
        return Err(malformed(format!(
            "the `{parameter}` parameter needs a filter name, such as `{parameter}[name]=value`"
        )));
    }
    match tail {
        "" => Ok((name.to_string(), false)),
        "[]" => Ok((name.to_string(), true)),
        _ => Err(malformed(format!(
            "filter `{name}` is nested too deeply; send `{parameter}[{name}]=value`"
        ))),
    }
}

/// Parse `table]`, refusing nesting.
fn parse_fields_key(rest: &str, parameter: &str) -> QueryBuilderResult<String> {
    let (table, tail) = rest
        .split_once(']')
        .ok_or_else(|| malformed(format!("the `{parameter}` parameter is missing a `]`")))?;
    if table.is_empty() || !tail.is_empty() {
        return Err(malformed(format!(
            "the `{parameter}` parameter takes a table name, such as `{parameter}[posts]=id,title`"
        )));
    }
    Ok(table.to_string())
}

/// Percent-decode one key or value, with `+` as a space. Bad escapes
/// and non-UTF-8 results are malformed, never lossy-decoded into a
/// different filter name than the client sent.
fn percent_decode(input: &str) -> QueryBuilderResult<String> {
    let bytes = input.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'+' => {
                decoded.push(b' ');
                index += 1;
            }
            b'%' => {
                let hex = bytes
                    .get(index + 1..index + 3)
                    .ok_or_else(|| malformed("incomplete percent encoding".to_string()))?;
                let hex = std::str::from_utf8(hex)
                    .map_err(|_| malformed("invalid percent encoding".to_string()))?;
                let byte = u8::from_str_radix(hex, 16)
                    .map_err(|_| malformed(format!("invalid percent encoding `%{hex}`")))?;
                decoded.push(byte);
                index += 3;
            }
            byte => {
                decoded.push(byte);
                index += 1;
            }
        }
    }
    if decoded.contains(&0) {
        // A NUL byte has no business in a parameter name or value,
        // and databases disagree about what to do with one.
        return Err(malformed(
            "the query string contains a NUL byte".to_string(),
        ));
    }
    String::from_utf8(decoded)
        .map_err(|_| malformed("the query string is not valid UTF-8".to_string()))
}

/// Split a comma-separated parameter value into trimmed, non-empty
/// tokens. An empty token (`sort=name,,title`, a trailing comma) is
/// malformed rather than silently dropped, because it usually means
/// a client built the list wrong.
pub(crate) fn split_list(value: &str, parameter: &str) -> QueryBuilderResult<Vec<String>> {
    if value.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut tokens = Vec::new();
    for token in value.split(',') {
        let token = token.trim();
        if token.is_empty() {
            return Err(malformed(format!(
                "the `{parameter}` parameter contains an empty entry"
            )));
        }
        tokens.push(token.to_string());
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::{Limits, ParameterNames, QueryParams};
    use crate::QueryBuilderError;

    fn parse(query: &str) -> Result<QueryParams, QueryBuilderError> {
        QueryParams::parse(query, &ParameterNames::default(), &Limits::default())
    }

    #[test]
    fn parses_every_parameter_kind() {
        let params = parse(
            "?filter[title]=hello+world&filter[tag][]=a&filter[tag][]=b\
             &sort=-created_at&include=author&fields[posts]=id,title&page=2",
        )
        .unwrap();
        assert_eq!(
            params.filters(),
            &[
                ("title".to_string(), vec!["hello world".to_string()]),
                ("tag".to_string(), vec!["a".to_string(), "b".to_string()]),
            ]
        );
        assert_eq!(params.sort(), Some("-created_at"));
        assert_eq!(params.include(), Some("author"));
        assert_eq!(
            params.fields(),
            &[(Some("posts".to_string()), "id,title".to_string())]
        );
    }

    #[test]
    fn repeated_scalar_filter_keeps_the_last() {
        let params = parse("filter[title]=first&filter[title]=second").unwrap();
        assert_eq!(
            params.filters(),
            &[("title".to_string(), vec!["second".to_string()])]
        );
    }

    #[test]
    fn percent_decoding_is_strict() {
        assert_eq!(
            parse("filter[title]=a%20b%26c").unwrap().filters()[0].1,
            vec!["a b&c".to_string()]
        );
        for query in [
            "filter[title]=%zz",
            "filter[title]=%2",
            "filter[title]=%",
            "filter[title]=%ff%fe",
            "filter[title]=a%00b",
        ] {
            assert!(
                matches!(parse(query), Err(QueryBuilderError::MalformedQuery { .. })),
                "{query}"
            );
        }
    }

    #[test]
    fn reserved_parameters_must_be_shaped_right() {
        for query in [
            "filter=title",
            "filter[]=x",
            "filter[title][nested]=x",
            "filter[title=x",
            "sort=a&sort=b",
            "include=a&include=b",
            "fields[]=id",
            "fields[posts][id]=x",
        ] {
            assert!(
                matches!(parse(query), Err(QueryBuilderError::MalformedQuery { .. })),
                "{query}"
            );
        }
    }

    #[test]
    fn unrelated_parameters_are_ignored() {
        let params = parse("page=2&per_page=50&search=hello").unwrap();
        assert!(params.is_empty());
    }
}
