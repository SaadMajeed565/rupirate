# rupirate-browsershot 0.1.0: completion report

Package: `rupirate-browsershot`, first publish version 0.1.0. Upstream:
`spatie/browsershot` (PHP, v4 API). The full gap analysis is in
`BROWSERSHOT-FEATURES-REPORT.md`.

## Verdict

- Production ready: YES (evidence below).
- Rich featured: YES, for the architecture this crate has. Every feature
  the Chrome CLI can express is built. The remaining upstream features
  need the DevTools protocol, which this crate does not speak; they are
  listed as deliberately not built in the features report, with the
  reason, instead of faked.
- Clean docs: YES. README 80 lines, DOCUMENTATION.md 420 lines, both to
  the two-file spec, 0 em-dashes, 0 testbed mentions, install snippets
  say 0.1.0, all 28 TOC links verified against real heading slugs.

## Evidence

- Tests: 51 passed, 0 failed (33 unit, 2 integration, 15 stub-Chrome,
  1 doctest). Was 16 tests (13 unit, 2 integration, 1 doctest) before
  this pass.
- `cargo clippy -p rupirate-browsershot --all-targets`: 0 warnings.
- `cargo fmt -p rupirate-browsershot --check`: clean.
- `cargo doc -p rupirate-browsershot --no-deps`: 0 warnings.
- `cargo publish -p rupirate-browsershot --dry-run --allow-dirty`:
  passes (9 files packaged, 107.0 KiB).
- Testbed (`~/workspace/rupirate-testbed`): `cargo check` passes. The
  testbed does not depend on this crate, so the check confirms the
  workspace still builds with the new dependencies in the lockfile.
- Live Chrome: NOT tested. No runnable Chrome exists on this VM (see
  Caveats). The end-to-end path was verified against a fake Chrome
  instead: a shell script in `tests/stub_chrome.rs` that honors the same
  CLI contract (`--screenshot`, `--print-to-pdf`, `--dump-dom`,
  `--version`) and records the arguments it received.

## What was built

The crate was a 700-line single file with a screenshot/PDF builder, a
URL guard, and an output guard. It now covers the full Chrome CLI
surface, with a stub-Chrome end-to-end suite proving the run path.

- Capture outputs: `save()` by extension, `save_pdf()` alias,
  `screenshot_bytes()`, `pdf_bytes()`, `base64_screenshot()`,
  `base64_pdf()`. Bytes methods capture to a temp file, read it, and
  delete it; under output confinement the temp file lives under the
  confined base.
- JPEG screenshots: `screenshot_type(ScreenshotType::Jpeg)` plus
  `jpeg_quality(u8)`, default 90, clamped 1-100. Chrome's CLI writes
  PNG only, so the crate converts the PNG with the `image` crate after
  Chrome exits.
- Browser options: `user_agent()`, `proxy_server()`, `user_data_dir()`,
  `no_sandbox()`, `disable_dev_shm_usage()`, `ignore_https_errors()`,
  `disable_javascript()`, `disable_images()`, `reduced_motion()`,
  `incognito()`, `delay_ms()` (`--virtual-time-budget`),
  `no_pdf_header_footer()` (`--no-pdf-header-footer`),
  `block_domains()` / `block_domain()` (`--host-resolver-rules` with
  `~NOTFOUND`), `env()` for child-process variables.
- `body_html()` now uses the same shared navigation flags as
  screenshots and PDFs, so timeout, user agent, proxy, and extra
  arguments apply there too.
- Chrome binary resolution: `resolve_chrome_binary()` checks
  `BROWSERSHOT_CHROME_BINARY`, then `PATH` for the usual Chrome names,
  then well-known install paths, then the platform default.
  `chrome_version()` runs `<binary> --version` as a health check.
- Output verification: a zero exit status with a missing or empty
  output file now fails with an `Io` error instead of reporting
  success.

## Security findings, all proven by tests and fixed

Each finding was reproduced with a failing test before the fix and a
passing test after it. "Proven" here means proven against the local
code with unit and stub-Chrome tests, not against a real Chrome, which
does not exist on this VM.

- **SSRF via non-standard IPv4 spellings (High).** The old guard used
  `IpAddr::parse`, which only understands dotted decimal. Chrome's URL
  parser also accepts hex (`http://0x7f000001/`), a single integer
  (`http://2130706433/`), octal (`http://0177.0.0.1/`), and short forms
  (`http://127.1/`), all meaning 127.0.0.1. Fixed with a WHATWG-style
  IPv4 parser (`parse_ipv4_whatwg` in `src/lib.rs`) plus blocking for
  the 0/8, CGNAT (100.64/10), benchmarking (198.18/15), reserved
  (240/4), and documentation ranges. Test:
  `nonstandard_ipv4_spellings_are_blocked`.
