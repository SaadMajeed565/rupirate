//! Turns a route table into an OpenAPI document.
//!
//! The generator is pure: it takes the framework's [`RouteInfo`] values and
//! the app's registered [`Operation`] metadata and returns an [`OpenApi`]
//! document. No framework state is read here, so it is unit-testable
//! without booting an application.

use std::collections::{BTreeMap, HashMap};

use laravel::routing::RouteInfo;
use serde_json::Value;

use crate::config::ScrambleConfig;
use crate::document::{Info, OpenApi, Operation, Parameter, Server, ServerVariable};

/// Methods `route:any` expands to. `HEAD` is left out: every `GET` route
/// already answers `HEAD`, and documenting it adds noise.
const ANY_METHODS: [&str; 6] = ["get", "post", "put", "patch", "delete", "options"];

/// Optional path segments multiply documented paths exponentially; cap work
/// so a hostile route table cannot blow memory or CPU during export.
const MAX_URI_EXPANSIONS: usize = 64;

/// One route, in the shape the generator needs. The framework's
/// [`RouteInfo`] converts into this, which keeps the generator pure and
/// unit-testable without booting an application.
#[derive(Debug, Clone)]
pub struct DocumentedRoute {
    /// The HTTP methods, as `RouteInfo` reports them (`GET`, `ANY`, ...).
    pub methods: Vec<String>,
    /// The URI pattern, e.g. `/api/users/{id}`.
    pub uri: String,
    /// The handler's path, e.g. `app::http::handlers::users::show`.
    pub handler: String,
    /// The domain pattern the route is bound to, if any, e.g.
    /// `{tenant}.example.com`.
    pub domain: Option<String>,
    /// The middleware type names on the route, outermost first, e.g.
    /// `laravel::auth::middleware::Authenticate`.
    pub middleware: Vec<String>,
}

impl From<&RouteInfo> for DocumentedRoute {
    fn from(route: &RouteInfo) -> Self {
        Self {
            methods: route.methods.clone(),
            uri: route.uri.clone(),
            handler: route.handler.clone(),
            domain: route.domain.clone(),
            middleware: route.middleware.clone(),
        }
    }
}

/// Build an OpenAPI document from routes.
///
/// `operations` maps a handler path (as `RouteInfo::handler` reports it,
/// e.g. `app::http::handlers::users::show`) to the metadata the app
/// registered for that handler. Routes without metadata still appear, with
/// their path parameters and a default `operationId`.
pub fn generate(
    routes: &[DocumentedRoute],
    operations: &HashMap<String, Operation>,
    config: &ScrambleConfig,
) -> OpenApi {
    let mut document = OpenApi::new(Info {
        title: config.title.clone(),
        version: config.version.clone(),
        description: config.description.clone(),
    });
    document.servers = config
        .server_urls()
        .into_iter()
        // A server URL is where API clients send credentials.
        // Only https, loopback http, and single-slash relative
        // URLs belong in the document: protocol-relative URLs,
        // userinfo, and plaintext remote hosts would aim those
        // credentials at another origin or expose them on the wire.
        .filter(|url| valid_server_url(url))
        .map(|url| Server {
            url,
            variables: BTreeMap::new(),
        })
        .collect();

    let excludes = config.exclude_patterns();
    let mut used_operation_ids: HashMap<String, usize> = HashMap::new();

    for route in routes {
        if excludes.iter().any(|pattern| excluded(&route.uri, pattern)) {
            continue;
        }
        // OpenAPI path keys start with `/`. A route table entry that
        // lacks it (or carries a query string) is normalized instead
        // of producing an invalid document.
        let route_uri = normalize_uri(&route.uri);
        for method in methods_of(route) {
            for uri in expand_optional_params(&route_uri) {
                let operation =
                    operation_for(route, &method, &uri, operations, &mut used_operation_ids);
                let item = document.paths.entry(uri).or_default();
                match item.get_mut(&method) {
                    // The same path and method on another domain: the
                    // framework allows it, but OpenAPI has one operation
                    // slot per path and method. Keep the first operation
                    // and record the other domain's server on it, so no
                    // domain is silently lost.
                    Some(existing) => {
                        for server in operation.servers {
                            if !existing.servers.iter().any(|s| s.url == server.url) {
                                existing.servers.push(server);
                            }
                        }
                    }
                    None => item.set(&method, operation),
                }
            }
        }
    }

    if config.bearer_auth {
        document.security = vec![BTreeMap::from([(
            "bearerAuth".to_owned(),
            Vec::<String>::new(),
        )])];
        ensure_bearer_scheme(&mut document, true);
    } else {
        ensure_bearer_scheme(&mut document, false);
    }

    collect_tags(&mut document);

    normalize(&mut document)
}

