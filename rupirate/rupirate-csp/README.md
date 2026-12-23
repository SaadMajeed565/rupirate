# rupirate-csp

[![crates.io](https://img.shields.io/crates/v/rupirate-csp.svg)](https://crates.io/crates/rupirate-csp)
[![downloads](https://img.shields.io/crates/d/rupirate-csp.svg)](https://crates.io/crates/rupirate-csp)
[![license](https://img.shields.io/crates/l/rupirate-csp.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/LICENSE)
[![docs.rs](https://docs.rs/rupirate-csp/badge.svg)](https://docs.rs/rupirate-csp)

Content-Security-Policy headers for Laravel Rust. A policy tells the browser where your pages may load scripts, styles, images, and everything else from, so injected markup cannot run code from an attacker's origin. This package builds the policy and sends it from middleware, with a fresh nonce per request handed to the framework's own nonce storage, so templates and Vite tags agree with the header.

## Features

- A `basic` preset policy out of the box: own origin only, no objects, no framing by other sites, nonce for inline scripts and styles.
- Every CSP directive as an enum, with keyword, host, scheme, hash, and nonce sources. Directives merge and duplicates drop.
- A fresh nonce per request, generated from the operating system's random source and shared with templates through `{{ csp_nonce() }}`.
- Report-only mode to watch violations before enforcing, plus `report-uri`, `report-to`, and `Reporting-Endpoints` reporting.
- Sandbox, Trusted Types, `upgrade-insecure-requests`, and the deprecated directives, each rendered the way browsers expect.
- Every string that reaches the header is validated when constructed, so a value from user input cannot inject another directive.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["csp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features csp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-csp = "0.2.0"
```

Examples use the facade paths (`rupirate::csp::...`). If you installed the crate directly, use `rupirate_csp::...` instead.

Register the provider in your application:

```rust
use laravel::Application;
use rupirate::csp::CspServiceProvider;

Application::configure().with_providers(|providers| {
    providers.add(CspServiceProvider);
});
```

The provider builds the configured policy and registers it for the middleware. A bad preset or report URI fails the boot with a clear message, instead of sending a broken header later. There are no migrations.

## Quick Start

Attach the middleware to the routes that serve pages:

```rust
use laravel::routing::Router;
use rupirate::csp::add_csp_headers;

async fn home() -> String {
    "Welcome".to_string()
}

fn routes(route: &mut Router) {
    route.get("/", home).middleware(add_csp_headers);
}
```

Responses now carry the `basic` policy, and inline scripts and styles opt in with the request's nonce:

```html
<script nonce="{{ csp_nonce() }}">/* your inline script */</script>
```

Start report-only while you tune the policy, then enforce:

```bash
CSP_REPORT_ONLY=true
CSP_REPORT_URI=/csp-reports
```

## Configuration

These settings build the policy the `add_csp_headers` middleware sends. A policy you build in code and pass to `add_csp_policy` does not read them.

| Env var | Default | Description |
|---|---|---|
| `CSP_ENABLED` | `true` | Send the configured policy at all. When false, `add_csp_headers` is a no-op. |
| `CSP_REPORT_ONLY` | `false` | Report violations without blocking. |
| `CSP_PRESET` | `basic` | Starting policy: `basic`, or `none` for an empty policy that sends no header. |
| `CSP_REPORT_URI` | empty | Where violation reports are POSTed, absolute or a path. Empty sends no `report-uri`. |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/DOCUMENTATION.md) for the full guide: building a policy in code, directives and sources, nonces, reporting, and the API reference.

## Limitations

- One policy per response. A handler that sets its own `Content-Security-Policy` header wins and the middleware leaves it alone, so per-route policies are explicit, never merged.
- The `basic` preset is a starting point. Pages loading from CDNs need those hosts added, which is why report-only mode exists.
- Violation reports are sent to your endpoint. Receiving, storing, and alerting on them is your application's job.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/LICENSE).
