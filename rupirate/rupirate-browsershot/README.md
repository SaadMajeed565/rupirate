# rupirate-browsershot

Headless-Chrome screenshots and PDFs via the Chrome CLI.

The library shells out to a headless Chrome binary and captures a page as a PNG screenshot or a PDF. It is inspired by Spatie `spatie/browsershot` for Laravel PHP, rebuilt natively in Rust with no Node and no Puppeteer: it drives Chrome directly through the flags the Chrome CLI understands. It is not affiliated with Spatie or Laravel.

Which one should you use? `rupirate-browsershot` is the low-level Chrome engine: screenshots and PDFs you drive yourself through the Chrome CLI. `rupirate-pdf` builds on it with a Laravel-shaped builder for HTML, view, and URL PDFs with headers, footers, and metadata, and also needs a Chrome binary. `rupirate-dompdf` renders HTML to PDF with printpdf and no browser, so it runs anywhere, but its CSS support is approximate.

## Features

- PNG screenshots and PDFs from any public URL or from raw HTML.
- JPEG screenshots with a configurable quality, converted from Chrome's PNG.
- Screenshots and PDFs as files, bytes, or base64 strings.
- Viewport size, device scale factor, scrollbars, delay, user agent, and proxy.
- Domain blocking, output confinement, and SSRF guards on navigation targets.
- Chrome binary resolution from an env var, `PATH`, or well-known install paths.
- Chrome version probe and wall-clock timeout on every run, so a hung browser is killed instead of hanging the app.
- Raw Chrome flags through `arg()`, with capture flags protected from override.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["browsershot"] }
```

```bash
# Or with cargo:
cargo add rupirate --features browsershot
```

Examples use the facade paths (`rupirate::browsershot::`). If you installed the crate directly, use `rupirate_browsershot::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-browsershot = "0.1.6"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-browsershot = { path = "../rupirate-browsershot" }
```

There is no service provider and no migration: the crate is a plain library, so depend on it from any Rust app.

Chrome must be installed where the app runs. The crate never downloads Chrome: install it on the machine first.
The crate finds it from the `BROWSERSHOT_CHROME_BINARY` variable, from `PATH`, or from a well-known install path; see Choosing the Chrome binary in DOCUMENTATION.md for the full order.

## Quick Start

The examples below use the rupirate facade, the recommended way to use this package.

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
        .pdf("monthly-report.pdf")?;
    println!("wrote {}", pdf.display());
    Ok(())
}
```

The screenshot call returns the resolved absolute path of the written file, and the PDF call does the same. Both fail with `BinaryNotFound` when no Chrome is installed, so check that first on a new machine.

## Configuration

| Variable | Default | Description |
| --- | --- | --- |
| `BROWSERSHOT_CHROME_BINARY` | `google-chrome` | Chrome binary to run when `chrome_binary()` is not set |

**Note:** the `BROWSERSHOT_CHROME_BINARY` value is only read when a `Browsershot` is built, so set it before constructing one. Passing `chrome_binary()` on the builder overrides the variable for that capture.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/DOCUMENTATION.md) for the full guide: every option, the safety guards, and the features that need the DevTools protocol and are not supported.

## Limitations

- Live rendering needs a real headless Chrome binary; the crate was verified against a stub Chrome only, because no runnable Chrome exists on this machine. A live proof was attempted again on 2026-12-15 and is still blocked here: downloading Chrome is denied by the machine's egress policy, the platform Chromium refuses headless startup from a plain shell, and the sandboxed Chromium wrapper produces no screenshot file for CLI capture. `tests/live_chrome.rs` runs the live screenshot/PDF/DOM proof on any machine with Chrome: set `BROWSERSHOT_TEST_CHROME_BINARY` to the binary.
- Full-page capture, element clips, waiting for a selector, clicking, cookies, extra HTTP headers, and PDF paper size and margins need the DevTools protocol and are not supported.
- Chrome writes PNG screenshots only; JPEG output is a conversion of that PNG.
- Hostname checks cannot see through DNS: a hostname that resolves to a private IP is not blocked, so only pass URLs you trust or run Chrome behind network egress controls.

## License

MIT
