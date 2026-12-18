use laravel::config::Section;

/// Configuration for the query-builder package.
///
/// These settings build the injected
/// [`QueryBuilders`](crate::QueryBuilders) factory. A
/// [`QueryBuilder`](crate::QueryBuilder) built directly with
/// `QueryBuilder::for_model` uses the same defaults compiled in, and
/// every setting can be overridden per endpoint on the builder.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Section)]
pub struct QueryBuilderConfig {
    /// The query parameter that carries filters: `filter[name]=value`.
    #[env("QUERY_BUILDER_FILTER_PARAMETER", default = "filter")]
    pub filter_parameter: String,

    /// The query parameter that carries sorts: `sort=-created_at`.
    #[env("QUERY_BUILDER_SORT_PARAMETER", default = "sort")]
    pub sort_parameter: String,

    /// The query parameter that carries includes: `include=author`.
    #[env("QUERY_BUILDER_INCLUDE_PARAMETER", default = "include")]
    pub include_parameter: String,

    /// The query parameter that carries sparse fields:
    /// `fields[posts]=id,title`.
    #[env("QUERY_BUILDER_FIELDS_PARAMETER", default = "fields")]
    pub fields_parameter: String,

    /// The query parameter that carries appends: `append=excerpt`.
    #[env("QUERY_BUILDER_APPEND_PARAMETER", default = "append")]
    pub append_parameter: String,

    /// Whether an unlisted filter, sort, include, or field is an
    /// error. When false, unlisted parameters are ignored instead,
    /// upstream's `disable_invalid_*_query_exception` switches.
    /// Ignoring is never the default: a typo'd parameter silently
    /// returning unfiltered results is how data leaks.
    #[env("QUERY_BUILDER_STRICT", default = true)]
    pub strict: bool,

    /// The most comma-separated values one filter may carry, which
    /// bounds the generated `IN` list.
    #[env("QUERY_BUILDER_MAX_FILTER_VALUES", default = 100)]
    pub max_filter_values: usize,

    /// The most filters one request may carry.
    #[env("QUERY_BUILDER_MAX_FILTERS", default = 50)]
    pub max_filters: usize,

    /// The most sorts one request may carry.
    #[env("QUERY_BUILDER_MAX_SORTS", default = 10)]
    pub max_sorts: usize,

    /// The most include paths one request may carry, which bounds
    /// eager loading.
    #[env("QUERY_BUILDER_MAX_INCLUDES", default = 20)]
    pub max_includes: usize,

    /// The most appends one request may carry.
    #[env("QUERY_BUILDER_MAX_APPENDS", default = 20)]
    pub max_appends: usize,

    /// The most sparse fields one request may carry, across every
    /// fieldset.
    #[env("QUERY_BUILDER_MAX_FIELDS", default = 100)]
    pub max_fields: usize,
}
