//! `QueryBuilder`, the entry point, and the `QueryBuilders`
//! factory the provider registers.

use std::collections::HashSet;
use std::future::Future;

use laravel::db::{col, Builder};
use laravel::model::Model;
use laravel::pagination::{Paginate, Paginator};

use crate::append::AllowedAppend;
use crate::config::QueryBuilderConfig;
use crate::error::{QueryBuilderError, QueryBuilderResult};
use crate::field::AllowedField;
use crate::filter::{validate_public_name, AllowedFilter};
use crate::include::AllowedInclude;
use crate::params::{split_list, Limits, ParameterNames, QueryParams};
use crate::sort::{parse_sort_token, AllowedSort, SortRequest};

/// Allow-listed query parameters for one model, applied on top of
/// the framework's own query builder.
///
/// Declare what the endpoint allows, then hand it the request's
/// query string. It validates the whole parameter set first - an
/// unlisted filter, sort, include, or field is a typed `400` naming
/// what is allowed - and only then adds clauses to the query. It
/// builds on the framework builder rather than replacing it: start
/// from any query you already have, with your own clauses in place.
///
/// ```ignore
/// let posts = QueryBuilder::<Post>::for_model()
///     .allowed_filters([
///         AllowedFilter::partial("title", Post::title),
///         AllowedFilter::exact("author_id", Post::author_id),
///     ])
///     .allowed_sorts([
///         AllowedSort::field("title", Post::title),
///         AllowedSort::field("created_at", Post::created_at),
///     ])
///     .allowed_includes([AllowedInclude::relation("author", Post::author)])
///     .default_sort("-created_at")
///     .apply_to(Post::query().filter(Post::published.eq(true)), query_string)?
///     .paginate(25)
///     .await?;
/// ```
///
/// `GET /posts?filter[title]=hello&sort=title&include=author` then
/// returns published posts whose title contains `hello`, ordered by
/// title, with authors loaded. `filter[password]=x` is a `400`.
pub struct QueryBuilder<M: Model> {
    filters: Vec<AllowedFilter<M>>,
    sorts: Vec<AllowedSort<M>>,
    includes: Vec<AllowedInclude<M>>,
    fields: Vec<AllowedField>,
    appends: Vec<AllowedAppend>,
    default_sorts: Vec<SortRequest>,
    names: ParameterNames,
    limits: Limits,
    strict: bool,
    tiebreak_by_key: bool,
}

impl<M: Model> Default for QueryBuilder<M> {
    fn default() -> Self {
        Self::for_model()
    }
}

impl<M: Model> QueryBuilder<M> {
    /// A builder for model `M` with the compiled-in defaults:
    /// `filter` / `sort` / `include` / `fields` parameters, strict
    /// validation, and the default limits. The injected
    /// [`QueryBuilders`] factory builds the same thing from the
    /// package configuration instead.
    #[must_use]
    pub fn for_model() -> Self {
        Self {
            filters: Vec::new(),
            sorts: Vec::new(),
            includes: Vec::new(),
            fields: Vec::new(),
            appends: Vec::new(),
            default_sorts: Vec::new(),
            names: ParameterNames::default(),
            limits: Limits::default(),
            strict: true,
            tiebreak_by_key: false,
        }
    }

    pub(crate) fn with_settings(names: ParameterNames, limits: Limits, strict: bool) -> Self {
        Self {
            names,
            limits,
            strict,
            ..Self::for_model()
        }
    }

    /// Allow these filters. Calling this again adds more.
    #[must_use]
    pub fn allowed_filters(mut self, filters: impl IntoIterator<Item = AllowedFilter<M>>) -> Self {
        self.filters.extend(filters);
        self
    }

    /// Allow these sorts. Calling this again adds more.
    #[must_use]
    pub fn allowed_sorts(mut self, sorts: impl IntoIterator<Item = AllowedSort<M>>) -> Self {
        self.sorts.extend(sorts);
        self
    }

    /// Allow these includes. Calling this again adds more.
    #[must_use]
    pub fn allowed_includes(
        mut self,
        includes: impl IntoIterator<Item = AllowedInclude<M>>,
    ) -> Self {
        self.includes.extend(includes);
        self
    }

