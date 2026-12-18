# rupirate-mailcoach-mailer — completion report (Phase A batch E, 2026-12-15)

Version 0.2.1 -> 0.3.0 (local only). Facade constraint updated 0.2 -> 0.3.

## API before/after
- Before: 680-line `transport.rs` held options, payload, transport; `build_payload` took nine positional arguments.
- After: `options.rs` (`MailcoachOptions` + `validate()` + caps), `payload.rs` (`PayloadParts` + `build_payload_from`; `build_payload` deprecated), `transport.rs` (transport only). All old paths re-exported.

## Defects fixed
- Config `Debug` could print the API token; now redacted.
- Server rejection text flowed unbounded with control characters into errors/logs (log forging, echoed values). Capped at 500 chars, controls stripped. Note the framework HTTP error remains the error source by design (queue permanence), and its Display includes a 120-char body summary.
- Empty template/mailer names, unbounded replacements, unbounded address lists, absurd timeouts, oversized/non-JSON success bodies, and implausible UUIDs are now bounded (`MAX_ADDRESSES` 1000, `MAX_TIMEOUT` 600s, replacements 256/1 MiB, response 1 MiB).
- Configured domain now returns the parsed (punycoded) host instead of the raw string.

## Features
- Added above. Blocked: framework `Attachment` has no size API, so the 25 MiB cap is enforced after the framework reads each attachment into memory; a pre-read cap needs a framework change.

## Tests
29 passed (12 unit, 16 package, 1 doc + 3 ignored). Facade feature `mailcoach_mailer` compiles (check).

## Caveats / live proof needed
- Never run against live Mailcoach. User must provide: a Mailcoach domain (or self-hosted base URL), an API token, a verified sender, and a saved template name; then send one template mail and one body mail to a real inbox and confirm delivery, UUID, and `store:false` behavior.
- Plain-http self-hosted base URLs remain allowed (documented, with a warning): token and mail travel unencrypted on that hop.
- Audit was my own; not run in a real app.
