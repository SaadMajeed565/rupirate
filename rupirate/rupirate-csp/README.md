# rupirate-csp

Content-Security-Policy headers with directives, nonces, report-only mode, and violation reporting, for Laravel Rust.

Laravel Rust's security middleware sends `X-Frame-Options` and `X-Content-Type-Options`, and its view layer can carry a CSP nonce, but nothing emits a `Content-Security-Policy` header. This package builds one and sends it from middleware, with a fresh nonce per request handed to the framework's own nonce storage, so templates and Vite tags agree with the header. It is a port of `spatie/laravel-csp` for Laravel PHP, rebuilt natively in Rust. It is not affiliated with Spatie or Laravel.

## Features

- A `basic` preset policy out of the box: own origin only, no objects, no framing by other sites, nonce for inline scripts and styles.
- Every CSP directive as an enum, with keyword, host, scheme, hash, and nonce sources; directives merge and duplicates drop.
- A fresh nonce per request, generated from the operating system's random source and shared with templates through `{{ csp_nonce() }}`.
- Report-only mode to watch violations before enforcing, plus `report-uri`, `report-to`, and `Reporting-Endpoints` reporting.
- Sandbox, Trusted Types, `upgrade-insecure-requests`, and the deprecated directives, each in the shape browsers expect.
- Every string that reaches the header is validated when constructed, so a value from user input cannot inject another directive.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["csp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features csp
```

Examples use the facade paths (`rupirate::csp::`). If you installed the crate directly, use `rupirate_csp::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-csp = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-csp = { path = "../rupirate-csp" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::csp::CspServiceProvider);
})
```

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

Attach the middleware to the routes that serve pages:

```rust
use rupirate::csp::add_csp_headers;

route.get("/", home).middleware(add_csp_headers);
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

| Env | Default | Meaning |
|---|---|---|
| `CSP_ENABLED` | `true` | Send the configured policy at all |
| `CSP_REPORT_ONLY` | `false` | Report violations without blocking |
| `CSP_PRESET` | `basic` | Starting policy: `basic` or `none` |
| `CSP_REPORT_URI` | _(empty)_ | Where violation reports are POSTed |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/DOCUMENTATION.md) for the full guide: building a policy in code, nonces, reporting, and every directive.

## Limitations

- One policy per response. A handler that sets its own `Content-Security-Policy` header wins and the middleware leaves it alone, so per-route policies are explicit, never merged.
- The `basic` preset is a starting point. Pages loading from CDNs need those hosts added, which is why report-only mode exists.
- Violation reports are sent to your endpoint; receiving, storing, and alerting on them is your application's job.

## License

MIT
