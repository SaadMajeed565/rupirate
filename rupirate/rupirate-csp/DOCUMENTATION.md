# rupirate-csp

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Building a Policy](#building-a-policy)
  - [Directives and sources](#directives-and-sources)
  - [Hosts, schemes, and hashes](#hosts-schemes-and-hashes)
  - [The basic preset](#the-basic-preset)
  - [Sandbox and Trusted Types](#sandbox-and-trusted-types)
- [Nonces](#nonces)
- [Report-Only Mode](#report-only-mode)
- [Violation Reporting](#violation-reporting)
  - [Report URI](#report-uri)
  - [Report to](#report-to)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [CspPolicy](#csppolicy)
  - [Directives, sources, and keywords](#directives-sources-and-keywords)
  - [Middleware and nonce](#middleware-and-nonce)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-csp` sends a Content-Security-Policy header from your Laravel Rust app. A policy tells the browser where your pages may load scripts, styles, images, and everything else from, so injected markup cannot run code from an attacker's origin.

The core pieces are short:

- `CspPolicy` in `src/policy.rs` is the policy: directives, report-only mode, and reporting.
- `Directive` in `src/directive.rs` names one directive, such as `script-src`.
- `Source` in `src/source.rs` is one entry in a directive's list: a `Keyword` such as `'self'`, a host, a scheme, a hash, or the per-request nonce.
- `Nonce` in `src/nonce.rs` is that nonce, generated fresh for every request.
- The middleware in `src/middleware.rs` sends the policy: `add_csp_headers` for the configured policy, `add_csp_policy` for one you build in code.

Every string that reaches the header is validated when it is constructed, so a value from user input cannot break out of its directive and inject another one.

This guide uses one example throughout: a blog that serves its own pages, loads images from `images.example.com`, and collects violation reports at `/csp-reports`. Swap in your own hosts. The flow stays the same.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["csp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features csp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-csp = "0.1.1"
```

Examples in this guide use the facade paths (`rupirate::csp::...`). If you installed the crate directly, use `rupirate_csp::...` instead. Everything else is identical.

Register the provider in your application. The provider lives in `src/provider.rs`:

```rust
use laravel::Application;
use rupirate::csp::CspServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CspServiceProvider);
});
```

The provider builds the configured policy (the `basic` preset unless `CSP_PRESET` says otherwise) and registers it for the `add_csp_headers` middleware. A bad preset or report URI fails the boot with a clear message, instead of sending a broken header later. There are no migrations and no config file to publish.

## Getting Started

Attach `add_csp_headers` to the routes that serve pages, usually the whole web group:

```rust
use laravel::routing::Router;
use rupirate::csp::add_csp_headers;

async fn home() -> String {
    "Welcome to the blog".to_string()
}

fn routes(route: &mut Router) {
    route.get("/", home).middleware(add_csp_headers);
}
```

Responses now carry the `basic` preset policy:

```text
Content-Security-Policy: default-src 'self'; base-uri 'self'; connect-src 'self'; font-src 'self' data:; form-action 'self'; frame-ancestors 'self'; img-src 'self' data:; media-src 'self'; object-src 'none'; script-src 'self' 'nonce-...'; style-src 'self' 'nonce-...'
```

Inline scripts and styles opt in with the request's nonce, which templates read from the framework:

```html
<script nonce="{{ csp_nonce() }}">/* your inline script */</script>
<style nonce="{{ csp_nonce() }}">/* your inline styles */</style>
```

Vite tags carry the same nonce automatically. Inline code without the nonce is blocked, which is the point: injected markup does not know the nonce.

The blog loads images from `images.example.com`, which the preset does not allow. That is the next section: build the policy in code, or watch it break first in report-only mode.

## Building a Policy

Build a policy in code when the preset is not enough, and attach it with `add_csp_policy`. Here is the blog policy: the preset, plus the image host, plus a report endpoint:

```rust
use std::sync::Arc;

use laravel::routing::Router;
use rupirate::csp::{add_csp_policy, CspPolicy, Directive, Source};

async fn home() -> String {
    "Welcome to the blog".to_string()
}

fn blog_policy() -> laravel::Result<CspPolicy> {
    Ok(CspPolicy::basic()
        .add(
            Directive::ImgSrc,
            [Source::host("https://images.example.com")?],
        )
        .report_uri("/csp-reports"))
}

fn routes(route: &mut Router) {
    let policy = blog_policy().expect("the blog policy is valid");
    route
        .get("/", home)
        .middleware(add_csp_policy(Arc::new(policy)));
}
```

Adding to a directive merges with what is already there, duplicates drop, and directives render in the order you first added them, so the header reads the way the policy was written. `remove` takes a directive back out. A policy built in code does not read the `CSP_*` configuration. The switches on the policy itself decide.

### Directives and sources

Every directive is a `Directive` variant, from `DefaultSrc` and `ScriptSrc` to `FrameAncestors` and `FormAction`. Most take a source list through `add`. Keywords convert automatically, so `[Keyword::SelfOrigin]` works:

```rust
use rupirate::csp::{CspPolicy, Directive, Keyword, Source};

fn strict_policy() -> CspPolicy {
    CspPolicy::new()
        .add(Directive::DefaultSrc, [Keyword::None])
        .add(Directive::ScriptSrc, [Keyword::SelfOrigin])
        .add_nonce_for(Directive::ScriptSrc)
        .add(Directive::UpgradeInsecureRequests, Vec::<Source>::new())
}
```

This renders `default-src 'none'; script-src 'self' 'nonce-...'; upgrade-insecure-requests`. Keywords are the `Keyword` enum: `SelfOrigin`, `None`, `UnsafeInline`, `UnsafeEval`, `UnsafeHashes`, `StrictDynamic`, `ReportSample`, `WasmUnsafeEval`, and `InlineSpeculationRules`. `Source::AnyHost` renders `*`, spelled out because it disables most of a directive's protection.

Directives that do not take a source list refuse one. `sandbox`, `trusted-types`, and the reporting directives have their own methods, valueless directives such as `upgrade-insecure-requests` take an empty list, and a nonce outside the script and style directives is refused because browsers ignore it there. A policy shape browsers would ignore fails when you build it, at boot, not silently in production. The `try_add` variant returns the error instead of panicking when a policy is built from input. The same pattern holds for reporting and Trusted Types: `try_report_uri`, `try_report_to`, `try_reporting_endpoint`, and `try_trusted_types`.

**Note:** `'none'` cannot be combined with other sources, because browsers ignore it there and the policy would be wider than it reads. The builder refuses the combination. Use `'none'` on its own.

### Hosts, schemes, and hashes

Host, scheme, and hash sources are validated when constructed:

```rust
use rupirate::csp::{HashAlgorithm, Source};

fn blog_sources() -> laravel::Result<Vec<Source>> {
    Ok(vec![
        Source::host("https://images.example.com")?,
        Source::host("*.example.com")?,
        Source::scheme("data")?,
        Source::hash(
            HashAlgorithm::Sha256,
            "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
        )?,
    ])
}
```

A host may carry a scheme, a port, and a path, and bracketed IPv6 literals such as `[::1]:8080` are allowed. A scheme is stored without its colon and renders with one, so `data` renders as `data:`. A hash must be base64 of exactly the length its algorithm produces: 44 characters for `sha256`, 64 for `sha384`, 88 for `sha512`.

Sources are re-validated when they are added to a policy, so building a `Source` variant directly cannot smuggle an unvalidated value into the header. Values containing whitespace, `;`, `,`, quotes, backslashes, or control characters are refused, as are userinfo (`user@host`) and a bare `*`. Those are exactly the characters that would let a value built from user input break out of its directive and inject another one, or split the header.

### The basic preset

`CspPolicy::basic()` is the starting policy: everything from your own origin, `data:` images and fonts, no objects, framing only by your own origin, and a nonce for inline scripts and styles. The full header is in [Getting Started](#getting-started).

It is a starting point, not a promise. Add the hosts your pages actually load from, as the blog adds `images.example.com`, and run the policy report-only first so you see what would break before it breaks.

`CspPolicy::new()` is the empty policy. An empty policy sends no header at all.

### Sandbox and Trusted Types

Sandbox the page itself, or require Trusted Types, with their dedicated methods:

```rust
use rupirate::csp::{CspPolicy, SandboxToken};

fn sandboxed_blog() -> CspPolicy {
    CspPolicy::basic()
        .sandbox([SandboxToken::AllowScripts, SandboxToken::AllowForms])
        .trusted_types(["blog"], false)
        .require_trusted_types_for_script()
}
```

An empty sandbox list sends a bare `sandbox`, the strictest form. The `SandboxToken` variants cover every `allow-*` flag, from `AllowDownloads` to `AllowTopNavigationToCustomProtocols`. Trusted Types names are validated as tokens, and the second argument, `allow_duplicates`, adds `'allow-duplicates'` when true.

## Nonces

When a policy uses a nonce, the middleware generates a fresh one for every request before your handler runs, and hands it to the framework's own nonce storage. Templates read `{{ csp_nonce() }}`, Vite tags carry it, and the header renders the same value.

A nonce is 32 alphanumeric characters (`NONCE_LENGTH`) from the operating system's random source, through the framework's random string generator. It is never reused across requests, because reuse would let an attacker who saw one page replay its nonce on the next. If the operating system cannot provide random bytes, generation panics instead of sending a policy with a guessable nonce.

The basic preset already nonces `script-src` and `style-src`. Add a nonce to another script or style directive with `add_nonce_for`:

```rust
use rupirate::csp::{CspPolicy, Directive};

fn nonced_elements() -> CspPolicy {
    CspPolicy::basic().add_nonce_for(Directive::ScriptSrcElem)
}
```

Nonces are accepted only where browsers honour them: `script-src`, `script-src-elem`, `style-src`, and `style-src-elem`. `Directive::accepts_nonce` reports the same rule.

A handler that sets its own nonce through the framework wins: the page carries that value, so the header carries it too. Only a nonce-shaped value is trusted for that. A value carrying header syntax falls back to the middleware's nonce. Do not set a nonce yourself unless you mean to own it.

**Warning:** `'unsafe-inline'` next to a nonce is ignored by modern browsers when a nonce is present, which is what you want. Do not add `Keyword::UnsafeInline` to make an old inline script work. Give the script the nonce instead.

You can also work with the `Nonce` type directly: `Nonce::generate()` makes one, `nonce.as_str()` reads it, and `Nonce::is_valid(value)` checks the shape.

## Report-Only Mode

Report-only sends `Content-Security-Policy-Report-Only`: browsers report violations but block nothing. Start here, watch the reports, then enforce. For the configured policy:

```bash
CSP_REPORT_ONLY=true
CSP_REPORT_URI=/csp-reports
```

Or on a policy built in code:

```rust
use rupirate::csp::CspPolicy;

fn watching_blog() -> CspPolicy {
    CspPolicy::basic()
        .report_only()
        .report_uri("/csp-reports")
}
```

`enforce()` switches a report-only policy back, and `is_report_only()` and `header_name()` report the current mode. The nonce, reporting, and handler-wins rules work the same in both modes.

## Violation Reporting

### Report URI

`report_uri` POSTs violation reports to a URL, absolute or a path on your own origin:

```rust
use rupirate::csp::CspPolicy;

fn reporting_blog() -> CspPolicy {
    CspPolicy::basic().report_uri("/csp-reports")
}
```

The endpoint receives JSON reports from browsers. Receiving, storing, and alerting on them is your application's job: add a route that accepts the POST and log what arrives. The URL is validated like every other string that reaches the header, so it cannot carry header syntax.

### Report to

`report_to` names a reporting endpoint group, and `reporting_endpoint` defines it. The middleware sends the group as a `Reporting-Endpoints` header next to the policy:

```rust
use rupirate::csp::CspPolicy;

fn grouped_reporting() -> CspPolicy {
    CspPolicy::basic()
        .report_uri("/csp-reports")
        .report_to("csp")
        .reporting_endpoint("csp", "https://example.com/csp-reports")
}
```

A `report-to` group with no defined endpoint fails validation, because it would report nowhere. Endpoint URLs must be absolute. Send both `report_uri` and `report_to` while browsers catch up: older browsers use the URI, newer ones the group.

## Configuration

These settings build the policy the `add_csp_headers` middleware sends. A policy you build in code and pass to `add_csp_policy` does not read them. The config section lives in `src/config.rs`:

| Env var | Default | Description |
|---|---|---|
| `CSP_ENABLED` | `true` | Send the configured policy at all. When false, `add_csp_headers` is a no-op. A policy passed to `add_csp_policy` in code is explicit and still sent. |
| `CSP_REPORT_ONLY` | `false` | Send the policy as `Content-Security-Policy-Report-Only`. |
| `CSP_PRESET` | `basic` | Starting policy: `basic`, or `none` for an empty policy that sends no header. |
| `CSP_REPORT_URI` | empty | Where violation reports are POSTed, absolute or a path. Empty sends no `report-uri`. |

An unknown preset or an invalid report URI fails the boot, even when `CSP_ENABLED` is false, so a bad value fails now instead of the day someone flips the switch back on.

There is no environment setting for arbitrary directives. A policy is code, reviewed like code, not a string in an env file. When the preset is not enough, build the policy in code and attach it with `add_csp_policy`.

## API Reference

### CspPolicy

`CspPolicy` lives in `src/policy.rs`. Builder methods consume and return the policy, so they chain.

| Method | What it does |
|---|---|
| `new()` | An empty policy. Sends no header. |
| `basic()` | The starting preset: own origin, `data:` images and fonts, no objects, nonce for inline scripts and styles. |
| `add(directive, sources)` | Add sources to a directive, merging and dropping duplicates. Panics on a shape browsers would ignore. |
| `try_add(directive, sources)` | The same, returning the error. |
| `add_nonce_for(directive)` | Add the per-request nonce source to a script or style directive. |
| `remove(directive)` | Take a directive back out. |
| `report_only()` / `enforce()` | Send report-only, or switch back to enforcing. |
| `report_uri(url)` / `try_report_uri(url)` | Where violation reports are POSTed. |
| `report_to(group)` / `try_report_to(group)` | Name the reporting endpoint group. |
| `reporting_endpoint(group, url)` / `try_reporting_endpoint(group, url)` | Define a reporting endpoint. |
| `sandbox(tokens)` | Set the `sandbox` directive. An empty list is the strictest form. |
| `trusted_types(names, allow_duplicates)` / `try_trusted_types(...)` | Set the `trusted-types` directive. |
| `require_trusted_types_for_script()` | Require Trusted Types for script sinks. |
| `is_empty()` / `has_directives()` / `is_report_only()` / `uses_nonce()` | Inspect the policy. |
| `header_name()` | `Content-Security-Policy`, or the report-only name. |
| `sources(directive)` | The sources on one directive, when it has a source list. |
| `validate()` | Check the whole policy shape. The middleware runs it per request. |
| `header_value(nonce)` | Render the header value, with the request nonce when the policy uses one. |
| `reporting_endpoints_value()` | Render the `Reporting-Endpoints` value, when endpoints are defined. |

### Directives, sources, and keywords

| Type | What it is |
|---|---|
| `Directive` | One variant per directive, with `as_str`, `is_valueless`, `accepts_nonce`, and `takes_sources`. Deprecated directives (`prefetch-src`, `navigate-to`, `block-all-mixed-content`) are included for policies that still send them. |
| `Source` | `Keyword`, `AnyHost`, `Host`, `Scheme`, `Hash`, or `Nonce`. Build string-shaped sources with `Source::host`, `Source::scheme`, and `Source::hash`, which validate and return `laravel::Result`. |
| `Keyword` | The quoted keywords, from `SelfOrigin` (`'self'`) to `InlineSpeculationRules`. Converts into `Source` automatically. |
| `HashAlgorithm` | `Sha256`, `Sha384`, or `Sha512`. |
| `SandboxToken` | One `allow-*` sandbox flag per variant, with `as_str`. |

### Middleware and nonce

| Item | What it does |
|---|---|
| `add_csp_headers` | Middleware that sends the configured policy from the provider. |
| `add_csp_policy(Arc<CspPolicy>)` | Middleware that sends a policy you built in code. |
| `Nonce::generate()` | A fresh 32-character nonce from the operating system's random source. |
| `Nonce::is_valid(value)` | Whether a value is nonce-shaped and safe to put in a header. |
| `CspConfig` | The configuration section behind the `CSP_*` variables. |
| `CspServiceProvider` | Registers the configured policy for the middleware. |

## Limitations

- One policy per response. A handler that sets its own `Content-Security-Policy` header wins and the middleware leaves it alone. Per-route policies are explicit, never merged. The `Reporting-Endpoints` header is still sent when the handler did not set it.
- The `basic` preset is a starting point. Pages loading from CDNs need those hosts added, and inline event handlers need `'unsafe-hashes'` or a refactor. Report-only mode shows you which.
- Violation reports are sent to your endpoint. Receiving, storing, deduplicating, and alerting on them is your application's job.
- `'none'` cannot be combined with other sources. The builder refuses the combination, so use `'none'` on its own.
- There is no environment setting for arbitrary directives. Anything past the preset, report-only switch, and report URI is a policy built in code.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/LICENSE).
