# rupirate-mailcoach-sdk — completion report (Phase A batch E, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only). Facade constraint updated 0.2 -> 0.3.

## API before/after
- Before: one `Mailcoach` god-class with ~45 flat methods (upstream shape), no grouping.
- After: same flat methods plus concept accessors `lists_api()`, `subscribers_api()`, `campaigns_api()`, `templates_api()`, `automation_mails_api()`, `automations_api()`, `transactional_api()` returning small borrowed resource types. `CreateCampaign` gained its missing setters; both request types gained `validate()`.
- Breaking: `ConfigError::InvalidEndpoint` no longer carries the rejected URL.

## Defects fixed
- `InvalidEndpoint(String)` echoed the rejected URL, usually containing the embedded credentials that caused rejection. Variant is now unit; identifier/unsafe-URL errors no longer echo values in `Display`.
- Identifier check allowed `%2e%2e`/`%2f` encoded traversal and bare `..`; now rejected, 255-byte cap.
- Pagination/custom links with embedded credentials passed the origin check; now refused.
- `send_test_campaign` joined emails with commas without validation: one address containing a comma smuggled extra recipients. Email/tag/subscriber list arguments now validated and capped.
- API error body/message/errors unbounded with control characters; capped and cleaned. Responses over 16 MiB rejected. `ListOptions` clamps page/per_page, drops empty sort/filters. Timeouts clamp to 600s. Config `Debug` redacts token.

## Features
- Added above. Blocked: webhooks/segments/suppressions/imports still have no typed methods (custom endpoints cover them); typing them needs live API shapes to verify against.

## Tests
37 passed (1 unit, 33 package, 3 doc + 2 ignored). Facade feature `mailcoach_sdk` compiles (check).

## Caveats / live proof needed
- Never run against a real Mailcoach install. User must provide: Mailcoach URL + API token for a test workspace, then exercise one list/subscriber/campaign/template round-trip and confirm response wrapping (`data` vs bare), action-call bodies, and comma-joined test-send acceptance (the documented behaviors-to-verify list).
- Audit was my own; not run in a real app.
