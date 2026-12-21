# rupirate-browsershot

[![crates.io](https://img.shields.io/crates/v/rupirate-browsershot.svg)](https://crates.io/crates/rupirate-browsershot)
[![downloads](https://img.shields.io/crates/d/rupirate-browsershot.svg)](https://crates.io/crates/rupirate-browsershot)
[![license](https://img.shields.io/crates/l/rupirate-browsershot.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/LICENSE)
[![docs.rs](https://docs.rs/rupirate-browsershot/badge.svg)](https://docs.rs/rupirate-browsershot)

Headless-Chrome screenshots and PDFs via the Chrome CLI. You build a capture with a fluent builder, and the crate shells out to a headless Chrome binary with the flags the Chrome CLI understands. There is no Node, no Puppeteer, and no DevTools connection: everything the CLI can do is covered, and what needs the DevTools protocol is stated plainly as not supported.

This is the low-level Chrome engine: screenshots and PDFs you drive yourself. `rupirate-pdf` builds on it with a builder for HTML, view, file, and URL PDFs, and also offers an in-process printpdf engine that needs no browser.

## Features

- PNG screenshots and PDFs from any public URL or from raw HTML.
- JPEG screenshots with a configurable quality, converted from Chrome's PNG.
- Screenshots and PDFs as files, bytes, or base64 strings, plus the rendered DOM as HTML.
- Viewport size, device scale factor, scrollbars, delay, user agent, and proxy.
- Domain blocking, output confinement, and SSRF guards on navigation targets, all failing closed before Chrome starts.
- Chrome binary resolution from an env var, `PATH`, or well-known install paths.
- Chrome version probe and a wall-clock timeout on every run, so a hung browser is killed instead of hanging the app. On Unix the timeout kills the whole Chrome process group, renderer children included.
- Raw Chrome flags through `arg()`, with capture flags protected from override.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["browsershot"] }
```

```bash
# Or with cargo:
cargo add rupirate --features browsershot
```

Or install the crate directly:

```toml
[dependencies]
rupirate-browsershot = "0.1.8"
```

Examples use the facade paths (`rupirate::browsershot::...`). If you installed the crate directly, use `rupirate_browsershot::...` instead.

There is no service provider and no migration. The crate is a plain library, so you can depend on it from any Rust app.

Chrome must be installed where the app runs. The crate never downloads Chrome. Install it on the machine first, and the crate finds it from the `BROWSERSHOT_CHROME_BINARY` variable, from `PATH`, or from a well-known install path.

## Quick Start

This example captures a monthly report page as a screenshot, and the same report as raw HTML rendered to PDF:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .window_size(1280, 800)
        .hide_scrollbars()
        .delay_ms(1000)
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());

    let pdf = Browsershot::html("<h1>Monthly report</h1><p>Revenue is up.</p>")
        .no_pdf_header_footer()
        .pdf("monthly-report.pdf")?;
    println!("wrote {}", pdf.display());

    Ok(())
}
```

Both calls return the resolved absolute path of the written file. Both fail with `BinaryNotFound` when no Chrome is installed, so check that first on a new machine with `chrome_version()`.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `BROWSERSHOT_CHROME_BINARY` | unset | Chrome binary to run. When unset, the crate searches `PATH` for the usual Chrome names, then well-known install paths, then falls back to `google-chrome` (the app bundle path on macOS). |

**Note:** the variable is read when a `Browsershot` is built, so set it before constructing one. Passing `chrome_binary()` on the builder overrides it for that capture. Every other option is a builder method.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/DOCUMENTATION.md) for the full guide: every option, the safety guards, error handling, and the API reference.

## Limitations

- The API is synchronous and blocks the calling thread. From a Tokio app, run captures through `tokio::task::spawn_blocking` so a capture does not stall a runtime worker. On Windows a timeout kills only the Chrome process itself, not the children it spawned.
- Live rendering needs a real headless Chrome binary. The crate is verified against a stub Chrome, not against a live Chrome.
- Full-page capture, element clips, waiting for a selector, clicking, cookies, extra HTTP headers, and PDF paper size and margins need the DevTools protocol and are not supported.
- Chrome writes PNG screenshots only. JPEG output is a conversion of that PNG.
- Hostname checks cannot see through DNS. A hostname that resolves to a private IP is not blocked, so only pass URLs you trust or run Chrome behind network egress controls.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/LICENSE).
