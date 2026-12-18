# rupirate-smtp

SMTP mail transport for Laravel Rust.

The framework sends mail through Resend, Amazon SES, or the log. This package adds the SMTP driver Laravel PHP ships in core, through the framework's own mail driver extension point, so `mail::to(..).send(..)` goes through your SMTP server. It is not affiliated with Laravel.

## Features

- STARTTLS and implicit TLS (SMTPS), verified against the Mozilla root store, with a custom CA option for internal servers.
- TLS is required, never a preference: a server that does not offer `STARTTLS` fails instead of downgrading, and credentials are refused over plaintext to a non-loopback host unless you explicitly allow it.
- AUTH PLAIN, LOGIN, CRAM-MD5, and XOAUTH2, chosen automatically or pinned per mailer.
- Connection reuse with `RSET` validation and safe reconnect; a retry can never deliver a message twice.
- Blind copies go in the envelope, never in the MIME headers; one rejected recipient aborts the whole message instead of silently delivering to a subset.
- Errors carry the SMTP reply code, the stage that failed, and whether a retry is safe, and never contain the password, even if the server echoes it.
- A recording `SmtpFake` transport for tests, and raw-MIME sending outside the framework mail flow.

## Installation

```toml
# Recommended - quick setup through the rupirate facade (one dependency, enable only what you need):
rupirate = { version = "0.4", features = ["smtp"] }
```

```bash
# Or with cargo:
cargo add rupirate --features smtp
```

Examples use the facade paths (`rupirate::smtp::`). If you installed the crate directly, use `rupirate_smtp::` instead.

```toml
# Or install the crate directly:
[dependencies]
rupirate-smtp = "0.1.0"
```

Or from a local checkout of <https://github.com/SaadMajeed565/rupirate>:

```toml
[dependencies]
rupirate-smtp = { path = "../rupirate-smtp" }
```

Register the provider:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::smtp::SmtpServiceProvider);
})
```

## Quick Start

Set the mailer and server in `.env`, using the same variable names as Laravel PHP:

```text
MAIL_MAILER=smtp
MAIL_HOST=smtp.example.com
MAIL_PORT=587
MAIL_USERNAME=postmaster@example.com
MAIL_PASSWORD=secret
MAIL_ENCRYPTION=tls
MAIL_FROM_ADDRESS=orders@example.com
```

Then send mail the usual way. Nothing SMTP-specific appears in your code:

```rust
use laravel::mail::{self, Message};

mail::to("customer@example.com")
    .bcc("blind@example.com")
    .send(Message::new().subject("Your order shipped").text("Hi!"))
    .await?;
```

For a local development server such as Mailpit, use `MAIL_HOST=127.0.0.1`, `MAIL_PORT=1025`, and `MAIL_ENCRYPTION=none`, with no username or password.

## Configuration

| Env | Default | Meaning |
|---|---|---|
| `MAIL_MAILER` | `log` | Set to `smtp` to make SMTP the default mailer |
| `MAIL_HOST` | `127.0.0.1` | SMTP server hostname or IP address |
| `MAIL_PORT` | `0` | Server port; `0` means 587 for `tls`, 465 for `ssl`, 25 for `none` |
| `MAIL_USERNAME` | _(empty)_ | AUTH username; empty means no authentication |
| `MAIL_PASSWORD` | _(empty)_ | AUTH password, or the OAuth access token for XOAUTH2 |
| `MAIL_ENCRYPTION` | `tls` | `tls` (STARTTLS), `ssl` (implicit TLS), or `none` |
| `MAIL_AUTH` | `auto` | `auto`, `plain`, `login`, `cram-md5`, or `xoauth2` |
| `MAIL_EHLO_DOMAIN` | _(empty)_ | Domain sent in `EHLO`; set your public hostname in production |
| `MAIL_SMTP_TIMEOUT` | `30` | Connect and per-reply timeout, in seconds |
| `MAIL_SMTP_REUSE` | `true` | Keep and reuse one connection across sends |
| `MAIL_SMTP_VERIFY_TLS` | `true` | Verify the server certificate; off only for local self-signed servers |
| `MAIL_SMTP_ALLOW_INSECURE_AUTH` | `false` | Allow credentials over plaintext to a non-loopback host |
| `MAIL_SMTP_MAX_MESSAGE_BYTES` | `33554432` | Largest message, MIME included, in bytes |

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/DOCUMENTATION.md) for the full guide: second mailers with their own settings, TLS and AUTH details, error handling and retries, and testing.

## Limitations

- One pooled connection per mailer; concurrent sends open extra connections rather than queueing on a pool.
- No client-certificate (mTLS) authentication and no DSN delivery-status requests.
- Addresses must be ASCII; internationalized domains are sent in punycode by the framework, and SMTPUTF8 is not requested.
- A message is delivered to every recipient or none: one rejected recipient aborts the send, so split bulk mail yourself.

## License

MIT
