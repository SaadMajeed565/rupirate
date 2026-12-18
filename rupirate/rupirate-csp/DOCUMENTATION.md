# rupirate-csp

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Building a Policy](#building-a-policy)
  - [Directives and Sources](#directives-and-sources)
  - [Hosts, Schemes, and Hashes](#hosts-schemes-and-hashes)
  - [The Basic Preset](#the-basic-preset)
  - [Sandbox and Trusted Types](#sandbox-and-trusted-types)
- [Nonces](#nonces)
- [Report-Only Mode](#report-only-mode)
- [Violation Reporting](#violation-reporting)
  - [Report URI](#report-uri)
  - [Report To](#report-to)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

A Content-Security-Policy tells the browser where your pages may load scripts, styles, images, and everything else from, so injected markup cannot run code from an attacker's origin. Laravel Rust sends two security headers itself and its view layer can carry a CSP nonce, but nothing emits the policy header. This package builds the policy and sends it from middleware.

The core pieces are short. `CspPolicy` is the policy: directives, report-only mode, and reporting. `Directive` names one directive, and `Source` is one entry in its list: a `Keyword` such as `'self'`, a host, a scheme, a hash, or the per-request nonce. `Nonce` is that nonce, generated fresh for every request. The middleware `add_csp_headers` sends the configured policy, and `add_csp_policy` sends one you build in code.

The running example in this guide is a blog that serves its own pages, loads images from `images.example.com`, and collects violation reports at `/csp-reports`.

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

The provider builds the configured policy and registers it for the middleware. A bad preset or report URI fails the boot with a clear message, instead of sending a broken header later.

## Getting Started

Attach `add_csp_headers` to the routes that serve pages. The source is `src/middleware.rs`.

```rust
use rupirate::csp::add_csp_headers;

route.get("/", home).middleware(add_csp_headers);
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

## Building a Policy

Build a policy in code when the preset is not enough, and attach it with `add_csp_policy`. The source is `src/policy.rs`.

```rust
use std::sync::Arc;
use rupirate::csp::{add_csp_policy, CspPolicy, Directive, Source};

let policy = CspPolicy::basic()
    .add(
        Directive::ImgSrc,
        [Source::host("https://images.example.com")?],
    )
    .report_uri("/csp-reports");

route.get("/", home).middleware(add_csp_policy(Arc::new(policy)));
```

Adding to a directive merges with what is already there, duplicates drop, and directives render in the order you first added them. `remove` takes a directive back out. A policy built in code does not read the `CSP_*` configuration; the switches on the policy itself decide.

### Directives and Sources

Every directive is a `Directive` variant, from `DefaultSrc` and `ScriptSrc` to `FrameAncestors` and `FormAction`. Most take a source list through `add`:

```rust
use rupirate::csp::{CspPolicy, Directive, Keyword};

let policy = CspPolicy::new()
    .add(Directive::DefaultSrc, [Keyword::None])
    .add(Directive::ScriptSrc, [Keyword::SelfOrigin])
    .add_nonce_for(Directive::ScriptSrc)
    .add(Directive::UpgradeInsecureRequests, Vec::<Source>::new());
```

Keywords are the `Keyword` enum: `SelfOrigin`, `None`, `UnsafeInline`, `UnsafeEval`, `UnsafeHashes`, `StrictDynamic`, `ReportSample`, `WasmUnsafeEval`, and `InlineSpeculationRules`. `Source::AnyHost` renders `*`, spelled out because it disables most of a directive's protection.

Directives that do not take a source list refuse one. `sandbox`, `trusted-types`, and the reporting directives have their own methods, valueless directives such as `upgrade-insecure-requests` take an empty list, and a nonce outside `script-src` and `style-src` is refused because browsers ignore it there. A policy shape browsers would ignore fails when you build it, at boot, not silently in production. The `try_add` variants return the error instead of panicking when a policy is built from input.

### Hosts, Schemes, and Hashes

Host, scheme, and hash sources are validated when constructed. The source is `src/source.rs`.

```rust
use rupirate::csp::{HashAlgorithm, Source};

let cdn = Source::host("https://cdn.example.com")?;
let subdomains = Source::host("*.example.com")?;
let data = Source::scheme("data")?;
let inline = Source::hash(
    HashAlgorithm::Sha256,
    "47DEQpj8HBSa+/TImW+5JCeuQeRkm5NMpJWZG3hSuFU=",
)?;
```

A host may carry a scheme, a port, and a path, and bracketed IPv6 literals such as `[::1]:8080` are allowed. Sources are re-validated when they are added to a policy, so building a `Source` variant directly cannot smuggle an unvalidated value into the header. Values containing whitespace, `;`, `,`, quotes, backslashes, or control characters are refused, as are userinfo (`user@host`) and a bare `*`. Those are exactly the characters that would let a value built from user input break out of its directive and inject another one, or split the header. A hash must be base64 of exactly the length its algorithm produces.

### The Basic Preset

`CspPolicy::basic()` is the starting policy, in the shape of upstream's Basic preset: everything from your own origin, `data:` images and fonts, no objects, framing only by your own origin, and a nonce for inline scripts and styles.

It is a starting point, not a promise. Add the CDNs your pages actually load from, and run the policy report-only first so you see what would break before it breaks.

### Sandbox and Trusted Types

Sandbox the page itself, or require Trusted Types, with their dedicated methods:

```rust
use rupirate::csp::{CspPolicy, SandboxToken};

let policy = CspPolicy::basic()
    .sandbox([SandboxToken::AllowScripts, SandboxToken::AllowForms])
    .trusted_types(["blog"], false)
    .require_trusted_types_for_script();
```

An empty sandbox list sends a bare `sandbox`, the strictest form. Trusted Types names are validated as tokens, and `allow_duplicates` adds `'allow-duplicates'`.

## Nonces

When a policy uses a nonce, the middleware generates a fresh one for every request before your handler runs, and hands it to the framework with `laravel::view::use_csp_nonce`. That is the framework's own nonce storage, reused rather than forked: templates read `{{ csp_nonce() }}`, Vite tags carry it, and the header renders the same value. The source is `src/nonce.rs`.

A nonce is 32 alphanumeric characters from the operating system's random source, through the framework's `laravel::str::random`. It is never reused across requests, because reuse would let an attacker who saw one page replay its nonce on the next. If the operating system cannot provide random bytes, generation panics instead of sending a policy with a guessable nonce.

Add a nonce to a directive with `add_nonce_for`:

```rust
let policy = CspPolicy::basic().add_nonce_for(Directive::ScriptSrcElem);
```

The basic preset already nonces `script-src` and `style-src`. A handler that sets its own nonce with `use_csp_nonce` wins: the page carries that value, so the header carries it too. Only a nonce-shaped value is trusted for that; a value carrying header syntax falls back to the middleware's nonce. Do not set a nonce yourself unless you mean to own it.

> [!WARNING]
> `'unsafe-inline'` next to a nonce is ignored by modern browsers when a nonce is present, which is what you want. Do not add `Keyword::UnsafeInline` to make an old inline script work; give the script the nonce instead.

## Report-Only Mode

Report-only sends `Content-Security-Policy-Report-Only`: browsers report violations but block nothing. Start here, watch the reports, then enforce.

```bash
CSP_REPORT_ONLY=true
CSP_REPORT_URI=/csp-reports
```

Or on a policy built in code:

```rust
let policy = CspPolicy::basic().report_only().report_uri("/csp-reports");
```

`enforce()` switches a report-only policy back. The nonce, reporting, and handler-wins rules work the same in both modes.

## Violation Reporting

### Report URI

`report_uri` POSTs violation reports to a URL, absolute or a path on your own origin:

```rust
let policy = CspPolicy::basic().report_uri("/csp-reports");
```

The endpoint receives JSON reports from browsers. Receiving, storing, and alerting on them is your application's job; add a route that accepts the POST and log what arrives. The URL is validated like every other string that reaches the header, so it cannot carry header syntax.

### Report To

`report_to` names a reporting endpoint group, and `reporting_endpoint` defines it. The middleware sends the group as a `Reporting-Endpoints` header next to the policy:

```rust
let policy = CspPolicy::basic()
    .report_to("csp")
    .reporting_endpoint("csp", "https://example.com/csp-reports");
```

A `report-to` group with no defined endpoint fails validation, because it would report nowhere. Endpoint URLs must be absolute. Send both `report_uri` and `report_to` while browsers catch up: older browsers use the URI, newer ones the group.

## Configuration

These settings build the policy the `add_csp_headers` middleware sends. A policy you build in code does not read them. The source is `src/config.rs`.

| Env | Default | Meaning |
|---|---|---|
| `CSP_ENABLED` | `true` | Send the configured policy at all. When false, `add_csp_headers` is a no-op |
| `CSP_REPORT_ONLY` | `false` | Send the policy report-only |
| `CSP_PRESET` | `basic` | Starting policy: `basic`, or `none` for an empty policy that sends no header |
| `CSP_REPORT_URI` | _(empty)_ | Where violation reports are POSTed, absolute or a path |

An unknown preset or an invalid report URI fails the boot. There is deliberately no environment setting for arbitrary directives: a policy is code, reviewed like code, not a string in an env file.

## Limitations

- One policy per response. A handler that sets its own `Content-Security-Policy` header wins and the middleware leaves it alone, the same rule the framework's security headers follow. Per-route policies are explicit, never merged.
- The `basic` preset is a starting point. Pages loading from CDNs need those hosts added, and inline event handlers need `'unsafe-hashes'` or a refactor; report-only mode shows you which.
- Violation reports are sent to your endpoint. Receiving, storing, deduplicating, and alerting on them is your application's job.
- `'none'` cannot be combined with other sources, because browsers ignore it there and the policy would be wider than it reads. The builder refuses the combination; use `'none'` on its own.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-csp/LICENSE).
