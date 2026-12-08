# rupirate-browsershot: upstream feature gap report

Upstream is `spatie/browsershot` (PHP, v4 API) as documented at
<https://spatie.be/docs/browsershot/v4/usage/creating-images> and
<https://spatie.be/docs/browsershot/v4/usage/creating-pdfs> (read
2026-12-08), with the v5 interaction methods (`click`, `selectOption`,
`type`) noted from the same docs. This report lists every upstream
feature, whether this crate has it, and what was built or deliberately
left out.

This crate drives Chrome directly through the Chrome CLI. It has no
Node, no Puppeteer, and no DevTools connection. Everything the CLI can
do is built. Everything that needs the DevTools protocol is listed
below as not built, with the reason, instead of faked.

## Already present before this pass

| Upstream feature | Status in rupirate-browsershot 0.1.0 |
| --- | --- |
| `url()` / `html()` capture targets | Present. `Browsershot::url()`, `Browsershot::html()`. |
| `windowSize()` | Present. `window_size()`, default 1280x800. |
| `deviceScaleFactor()` | Present. `device_scale_factor()`. |
| `hideScrollbars()` | Present. `hide_scrollbars()`. |
| `timeout()` | Present. `timeout_ms()` sets Chrome's `--timeout` and the process wall-clock budget. |
| `save()` screenshot, `savePdf()` | Present as `screenshot()` and `pdf()`. |
| `bodyHtml()` | Present. `body_html()`. |
| `addChromiumArguments()` | Present as `arg()`. |
| `setChromePath()` | Present as `chrome_binary()`. |
| SSRF and path guards | Crate-specific, no upstream equivalent. Private-host blocking, `..` rejection, output confinement. Kept and hardened in this pass. |

## Built in this pass

| Upstream feature | Status in rupirate-browsershot 0.1.0 |
| --- | --- |
| `setScreenshotType('jpeg', quality)` | Built. `screenshot_type(ScreenshotType::Jpeg)` plus `jpeg_quality(u8)`, default 90, clamped 1-100. Chrome's CLI writes PNG only, so the crate converts the PNG to JPEG with the `image` crate after Chrome exits. |
| `base64Screenshot()` | Built. `base64_screenshot()`. |
| `base64Pdf()` | Built. `base64_pdf()`. |
| `screenshot()` / `pdf()` returning bytes | Built. `screenshot_bytes()`, `pdf_bytes()`. Upstream returns bytes from `screenshot()` / `pdf()`; this crate keeps those names for the file form and adds the `_bytes` methods. |
| `save()` extension dispatch | Built. `save()` writes a PDF for a `.pdf` extension (case-insensitive) and a screenshot otherwise. |
| `savePdf()` alias | Built. `save_pdf()` aliases `pdf()`. |
| `userAgent()` | Built. `user_agent()` maps to `--user-agent`. |
| `setProxy()` | Built. `proxy_server()` maps to `--proxy-server`. |
| `userDataDir()` / `setUserDataDir()` | Built. `user_data_dir()` maps to `--user-data-dir`. |
| `noSandbox()` | Built. `no_sandbox()` maps to `--no-sandbox`. |
| `ignoreHttpsErrors()` | Built. `ignore_https_errors()` maps to `--ignore-certificate-errors`. |
| `disableJavascript()` | Built. `disable_javascript()` maps to `--disable-javascript`. |
| `disableImages()` | Built. `disable_images()` maps to `--blink-settings=imagesEnabled=false`. |
| `reducedMotion()` | Built. `reduced_motion()` maps to `--force-prefers-reduced-motion`. |
| `setDelay()` | Built. `delay_ms()` maps to `--virtual-time-budget`, the CLI way to let JavaScript and lazy resources finish before capture. |
| `blockDomains()` | Built. `block_domains()` / `block_domain()` map each domain (and its subdomains) to `~NOTFOUND` with `--host-resolver-rules`. |
| `showBrowserHeaderAndFooter()` (off switch) | Built as `no_pdf_header_footer()`, which maps to `--no-pdf-header-footer`. The CLI only has the off switch; there is no way to supply custom header or footer HTML. |
| `setEnvironmentOptions()` | Built. `env(key, value)` sets variables on the Chrome child process. |
| Chrome binary discovery | Built. `resolve_chrome_binary()` checks `BROWSERSHOT_CHROME_BINARY`, then `PATH` for the usual Chrome names, then well-known install paths, then the platform default. `chrome_version()` runs `<binary> --version` as a health check. |
| Container flags with no upstream method | Built. `disable_dev_shm_usage()` maps to `--disable-dev-shm-usage`; `incognito()` maps to `--incognito`. |

