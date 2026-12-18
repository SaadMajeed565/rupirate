# rupirate-smtp Documentation

- [Introduction](#introduction)
- [Installation](#installation)
- [Getting Started](#getting-started)
- [Sending Mail](#sending-mail)
- [Encryption](#encryption)
  - [STARTTLS and implicit TLS](#starttls-and-implicit-tls)
  - [Certificates](#certificates)
  - [Plaintext](#plaintext)
- [Authentication](#authentication)
- [A Second Mailer](#a-second-mailer)
- [Connection Reuse](#connection-reuse)
- [Errors and Retries](#errors-and-retries)
- [Raw MIME](#raw-mime)
- [Testing](#testing)
- [Configuration](#configuration)
- [Limitations](#limitations)
- [License](#license)

## Introduction

The framework sends mail through Resend, Amazon SES, or the log, and lets a package register another transport by name. This package registers the `smtp` driver, so your application sends through any SMTP server: a provider's submission service, your own Postfix, or a local Mailpit while you develop.

You configure one server in the environment and send mail the usual way. The running example in this guide is an orders application sending through `smtp.example.com` on port 587 with STARTTLS.

The package has one type per concept. `SmtpServiceProvider` wires it into the application, `SmtpConfig` is the environment section, `SmtpSettings` describes one server, `SmtpMailer` holds the registration helpers, `SmtpTransport` sends, `Envelope` is who a message is from and delivered to, and `SmtpError` reports failures.

## Installation

Install through the rupirate facade, the recommended way to use this package:

```toml
rupirate = { version = "0.4", features = ["smtp"] }
```

Or with cargo:

```bash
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

Register the provider in `src/app.rs`:

```rust
Application::configure().with_providers(|providers| {
    providers.add(rupirate::smtp::SmtpServiceProvider);
})
```

The provider discovers the `MAIL_*` environment section, adds a mailer named `smtp`, and registers the driver. Your own config runs after providers, so a mailer you define named `smtp` replaces the default one.

## Getting Started

Set the server in `.env`. The variable names match Laravel PHP, so an existing `.env` carries over:

```text
MAIL_MAILER=smtp
MAIL_HOST=smtp.example.com
MAIL_PORT=587
MAIL_USERNAME=postmaster@example.com
MAIL_PASSWORD=secret
MAIL_ENCRYPTION=tls
MAIL_FROM_ADDRESS=orders@example.com
MAIL_FROM_NAME=Acme Orders
```

`MAIL_ENCRYPTION=tls` means STARTTLS, `ssl` means implicit TLS on connect, and `none` means plaintext. When the default mailer sends through SMTP, the provider validates these settings at boot, so an unknown encryption value or a username without a password fails startup instead of the first email.

For local development with Mailpit or MailHog, point at the local server with no encryption and no credentials:

```text
MAIL_MAILER=smtp
MAIL_HOST=127.0.0.1
MAIL_PORT=1025
MAIL_ENCRYPTION=none
```

## Sending Mail

You send mail exactly as you would through any other mailer. The source is `src/transport.rs`, which implements the framework `Transport` trait:

```rust
use laravel::mail::{self, Message};

let sent = mail::to("customer@example.com")
    .cc("copy@example.com")
    .bcc("blind@example.com")
    .send(Message::new().subject("Your order shipped").text("Hi!"))
    .await?;
```

The framework renders the message to MIME, and the transport delivers it with an envelope of every recipient. Blind copies are `RCPT TO` commands only; the MIME has no `Bcc` header, so blind recipients stay blind. When the server's reply names a queue id, such as `250 Ok: queued as 4XyZ12`, `sent.id()` returns it.

One rejected recipient aborts the whole message and nothing is delivered. You never get a silent partial delivery where some recipients received the mail and others did not; fix the address and send again.

Queued mail works the same way, because the driver is an ordinary framework mailer:

```rust
mail::to("customer@example.com").queue(OrderShipped { order_id: 42 }).await?;
```

A failover mailer can name `smtp` beside another mailer, and the framework tries them in order.

## Encryption

The TLS policy lives in `src/settings.rs` (`TlsMode`) and is enforced in `src/client.rs`.

### STARTTLS and implicit TLS

Encryption is a requirement, never a preference. With `MAIL_ENCRYPTION=tls`, the transport connects, reads the server's extensions, and upgrades with `STARTTLS` before it sends credentials or message data. If the server does not offer `STARTTLS`, sending fails.

> [!WARNING]
> That failure is the point. A server, or a machine in the middle, that strips the `STARTTLS` extension is attempting a downgrade. The transport refuses instead of sending your password and mail in plaintext.

With `MAIL_ENCRYPTION=ssl`, TLS starts on connect, the mode providers usually offer on port 465. After a STARTTLS upgrade the transport greets again and uses only the extensions the server advertises inside TLS, as RFC 3207 requires.

### Certificates

Certificates are verified against the Mozilla root store, and the certificate must be valid for the host you connect to. For an internal server with a private CA, give a mailer its own settings with the CA bundle; verification stays on and only the trust anchor changes:

```rust
use rupirate::smtp::SmtpSettings;

let settings = SmtpSettings::new("mail.internal.example.com")
    .tls_ca_pem(std::fs::read("internal-ca.pem")?);
```

When the certificate names a different host than the one you connect to, set `tls_server_name`. Turning verification off with `MAIL_SMTP_VERIFY_TLS=false`, or `verify_tls(false)` in settings, accepts any certificate including a man-in-the-middle's. It exists for local development servers with self-signed certificates.

### Plaintext

`MAIL_ENCRYPTION=none` sends in plaintext. Credentials are refused over plaintext to a non-loopback host, because AUTH PLAIN and LOGIN put the password on the wire in base64, which is not encryption. Loopback hosts such as `127.0.0.1` and `localhost` are exempt, so local development servers keep working.

If you truly send credentials over a trusted private network in plaintext, opt in explicitly with `MAIL_SMTP_ALLOW_INSECURE_AUTH=true` or `allow_insecure_auth(true)`.

## Authentication

When a username and password are set, the transport authenticates after encryption is established. If the server does not offer AUTH, sending fails rather than going out unauthenticated. The mechanisms are:

| Mechanism | `MAIL_AUTH` | Notes |
|---|---|---|
| Automatic | `auto` | PLAIN if offered, else LOGIN, else CRAM-MD5 |
| PLAIN | `plain` | RFC 4616; the usual submission mechanism over TLS |
| LOGIN | `login` | The two-step exchange older servers require |
| CRAM-MD5 | `cram-md5` | The password never crosses the wire, only an HMAC-MD5 of the challenge |
| XOAUTH2 | `xoauth2` | `MAIL_PASSWORD` holds an OAuth 2.0 access token, sent as a bearer token |

XOAUTH2 is never chosen by `auto`, because its password field is a token rather than a password. Select it explicitly for Google or Microsoft submission with OAuth.

A wrong password fails permanently with the server's `535` reply. The error message never contains the password, even when a broken or hostile server echoes it back in its reply text.

## A Second Mailer

The environment describes one server. For a second server, give a mailer its own `SmtpSettings` with `SmtpMailer::config` in your mail config:

```rust
use laravel::config::mail::Mail;
use laravel::config::{self, Env};
use rupirate::smtp::{SmtpMailer, SmtpSettings, TlsMode};

#[config::section]
fn mail(env: &Env) -> Mail {
    let mut mail = Mail::from_env(env);
    mail.add_mailer(
        "broadcasts",
        SmtpMailer::config(
            SmtpSettings::new("smtp.broadcasts.example.com")
                .tls(TlsMode::ImplicitTls)
                .credentials("broadcasts@example.com", "secret")
                .ehlo_domain("orders.example.com"),
        ),
    );
    mail
}
```

You then choose it by name: `mail::mailer("broadcasts").to(..).send(..)`. Settings are validated when the transport is built on the mailer's first send, and a mailer whose settings are of the wrong type fails loudly instead of falling back to the environment.

`SmtpSettings` is a builder. Every knob has a method: `port`, `tls`, `credentials`, `auth`, `ehlo_domain`, `timeout`, `reuse_connections`, `verify_tls`, `tls_server_name`, `tls_ca_pem`, `allow_insecure_auth`, and `max_message_bytes`. Its `Debug` output redacts the password.

## Connection Reuse

One connection is kept per mailer and reused across sends. Before a reuse, the transport validates the connection with `RSET`; a connection the server closed while idle is replaced transparently. Concurrent sends each open their own connection rather than queueing, and one idle connection stays pooled.

A retry never duplicates a message. Reconnecting happens only when the failure came before the message body was accepted. Once the terminating `.` is sent, a lost reply is reported as an error and the message is not resent, because the server may have accepted it.

Turn reuse off for a server that dislikes long-lived connections, with `MAIL_SMTP_REUSE=false` or `reuse_connections(false)`. Each send then connects, authenticates, sends, and disconnects.

## Errors and Retries

Failures are `SmtpError` values, carried into the framework error with status 503 when transient and 502 when permanent. The error tells you where the conversation failed and whether trying again can help:

```rust
use rupirate::smtp::{Stage, SmtpError};

match transport.send_raw(&envelope, &mime).await {
    Ok(queue_id) => { /* delivered */ }
    Err(error) if error.is_transient() => { /* retry later */ }
    Err(error) => {
        eprintln!("stage {:?}, code {:?}", error.stage(), error.code());
    }
}
```

| Stage | Meaning | Retry |
|---|---|---|
| `Config` | The settings are invalid; nothing was attempted | Fix the settings |
| `Connect` | Connecting, greeting, `EHLO`, or the TLS upgrade | Transient failures retry |
| `Auth` | The AUTH exchange | A `535` is permanent; fix the credentials |
| `Envelope` | `MAIL FROM` or a recipient was refused | A `550` recipient is permanent |
| `Data` | The message was refused before the body | Depends on the reply code |
| `Accepted` | The body was sent; an explicit refusal means not delivered, a lost reply means it may have been accepted | Never retry a lost reply automatically |

SMTP `4xx` replies are transient and `5xx` replies are permanent, following the protocol. Timeouts and dropped connections before `DATA` are transient. `error.may_have_delivered()` is true only for the `Accepted` stage.

## Raw MIME

Outside the framework mail flow, `SmtpTransport::send_raw` sends a complete RFC 5322 message with an explicit `Envelope`:

```rust
use rupirate::smtp::{Envelope, SmtpSettings, SmtpTransport};

let transport = SmtpTransport::new(SmtpSettings::new("smtp.example.com"))?;
let envelope = Envelope::new("orders@example.com", ["customer@example.com"])?;
let queue_id = transport.send_raw(&envelope, mime_bytes).await?;
```

The envelope addresses are checked before they reach a protocol command, so an address containing a line break or angle bracket is refused instead of becoming an extra SMTP command. The MIME is dot-stuffed and its line endings are normalized to CRLF on the wire.

## Testing

The framework's `mail::fake` records rendered email and is usually all you need. When a test needs the SMTP-level view, the envelope with blind copies and the exact MIME, register `SmtpFake` as the driver instead:

```rust
use rupirate::smtp::SmtpFake;

app.mail().extend("smtp", |_app, _definition| async { Ok(SmtpFake::new()) });
```

Keep a handle to the fake to assert on `recorded()`, where each `RecordedMessage` gives you `envelope()` and `mime_text()`.

## Configuration

The environment section is `SmtpConfig` in `src/config.rs`. Every variable:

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

A message larger than the cap, or larger than the server's advertised `SIZE` limit, fails before `DATA` is sent. The timeout bounds connecting and each reply, so a silent server fails instead of hanging a worker.

## Limitations

- One pooled connection per mailer; concurrent sends open extra connections rather than queueing on a pool.
- No client-certificate (mTLS) authentication and no DSN delivery-status requests.
- Addresses must be ASCII; internationalized domains are sent in punycode by the framework, and SMTPUTF8 is not requested.
- A message is delivered to every recipient or none: one rejected recipient aborts the send, so split bulk mail yourself.
- At most 1000 recipients per message.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/LICENSE).
