# rupirate-browsershot

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Taking a Screenshot](#taking-a-screenshot)
- [Rendering a PDF](#rendering-a-pdf)
- [Capturing Raw HTML](#capturing-raw-html)
- [Saving by File Extension](#saving-by-file-extension)
- [Bytes and Base64 Output](#bytes-and-base64-output)
- [Reading the Rendered DOM](#reading-the-rendered-dom)
- [Viewport and Scale](#viewport-and-scale)
- [Waiting for the Page](#waiting-for-the-page)
- [Using from Tokio](#using-from-tokio)
- [Browser Options](#browser-options)
  - [Identity and network](#identity-and-network)
  - [Profile and sandbox](#profile-and-sandbox)
  - [Rendering switches](#rendering-switches)
  - [Raw arguments and environment](#raw-arguments-and-environment)
- [Blocking Domains](#blocking-domains)
- [Choosing the Chrome Binary](#choosing-the-chrome-binary)
- [Checking the Chrome Version](#checking-the-chrome-version)
- [Output Paths and Confinement](#output-paths-and-confinement)
- [Safety Guards](#safety-guards)
  - [Navigation targets](#navigation-targets)
  - [Raw HTML](#raw-html)
  - [Output paths](#output-paths)
  - [Chrome arguments](#chrome-arguments)
- [Error Handling](#error-handling)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [Builder methods](#builder-methods)
  - [Capture methods](#capture-methods)
  - [Types](#types)
- [Limitations](#limitations)
- [License](#license)

## Introduction

`rupirate-browsershot` captures web pages with a headless Chrome binary. You build a capture with the `Browsershot` builder in `src/lib.rs`, and the crate shells out to Chrome with the flags the Chrome CLI understands (`--screenshot`, `--print-to-pdf`, `--dump-dom`, `--virtual-time-budget`, and friends). There is no Node, no Puppeteer, and no DevTools connection in this crate.

This is the low-level Chrome engine: screenshots and PDFs you drive yourself through the Chrome CLI. `rupirate-pdf` builds on it with a builder for HTML, view, file, and URL PDFs, and also offers an in-process printpdf engine that needs no browser but renders CSS approximately.

Three ideas carry the whole crate:

- A builder holds the target and every capture option.
- A run spawns Chrome once, waits for it with a wall-clock budget, and checks that Chrome actually wrote a file.
- Guards check the URL, the HTML, and the output path before Chrome ever starts.

This guide uses one example throughout: a monthly report page at `https://example.com/monthly-report`, and the same report as raw HTML. Every example captures that page, so you can compare the options directly.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["browsershot"] }
```

```bash
# Or with cargo:
cargo add rupirate --features browsershot
```

Or install the crate directly:

```toml
[dependencies]
rupirate-browsershot = "0.2.0"
```

Examples in this guide use the facade paths (`rupirate::browsershot::...`). If you installed the crate directly, use `rupirate_browsershot::...` instead. Everything else is identical.

There is no service provider and no migration. The crate is a plain library, so you can depend on it from any Rust app. A headless Chrome or Chromium binary must be installed where the app runs, and the app must be able to execute it. The crate never downloads Chrome.

## Getting Started

You take a screenshot of the monthly report page with the builder and one capture call:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .window_size(1280, 800)
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

The call returns the resolved absolute path of the written file. The default viewport is 1280 by 800, and the screenshot is a PNG unless you pick JPEG. The rest of this guide takes each option in turn.

## Taking a Screenshot

`screenshot()` writes the capture to the path you pass and returns the resolved absolute path:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .window_size(1280, 800)
        .hide_scrollbars()
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Chrome writes PNG only, so PNG is the default. You pick JPEG with `screenshot_type()` and set the quality with `jpeg_quality()`:

```rust
use rupirate::browsershot::{Browsershot, ScreenshotType};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .screenshot_type(ScreenshotType::Jpeg)
        .jpeg_quality(85)
        .screenshot("monthly-report.jpg")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

The crate converts Chrome's PNG to JPEG after Chrome exits. The default quality is 90, and values outside 1 to 100 are clamped. The file extension does not pick the format: a `.jpg` path with the default PNG type still holds PNG bytes, so set the type explicitly.

## Rendering a PDF

`pdf()` renders the page with `--print-to-pdf` and returns the resolved absolute path:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .pdf("monthly-report.pdf")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Chrome includes its default header and footer in the PDF: the date and title at the top, the URL and page number at the bottom. You omit them with `no_pdf_header_footer()`:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .no_pdf_header_footer()
        .pdf("monthly-report.pdf")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

The flag only affects PDFs. Screenshots ignore it. Paper size, margins, orientation, scale, page ranges, and custom header and footer HTML are not available through the Chrome CLI, so this crate does not offer them. Page size follows the print CSS of the page.

## Capturing Raw HTML

`html()` captures a string of HTML instead of fetching a URL:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::html("<h1>Monthly report</h1><p>Revenue is up.</p>")
        .window_size(1280, 800)
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

The HTML travels to Chrome inside a `data:text/html` URL, so the page never touches the network to load itself. JavaScript inside the HTML still runs, and the page can still fetch remote resources, which the safety guards check. See [Raw HTML](#raw-html). Very large HTML can exceed Chrome's URL length limit, so keep the markup modest, or serve the page over HTTP and capture the URL instead.

## Saving by File Extension

`save()` picks the format from the output extension. A `.pdf` extension writes a PDF and anything else writes a screenshot:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let shot = Browsershot::url("https://example.com/monthly-report");
    let png = shot.save("monthly-report.png")?;
    let pdf = shot.save("monthly-report.pdf")?;
    println!("wrote {} and {}", png.display(), pdf.display());
    Ok(())
}
```

The extension match is case-insensitive, so `.PDF` also writes a PDF. `save_pdf()` is an alias for `pdf()`. The builder is reusable: one `Browsershot` value can capture several outputs, as above.

## Bytes and Base64 Output

`screenshot_bytes()`, `pdf_bytes()`, `base64_screenshot()`, and `base64_pdf()` run the same capture and hand the bytes back instead of leaving a file on disk:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let png = Browsershot::url("https://example.com/monthly-report").screenshot_bytes()?;
    let encoded = Browsershot::url("https://example.com/monthly-report").base64_screenshot()?;
    let pdf = Browsershot::url("https://example.com/monthly-report").pdf_bytes()?;
    let pdf_encoded = Browsershot::url("https://example.com/monthly-report").base64_pdf()?;

    println!(
        "{} png bytes, {} base64 chars, {} pdf bytes, {} pdf base64 chars",
        png.len(),
        encoded.len(),
        pdf.len(),
        pdf_encoded.len()
    );
    Ok(())
}
```

The bytes methods capture to a temporary file, read it, and delete it. When you configure output confinement, the temporary file lives under the confined base, so the bytes methods keep working with confinement on. `screenshot_bytes()` and `base64_screenshot()` honor the JPEG setting.

## Reading the Rendered DOM

`body_html()` dumps the rendered DOM as HTML and returns it as a string, with `--dump-dom`. It uses the same navigation flags as a screenshot, so the timeout, user agent, proxy, and extra arguments you set apply there too:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dom = Browsershot::url("https://example.com/monthly-report")
        .delay_ms(1000)
        .body_html()?;
    println!("{} bytes of rendered HTML", dom.len());
    Ok(())
}
```

Use it to check what the page rendered, or to scrape a page that needs JavaScript to build its content. A non-UTF-8 dump fails with `CommandFailed`.

## Viewport and Scale

`window_size()`, `device_scale_factor()`, and `hide_scrollbars()` map to `--window-size`, `--force-device-scale-factor`, and `--hide-scrollbars`:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .window_size(1440, 900)
        .device_scale_factor(2.0)
        .hide_scrollbars()
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Both window dimensions must be at least 1, and the scale factor must be finite and greater than zero. A bad value fails with `DisallowedChromeArgument` before Chrome starts. A scale factor of 2.0 captures at retina density. The capture is the viewport only: full-page capture needs the DevTools protocol and is not supported.

## Waiting for the Page

A screenshot taken too early can miss fonts, charts, and lazy content. `delay_ms()` and `timeout_ms()` control the wait:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .delay_ms(2000)
        .timeout_ms(30_000)
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

`delay_ms()` maps to Chrome's `--virtual-time-budget`: Chrome fast-forwards its virtual clock by that many milliseconds before capturing, which lets JavaScript, fonts, and lazy resources finish. It is a virtual clock, not a real sleep, and it is the CLI approximation of a delay. Waiting for a selector or for network idle needs the DevTools protocol and is not supported.

`timeout_ms()` sets Chrome's own `--timeout` flag and also bounds the whole Chrome run. Once the budget expires the run is killed and the call fails with `TimedOut`. On Unix the kill takes down the whole process group, so the renderer and GPU children Chrome spawned die with it instead of surviving as orphans. On Windows only the Chrome process itself is killed, and its children can outlive the timeout. The default budget is 60 seconds, so a hung browser never hangs your app forever.

## Using from Tokio

Every capture call is synchronous: it spawns Chrome and blocks the calling thread until the capture finishes or the timeout expires. There is no async API. Calling it directly on a Tokio worker stalls that worker for the whole capture, so from a Tokio app run it through `tokio::task::spawn_blocking`:

```rust
use rupirate::browsershot::Browsershot;

async fn capture_report() -> Result<std::path::PathBuf, Box<dyn std::error::Error>> {
    let shot = Browsershot::url("https://example.com/monthly-report")
        .window_size(1280, 800)
        .timeout_ms(30_000);
    let path = tokio::task::spawn_blocking(move || shot.screenshot("monthly-report.png"))
        .await??;
    Ok(path)
}
```

The builder moves into the blocking task, the capture runs on Tokio's blocking thread pool, and the runtime workers stay free. The same pattern applies to `pdf()`, `body_html()`, and the bytes and base64 methods.

## Browser Options

There is one setter per supported Chrome flag, all in `src/lib.rs`. Every option below applies to screenshots, PDFs, and `body_html()` alike, because they all share the same navigation flags.

### Identity and network

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .user_agent("ReportBot/1.0")
        .proxy_server("http://127.0.0.1:8080")
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

`user_agent()` sets `--user-agent` and `proxy_server()` sets `--proxy-server`. The proxy value uses Chrome's own format, such as `http://127.0.0.1:8080` or `socks5://127.0.0.1:1080`. Values with control characters are rejected before Chrome starts. Extra HTTP headers and cookies need the DevTools protocol and are not supported.

### Profile and sandbox

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .user_data_dir("/tmp/report-profile")
        .no_sandbox()
        .disable_dev_shm_usage()
        .incognito()
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

`user_data_dir()` sets `--user-data-dir`. An absolute path is recommended, because a relative path resolves against the working directory of the Chrome process. `no_sandbox()` sets `--no-sandbox` and `disable_dev_shm_usage()` sets `--disable-dev-shm-usage`. Both are commonly needed inside containers. `incognito()` sets `--incognito`.

`ignore_https_errors()` sets `--ignore-certificate-errors`, which you want for self-signed certificates on a test host and nowhere else:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .ignore_https_errors()
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

### Rendering switches

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .disable_javascript()
        .disable_images()
        .reduced_motion()
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

`disable_javascript()` sets `--disable-javascript` and `disable_images()` sets `--blink-settings=imagesEnabled=false`. Some pages render wrong without JavaScript or images, so check the result. `reduced_motion()` sets `--force-prefers-reduced-motion` for pages that animate.

### Raw arguments and environment

`arg()` is the escape hatch for Chrome flags this crate has no setter for, and `env()` sets an environment variable on the Chrome child process:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .arg("--lang=en-US")
        .env("TZ", "UTC")
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Capture flags cannot be passed through `arg()`: `--screenshot`, `--print-to-pdf`, and `--dump-dom` are rejected, with or without a leading dash, and so is a bare `--`. See [Chrome arguments](#chrome-arguments).

You can inspect the exact argument list a capture will pass to Chrome, without running it, with `command_args()`:

```rust
use std::path::Path;

use rupirate::browsershot::{Browsershot, OutputKind};

fn main() {
    let shot = Browsershot::url("https://example.com/monthly-report").window_size(1440, 900);
    let args = shot.command_args(OutputKind::Screenshot, Path::new("monthly-report.png"));
    assert!(args.iter().any(|arg| arg == "--window-size=1440,900"));
    println!("chrome {}", args.join(" "));
}
```

## Blocking Domains

`block_domains()` and `block_domain()` map each domain to `~NOTFOUND` with `--host-resolver-rules`, so the page cannot reach it:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .block_domains(["googletagmanager.com", "doubleclick.net"])
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Each entry blocks the domain and its subdomains, which is useful for ads and trackers that slow a capture down. Entries must be plain hostnames: empty values, whitespace, commas, and IP addresses are rejected. This blocks by hostname only. Blocking a single URL path needs request interception, which the Chrome CLI cannot do.

## Choosing the Chrome Binary

`resolve_chrome_binary()` and the `chrome_binary()` setter decide which binary runs. Resolution happens when you build a `Browsershot`, in this order:

| Priority | Source |
|---|---|
| 1 | The `BROWSERSHOT_CHROME_BINARY` environment variable, when set and non-empty. |
| 2 | The first executable in `PATH` named `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `chrome`, or `headless_shell`. |
| 3 | Well-known install paths, such as `/usr/bin/google-chrome`, `/opt/google/chrome/chrome`, and the macOS app bundle path. |
| 4 | The platform default from `default_chrome_binary()`: `google-chrome`, or the app bundle path on macOS. |

You override the resolution for one capture with `chrome_binary()`:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .chrome_binary("/usr/bin/chromium")
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

`chrome_binary()` accepts a name or an absolute path. A binary path with control characters is rejected. A missing binary fails with `BinaryNotFound`.

## Checking the Chrome Version

`chrome_version()` runs `<binary> --version` and returns the version string:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let version = Browsershot::url("https://example.com/monthly-report").chrome_version()?;
    println!("chrome: {version}");
    Ok(())
}
```

Use it as a health check before a capture, or at application startup. It fails with `BinaryNotFound` when no Chrome is installed, and with `CommandFailed` when the binary runs but exits non-zero.

## Output Paths and Confinement

`strict_output_paths()` and `confine_output_to()` control where captures may be written. Output paths resolve against the working directory, and every capture returns the resolved absolute path:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("https://example.com/monthly-report")
        .confine_output_to("/srv/app/captures")
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

Strict paths are on by default, and they reject any output path containing `..`. `confine_output_to()` requires the output to stay under the given directory after canonicalization, so a symlink cannot smuggle the file out. A confinement base that does not exist fails with a clear `DisallowedOutputPath` error instead of an I/O error. After Chrome exits successfully, the crate checks that the output file exists and is not empty. A zero exit status with no file fails with an `Io` error.

## Safety Guards

Every capture is validated before Chrome starts. The guards fail closed: a rejected capture never spawns Chrome.

### Navigation targets

Only `http://` and `https://` targets are allowed by default. `file://` targets are denied unless you call `allow_file_urls(true)`, and `javascript:`, `vbscript:`, and bare `data:` URLs are always denied. Use `html()` for inline HTML instead of a `data:` URL.

Private hosts are denied unless you call `allow_private_network(true)`: loopback, RFC1918, link-local, and cloud metadata hosts, plus the names `localhost`, `metadata`, and `metadata.google.internal` and the suffixes `.localhost`, `.local`, `.internal`, and `.home.arpa`. Set it only when you trust every URL, for example capturing your own app on a staging host:

```rust
use rupirate::browsershot::Browsershot;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = Browsershot::url("http://127.0.0.1:8080/monthly-report")
        .allow_private_network(true)
        .screenshot("monthly-report.png")?;
    println!("wrote {}", path.display());
    Ok(())
}
```

The check understands the spellings Chrome accepts for an IPv4 address, so `http://0x7f000001/`, `http://2130706433/`, `http://0177.0.0.1/`, and `http://127.1/` are all blocked as loopback, and IPv4-mapped IPv6 addresses such as `http://[::ffff:127.0.0.1]/` are blocked too. Percent-encoded hosts such as `http://%31%32%37.0.0.1/` are decoded before the check, and tab and newline characters are stripped the way Chrome strips them.

**Warning:** the hostname check cannot see through DNS, redirects, or subresources. A hostname that resolves to a private IP is not blocked, and a public page can redirect to, or load resources from, a private address. Only pass URLs you trust, or run Chrome behind network egress controls.

### Raw HTML

HTML passed to `html()` must not reference local files. Any literal `file:` in the HTML is rejected unless you call `allow_file_urls(true)`, because the same text can be a link target once the page renders. The check decodes HTML character references first, so `&#102;ile:`, `&#x66;ile:`, and `file&colon;//` are caught, and tab and newline characters are stripped first, so a tab inside `file:` is caught too.

Embedded `http://` and `https://` URLs inside the HTML go through the same host check as a navigation target. An image from `http://169.254.169.254/` is rejected, and a public image from `https://example.com/` passes. `allow_private_network(true)` lifts that check for embedded URLs as well.

### Output paths

Strict paths reject `..` by default, and `confine_output_to()` pins outputs under one directory after canonicalization. Both guards run before Chrome starts, so a hostile path never reaches the browser.

### Chrome arguments

Extra arguments go through `arg()`. Capture flags cannot be passed that way: `--screenshot`, `--print-to-pdf`, and `--dump-dom` are rejected, with or without a leading dash, so a caller cannot override the capture the builder is performing. A bare `--` argument is rejected for the same reason. The builder always appends `--` immediately before the URL, so a URL starting with `--` is treated as a positional argument and never as a Chrome flag.

## Error Handling

`BrowsershotError` in `src/lib.rs` covers every failure. The table lists each variant and when it appears:

| Error | When it appears |
|---|---|
| `BinaryNotFound` | The Chrome binary could not be found or started. |
| `CommandFailed` | Chrome ran but exited non-zero. Carries the status and stderr. |
| `TimedOut` | Chrome did not finish within the wall-clock budget. |
| `Io` | A plain I/O error, a missing or empty output file, or a JPEG conversion failure. |
| `UnsafeNavigationTarget` | A blocked scheme, a private host, or a forbidden reference in HTML. |
| `OutputPathEscape` | The output path escapes the configured confinement directory. |
| `DisallowedOutputPath` | An empty path, a `..` path under strict mode, or a missing confinement base. |
| `DisallowedChromeArgument` | A forbidden extra argument, a bad window size or scale factor, or a bad option value. |

You match on the variants you can act on, and report the rest:

```rust
use rupirate::browsershot::{Browsershot, BrowsershotError};

fn main() {
    match Browsershot::url("https://example.com/monthly-report").screenshot("monthly-report.png") {
        Ok(path) => println!("wrote {}", path.display()),
        Err(BrowsershotError::BinaryNotFound(binary)) => {
            eprintln!("install Chrome or set BROWSERSHOT_CHROME_BINARY (looked for {binary})");
        }
        Err(BrowsershotError::TimedOut { timeout_ms }) => {
            eprintln!("chrome did not finish within {timeout_ms}ms");
        }
        Err(err) => eprintln!("capture failed: {err}"),
    }
}
```

## Configuration

There is one environment variable. Every other option is a builder method.

| Env var | Default | Effect |
|---|---|---|
| `BROWSERSHOT_CHROME_BINARY` | unset | Chrome binary to run. When unset, resolution searches `PATH`, then well-known install paths, then the platform default. Read when a `Browsershot` is built. |

## API Reference

### Builder methods

| Method | Effect |
|---|---|
| `Browsershot::url(url)` | Capture the page at a URL. |
| `Browsershot::html(html)` | Capture raw HTML as a page. |
| `window_size(width, height)` | Viewport size in CSS pixels. Default 1280 by 800. |
| `device_scale_factor(factor)` | Device scale factor, such as `2.0` for retina. |
| `hide_scrollbars()` | Hide scrollbars in the capture. |
| `delay_ms(ms)` | Fast-forward Chrome's virtual clock before capturing. |
| `timeout_ms(ms)` | Wall-clock budget for the whole Chrome run. Default 60,000. |
| `screenshot_type(type)` / `jpeg_quality(quality)` | PNG or JPEG output, and JPEG quality 1 to 100. Default PNG, quality 90. |
| `no_pdf_header_footer()` | Omit Chrome's default PDF header and footer. |
| `user_agent(agent)` / `proxy_server(proxy)` | Identity and network options. |
| `user_data_dir(dir)` / `incognito()` | Browser profile options. |
| `no_sandbox()` / `disable_dev_shm_usage()` | Container options. |
| `ignore_https_errors()` | Ignore certificate errors. |
| `disable_javascript()` / `disable_images()` / `reduced_motion()` | Rendering switches. |
| `block_domain(domain)` / `block_domains(domains)` | Block a domain and its subdomains. |
| `arg(flag)` / `env(key, value)` | A raw Chrome argument, or an environment variable for the child process. |
| `chrome_binary(binary)` | Override the resolved Chrome binary. |
| `allow_private_network(allow)` | Allow loopback and private-network targets. Default deny. |
| `allow_file_urls(allow)` | Allow `file://` targets and references. Default deny. |
| `strict_output_paths(strict)` | Reject output paths containing `..`. Default on. |
| `confine_output_to(base)` | Require outputs to stay under a directory. |
| `command_args(kind, output)` | The argument list a capture will pass to Chrome, without running it. |

### Capture methods

| Method | What it returns |
|---|---|
| `screenshot(output)` | A screenshot file. Returns the resolved absolute path. |
| `pdf(output)` / `save_pdf(output)` | A PDF file. Returns the resolved absolute path. |
| `save(output)` | A PDF for a `.pdf` extension, a screenshot otherwise. |
| `screenshot_bytes()` / `pdf_bytes()` | The capture as bytes. No file is left on disk. |
| `base64_screenshot()` / `base64_pdf()` | The capture as a base64 string. |
| `body_html()` | The rendered DOM as an HTML string. |
| `chrome_version()` | The Chrome version string. A health check. |

### Types

| Type | What it is |
|---|---|
| `Browsershot` | The fluent builder. |
| `ScreenshotType` | `Png` (default) or `Jpeg`. |
| `OutputKind` | `Screenshot` or `Pdf`, for `command_args()`. |
| `BrowsershotError` | Every capture failure. See [Error Handling](#error-handling). |
| `resolve_chrome_binary()` | The binary resolution described above, as a `PathBuf`. |
| `default_chrome_binary()` | The platform default binary name or path. |

## Limitations

- The API is synchronous and blocks the calling thread for the whole capture. There is no async API; from Tokio, run captures through `spawn_blocking` (see [Using from Tokio](#using-from-tokio)).
- On timeout, Unix kills the whole Chrome process group. Windows kills only the Chrome process itself, so children it spawned can outlive the timeout there.
- Live rendering needs a real headless Chrome binary. The crate is verified against a stub Chrome: command construction, the guards, and error handling are tested, and live rendering against a real Chrome is not. Verify `delay_ms`, domain blocking, and the rendering switches against your Chrome version before relying on them in production.
- Features that need the DevTools protocol are not supported: full-page capture, element clips, waiting for a selector or a JavaScript function, waiting for network idle, clicking, typing, selecting options, cookies, extra HTTP headers, media and device emulation, dismissing dialogs, and script or style injection.
- PDF paper size, margins, orientation, scale, page ranges, and custom header and footer HTML are not available through the Chrome CLI, so this crate does not offer them. Page size follows the print CSS of the page.
- Chrome writes PNG screenshots only. JPEG output is a conversion of that PNG, done after Chrome exits.
- Blocking works by hostname only. Blocking a single URL path needs request interception, which the Chrome CLI cannot do.
- The hostname check cannot see through DNS. A hostname that resolves to a private IP is not blocked.
- HTML passed to `html()` travels inside a `data:` URL, so very large HTML can exceed Chrome's URL length limit.
- The confinement check and the Chrome write are not atomic: a path that is safe when checked could be redirected by a concurrent filesystem change before Chrome writes it.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/LICENSE).