## Deliberately not built

Every item below needs the DevTools protocol (Puppeteer in upstream), which this crate does not speak. Adding any of them means adding a WebSocket CDP client and an async runtime, which is a different architecture, not a missing setter. None of them can be tested live on this machine either: no runnable Chrome exists here (see the completion report).

| Upstream feature | Reason |
| --- | --- |
| `fullPage()` | Needs `Page.captureScreenshot` with `captureBeyondViewport` over CDP. The CLI screenshots the viewport only. |
| `clip()` / `select()` (element screenshot) | Needs CDP clip regions / element bounding boxes. The CLI has no clip flag. |
| `waitUntilNetworkIdle()` | Needs CDP network events. `delay_ms()` (virtual time budget) is the CLI approximation for waiting. |
| `waitForFunction()` / `waitForSelector()` | Needs CDP `Runtime.evaluate` polling. Not expressible as a CLI flag. |
| `click()` / `selectOption()` / `type()` (v5) | Needs CDP input dispatch. No CLI equivalent. |
| `dismissDialogs()` | Needs CDP `Page.javascriptDialogOpening` handling. |
| `setCookies()` | Needs CDP `Network.setCookie` / `Storage` domain. |
| `setExtraHttpHeaders()` | Needs CDP `Network.setExtraHTTPHeaders`. |
| `emulateMedia()` / `emulateMediaFeatures()` | Needs CDP `Emulation.setEmulatedMedia`. |
| `device()` / `mobile()` / `touch()` | Needs CDP device emulation. Partly approximated by combining `user_agent()`, `window_size()`, and `device_scale_factor()`, which the docs show. |
| `hideBackground()` / `showBackground()` / `transparentBackground()` | Needs CDP `Page.captureScreenshot` with `omitBackground` / print-to-PDF background flags. |
| `addScriptTag()` / `addStyleTag()` | Needs CDP `Page.addScriptToEvaluateOnNewDocument` / style injection. |
| `blockUrls()` (URL-level blocking) | Needs CDP request interception. `block_domains()` is the host-level approximation that the CLI supports. |
| PDF `paperSize()` / `format()` | No CLI flag sets the paper size. Chrome's `--print-to-pdf` uses its default (Letter) and the page's print CSS. |
| PDF `margins()` | No CLI flag sets margins. |
| PDF `landscape()` | No CLI flag sets orientation. |
| PDF `scale()` | No CLI flag sets the print scale. |
| PDF `pageRanges()` | No CLI flag sets page ranges. |
| PDF `preferCssPageSize()` | No CLI flag. |
| PDF `headerHtml()` / `footerHtml()` / `hideHeader()` / `hideFooter()` | No CLI flag supplies header or footer templates. Only the on/off switch exists (`--no-pdf-header-footer`). |
| Image manipulation (`greyscale()` and friends via spatie/image) | Upstream treats this as an optional dependency. The sibling `rupirate-image` crate covers post-processing; this crate stays a capture library. |
| `setNodeBinary()` / `setNpmBinary()` / `setIncludePath()` / `setBinPath()` / `setTemporaryPath()` | Node and Puppeteer concepts. This crate has no Node dependency, so there is nothing to point at. |
| `setRemoteInstance()` | Needs a CDP WebSocket connection to a running Chrome. |
| `setOption()` arbitrary Puppeteer options | Puppeteer concepts. The CLI equivalent is `arg()`, which passes raw Chrome flags. |

## Deliberate defaults that differ from upstream

- PDF header and footer are ON by default in this crate, because that is the Chrome CLI default. Upstream defaults to OFF. Call `no_pdf_header_footer()` to match upstream.
- The wall-clock budget defaults to 60 seconds. Upstream's default navigation timeout is 30 seconds. This crate's budget also kills a hung Chrome process, which upstream's timeout does not do by itself.
- `delay_ms()` fast-forwards Chrome's virtual clock (`--virtual-time-budget`) instead of sleeping. On a JavaScript-heavy page the capture usually happens sooner than a real sleep of the same length, and virtual time does not advance while the page waits on real network I/O the same way wall-clock time does.
- `block_domains()` fails name resolution (`~NOTFOUND`) instead of intercepting requests. The page still loads; the blocked resources fail. A blocked domain that the page needs for layout can change the render.
- JPEG quality defaults to 90. Upstream passes the quality through to Puppeteer, which leaves it to Chrome when unset.
- `screenshot()` and `pdf()` return the resolved absolute path. Upstream `save()` returns nothing and `screenshot()` / `pdf()` return bytes; this crate splits those into the file methods and the `_bytes` / `base64_` methods.