    /// Allow these sparse fields. Calling this again adds more.
    #[must_use]
    pub fn allowed_fields(mut self, fields: impl IntoIterator<Item = AllowedField>) -> Self {
        self.fields.extend(fields);
        self
    }

    /// Allow these appends. Calling this again adds more.
    #[must_use]
    pub fn allowed_appends(mut self, appends: impl IntoIterator<Item = AllowedAppend>) -> Self {
        self.appends.extend(appends);
        self
    }

    /// Sort by this when the client sends no `sort`, in the same
    /// syntax: `default_sort("-created_at")`. The sort must also be
    /// allowed. Without a default, an unsorted request stays
    /// unordered, which makes pagination unstable; set one.
    #[must_use]
    pub fn default_sort(mut self, sort: &str) -> Self {
        self.default_sorts = vec![parse_sort_token(sort.trim())];
        self
    }

    /// Several default sorts, applied in order.
    #[must_use]
    pub fn default_sorts<'a>(mut self, sorts: impl IntoIterator<Item = &'a str>) -> Self {
        self.default_sorts = sorts
            .into_iter()
            .map(|sort| parse_sort_token(sort.trim()))
            .collect();
        self
    }

    /// Whether unlisted parameters are errors. Strict is the
    /// default; turning it off ignores unlisted filters, sorts,
    /// includes, and fields instead, upstream's
    /// `disable_invalid_*_query_exception` behaviour. Limits and
    /// malformed values are still refused either way.
    #[must_use]
    pub fn strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Ignore unlisted parameters instead of refusing them. The
    /// same as `strict(false)`, named for the call site.
    #[must_use]
    pub fn ignore_invalid(self) -> Self {
        self.strict(false)
    }

    /// Rename the five query parameters.
    #[must_use]
    pub fn parameter_names(mut self, names: ParameterNames) -> Self {
        self.names = names;
        self
    }

    /// Replace the request limits.
    #[must_use]
    pub fn limits(mut self, limits: Limits) -> Self {
        self.limits = limits;
        self
    }

    /// Append the model key as the final ordering whenever a sort
    /// applies, so equal rows page in a stable sequence. Recommended
    /// with pagination.
    #[must_use]
    pub fn tiebreak_by_key(mut self) -> Self {
        self.tiebreak_by_key = true;
        self
    }

    /// The parameter names this builder reads.
    #[must_use]
    pub fn names(&self) -> &ParameterNames {
        &self.names
    }

    /// Check the allow-list itself: no duplicated names, no default
    /// sort that is not allowed, no field that is not a column of
    /// the model. `apply` runs this first; call it directly in a
    /// test to catch a bad definition at build time instead of on
    /// the first request.
    ///
    /// # Errors
    ///
    /// Fails with [`InvalidDefinition`](QueryBuilderError::InvalidDefinition)
    /// describing the inconsistency.
    pub fn validate(&self) -> QueryBuilderResult<()> {
        check_unique("filter", self.filters.iter().map(AllowedFilter::name))?;
        check_unique("sort", self.sorts.iter().map(AllowedSort::name))?;
        check_unique("include", self.includes.iter().map(AllowedInclude::name))?;
        check_unique("append", self.appends.iter().map(AllowedAppend::name))?;
        self.validate_parameter_names()?;
        for filter in &self.filters {
            validate_public_name("filter", filter.name())?;
            if let Some(error) = filter.definition_error() {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "filter `{}`: {error}",
                    filter.name()
                )));
            }
        }
        for append in &self.appends {
            validate_public_name("append", append.name())?;
        }
        for sort in &self.sorts {
            validate_public_name("sort", sort.name())?;
        }
        for include in &self.includes {
            if let Some(error) = include.definition_error() {
                return Err(QueryBuilderError::InvalidDefinition(error.to_string()));
            }
        }
        for default in &self.default_sorts {
            if !self.sorts.iter().any(|sort| sort.name() == default.name) {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "default sort `{}` is not an allowed sort",
                    default.name
                )));
            }
        }
        let mut seen_fields: HashSet<(Option<&str>, &str)> = HashSet::new();
        for field in &self.fields {
            validate_public_name("field", field.name())?;
            if let Some(table) = field.table() {
                validate_public_name("field table", table)?;
            }
            if !seen_fields.insert((field.table(), field.name())) {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "field `{}` is allowed more than once for the same table",
                    field.name()
                )));
            }
            if field.table().is_none()
                && !M::META
                    .columns
                    .iter()
                    .any(|column| column.name == field.column())
            {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "field `{}` resolves to `{}`, which is not a column of model `{}`",
                    field.name(),
                    field.column(),
                    M::META.name
                )));
            }
        }
        Ok(())
    }

    fn validate_parameter_names(&self) -> QueryBuilderResult<()> {
        let names = [
            ("filter", &self.names.filter),
            ("sort", &self.names.sort),
            ("include", &self.names.include),
            ("fields", &self.names.fields),
            ("append", &self.names.append),
        ];
        for (kind, name) in &names {
            let valid = !name.is_empty()
                && name
                    .chars()
                    .all(|c| !c.is_whitespace() && !"[],=&".contains(c));
            if !valid {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "the {kind} parameter name `{name}` is empty or contains parameter syntax"
                )));
            }
        }
        let mut seen: HashSet<&str> = HashSet::new();
        for (_, name) in &names {
            if !seen.insert(name.as_str()) {
                return Err(QueryBuilderError::InvalidDefinition(format!(
                    "the parameter name `{name}` is used for more than one parameter kind"
                )));
            }
        }
        Ok(())
    }

    /// Parse a query string with this builder's parameter names and
    /// limits, for use with
    /// [`apply_params`](QueryBuilder::apply_params) and
    /// [`requested_fields`](QueryBuilder::requested_fields).
    ///
    /// # Errors
    ///
    /// Fails the same way parsing in `apply` does.
    pub fn parse(&self, query: &str) -> QueryBuilderResult<QueryParams> {
        QueryParams::parse(query, &self.names, &self.limits)
    }

    /// Validate `query` and apply it to a fresh query for the model.
    ///
    /// # Errors
    ///
    /// Fails with a typed `400` for anything unlisted, malformed, or
    /// over a limit; nothing is applied on failure.
    pub fn apply(&self, query: &str) -> QueryBuilderResult<Builder<M>> {
        self.apply_to(laravel::model::__query::<M>(), query)
    }

    /// Validate `query` and apply it on top of a query you already
    /// built, keeping its clauses. This is how an endpoint scopes
    /// every request - published posts only, the current tenant -
    /// while clients filter within that scope.
    ///
    /// # Errors
    ///
    /// Fails the same way [`apply`](QueryBuilder::apply) does.
    pub fn apply_to(
        &self,
        query: Builder<M>,
        query_string: &str,
    ) -> QueryBuilderResult<Builder<M>> {
        let params = self.parse(query_string)?;
        self.apply_params(query, &params)
    }

    /// Validate already-parsed parameters and apply them on top of
    /// `query`.
    ///
    /// # Errors
    ///
    /// Fails the same way [`apply`](QueryBuilder::apply) does.
    pub fn apply_params(
        &self,
        mut query: Builder<M>,
        params: &QueryParams,
    ) -> QueryBuilderResult<Builder<M>> {
        self.validate()?;
        let plan = self.plan(params)?;

        for (filter, values) in &plan.filters {
            query = filter.apply(query, values, &self.limits)?;
        }
        for (include, rest) in &plan.includes {
            query = include.apply_path(query, rest);
        }
        let sorts = if plan.sorts.is_empty() {
            &self.default_sorts
        } else {
            &plan.sorts
        };
        for request in sorts {
            let sort = self
                .sorts
                .iter()
                .find(|sort| sort.name() == request.name)
                .expect("sorts are validated before they are applied");
            query = sort.apply(query, request.direction);
        }
        if self.tiebreak_by_key && !sorts.is_empty() {
            query = query.order_by(col(M::META.key.name()).asc());
        }
        Ok(query)
    }

    /// The columns the client asked for on the model's own table,
    /// resolved from aliases, with the key first. `None` when the
    /// client sent no fieldset for the model, meaning "every
    /// field". Shape your response with this list; the query itself
    /// still reads every column, because a model needs them all.
    ///
    /// # Errors
    ///
    /// Fails when a requested field is not allowed, in strict mode.
    pub fn requested_fields(
        &self,
        params: &QueryParams,
    ) -> QueryBuilderResult<Option<Vec<String>>> {
        self.validate()?;
        let plan = self.plan(params)?;
        Ok(plan.model_fields.map(|mut columns| {
            let key = M::META.key.name().to_string();
            columns.retain(|column| column != &key);
            columns.insert(0, key);
            columns
        }))
    }

    /// The fields the client asked for on a related table, resolved
    /// the same way. `None` when no fieldset was sent for it.
    ///
    /// # Errors
    ///
    /// Fails when a requested field is not allowed, in strict mode.
    pub fn requested_fields_for(
        &self,
        params: &QueryParams,
        table: &str,
    ) -> QueryBuilderResult<Option<Vec<String>>> {
        self.validate()?;
        let plan = self.plan(params)?;
        Ok(plan
            .relation_fields
            .into_iter()
            .find(|(name, _)| name == table)
            .map(|(_, columns)| columns))
    }

    /// The appends the client asked for, in request order with
    /// duplicates removed. Compute exactly these in your serializer.
    ///
    /// # Errors
    ///
    /// Fails when a requested append is not allowed, in strict mode,
    /// and the same way the rest of the parameter set can fail:
    /// the whole request is validated, not only its appends.
    pub fn requested_appends(&self, params: &QueryParams) -> QueryBuilderResult<Vec<String>> {
        self.validate()?;
        Ok(self.plan(params)?.appends)
    }

    /// Apply `query` and fetch every matching model.
    ///
    /// # Errors
    ///
    /// Fails with the typed `400` for invalid parameters, or the
    /// database error when the query fails.
    pub fn get(&self, query: &str) -> impl Future<Output = laravel::Result<Vec<M>>> + Send + '_ {
        let applied = self.apply(query);
        async move {
            let query = applied?;
            query.get().await
        }
    }

    /// Apply `query` and paginate the result with the framework
    /// paginator. The `page` parameter is the paginator's, read from
    /// the request by the framework; this package ignores it.
    ///
    /// # Errors
    ///
    /// Fails with the typed `400` for invalid parameters. Await the
    /// returned paginator for the database result.
    pub fn paginate(
        &self,
        query: &str,
        per_page: u64,
    ) -> QueryBuilderResult<Paginate<Paginator<M>>> {
        Ok(self.apply(query)?.paginate(per_page))
    }

    /// Validate the parameters against the allow-list and return
    /// the plan, applying nothing. This is what makes refusal
    /// atomic: every name is checked before any clause exists.
    fn plan<'a>(&'a self, params: &QueryParams) -> QueryBuilderResult<Plan<'a, M>> {
        let mut plan = Plan::default();

        // Filters.
        if params.filters().len() > self.limits.max_filters {
            return Err(QueryBuilderError::TooManyParameters {
                parameter: self.names.filter.clone(),
                count: params.filters().len(),
                max: self.limits.max_filters,
            });
        }
        let mut sent: HashSet<&str> = HashSet::new();
        for (name, values) in params.filters() {
            sent.insert(name.as_str());
            match self.filters.iter().find(|filter| filter.name() == name) {
                Some(filter) => {
                    if !filter.is_ignored(values) {
                        plan.filters.push((filter, values.clone()));
                    }
                }
                None => {
                    if self.strict {
                        return Err(QueryBuilderError::InvalidFilter {
                            filter: name.clone(),
                            allowed: self
                                .filters
                                .iter()
                                .map(|filter| filter.name().to_string())
                                .collect(),
                        });
                    }
                }
            }
        }
        for filter in &self.filters {
            if !sent.contains(filter.name()) {
                if let Some(default) = filter.default_value() {
                    plan.filters.push((filter, vec![default.to_string()]));
                }
            }
        }
        // Values are checked now, before any clause or callback
        // runs, so a bad value refuses the whole request atomically.
        for (filter, values) in &plan.filters {
            filter.validate_values(values, &self.limits)?;
        }

        // Sorts.
        if let Some(raw) = params.sort() {
            let tokens = split_list(raw, &self.names.sort)?;
            if tokens.len() > self.limits.max_sorts {
                return Err(QueryBuilderError::TooManyParameters {
                    parameter: self.names.sort.clone(),
                    count: tokens.len(),
                    max: self.limits.max_sorts,
                });
            }
            let mut seen: HashSet<String> = HashSet::new();
            for token in tokens {
                let request = parse_sort_token(&token);
                if !seen.insert(request.name.clone()) {
                    return Err(QueryBuilderError::MalformedQuery {
                        reason: format!("sort `{}` was sent more than once", request.name),
                    });
                }
                if self.sorts.iter().any(|sort| sort.name() == request.name) {
                    plan.sorts.push(request);
                } else if self.strict {
                    return Err(QueryBuilderError::InvalidSort {
                        sort: request.name,
                        allowed: self
                            .sorts
                            .iter()
                            .map(|sort| sort.name().to_string())
                            .collect(),
                    });
                }
            }
        }

        // Includes.
        if let Some(raw) = params.include() {
            let paths = split_list(raw, &self.names.include)?;
            if paths.len() > self.limits.max_includes {
                return Err(QueryBuilderError::TooManyParameters {
                    parameter: self.names.include.clone(),
                    count: paths.len(),
                    max: self.limits.max_includes,
                });
            }
            let mut seen: HashSet<String> = HashSet::new();
            for path in paths {
                if !seen.insert(path.clone()) {
                    continue;
                }
                let segments: Vec<String> = path.split('.').map(str::to_string).collect();
                let first = &segments[0];
                match self.includes.iter().find(|include| include.name() == first) {
                    Some(include) => {
                        if segments.iter().any(|segment| segment.is_empty()) {
                            if self.strict {
                                return Err(QueryBuilderError::InvalidInclude {
                                    include: path.clone(),
                                    allowed: self.include_names(),
                                });
                            }
                            continue;
                        }
                        match include.validate_path(&path, &segments[1..]) {
                            Ok(()) => plan.includes.push((include, segments[1..].to_vec())),
                            Err(error) => {
                                if self.strict {
                                    return Err(error);
                                }
                            }
                        }
                    }
                    None => {
                        if self.strict {
                            return Err(QueryBuilderError::InvalidInclude {
                                include: path.clone(),
                                allowed: self.include_names(),
                            });
                        }
                    }
                }
            }
        }

        // Fields.
        let mut field_count = 0usize;
        for (table, raw) in params.fields() {
            let requested = split_list(raw, &self.names.fields)?;
            if requested.is_empty() {
                continue;
            }
            field_count += requested.len();
            if field_count > self.limits.max_fields {
                return Err(QueryBuilderError::TooManyParameters {
                    parameter: self.names.fields.clone(),
                    count: field_count,
                    max: self.limits.max_fields,
                });
            }
            let is_model_table = table.as_deref().is_none_or(|table| table == M::META.table);
            if is_model_table {
                let columns = self.resolve_fields(None, &requested)?;
                plan.model_fields = Some(columns);
            } else {
                let table = table.as_deref().expect("checked above");
                if !self.fields.iter().any(|field| field.table() == Some(table)) {
                    if self.strict {
                        return Err(QueryBuilderError::InvalidField {
                            field: table.to_string(),
                            allowed: self.field_tables(),
                        });
                    }
                    continue;
                }
                let columns = self.resolve_fields(Some(table), &requested)?;
                // A repeated fieldset for one table replaces the
                // earlier one, the way a repeated scalar filter does.
                plan.relation_fields.retain(|(name, _)| name != table);
                plan.relation_fields.push((table.to_string(), columns));
            }
        }

        // Appends.
        if let Some(raw) = params.append() {
            let requested = split_list(raw, &self.names.append)?;
            if requested.len() > self.limits.max_appends {
                return Err(QueryBuilderError::TooManyParameters {
                    parameter: self.names.append.clone(),
                    count: requested.len(),
                    max: self.limits.max_appends,
                });
            }
            for name in requested {
                if self.appends.iter().any(|append| append.name() == name) {
                    if !plan.appends.contains(&name) {
                        plan.appends.push(name);
                    }
                } else if self.strict {
                    return Err(QueryBuilderError::InvalidAppend {
                        append: name,
                        allowed: self
                            .appends
                            .iter()
                            .map(|append| append.name().to_string())
                            .collect(),
                    });
                }
            }
        }

        Ok(plan)
    }

    fn resolve_fields(
        &self,
        table: Option<&str>,
        requested: &[String],
    ) -> QueryBuilderResult<Vec<String>> {
        let allowed: Vec<&AllowedField> = self
            .fields
            .iter()
            .filter(|field| field.table() == table)
            .collect();
        let mut columns: Vec<String> = Vec::new();
        for name in requested {
            match allowed.iter().find(|field| field.name() == name) {
                Some(field) => {
                    let column = field.column().to_string();
                    if !columns.contains(&column) {
                        columns.push(column);
                    }
                }
                None => {
                    if self.strict {
                        return Err(QueryBuilderError::InvalidField {
                            field: name.clone(),
                            allowed: allowed
                                .iter()
                                .map(|field| field.name().to_string())
                                .collect(),
                        });
                    }
                }
            }
        }
        Ok(columns)
    }

    fn include_names(&self) -> Vec<String> {
        self.includes
            .iter()
            .map(|include| include.name().to_string())
            .collect()
    }

    fn field_tables(&self) -> Vec<String> {
        let mut tables: Vec<String> = vec![M::META.table.to_string()];
        for field in &self.fields {
            if let Some(table) = field.table() {
                if !tables.iter().any(|existing| existing == table) {
                    tables.push(table.to_string());
                }
            }
        }
        tables
    }
}