/// Add the `bearerAuth` scheme to the document's components when anything
/// in it requires it: a global setting, an operation's own security, or a
/// route behind the framework's `Authenticate` middleware.
fn ensure_bearer_scheme(document: &mut OpenApi, force: bool) {
    let needs_scheme = force
        || document
            .paths
            .values()
            .flat_map(|item| {
                item.operations()
                    .into_iter()
                    .map(|(_, operation)| operation)
            })
            .flat_map(|operation| operation.security.iter())
            .any(|requirement| requirement.contains_key("bearerAuth"));
    if needs_scheme {
        let mut components = document.components.take().unwrap_or_default();
        components
            .security_schemes
            .entry("bearerAuth".to_owned())
            .or_insert(
                serde_json::json!({ "type": "http", "scheme": "bearer", "bearerFormat": "JWT" }),
            );
        document.components = Some(components);
    }
}

/// The HTTP methods a route documents.
fn methods_of(route: &DocumentedRoute) -> Vec<String> {
    let mut methods = Vec::new();
    for method in &route.methods {
        let lower = method.to_ascii_lowercase();
        if lower == "any" {
            methods.extend(ANY_METHODS.iter().map(|m| m.to_string()));
        } else if lower != "head" {
            methods.push(lower);
        }
    }
    methods.sort();
    methods.dedup();
    methods
}

/// Whether `uri` matches an exclude pattern: `prefix/*` matches a prefix,
/// anything else matches exactly. Trailing slashes on `uri` are ignored so
/// `/up` excludes `/up/` as well.
fn normalize_uri(uri: &str) -> String {
    // No query stripping: `{id?}` optional parameters contain a `?`
    // that is part of the path pattern.
    if uri.starts_with('/') {
        uri.to_owned()
    } else {
        format!("/{uri}")
    }
}

fn excluded(uri: &str, pattern: &str) -> bool {
    let uri = normalize_path_for_exclude(&normalize_uri(uri));
    let pattern = normalize_uri(pattern);
    match pattern.strip_suffix("/*") {
        Some(prefix) => {
            let prefix = normalize_path_for_exclude(prefix);
            uri == prefix || uri.starts_with(&format!("{prefix}/"))
        }
        None => uri == normalize_path_for_exclude(&pattern),
    }
}

/// Collapse `//`, `/./`, and `/../` so an excluded path cannot be
/// evaded by spelling it with redundant segments.
fn normalize_path_for_exclude(uri: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for segment in uri.split('/') {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            segment => parts.push(segment),
        }
    }
    format!("/{}", parts.join("/"))
}

/// Whether a configured server URL may enter the document.
pub(crate) fn valid_server_url(url: &str) -> bool {
    if url.chars().any(|c| c.is_control() || c.is_whitespace()) {
        return false;
    }
    if let Some(rest) = url.strip_prefix("https://") {
        let authority = rest.split('/').next().unwrap_or_default();
        return !authority.is_empty() && !authority.contains('@');
    }
    if let Some(rest) = url.strip_prefix("http://") {
        let authority = rest.split('/').next().unwrap_or_default();
        if authority.contains('@') {
            return false;
        }
        let host = if let Some(end) = authority.find(']') {
            &authority[..=end]
        } else {
            authority.split(':').next().unwrap_or_default()
        };
        return matches!(host, "localhost" | "127.0.0.1" | "[::1]");
    }
    url.starts_with('/') && !url.starts_with("//") && !url.contains('\\')
}

