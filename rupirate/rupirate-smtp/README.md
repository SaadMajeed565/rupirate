# rupirate-smtp

[![crates.io](https://img.shields.io/crates/v/rupirate-smtp.svg)](https://crates.io/crates/rupirate-smtp)
[![downloads](https://img.shields.io/crates/d/rupirate-smtp.svg)](https://crates.io/crates/rupirate-smtp)
[![license](https://img.shields.io/crates/l/rupirate-smtp.svg)](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/LICENSE)
[![docs.rs](https://docs.rs/rupirate-smtp/badge.svg)](https://docs.rs/rupirate-smtp)

SMTP adds an SMTP mail transport to your Laravel Rust application. The framework sends mail through Resend, Amazon SES, the log, or a transport of your own; this package is that transport for SMTP, registered through the framework's mail driver extension point. Set `MAIL_MAILER=smtp` and the `MAIL_*` variables, and every `mail::to(..).send(..)` goes through your SMTP server: a provider's submission service, your own Postfix, or a local Mailpit while you develop. Nothing SMTP-specific appears in your sending code.

## Features

- STARTTLS and implicit TLS (SMTPS), verified against the Mozilla root store, with a custom CA option for internal servers.
- TLS is required, never a preference: a server that does not offer `STARTTLS` fails instead of downgrading, and credentials are refused over plaintext to a non-loopback host unless you explicitly allow it.
- AUTH PLAIN, LOGIN, CRAM-MD5, and XOAUTH2, chosen automatically or pinned per mailer.
- Connection reuse with `RSET` validation and safe reconnect; a retry can never deliver a message twice.
- Blind copies go in the envelope, never in the MIME headers; one rejected recipient aborts the whole message instead of silently delivering to a subset.
- Errors carry the SMTP reply code, the stage that failed, and whether a retry is safe, and never contain the password, even if the server echoes it.
- A recording `SmtpFake` transport for tests, and raw-MIME sending outside the framework mail flow.

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.6.0", features = ["smtp"] }
```

```bash
cargo add rupirate --features smtp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-smtp = "0.2.0"
```

Examples use the facade paths (`rupirate::smtp::`). If you installed the crate directly, use `rupirate_smtp::` instead.

Register the provider:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::smtp::SmtpServiceProvider);
});
```

The provider discovers the `MAIL_*` environment section, adds a mailer named `smtp`, and registers the driver. No migration is needed, and there is no config file to write.

## Quick Start

Set the mailer and server in `.env`:

```text
MAIL_MAILER=smtp
MAIL_HOST=smtp.example.com
MAIL_PORT=587
MAIL_USERNAME=postmaster@example.com
MAIL_PASSWORD=secret
MAIL_ENCRYPTION=tls
MAIL_FROM_ADDRESS=orders@example.com
```

Then send mail the usual way:

```rust
use laravel::mail::{self, Message};

pub async fn send_order() -> laravel::Result<()> {
    mail::to("customer@example.com")
        .bcc("blind@example.com")
        .send(Message::new().subject("Your order shipped").text("Hi!"))
        .await?;
    Ok(())
}
```

`MAIL_ENCRYPTION=tls` means STARTTLS, `ssl` means implicit TLS on connect, and `none` means plaintext. When the default mailer sends through SMTP, the provider validates these settings at boot, so an unknown encryption value or a username without a password fails startup instead of the first email.

For a local development server such as Mailpit, use `MAIL_HOST=127.0.0.1`, `MAIL_PORT=1025`, and `MAIL_ENCRYPTION=none`, with no username or password.

## Configuration

| Env var | Default | Description |
|---|---|---|
| `MAIL_MAILER` | `log` | Framework variable. Set to `smtp` to make SMTP the default mailer. |
| `MAIL_HOST` | `127.0.0.1` | SMTP server hostname or IP address. |
| `MAIL_PORT` | `0` | Server port. `0` means 587 for `tls`, 465 for `ssl`, 25 for `none`. |
| `MAIL_USERNAME` | empty | AUTH username. Empty means no authentication. |
| `MAIL_PASSWORD` | empty | AUTH password, or the OAuth access token for XOAUTH2. |
| `MAIL_ENCRYPTION` | `tls` | `tls` (STARTTLS), `ssl` (implicit TLS), or `none`. |
| `MAIL_AUTH` | `auto` | `auto`, `plain`, `login`, `cram-md5`, or `xoauth2`. |
| `MAIL_EHLO_DOMAIN` | empty | Domain sent in `EHLO`. Empty sends `localhost`; set your public hostname in production. |
| `MAIL_SMTP_TIMEOUT` | `30` | Connect and per-reply timeout, in seconds. |
| `MAIL_SMTP_REUSE` | `true` | Keep and reuse one connection across sends. |
| `MAIL_SMTP_VERIFY_TLS` | `true` | Verify the server certificate. Off only for local self-signed servers. |
| `MAIL_SMTP_ALLOW_INSECURE_AUTH` | `false` | Allow credentials over plaintext to a non-loopback host. |
| `MAIL_SMTP_MAX_MESSAGE_BYTES` | `33554432` | Largest message, MIME included, in bytes. |

`MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME` are framework variables for the default sender.

## Documentation

See [DOCUMENTATION.md](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/DOCUMENTATION.md) for the full guide: second mailers with their own settings, TLS and AUTH details, error handling and retries, and testing.

## Limitations

- One pooled connection per mailer; concurrent sends open extra connections rather than queueing on a pool.
- No client-certificate (mTLS) authentication and no DSN delivery-status requests.
- Addresses must be ASCII; internationalized domains are sent in punycode by the framework, and SMTPUTF8 is not requested.
- A message is delivered to every recipient or none: one rejected recipient aborts the send, so split bulk mail yourself.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/LICENSE).