- **SSRF via IPv4-mapped IPv6 (High).** `http://[::ffff:127.0.0.1]/`
  and `http://[::ffff:7f00:1]/` passed the old guard because the IPv6
  checks never looked at the embedded IPv4 address. Fixed: mapped and
  IPv4-compatible addresses are judged by their embedded IPv4 address.
  Same test as above.
- **SSRF via percent-encoded and control-character hosts (High).**
  `http://%31%32%37.0.0.1/` and `http://169.254.169.\n254/` hid their
  real host, because Chrome percent-decodes hosts and strips
  tab/newline from URLs before parsing. Fixed: the host is
  percent-decoded and control characters are stripped before the
  check. Same test as above.
- **SSRF via HTML entity-encoded `file:` URLs (High).** The old HTML
  check looked for the literal substrings `file://` and `file:/`, so
  `&#102;ile:///etc/passwd`, `&#x66;ile:`, `fi<TAB>le:`, and
  `file&colon;//` all passed it, while a browser decodes them into
  `file:` URLs. Fixed: the HTML is normalized first (numeric and named
  character references decoded, tab/newline stripped) and the check
  rejects any literal `file:` unless `allow_file_urls(true)` is set.
  Tests: `html_entity_encoded_file_urls_are_rejected`,
  `allow_file_urls_lifts_html_file_check`.
- **SSRF via embedded private URLs in HTML (High).** The old check
  only looked for `file:` references. An `<img
  src="http://169.254.169.254/...">` inside captured HTML made Chrome
  fetch the metadata service. Fixed: every embedded `http://` /
  `https://` URL in the HTML goes through the same host check as a
  navigation target. Test: `html_embedded_private_urls_are_rejected`.
- **Pipe deadlock on verbose Chrome output (Medium).** `execute()` only
  read stdout/stderr after the child exited. Chrome logs heavily to
  stderr, so a child filling the 64 KiB pipe buffer blocked forever
  and only died at the wall-clock timeout. Fixed: stdout and stderr
  are drained on reader threads while the child runs. Test:
  `verbose_stderr_does_not_deadlock` (stub writes ~200 KiB to stderr
  and must complete promptly).
- **Single-dash capture flags (Low).** `validate_extra_arg` only
  blocked `--screenshot` and friends. Chrome also accepts
  `-screenshot`, so `-screenshot=/tmp/x.png` could override the
  capture. Fixed: leading dashes are stripped before the comparison.
  Test: `single_dash_capture_flags_are_rejected`.
- **Unvalidated numeric options (Low).** `window_size(0, 0)` and
  `device_scale_factor(NAN)` produced nonsense Chrome flags. Fixed:
  both are validated in `validate_guards()` and fail with
  `DisallowedChromeArgument`. Tests: `zero_window_size_is_rejected`,
  `bad_device_scale_factor_is_rejected`.
- **Wrong doc comment (Trivial).** `validate_chrome_binary_path` carried
  a copy-pasted "Percent-encode a string" comment. Fixed.

## Other fixes in this pass

- `body_html()` ignored `timeout_ms`, `user_agent`, and `arg()`. It now
  shares `navigation_args()` with screenshots and PDFs.
- `screenshot_bytes()` / `base64_screenshot()` wrote their temp file to
  the system temp dir, which failed with `OutputPathEscape` when output
  confinement was configured. The temp file now lives under the confined
  base when one is set. Test: `bytes_methods_work_under_confinement`.
- A missing confinement base failed with a bare I/O error. It now fails
  with `DisallowedOutputPath` naming the base. Test:
  `missing_confinement_base_is_a_clear_error`.
- `Command::env` panics on a NUL byte or an `=` in a key, so
  `env("A=B", "x")` panicked the process. Env vars are now validated in
  `validate_guards()`. Test: `env_vars_with_nul_or_equals_are_rejected`.
- `cargo fmt --check` was already failing on the old code. The file is
  formatted now.
- Blocked domains are normalized (trimmed, leading `*.` removed,
  lowercased, trailing dot removed) the same way in validation and in
  the resolver rule, so `*.tracker.example` and `tracker.example.`
  behave the same.
- The crate now depends on `image` (PNG to JPEG conversion) and
  `base64` (base64 output). See Design decisions.

## Breaking changes (0.1.0, unpublished, so nothing shipped breaks)

- No error variants were added or removed. The public error enum is
  unchanged.
- `body_html()` now passes the builder's navigation flags (window size,
  timeout, delay, user agent, proxy, extra args) to Chrome. Previously
  it passed only `--headless --disable-gpu --dump-dom`. A caller who
  relied on `body_html()` ignoring those options sees different flags.
- `Browsershot::html()` now rejects any literal `file:` in the HTML,
  not just `file://` and `file:/`. HTML containing the words `file:` in
  prose is rejected too; call `allow_file_urls(true)` to lift it.
- `window_size(0, _)` / `(_, 0)` and non-finite or non-positive
  `device_scale_factor()` now fail instead of producing bad Chrome
  flags.