/// Expand optional path segments (`{id?}`) into one URI per combination:
/// `/users/{id?}` becomes `/users` and `/users/{id}`.
fn expand_optional_params(uri: &str) -> Vec<String> {
    let mut uris = vec![uri.to_owned()];
    for segment in uri
        .split('/')
        .filter(|s| s.starts_with('{') && s.ends_with("?}"))
    {
        let name = &segment[1..segment.len() - 2];
        let mut expanded = Vec::with_capacity(uris.len() * 2);
        for base in &uris {
            expanded.push(base.replace(segment, &format!("{{{name}}}")));
            expanded.push(remove_segment(base, segment));
        }
        uris = expanded;
        if uris.len() > MAX_URI_EXPANSIONS {
            // Too many combinations to document: fall back to the form
            // with every optional segment required, which is always a
            // valid path. Returning the unexpanded URI would document a
            // literal `{id?}` parameter, which OpenAPI does not allow.
            return vec![uri.replace("?}", "}")];
        }
    }
    uris.sort();
    uris.dedup();
    uris
}

/// Remove one `/segment` from a URI, collapsing a doubled slash and
/// keeping `/` for the root.
fn remove_segment(uri: &str, segment: &str) -> String {
    let removed = uri.replacen(&format!("/{segment}"), "", 1);
    if removed.is_empty() {
        "/".to_owned()
    } else {
        removed
    }
}

/// Build the operation for one route + method + URI.
fn operation_for(
    route: &DocumentedRoute,
    method: &str,
    uri: &str,
    operations: &HashMap<String, Operation>,
    used_operation_ids: &mut HashMap<String, usize>,
) -> Operation {
    let mut operation = operations.get(&route.handler).cloned().unwrap_or_default();

    // Path parameters come from the URI; registered metadata may override
    // one (for example to give it a description or a non-string schema),
    // but a path parameter is always required: an override that marks it
    // optional would make the document invalid.
    for name in path_params(uri) {
        match operation
            .parameters
            .iter_mut()
            .find(|p| p.name == name && p.location == "path")
        {
            Some(existing) => existing.required = true,
            None => operation.parameters.push(Parameter::path(&name)),
        }
    }
    operation.parameters.sort_by(|a, b| {
        (a.location.as_str(), a.name.as_str()).cmp(&(b.location.as_str(), b.name.as_str()))
    });

    // A route bound to a domain documents that domain as the operation's
    // server, unless the registered metadata already sets servers.
    if operation.servers.is_empty() {
        if let Some(domain) = route
            .domain
            .as_deref()
            .filter(|domain| valid_domain_pattern(domain))
        {
            operation.servers = vec![server_for_domain(domain)];
        }
    }

    // A route behind the framework's authentication middleware requires
    // the bearer scheme, unless the registered metadata already declares
    // its own security.
    if operation.security.is_empty() && route.middleware.iter().any(|name| is_auth_middleware(name))
    {
        operation.security = vec![BTreeMap::from([(
            "bearerAuth".to_owned(),
            Vec::<String>::new(),
        )])];
    }

    if operation.responses.is_empty() {
        operation.responses.insert(
            "200".to_owned(),
            crate::document::Response {
                description: "OK".to_owned(),
                content: None,
            },
        );
    }

    if operation.operation_id.is_none() {
        operation.operation_id = Some(default_operation_id(method, uri));
    }
    disambiguate_operation_id(&mut operation, used_operation_ids);

    operation
}

/// Default `operationId` from HTTP method and URI slug (no handler module path).
fn default_operation_id(method: &str, uri: &str) -> String {
    let mut slug = method.to_owned();
    for segment in uri.split('/').filter(|segment| !segment.is_empty()) {
        slug.push('_');
        if let Some(name) = segment
            .strip_prefix('{')
            .and_then(|rest| rest.strip_suffix('}'))
        {
            slug.push_str(
                name.trim_end_matches('?')
                    .split(':')
                    .next()
                    .unwrap_or(name)
                    .trim_end_matches('?'),
            );
        } else {
            slug.push_str(segment);
        }
    }
    slug
}

/// Ensure every operation id in the document is unique (handles duplicates from
/// custom metadata as well as auto-generated ids).
fn disambiguate_operation_id(
    operation: &mut Operation,
    used_operation_ids: &mut HashMap<String, usize>,
) {
    let Some(id) = operation.operation_id.as_ref() else {
        return;
    };
    let mut candidate = id.clone();
    let mut count = 1usize;
    while used_operation_ids.contains_key(&candidate) {
        count += 1;
        candidate = format!("{id}__{count}");
    }
    used_operation_ids.insert(candidate.clone(), count);
    operation.operation_id = Some(candidate);
}

