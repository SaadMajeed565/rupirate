# rupirate-browsershot

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Taking a screenshot](#taking-a-screenshot)
- [Rendering a PDF](#rendering-a-pdf)
- [Capturing raw HTML](#capturing-raw-html)
- [Saving by file extension](#saving-by-file-extension)
- [Bytes and base64 output](#bytes-and-base64-output)
- [Viewport and scale](#viewport-and-scale)
- [Waiting for the page](#waiting-for-the-page)
- [Browser options](#browser-options)
  - [Identity and network](#identity-and-network)
  - [Profile and sandbox](#profile-and-sandbox)
  - [Rendering switches](#rendering-switches)
- [Blocking domains](#blocking-domains)
- [Choosing the Chrome binary](#choosing-the-chrome-binary)
- [Checking the Chrome version](#checking-the-chrome-version)
- [Output paths and confinement](#output-paths-and-confinement)
- [Safety guards](#safety-guards)
  - [Navigation targets](#navigation-targets)
  - [Raw HTML](#raw-html)
  - [Output paths](#output-paths)
  - [Chrome arguments](#chrome-arguments)
- [Error handling](#error-handling)
- [Configuration](#configuration)
- [Limitations](#limitations)
  - [Behaviors to verify](#behaviors-to-verify)
- [License](#license)

## Introduction

`rupirate-browsershot` captures web pages with a headless Chrome binary. You build a capture with the `Browsershot` builder in `src/lib.rs`, and the crate shells out to Chrome with the flags the Chrome CLI understands. There is no Node, no Puppeteer, and no DevTools connection in this crate.

Which one should you use? `rupirate-browsershot` is the low-level Chrome engine: screenshots and PDFs you drive yourself through the Chrome CLI. `rupirate-pdf` builds on it with a Laravel-shaped builder for HTML, view, and URL PDFs with headers, footers, and metadata, and also needs a Chrome binary. `rupirate-dompdf` renders HTML to PDF with printpdf and no browser, so it runs anywhere, but its CSS support is approximate.

The package has three ideas you use together:

- A builder holds the target and every capture option.
- A run spawns Chrome once, waits for it with a wall-clock budget, and checks that Chrome actually wrote a file.
- Guards check the URL, the HTML, and the output path before Chrome ever starts.

The running example in this guide captures a monthly report page at `https://example.com/monthly-report`, and the same report as raw HTML. Every example uses that page so you can compare the options directly.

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

Or install the crate directly:

```toml
[dependencies]
rupirate-browsershot = "0.1.6"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-browsershot = { path = "../rupirate-browsershot" }
```

There is no service provider and no migration. The crate is a plain library, so depend on it from any Rust app. A headless Chrome or Chromium binary must be installed where the app runs, and the app must be able to execute it.

## Getting Started

The examples below use the rupirate facade, the recommended way to use this package.

Take a screenshot of the monthly report page:

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .window_size(1280, 800)
    .screenshot("monthly-report.png")?;
```

The call returns the resolved absolute path of the written file. The default viewport is 1280 by 800. The screenshot is a PNG unless you pick JPEG (see [Taking a screenshot](#taking-a-screenshot)).

## Taking a screenshot

`src/lib.rs` defines `screenshot()` on the builder. It writes the capture to the path you pass and returns the resolved absolute path.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .window_size(1280, 800)
    .hide_scrollbars()
    .screenshot("monthly-report.png")?;
```

Chrome writes PNG only, so PNG is the default. Pick JPEG with `screenshot_type()` and set the quality with `jpeg_quality()`:

```rust
use rupirate::browsershot::{Browsershot, ScreenshotType};

let path = Browsershot::url("https://example.com/monthly-report")
    .screenshot_type(ScreenshotType::Jpeg)
    .jpeg_quality(85)
    .screenshot("monthly-report.jpg")?;
```

The crate converts Chrome's PNG to JPEG after Chrome exits, with the `image` crate. The default quality is 90. Values outside 1 to 100 are clamped. The file extension does not pick the format: a `.jpg` path with the default PNG type still holds PNG bytes, so set the type explicitly.

## Rendering a PDF

`src/lib.rs` defines `pdf()` on the builder. It renders the page with `--print-to-pdf` and returns the resolved absolute path.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .pdf("monthly-report.pdf")?;
```

Chrome includes its default header and footer in the PDF (date and title at the top, URL and page number at the bottom). Omit them with `no_pdf_header_footer()`:

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .no_pdf_header_footer()
    .pdf("monthly-report.pdf")?;
```

The flag only affects PDFs. Screenshots ignore it. Paper size, margins, orientation, scale, page ranges, and custom header and footer HTML are not available through the Chrome CLI, so this crate does not offer them (see [Limitations](#limitations)).

## Capturing raw HTML

`src/lib.rs` defines `html()` on the builder. It captures a string of HTML instead of fetching a URL.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::html("<h1>Monthly report</h1><p>Revenue is up.</p>")
    .window_size(1280, 800)
    .screenshot("monthly-report.png")?;
```

The HTML travels to Chrome inside a `data:text/html` URL, so the page never touches the network to load itself. JavaScript inside the HTML still runs, and the page can still fetch remote resources, which the safety guards check (see [Raw HTML](#raw-html)). Very large HTML can exceed Chrome's URL length limit, so keep the markup modest or serve the page over HTTP and capture the URL instead.

## Saving by file extension

`src/lib.rs` defines `save()`, which picks the format from the output extension like upstream `save()`. A `.pdf` extension writes a PDF and anything else writes a screenshot.

```rust
use rupirate::browsershot::Browsershot;

let shot = Browsershot::url("https://example.com/monthly-report");
let png = shot.save("monthly-report.png")?;
let pdf = shot.save("monthly-report.pdf")?;
```

The extension match is case-insensitive, so `.PDF` also writes a PDF. `save_pdf()` is an alias for `pdf()` and mirrors upstream `savePdf()`.

## Bytes and base64 output

`src/lib.rs` defines `screenshot_bytes()`, `pdf_bytes()`, `base64_screenshot()`, and `base64_pdf()`. They run the same capture and hand the bytes back instead of leaving a file on disk.

```rust
use rupirate::browsershot::Browsershot;

let png = Browsershot::url("https://example.com/monthly-report")
    .screenshot_bytes()?;
let encoded = Browsershot::url("https://example.com/monthly-report")
    .base64_screenshot()?;
let pdf = Browsershot::url("https://example.com/monthly-report")
    .pdf_bytes()?;
```

The bytes methods capture to a temporary file, read it, and delete it. When you configure output confinement, the temporary file lives under the confined base, so the bytes methods keep working with confinement on. `screenshot_bytes()` and `base64_screenshot()` honor the JPEG setting.

## Viewport and scale

`src/lib.rs` defines `window_size()`, `device_scale_factor()`, and `hide_scrollbars()` on the builder. They map to `--window-size`, `--force-device-scale-factor`, and `--hide-scrollbars`.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .window_size(1440, 900)
    .device_scale_factor(2.0)
    .hide_scrollbars()
    .screenshot("monthly-report.png")?;
```

Both window dimensions must be at least 1, and the scale factor must be finite and greater than zero. A bad value fails with `DisallowedChromeArgument` before Chrome starts. A scale factor of 2.0 captures at retina density.

## Waiting for the page

`src/lib.rs` defines `delay_ms()` and `timeout_ms()` on the builder. A screenshot taken too early can miss fonts, charts, and lazy content.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .delay_ms(2000)
    .timeout_ms(30_000)
    .screenshot("monthly-report.png")?;
```

`delay_ms()` maps to Chrome's `--virtual-time-budget`: Chrome fast-forwards its virtual clock by that many milliseconds before capturing, which lets JavaScript and lazy resources finish. `timeout_ms()` sets Chrome's own `--timeout` flag and also bounds the whole Chrome process. The process is killed once the budget expires, and the call fails with `TimedOut`. The default budget is 60 seconds.

## Browser options

`src/lib.rs` defines one setter per supported Chrome flag. Every option below applies to screenshots, PDFs, and `body_html()` alike, because they all share the same navigation flags.

### Identity and network

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .user_agent("ReportBot/1.0")
    .proxy_server("http://127.0.0.1:8080")
    .screenshot("monthly-report.png")?;
```

`user_agent()` sets `--user-agent` and `proxy_server()` sets `--proxy-server`. The proxy value uses Chrome's own format, such as `http://127.0.0.1:8080` or `socks5://127.0.0.1:1080`. Values with control characters are rejected before Chrome starts.

### Profile and sandbox

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .user_data_dir("/tmp/report-profile")
    .no_sandbox()
    .disable_dev_shm_usage()
    .incognito()
    .ignore_https_errors()
    .screenshot("monthly-report.png")?;
```

`user_data_dir()` sets `--user-data-dir`. An absolute path is recommended. `no_sandbox()` sets `--no-sandbox` and `disable_dev_shm_usage()` sets `--disable-dev-shm-usage`; both are commonly needed inside containers. `incognito()` sets `--incognito`. `ignore_https_errors()` sets `--ignore-certificate-errors`, which you want for self-signed certificates on a test host and nowhere else.

### Rendering switches

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .disable_javascript()
    .disable_images()
    .reduced_motion()
    .screenshot("monthly-report.png")?;
```

`disable_javascript()` sets `--disable-javascript` and `disable_images()` sets `--blink-settings=imagesEnabled=false`. Some pages render wrong without JavaScript or images, so check the result. `reduced_motion()` sets `--force-prefers-reduced-motion` for pages that animate.

## Blocking domains

`src/lib.rs` defines `block_domains()` and `block_domain()` on the builder. They map each domain to `~NOTFOUND` with `--host-resolver-rules`, so the page cannot reach it.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .block_domains(["googletagmanager.com", "doubleclick.net"])
    .screenshot("monthly-report.png")?;
```

Each entry blocks the domain and its subdomains, which is useful for ads and trackers that slow a capture down. Entries must be plain hostnames: empty values, whitespace, commas, and IP addresses are rejected. This blocks by hostname only. Blocking a single URL path needs request interception, which the Chrome CLI cannot do (see [Limitations](#limitations)).

## Choosing the Chrome binary

`src/lib.rs` defines `resolve_chrome_binary()` and the `chrome_binary()` setter. The binary resolves in this order:

| Priority | Source |
| --- | --- |
| 1 | `BROWSERSHOT_CHROME_BINARY` environment variable, when set and non-empty |
| 2 | First executable in `PATH` named `google-chrome`, `google-chrome-stable`, `chromium`, `chromium-browser`, `chrome`, or `headless_shell` |
| 3 | Well-known install paths (`/usr/bin/google-chrome`, `/opt/google/chrome/chrome`, and the macOS app bundle path) |
| 4 | Platform default: `google-chrome`, or the app bundle path on macOS |

Override the resolution for one capture with `chrome_binary()`:

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .chrome_binary("/usr/bin/chromium")
    .screenshot("monthly-report.png")?;
```

`chrome_binary()` accepts a name or an absolute path. A binary path with control characters is rejected. A missing binary fails with `BinaryNotFound`.

## Checking the Chrome version

`src/lib.rs` defines `chrome_version()` on the builder. It runs `<binary> --version` and returns the version string.

```rust
use rupirate::browsershot::Browsershot;

let version = Browsershot::url("https://example.com/monthly-report")
    .chrome_version()?;
println!("chrome: {version}");
```

Use it as a health check before a capture. It fails with `BinaryNotFound` when no Chrome is installed, and with `CommandFailed` when the binary runs but exits non-zero.

## Output paths and confinement

`src/lib.rs` defines `strict_output_paths()` and `confine_output_to()` on the builder. Output paths are resolved against the working directory, and every capture returns the resolved absolute path.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .confine_output_to("/srv/app/captures")
    .screenshot("monthly-report.png")?;
```

Strict paths are on by default, and they reject any output path containing `..`. `confine_output_to()` requires the output to stay under the given directory after canonicalization, so a symlink cannot smuggle the file out. A confinement base that does not exist fails with a clear `DisallowedOutputPath` error instead of an I/O error. After Chrome exits successfully, the crate checks that the output file exists and is not empty; a zero exit status with no file fails with an `Io` error.

## Safety guards

`src/lib.rs` validates every capture before Chrome starts. The guards fail closed: a rejected capture never spawns Chrome.

### Navigation targets

Only `http://` and `https://` targets are allowed by default. `file://` targets are denied unless you call `allow_file_urls(true)`, and `javascript:`, `vbscript:`, and bare `data:` URLs are always denied. Use `html()` for inline HTML instead of a `data:` URL.

```rust
use rupirate::browsershot::Browsershot;

let path = Browsershot::url("https://example.com/monthly-report")
    .allow_private_network(true)
    .screenshot("monthly-report.png")?;
```

Private hosts are denied unless you call `allow_private_network(true)`: loopback, RFC1918, link-local, and cloud metadata hosts, plus the names `localhost`, `metadata`, and `metadata.google.internal` and the suffixes `.localhost`, `.local`, `.internal`, and `.home.arpa`. The check understands the spellings Chrome accepts for an IPv4 address, so `http://0x7f000001/`, `http://2130706433/`, `http://0177.0.0.1/`, and `http://127.1/` are all blocked as loopback, and IPv4-mapped IPv6 addresses such as `http://[::ffff:127.0.0.1]/` are blocked too. Percent-encoded hosts such as `http://%31%32%37.0.0.1/` are decoded before the check, and tab and newline characters are stripped the way Chrome strips them.

> [!WARNING]
> The hostname check cannot see through DNS. A hostname that resolves to a private IP is not blocked, so only pass URLs you trust, or run Chrome behind network egress controls.

### Raw HTML

HTML passed to `html()` must not reference local files. Any literal `file:` in the HTML is rejected unless you call `allow_file_urls(true)`, because the same text can be a link target once the page renders. The check decodes HTML character references first, so `&#102;ile:`, `&#x66;ile:`, and `file&colon;//` are caught, and tab and newline characters are stripped first, so `fi<TAB>le:` is caught too.

Embedded `http://` and `https://` URLs inside the HTML go through the same host check as a navigation target. An image from `http://169.254.169.254/` is rejected, and a public image from `https://example.com/` passes. `allow_private_network(true)` lifts that check for embedded URLs as well.

### Output paths

Strict paths reject `..` by default, and `confine_output_to()` pins outputs under one directory after canonicalization. Both guards run before Chrome starts, so a hostile path never reaches the browser.

### Chrome arguments

Extra arguments go through `arg()`, which is the escape hatch for flags this crate has no setter for. Capture flags cannot be passed that way: `--screenshot`, `--print-to-pdf`, and `--dump-dom` are rejected, with or without a leading dash, so a caller cannot override the capture the builder is performing. A bare `--` argument is rejected for the same reason. The builder always appends `--` immediately before the URL, so a URL starting with `--` is treated as a positional argument and never as a Chrome flag.

## Error handling

`src/lib.rs` defines `BrowsershotError`. The table lists every variant and when it appears.

| Error | When it appears |
| --- | --- |
| `BinaryNotFound` | The Chrome binary could not be found or started |
| `CommandFailed` | Chrome ran but exited non-zero; carries the status and stderr |
| `TimedOut` | Chrome did not finish within the wall-clock budget |
| `Io` | A plain I/O error, a missing or empty output file, or a JPEG conversion failure |
| `UnsafeNavigationTarget` | A blocked scheme, a private host, or a forbidden reference in HTML |
| `OutputPathEscape` | The output path escapes the configured confinement directory |
| `DisallowedOutputPath` | An empty path, a `..` path under strict mode, or a missing confinement base |
| `DisallowedChromeArgument` | A forbidden extra argument, a bad window size or scale factor, or a bad option value |

```rust
use rupirate::browsershot::{Browsershot, BrowsershotError};

match Browsershot::url("https://example.com/monthly-report").screenshot("monthly-report.png") {
    Ok(path) => println!("wrote {}", path.display()),
    Err(BrowsershotError::BinaryNotFound(binary)) => {
        eprintln!("install Chrome or set BROWSERSHOT_CHROME_BINARY (looked for {binary})")
    }
    Err(BrowsershotError::TimedOut { timeout_ms }) => {
        eprintln!("chrome did not finish within {timeout_ms}ms")
    }
    Err(err) => eprintln!("capture failed: {err}"),
}
```

`body_html()` returns the rendered DOM as a string and fails the same way. It uses the same navigation flags as a screenshot, so the timeout, user agent, proxy, and extra arguments you set apply there too.

You can also dump the rendered DOM without saving a file:

```rust
use rupirate::browsershot::Browsershot;

let dom = Browsershot::url("https://example.com/monthly-report")
    .body_html()?;
```

## Configuration

| Variable | Default | Description |
| --- | --- | --- |
| `BROWSERSHOT_CHROME_BINARY` | `google-chrome` | Chrome binary to run when `chrome_binary()` is not set |

The variable is read when a `Browsershot` is built, so set it before constructing one. There are no other environment variables. Every other option is a builder method.

## Limitations

- Live rendering needs a real headless Chrome binary. The crate was verified against a stub Chrome only, because no runnable Chrome exists on this machine: the platform build at `/opt/meta-chromium/chrome` refuses to start headless from a plain shell (`Hatch WebGL domain policy is required for browser startup`), and no `google-chrome` or `chromium` binary is installed. This was re-checked on 2026-12-15: downloading Google Chrome is denied by the machine's egress policy (`downloading Chromium into the runtime cell is blocked`), Ubuntu's `chromium-browser` package is a snap wrapper, and the sanctioned sandboxed Chromium at `/opt/hatch/bin/hatch-chromium-sandbox` does not serve CLI capture: `--screenshot` exits 0 but writes no file, and with the `--` separator this crate appends before the URL it fails with `Multiple targets are not supported in headless mode`. The live proof is ready to run anywhere Chrome exists: `tests/live_chrome.rs` (screenshot PNG, PDF, and DOM dump) runs when `BROWSERSHOT_TEST_CHROME_BINARY` names a real binary, and skips otherwise.
- These upstream features need the DevTools protocol, which this crate does not speak, so they are not supported: full-page capture, element clips (`clip`, `select`), waiting for a selector or a JavaScript function, waiting for network idle, clicking, typing, selecting options, cookies, extra HTTP headers, media and device emulation, dismissing dialogs, and script or style injection.
- PDF paper size, margins, orientation, scale, page ranges, and custom header and footer HTML are not available through the Chrome CLI, so this crate does not offer them. Page size follows the print CSS of the page.
- Chrome writes PNG screenshots only. JPEG output is a conversion of that PNG, done after Chrome exits.
- Blocking works by hostname only. Blocking a single URL path needs request interception, which the Chrome CLI cannot do.
- The hostname check cannot see through DNS. A hostname that resolves to a private IP is not blocked.
- HTML passed to `html()` travels inside a `data:` URL, so very large HTML can exceed Chrome's URL length limit.
- The confinement check and the Chrome write are not atomic: a path that is safe when checked could be redirected by a concurrent filesystem change before Chrome writes it.

### Behaviors to verify

These behaviors were checked at the argument level only, because no runnable Chrome exists on this machine (re-checked 2026-12-15; see the limitation above for the exact blockers). Verify them against a real Chrome before relying on them in production:

- `--virtual-time-budget` waits the way `delay_ms()` promises on a JavaScript-heavy page.
- `--host-resolver-rules` with `~NOTFOUND` blocks the domain and its subdomains without breaking the rest of the page.
- `--disable-javascript` and `--blink-settings=imagesEnabled=false` change rendering the way the docs describe.
- `--timeout` behaves the same under the new headless mode in current Chrome versions.
- The exact URL length limit Chrome applies to the `data:` URL built by `html()`.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-browsershot/LICENSE) in the crate.