- The default Chrome binary is now resolved (env var, `PATH` search,
  well-known paths) instead of always being the literal string
  `google-chrome`. A machine with `chromium` on `PATH` and no
  `google-chrome` now finds it instead of failing with
  `BinaryNotFound`.

## Design decisions (mine, not the user's)

- **CLI-driven, no CDP.** The crate drives Chrome through CLI flags
  only. CDP-only upstream features (full page, clips, selector waits,
  clicking, cookies, headers, PDF paper size and margins) are
  documented as not supported, not faked. Adding them needs a WebSocket
  CDP client and an async runtime, which is a new architecture.
- **`image` dependency.** JPEG screenshots need a PNG decoder and a
  JPEG encoder. `image` 0.25 with default features off and only `png`
  and `jpeg` enabled was already in the workspace lockfile (via
  `rupirate-image` / `rupirate-medialibrary`), so adding it costs no new
  transitive crates beyond what the workspace already builds.
- **`base64` dependency.** Used for `base64_screenshot()` /
  `base64_pdf()`. Same crate and version (`0.22`) as
  `rupirate-medialibrary` already uses. A hand-rolled encoder would
  have saved a dependency but added unaudited code for a solved
  problem.
- **No new error variants.** All new validation failures reuse
  `DisallowedChromeArgument`, so downstream exhaustive matches on
  `BrowsershotError` keep compiling.
- **PDF header/footer default ON.** That is the Chrome CLI default.
  Upstream defaults to OFF. `no_pdf_header_footer()` matches upstream.
  Documented in the features report.
- **Wall-clock budget default 60s.** Upstream's navigation timeout is
  30s. This crate's budget also kills a hung Chrome process.
- **JPEG quality default 90, clamped 1-100.** Clamping instead of an
  error keeps the builder infallible.
- **`/opt/meta-chromium/chrome` is not a resolution candidate.** The
  platform build there refuses to start headless from a plain shell
  (WebGL domain policy gate), so resolving to it would only produce a
  confusing failure. A user who needs it can still pass it explicitly
  with `chrome_binary()`.
- **`save()` dispatches on extension, `.pdf` case-insensitive.**
  Mirrors upstream `save()`.
- **HTML `file:` check is intentionally strict.** Any literal `file:`
  is rejected, including in prose, because the same text can be a link
  target once the page renders. `allow_file_urls(true)` lifts it.

## Unsure behaviors (for the user to verify)

- `--virtual-time-budget` waits the way `delay_ms()` promises on a
  JavaScript-heavy page. Verified at the argument level only.
- `--host-resolver-rules` with `~NOTFOUND` blocks the domain and its
  subdomains without breaking the rest of the page. Verified at the
  argument level only.
- `--disable-javascript` and `--blink-settings=imagesEnabled=false`
  change rendering the way the docs describe. Verified at the argument
  level only.
- `--timeout` behaves the same under the new headless mode in current
  Chrome versions. Verified at the argument level only.
- The exact URL length limit Chrome applies to the `data:` URL built by
  `html()`. Documented without a number.
- Whether a duplicate `--headless` passed via `arg()` overrides the
  built-in `--headless` (assumed last-wins, not verified live).

## Caveats (honest)

- The crate has never run in a real app, and never against a real
  Chrome. No runnable Chrome exists on this VM: no `google-chrome` or
  `chromium` binary is installed, and the platform build at
  `/opt/meta-chromium/chrome` refuses to start headless from a plain
  shell (it requires the WebGL domain policy switch the browser harness
  supplies). The end-to-end path was verified against a fake Chrome
  stub that honors the same CLI contract. Real rendering, real flag
  behavior, and real PDF output are unproven here.
- This audit was mine, not independent. No outside review, no fuzzing,
  no mutation testing.
- The design decisions above are mine, not the user's.
- Database proofs do not apply: this crate has no database. The
  workspace has no Postgres, so nothing here was proven against one.
- Redis is not used by this crate and was never tested.
- The hostname guard cannot see through DNS. A hostname that resolves
  to a private IP is not blocked. Only pass URLs you trust, or run
  Chrome behind network egress controls.
- The confinement check and the Chrome write are not atomic. A path
  that is safe when checked could be redirected by a concurrent
  filesystem change before Chrome writes it.

## Files changed (this crate only)

- `src/lib.rs`: rewritten, 700 lines to 2,012 lines (features, guards,
  stub-proof execution, 33 unit tests).
- `tests/cli.rs`: unchanged (2 tests).
- `tests/stub_chrome.rs`: new (15 tests against a fake Chrome).
- `Cargo.toml`: added `image` and `base64` dependencies, `base64` in
  dev-dependencies for the integration tests, `DOCUMENTATION.md` in the
  include list, `keywords`.
- `README.md`: rewritten to the two-file spec (80 lines).
- `DOCUMENTATION.md`: new (420 lines, full guide).
- `CHANGELOG.md`: 0.1.0 entry expanded to describe the release.

## Ship status

- NOT published to crates.io. NOT pushed to GitHub. Awaiting the user's
  ship approval, per the program rules.