/// The validated plan: everything checked, nothing applied yet.
struct Plan<'a, M: Model> {
    filters: Vec<(&'a AllowedFilter<M>, Vec<String>)>,
    sorts: Vec<SortRequest>,
    includes: Vec<(&'a AllowedInclude<M>, Vec<String>)>,
    model_fields: Option<Vec<String>>,
    relation_fields: Vec<(String, Vec<String>)>,
    appends: Vec<String>,
}

impl<M: Model> Default for Plan<'_, M> {
    fn default() -> Self {
        Self {
            filters: Vec::new(),
            sorts: Vec::new(),
            includes: Vec::new(),
            model_fields: None,
            relation_fields: Vec::new(),
            appends: Vec::new(),
        }
    }
}

fn check_unique<'a>(kind: &str, names: impl Iterator<Item = &'a str>) -> QueryBuilderResult<()> {
    let mut seen: HashSet<&str> = HashSet::new();
    for name in names {
        if !seen.insert(name) {
            return Err(QueryBuilderError::InvalidDefinition(format!(
                "{kind} `{name}` is allowed more than once"
            )));
        }
    }
    Ok(())
}

/// The injected factory: builds [`QueryBuilder`]s carrying the
/// package configuration, so parameter names, strictness, and limits
/// are set once for the whole application.
///
/// The provider registers one `QueryBuilders`; inject it in a
/// handler and call `for_model` per endpoint.
#[derive(Debug, Clone)]
pub struct QueryBuilders {
    names: ParameterNames,
    limits: Limits,
    strict: bool,
}

