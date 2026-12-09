# Changelog

All notable changes to `rupirate-browsershot` will be documented in this file.

## [0.1.3] - 2026-12-08

- Docs only: code examples now use the facade paths (`rupirate::browsershot::`); direct-install import paths are noted after Installation.

## [0.1.2] - 2026-12-08

- Docs only: DOCUMENTATION.md now shows the facade install instructions first, matching the README.

## [0.1.1] - 2026-12-08

- Docs only: README now shows the facade install instructions.

## [0.1.0] - 2026-12-08

- Initial release.
- Headless-Chrome screenshots and PDFs via the Chrome CLI, with no Node or Puppeteer dependency.
- Fluent builder: viewport, device scale factor, scrollbars, delay, timeout, user agent, proxy, user data dir, sandbox, certificate errors, JavaScript and image toggles, reduced motion, incognito, domain blocking, and extra Chrome arguments.
- Screenshots as PNG or JPEG, PDFs, HTML capture, `save()` by extension, and bytes and base64 output.
- Chrome binary resolution from `BROWSERSHOT_CHROME_BINARY`, `PATH`, and well-known install paths, plus a `chrome_version()` health check.
- Safety guards: SSRF blocking for private hosts and non-standard IP spellings, HTML file-reference and embedded-URL checks, output confinement, and capture-flag protection.
- Full documentation in `DOCUMENTATION.md`.