/// The `{name}` parameters of a URI, in order.
fn path_params(uri: &str) -> Vec<String> {
    uri.split('/')
        .filter_map(|segment| {
            segment
                .strip_prefix('{')
                .and_then(|rest| rest.strip_suffix('}'))
                .map(|name| {
                    // `{id:\\d+}` style constraints name the parameter
                    // before the colon.
                    name.trim_end_matches('?')
                        .split(':')
                        .next()
                        .unwrap_or(name)
                        .trim_end_matches('?')
                        .to_owned()
                })
        })
        .collect()
}

/// The server for a domain-bound route: `https://{tenant}.example.com`,
/// with every `{parameter}` declared as a server variable whose default
/// is the parameter's own name.
fn server_for_domain(domain: &str) -> Server {
    let mut variables = BTreeMap::new();
    let mut rest = domain;
    while let Some(open) = rest.find('{') {
        let after_open = &rest[open + 1..];
        let Some(close) = after_open.find('}') else {
            break;
        };
        let name = &after_open[..close];
        if !name.is_empty() {
            variables.entry(name.to_owned()).or_insert(ServerVariable {
                default: name.to_owned(),
                description: None,
            });
        }
        rest = &after_open[close + 1..];
    }
    Server {
        url: format!("https://{domain}"),
        variables,
    }
}

/// Whether a route domain pattern is safe to turn into a server URL:
/// host characters, `{parameter}` placeholders, and an optional port.
/// A domain carrying `/`, `@`, or whitespace could otherwise reshape
/// the URL (`https://expected@evil.example`).
fn valid_domain_pattern(domain: &str) -> bool {
    !domain.is_empty()
        && domain.len() <= 255
        && domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '{' | '}' | '_' | ':'))
}

/// Whether a middleware type name is the framework's authentication
/// middleware. Names are full type paths such as
/// `laravel::auth::middleware::Authenticate` (or a generic such as
/// `AuthenticateVia<G>`); the check looks at the last path segment, so a
/// guard middleware such as `RedirectIfAuthenticated` does not match.
fn is_auth_middleware(name: &str) -> bool {
    let without_generics = name.split('<').next().unwrap_or(name);
    let last = without_generics
        .rsplit("::")
        .next()
        .unwrap_or(without_generics);
    last == "Authenticate" || last == "AuthenticateVia"
}

/// Collect every tag operations use into the document's `tags` block.
fn collect_tags(document: &mut OpenApi) {
    let mut names: Vec<String> = document
        .paths
        .values()
        .flat_map(|item| {
            item.operations()
                .into_iter()
                .map(|(_, operation)| operation)
        })
        .flat_map(|operation| operation.tags.iter().cloned())
        .collect();
    names.sort();
    names.dedup();
    document.tags = names
        .into_iter()
        .map(|name| crate::document::Tag {
            name,
            description: String::new(),
        })
        .collect();
}

/// Normalize a finished document:
///
/// * hoist every `$defs` object (from `schemars` schemas) into
///   `components.schemas`,
/// * rewrite `#/$defs/Name` references to `#/components/schemas/Name`,
/// * drop stray `$schema` markers.
pub fn normalize(document: &mut OpenApi) -> OpenApi {
    let Ok(mut value) = serde_json::to_value(&*document) else {
        // Serialization of a struct we just built cannot fail in practice;
        // if it ever did, return the document unchanged.
        return document.clone();
    };
    let mut defs: BTreeMap<String, Value> = BTreeMap::new();
    collect_defs(&mut value, &mut defs);
    // Definitions can themselves hold `$defs` and `#/$defs/...`
    // references. Collect from inside them too, then rewrite every
    // reference in the finished document, hoisted schemas included.
    let mut nested: BTreeMap<String, Value> = BTreeMap::new();
    for schema in defs.values_mut() {
        collect_defs(schema, &mut nested);
    }
    for (name, schema) in nested {
        defs.entry(name).or_insert(schema);
    }
    if !defs.is_empty() {
        let components = value
            .as_object_mut()
            .expect("a document serializes to an object")
            .entry("components")
            .or_insert_with(|| serde_json::json!({}));
        let schemas = components
            .as_object_mut()
            .expect("components serializes to an object")
            .entry("schemas")
            .or_insert_with(|| serde_json::json!({}));
        let schemas = schemas.as_object_mut().expect("schemas is an object");
        for (name, schema) in defs {
            schemas.entry(name).or_insert(schema);
        }
    }
    rewrite_refs(&mut value);
    // If the rewritten value no longer parses as an OpenAPI document,
    // return the original document unchanged rather than a partial one.
    serde_json::from_value(value).unwrap_or_else(|_| document.clone())
}