impl Default for QueryBuilders {
    fn default() -> Self {
        Self {
            names: ParameterNames::default(),
            limits: Limits::default(),
            strict: true,
        }
    }
}

impl QueryBuilders {
    /// A factory built from the package configuration.
    #[must_use]
    pub fn from_config(config: &QueryBuilderConfig) -> Self {
        Self {
            names: ParameterNames {
                filter: config.filter_parameter.clone(),
                sort: config.sort_parameter.clone(),
                include: config.include_parameter.clone(),
                fields: config.fields_parameter.clone(),
                append: config.append_parameter.clone(),
            },
            limits: Limits {
                max_filter_values: config.max_filter_values,
                max_filters: config.max_filters,
                max_sorts: config.max_sorts,
                max_includes: config.max_includes,
                max_appends: config.max_appends,
                max_fields: config.max_fields,
                ..Limits::default()
            },
            strict: config.strict,
        }
    }

    /// A builder for model `M` carrying this factory's settings.
    /// Declare the endpoint's allow-list on the result.
    #[must_use]
    pub fn for_model<M: Model>(&self) -> QueryBuilder<M> {
        QueryBuilder::with_settings(self.names.clone(), self.limits, self.strict)
    }

    /// The parameter names builders from this factory read.
    #[must_use]
    pub fn parameter_names(&self) -> &ParameterNames {
        &self.names
    }

    /// Whether builders from this factory refuse unlisted
    /// parameters.
    #[must_use]
    pub fn is_strict(&self) -> bool {
        self.strict
    }
}
