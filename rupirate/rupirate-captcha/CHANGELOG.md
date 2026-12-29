# Changelog

## 0.4.0 — 2026-12-27

- Moved to Laravel Rust 0.7 (skipping the 0.6 pin; includes 0.6 behavioral changes). Breaking for applications still on Laravel Rust 0.5: upgrade the framework first. Check default table-name inflection (0.6), login throttling (0.6), and `ASSET_URL` asset serving (0.7) where they apply.

## 0.3.0 — 2026-12-23

- Security hardening from the ecosystem-wide wild-attacker audit (two waves, plus a reattack of the upgraded tree): stricter input validation and resource bounds, fail-closed error paths, and regression tests for the holes found in this package. Inputs that were previously accepted and could crash, hang, leak, or bypass a check are now refused, so treat this as a breaking release even where the API shape is unchanged.
- Moved to Laravel Rust 0.5.
- Documentation corrected: the honeypot is reachable through the facade `captcha_honeypot` forwarding feature; it never needed a direct-crate install except for honeypot-only or single-driver shapes.

## 0.2.1 — 2026-12-19

Documentation refresh: README and guide rewritten in the rupirate house style with complete, verified examples; package description corrected where it overclaimed. No behaviour change.

## 0.2.0

- The honeypot strategy joins the package: the former `rupirate-honeypot` crate is now the opt-in `honeypot` feature (`rupirate_captcha::honeypot`), so form bot protection is one package with two strategies — external provider drivers and the self-hosted trap field + signed timestamp — that compose on the same form. `CaptchaServiceProvider` registers the honeypot alongside the provider service when the feature is on. Default features and the provider API are unchanged, and provider-only installs gain no dependencies; honeypot-only installs use `default-features = false, features = ["honeypot"]`.
- Migrating from `rupirate-honeypot` 0.3.0: replace the dependency, change `rupirate_honeypot::X` paths to `rupirate_captcha::honeypot::X`, register `CaptchaServiceProvider` instead of `HoneypotServiceProvider`, and rename `Fields` to `HoneypotFields` and `RejectSpam` to `RejectSpamResponder` (the duplicate aliases are removed). `HONEYPOT_*` environment variables, field names, defaults, responders, the spam event, the validation rule, the MiniJinja helper, and the signed-token format are unchanged.

## 0.1.0

- Initial release: reCAPTCHA (v2 and v3), Cloudflare Turnstile, and hCaptcha as feature-gated drivers of one package, behind one verification API. Fail-closed verification with hostname, action, and score policy checks, a `CaptchaRule` validation rule, a `verify_captcha` middleware, fixed provider endpoints with no redirect following, response size caps, secret redaction in errors and `Debug`, Turnstile idempotency keys, hCaptcha site-key binding, and a `CaptchaFake` recording transport for tests.