/// Move every `$defs` object in `value` into `defs`, removing the key.
fn collect_defs(value: &mut Value, defs: &mut BTreeMap<String, Value>) {
    match value {
        Value::Object(map) => {
            if let Some(Value::Object(taken)) = map.remove("$defs") {
                for (name, schema) in taken {
                    defs.entry(name).or_insert(schema);
                }
            }
            for child in map.values_mut() {
                collect_defs(child, defs);
            }
        }
        Value::Array(items) => {
            for child in items {
                collect_defs(child, defs);
            }
        }
        _ => {}
    }
}

/// Rewrite `#/$defs/Name` references to `#/components/schemas/Name`.
fn rewrite_refs(value: &mut Value) {
    match value {
        Value::Object(map) => {
            map.remove("$schema");
            for (key, child) in map.iter_mut() {
                let mut rewritten = false;
                if key == "$ref" {
                    if let Value::String(reference) = &*child {
                        if let Some(name) = reference.strip_prefix("#/$defs/") {
                            *child = Value::String(format!("#/components/schemas/{name}"));
                            rewritten = true;
                        }
                    }
                }
                if !rewritten {
                    rewrite_refs(child);
                }
            }
        }
        Value::Array(items) => {
            for child in items {
                rewrite_refs(child);
            }
        }
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn route(methods: &[&str], uri: &str, handler: &str) -> DocumentedRoute {
        DocumentedRoute {
            methods: methods.iter().map(|m| m.to_string()).collect(),
            uri: uri.to_owned(),
            handler: handler.to_owned(),
            domain: None,
            middleware: Vec::new(),
        }
    }

    fn config() -> ScrambleConfig {
        ScrambleConfig {
            title: "Test API".to_owned(),
            version: "2.0.0".to_owned(),
            description: String::new(),
            servers: String::new(),
            output_path: "openapi.json".to_owned(),
            exclude_paths: "/docs,/docs/*,/up".to_owned(),
            bearer_auth: false,
            ui_title: "Test API".to_owned(),
            serve_docs: true,
            docs_json_path: "/docs/api.json".to_owned(),
            docs_ui_path: "/docs/api".to_owned(),
        }
    }

    #[test]
    fn get_route_becomes_a_path_with_a_path_parameter() {
        let routes = [route(&["GET", "HEAD"], "/api/users/{id}", "users::show")];
        let document = generate(&routes, &HashMap::new(), &config());

        let item = &document.paths["/api/users/{id}"];
        let operation = item.get.as_ref().unwrap();
        assert_eq!(operation.operation_id.as_deref(), Some("get_api_users_id"));
        assert_eq!(operation.parameters.len(), 1);
        assert_eq!(operation.parameters[0].name, "id");
        assert_eq!(operation.parameters[0].location, "path");
        assert!(operation.parameters[0].required);
        assert!(operation.responses.contains_key("200"));
        assert!(item.post.is_none());
    }

    #[test]
    fn optional_path_parameters_expand_into_two_paths() {
        let routes = [route(&["GET"], "/api/users/{id?}", "users::show")];
        let document = generate(&routes, &HashMap::new(), &config());

        assert!(document.paths.contains_key("/api/users"));
        assert!(document.paths.contains_key("/api/users/{id}"));
        assert!(document.paths["/api/users"]
            .get
            .as_ref()
            .unwrap()
            .parameters
            .is_empty());
    }

    #[test]
    fn excluded_paths_are_skipped() {
        let routes = [
            route(&["GET"], "/up", "health"),
            route(&["GET"], "//up", "health2"),
            route(&["GET"], "/./up", "health3"),
            route(&["GET"], "/x/../up", "health4"),
            route(&["GET"], "/docs//api.json", "docs::json"),
            route(&["GET"], "/api/users", "users::index"),
        ];
        let document = generate(&routes, &HashMap::new(), &config());

        assert_eq!(document.paths.len(), 1);
        assert!(document.paths.contains_key("/api/users"));
    }

    #[test]
    fn registered_metadata_merges_over_route_defaults() {
        let routes = [route(&["POST"], "/api/users", "users::store")];
        let mut operations = HashMap::new();
        operations.insert(
            "users::store".to_owned(),
            Operation::new()
                .summary("Create a user")
                .tag("users")
                .response(201, "Created"),
        );
        let document = generate(&routes, &operations, &config());

        let operation = document.paths["/api/users"].post.as_ref().unwrap();
        assert_eq!(operation.summary.as_deref(), Some("Create a user"));
        assert_eq!(operation.tags, vec!["users"]);
        assert!(operation.responses.contains_key("201"));
        assert!(!operation.responses.contains_key("200"));
        assert_eq!(document.tags.len(), 1);
        assert_eq!(document.tags[0].name, "users");
    }

    #[test]
    fn bearer_auth_adds_the_scheme_and_a_global_requirement() {
        let routes = [route(&["GET"], "/api/users", "users::index")];
        let mut config = config();
        config.bearer_auth = true;
        let document = generate(&routes, &HashMap::new(), &config);

        let components = document.components.as_ref().unwrap();
        assert!(components.security_schemes.contains_key("bearerAuth"));
        assert_eq!(document.security.len(), 1);
    }

    #[test]
    fn domain_route_documents_its_server_with_variables() {
        let mut routes = [route(&["GET"], "/api/users", "users::index")];
        routes[0].domain = Some("{tenant}.example.com".to_owned());
        let document = generate(&routes, &HashMap::new(), &config());

        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert_eq!(operation.servers.len(), 1);
        assert_eq!(operation.servers[0].url, "https://{tenant}.example.com");
        assert_eq!(operation.servers[0].variables["tenant"].default, "tenant");
    }

    #[test]
    fn auth_middleware_requires_bearer_auth_without_the_global_flag() {
        let mut routes = [route(&["GET"], "/api/users", "users::index")];
        routes[0].middleware = vec!["laravel::auth::middleware::Authenticate".to_owned()];
        let document = generate(&routes, &HashMap::new(), &config());

        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert_eq!(operation.security.len(), 1);
        assert!(operation.security[0].contains_key("bearerAuth"));
        assert!(document
            .components
            .as_ref()
            .unwrap()
            .security_schemes
            .contains_key("bearerAuth"));
        assert!(document.security.is_empty());
    }

    #[test]
    fn guest_and_unrelated_middleware_do_not_require_auth() {
        let mut routes = [route(&["GET"], "/api/users", "users::index")];
        routes[0].middleware = vec![
            "laravel::http::middleware::TrimStrings".to_owned(),
            "laravel::auth::middleware::RedirectIfAuthenticated".to_owned(),
        ];
        let document = generate(&routes, &HashMap::new(), &config());

        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert!(operation.security.is_empty());
        assert!(document.components.is_none());
    }

    #[test]
    fn too_many_optional_parameters_fall_back_to_a_valid_path() {
        let routes = [route(
            &["GET"],
            "/a/{p1?}/{p2?}/{p3?}/{p4?}/{p5?}/{p6?}/{p7?}",
            "a::show",
        )];
        let document = generate(&routes, &HashMap::new(), &config());

        assert_eq!(document.paths.len(), 1);
        assert!(document
            .paths
            .contains_key("/a/{p1}/{p2}/{p3}/{p4}/{p5}/{p6}/{p7}"));
        assert!(!document.paths.keys().any(|path| path.contains("?}")));
    }

    #[test]
    fn a_path_parameter_override_cannot_make_it_optional() {
        let routes = [route(&["GET"], "/api/users/{id}", "users::show")];
        let mut operations = HashMap::new();
        let mut parameter = Parameter::path("id");
        parameter.required = false;
        operations.insert(
            "users::show".to_owned(),
            Operation::new().parameter(parameter),
        );
        let document = generate(&routes, &operations, &config());

        let operation = document.paths["/api/users/{id}"].get.as_ref().unwrap();
        assert_eq!(operation.parameters.len(), 1);
        assert!(operation.parameters[0].required);
    }

    #[test]
    fn registered_servers_win_over_the_route_domain() {
        let mut routes = [route(&["GET"], "/api/users", "users::index")];
        routes[0].domain = Some("tenant.example.com".to_owned());
        let mut operations = HashMap::new();
        let mut operation = Operation::new();
        operation.servers = vec![crate::document::Server {
            url: "https://api.example.com".to_owned(),
            variables: BTreeMap::new(),
        }];
        operations.insert("users::index".to_owned(), operation);
        let document = generate(&routes, &operations, &config());

        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert_eq!(operation.servers.len(), 1);
        assert_eq!(operation.servers[0].url, "https://api.example.com");
    }

    #[test]
    fn hoisted_definitions_have_their_refs_rewritten() {
        let mut operations = HashMap::new();
        let mut operation = Operation::new().response(200, "OK");
        operation.responses.get_mut("200").unwrap().content = Some(BTreeMap::from([(
            "application/json".to_owned(),
            crate::document::MediaType {
                schema: serde_json::json!({
                    "$ref": "#/$defs/Outer",
                    "$defs": {
                        "Outer": {
                            "type": "object",
                            "properties": { "inner": { "$ref": "#/$defs/Inner" } },
                            "$defs": { "Inner": { "type": "string" } }
                        }
                    }
                }),
            },
        )]));
        operations.insert("users::show".to_owned(), operation);
        let routes = [route(&["GET"], "/api/users", "users::show")];
        let document = generate(&routes, &operations, &config());
        let json = document.to_json().unwrap();
        assert!(!json.contains("#/$defs/"), "{json}");
        assert!(json.contains("#/components/schemas/Inner"), "{json}");
        let schemas = &document.components.as_ref().unwrap().schemas;
        assert!(schemas.contains_key("Outer"));
        assert!(schemas.contains_key("Inner"));
    }

    #[test]
    fn hostile_domains_and_server_schemes_are_dropped() {
        let mut routes = [route(&["GET"], "/api/users", "users::index")];
        routes[0].domain = Some("expected.example@evil.example".to_owned());
        let mut config = config();
        config.servers = "javascript:alert(1),https://api.example.com,/relative,//evil.example,https://user:pass@api.example.com,http://api.example.com,http://127.0.0.1:8000".to_owned();
        let document = generate(&routes, &HashMap::new(), &config);
        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert!(operation.servers.is_empty());
        let urls: Vec<&str> = document.servers.iter().map(|s| s.url.as_str()).collect();
        assert_eq!(
            urls,
            [
                "https://api.example.com",
                "/relative",
                "http://127.0.0.1:8000"
            ]
        );
    }

    #[test]
    fn operation_ids_never_collide_with_suffixed_ids() {
        let mut operations = HashMap::new();
        for handler in ["h1", "h2", "h3"] {
            operations.insert(
                handler.to_owned(),
                Operation::new().operation_id(if handler == "h2" { "x__2" } else { "x" }),
            );
        }
        let routes = [
            route(&["GET"], "/one", "h1"),
            route(&["GET"], "/two", "h2"),
            route(&["GET"], "/three", "h3"),
        ];
        let document = generate(&routes, &operations, &config());
        let mut ids: Vec<String> = document
            .paths
            .values()
            .filter_map(|item| item.get.as_ref())
            .filter_map(|op| op.operation_id.clone())
            .collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), 3, "{ids:?}");
    }

    #[test]
    fn the_same_path_on_two_domains_keeps_both_servers() {
        let mut first = route(&["GET"], "/api/users", "users::index");
        first.domain = Some("{tenant}.example.com".to_owned());
        let mut second = route(&["GET"], "/api/users", "users::index");
        second.domain = Some("api.example.com".to_owned());
        let document = generate(&[first, second], &HashMap::new(), &config());

        let operation = document.paths["/api/users"].get.as_ref().unwrap();
        assert_eq!(operation.servers.len(), 2);
        assert_eq!(operation.servers[0].url, "https://{tenant}.example.com");
        assert_eq!(operation.servers[1].url, "https://api.example.com");
    }
}
