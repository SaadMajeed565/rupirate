# rupirate-smtp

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
- [Server Settings in Code](#server-settings-in-code)
- [Connection Reuse](#connection-reuse)
- [Errors and Retries](#errors-and-retries)
- [Raw MIME](#raw-mime)
- [Testing](#testing)
- [Configuration](#configuration)
- [API Reference](#api-reference)
  - [SmtpSettings methods](#smtpsettings-methods)
  - [Transport and envelope](#transport-and-envelope)
- [Troubleshooting](#troubleshooting)
- [Limitations](#limitations)
- [License](#license)

## Introduction

SMTP sends your application's mail through an SMTP server. The framework sends mail through Resend, Amazon SES, the log, or a transport of your own, registered by name. This package registers the `smtp` driver, so your application sends through any SMTP server: a provider's submission service, your own Postfix, or a local Mailpit while you develop.

The core pieces are one type per concept:

- **`SmtpServiceProvider`** (`src/provider.rs`) wires the package into the application.
- **`SmtpConfig`** (`src/config.rs`) is the `MAIL_*` environment section.
- **`SmtpSettings`** (`src/settings.rs`) describes one server, for a mailer of its own. `TlsMode`, `AuthMechanism`, and `Credentials` are its parts.
- **`SmtpMailer`** (`src/mailer.rs`) holds the registration helpers for the `smtp` driver.
- **`SmtpTransport`** (`src/transport.rs`) is the transport itself, including raw-MIME sending outside the framework mail flow.
- **`Envelope`** (`src/envelope.rs`) is who a message is from and delivered to, blind copies included.
- **`SmtpError`** (`src/error.rs`) reports failures, with the stage they happened at and whether a retry is safe. Messages never contain the password.
- **`SmtpFake`** (`src/fake.rs`) is a recording transport for tests.

This guide uses one example throughout: an orders application sending through `smtp.example.com` on port 587 with STARTTLS, from `orders@example.com`. Swap in your own server. The flow stays the same.

```mermaid
sequenceDiagram
    participant App
    participant Transport as SmtpTransport
    participant Server as smtp.example.com
    App->>Transport: mail::to(customer).send(message)
    Transport->>Server: connect, EHLO, STARTTLS, EHLO
    Transport->>Server: AUTH, MAIL FROM, RCPT TO (bcc included)
    Transport->>Server: DATA, MIME, terminating dot
    Server-->>Transport: 250 Ok: queued as 4XyZ12
    Transport-->>App: sent, id 4XyZ12
```

## Installation

Recommended: install through the rupirate facade, one dependency with only the features you enable.

```toml
[dependencies]
rupirate = { version = "0.5.1", features = ["smtp"] }
```

```bash
cargo add rupirate --features smtp
```

Or install the crate directly:

```toml
[dependencies]
rupirate-smtp = "0.1.1"
```

Examples use the facade paths (`rupirate::smtp::`). If you installed the crate directly, use `rupirate_smtp::` instead.

Register the provider in your application:

```rust
use laravel::Application;

Application::configure().with_providers(|providers| {
    providers.add(rupirate::smtp::SmtpServiceProvider);
});
```

The provider discovers the `MAIL_*` environment section, adds a mailer named `smtp` using the `smtp` driver unless your application defines its own, and registers the driver factory. Your own config runs after providers, so a mailer you define named `smtp` replaces the default one. No migration is needed, and there is no config file to publish.

When the default mailer sends through SMTP, the provider validates the settings at boot, so a bad `MAIL_ENCRYPTION` or a half-set credential pair fails startup instead of the first email. A default mailer with its own `SmtpSettings` validates those when its transport is built.

## Getting Started

Set the server in `.env`:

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

`MAIL_MAILER`, `MAIL_FROM_ADDRESS`, and `MAIL_FROM_NAME` are framework variables. The rest describe the SMTP server. `MAIL_ENCRYPTION=tls` means STARTTLS, `ssl` means implicit TLS on connect, and `none` means plaintext. A username without a password, or a password without a username, is an error, not a silent unauthenticated send.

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

pub async fn send_order() -> laravel::Result<Option<String>> {
    let sent = mail::to("customer@example.com")
        .cc("copy@example.com")
        .bcc("blind@example.com")
        .send(Message::new().subject("Your order shipped").text("Hi!"))
        .await?;
    Ok(sent.id().map(str::to_owned))
}
```

The framework renders the message to MIME, and the transport delivers it with an envelope of every recipient. Blind copies are `RCPT TO` commands only; the MIME has no `Bcc` header, so blind recipients stay blind. A person in both `To` and `Bcc` receives one copy, because envelope recipients are deduplicated case-insensitively. When the server's reply names a queue id, such as `250 Ok: queued as 4XyZ12`, `sent.id()` returns it.

One rejected recipient aborts the whole message and nothing is delivered. You never get a silent partial delivery where some recipients received the mail and others did not; fix the address and send again. At most 1000 recipients (`MAX_RECIPIENTS`) may share one message.

## Encryption

The TLS policy lives in `src/settings.rs` (`TlsMode`) and is enforced in `src/client.rs`.

### STARTTLS and implicit TLS

Encryption is a requirement, never a preference. With `MAIL_ENCRYPTION=tls`, the transport connects, reads the server's extensions, and upgrades with `STARTTLS` before it sends credentials or message data. If the server does not offer `STARTTLS`, sending fails.

**Warning:** That failure is the point. A server, or a machine in the middle, that strips the `STARTTLS` extension is attempting a downgrade. The transport refuses instead of sending your password and mail in plaintext.

With `MAIL_ENCRYPTION=ssl`, TLS starts on connect, the mode providers usually offer on port 465. After a STARTTLS upgrade the transport greets again and uses only the extensions the server advertises inside TLS, as RFC 3207 requires.

### Certificates

Certificates are verified against the Mozilla root store, and the certificate must be valid for the host you connect to. For an internal server with a private CA, give a mailer its own settings with the CA bundle; verification stays on and only the trust anchor changes:

```rust
use rupirate::smtp::SmtpSettings;

pub fn internal_settings() -> std::io::Result<SmtpSettings> {
    Ok(SmtpSettings::new("mail.internal.example.com")
        .tls_ca_pem(std::fs::read("internal-ca.pem")?))
}
```

When the certificate names a different host than the one you connect to, set `tls_server_name`. Turning verification off with `MAIL_SMTP_VERIFY_TLS=false`, or `verify_tls(false)` in settings, accepts any certificate including a man-in-the-middle's. It exists for local development servers with self-signed certificates.

### Plaintext

`MAIL_ENCRYPTION=none` sends in plaintext. Credentials are refused over plaintext to a non-loopback host, because AUTH PLAIN and LOGIN put the password on the wire in base64, which is not encryption. Loopback hosts such as `127.0.0.1` and `localhost` are exempt, so local development servers keep working.

If you truly send credentials over a trusted private network in plaintext, opt in explicitly with `MAIL_SMTP_ALLOW_INSECURE_AUTH=true` or `allow_insecure_auth(true)`.

## Authentication

When a username and password are set, the transport authenticates after encryption is established. If the server does not offer AUTH, sending fails rather than going out unauthenticated. The mechanisms are:

| Mechanism | `MAIL_AUTH` | Notes |
|---|---|---|
| Automatic | `auto` | PLAIN if offered, else LOGIN, else CRAM-MD5. |
| PLAIN | `plain` | RFC 4616; the usual submission mechanism over TLS. |
| LOGIN | `login` | The two-step exchange older servers require. |
| CRAM-MD5 | `cram-md5` | The password never crosses the wire, only an HMAC-MD5 of the challenge. |
| XOAUTH2 | `xoauth2` | `MAIL_PASSWORD` holds an OAuth 2.0 access token. |

XOAUTH2 is never chosen by `auto`, because its password field is a token rather than a password. Select it explicitly for submission with OAuth.

A wrong password fails permanently with the server's `535` reply. The error message never contains the password, even when a broken or hostile server echoes it back in its reply text. Server replies are scrubbed of the credentials and their base64 forms before they can reach an error, and the `Debug` output of `SmtpSettings`, `Credentials`, and `SmtpConfig` never shows the password.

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

You then choose it by name through the framework mail API. Settings are validated when the transport is built on the mailer's first send, and a mailer whose settings are of the wrong type fails loudly instead of falling back to the environment. A mailer without settings uses the `MAIL_*` environment section.

`SmtpSettings` is a builder. Every knob has a method: `port`, `tls`, `credentials`, `auth`, `ehlo_domain`, `timeout`, `reuse_connections`, `verify_tls`, `tls_server_name`, `tls_ca_pem`, `allow_insecure_auth`, and `max_message_bytes`. Its defaults are STARTTLS on port 587, no credentials, automatic AUTH, a 30 second timeout, connection reuse on, and certificates verified. The full list is in [SmtpSettings methods](#smtpsettings-methods).

## Server Settings in Code

The environment section covers one server. `SmtpSettings` covers the same ground in code, for a mailer of its own or a transport you build directly. The builder starts from the defaults (STARTTLS, port following the TLS mode, automatic AUTH, 30 second timeout, reuse on, certificates verified) and each method changes one knob:

```rust
use std::time::Duration;

use rupirate::smtp::{AuthMechanism, SmtpSettings, TlsMode};

pub fn orders_settings() -> SmtpSettings {
    SmtpSettings::new("smtp.example.com")
        .port(587)
        .tls(TlsMode::StartTls)
        .credentials("postmaster@example.com", "secret")
        .auth(AuthMechanism::Auto)
        .ehlo_domain("orders.example.com")
        .timeout(Duration::from_secs(30))
        .reuse_connections(true)
        .max_message_bytes(32 * 1024 * 1024)
}
```

Set `ehlo_domain` to your application's public hostname in production. Some servers check it, and the empty environment value sends `localhost`. An IP literal in brackets, such as `[203.0.113.7]`, is also valid.

The timeout bounds connecting and each command reply, so a silent server fails instead of hanging a worker. The message cap is checked before connecting, and a message larger than the server's advertised `SIZE` limit fails before `DATA` is sent. `validate()` runs the same checks transport construction runs, so a bad host, credential, or TLS combination fails at startup instead of on the first send.


## Connection Reuse

One connection is kept per mailer and reused across sends. Before a reuse, the transport validates the connection with `RSET`; a connection the server closed while idle is replaced transparently. Concurrent sends each open their own connection rather than queueing, and one idle connection stays pooled.

A retry never duplicates a message. Reconnecting happens only when the failure came before the message body was accepted. Once the terminating `.` is sent, a lost reply is reported as an error and the message is not resent, because the server may have accepted it.

Turn reuse off for a server that dislikes long-lived connections, with `MAIL_SMTP_REUSE=false` or `reuse_connections(false)`. Each send then connects, authenticates, sends, and disconnects. `SmtpTransport::close` closes the pooled connection with a polite `QUIT`; the next send reconnects.

## Errors and Retries

Failures are `SmtpError` values, carried into the framework error with status 503 when transient and 502 when permanent. The error tells you where the conversation failed and whether trying again can help:

```rust
use rupirate::smtp::{Envelope, SmtpSettings, SmtpTransport};

pub async fn send_with_retry_policy(mime: &[u8]) -> String {
    let transport = match SmtpTransport::new(
        SmtpSettings::new("smtp.example.com")
            .credentials("postmaster@example.com", "secret"),
    ) {
        Ok(transport) => transport,
        Err(error) => return format!("bad settings: {error}"),
    };
    let envelope = match Envelope::new("orders@example.com", ["customer@example.com"]) {
        Ok(envelope) => envelope,
        Err(error) => return format!("bad envelope: {error}"),
    };
    match transport.send_raw(&envelope, mime).await {
        Ok(queue_id) => format!("delivered, queue id {queue_id:?}"),
        Err(error) if error.may_have_delivered() => {
            "reply lost after DATA; do not retry automatically".into()
        }
        Err(error) if error.is_transient() => "transient failure; retry later".into(),
        Err(error) => format!("stage {:?}, code {:?}", error.stage(), error.code()),
    }
}
```

| Stage | Meaning | Retry |
|---|---|---|
| `Config` | The settings are invalid; nothing was attempted. | Fix the settings. |
| `Connect` | Connecting, greeting, `EHLO`, or the TLS upgrade. | Transient failures retry. |
| `Auth` | The AUTH exchange. | A `535` is permanent; fix the credentials. |
| `Envelope` | `MAIL FROM` or a recipient was refused. | A `550` recipient is permanent. |
| `Data` | The message was refused before the body. | Depends on the reply code. |
| `Accepted` | The body was sent; an explicit refusal means not delivered, a lost reply means it may have been accepted. | Never retry a lost reply automatically. |

SMTP `4xx` replies are transient and `5xx` replies are permanent, following the protocol. Timeouts and dropped connections before `DATA` are transient. `error.may_have_delivered()` is true only for the `Accepted` stage with no reply code. `error.status()` is the HTTP status the error carries into the framework, and `into_laravel_error()` performs that conversion keeping the status.

## Raw MIME

Outside the framework mail flow, `SmtpTransport::send_raw` sends a complete RFC 5322 message with an explicit `Envelope`:

```rust
use rupirate::smtp::{Envelope, SmtpError, SmtpSettings, SmtpTransport};

pub async fn send_raw_order(mime_bytes: &[u8]) -> Result<Option<String>, SmtpError> {
    let transport = SmtpTransport::new(
        SmtpSettings::new("smtp.example.com")
            .credentials("postmaster@example.com", "secret"),
    )?;
    let envelope = Envelope::new(
        "orders@example.com",
        ["customer@example.com", "blind@example.com"],
    )?;
    transport.send_raw(&envelope, mime_bytes).await
}
```

The envelope addresses are checked before they reach a protocol command, so an address containing a line break or angle bracket is refused instead of becoming an extra SMTP command. The MIME is dot-stuffed and its line endings are normalized to CRLF on the wire. A message larger than the configured cap fails before connecting.

## Testing

The framework's `mail::fake` records rendered email and is usually all you need. When a test needs the SMTP-level view, the envelope with blind copies and the exact MIME, register `SmtpFake` as the driver instead. Keep a handle to the fake to assert on what it recorded:

```rust
use rupirate::smtp::SmtpFake;

pub fn fake_assertions(fake: &SmtpFake) -> (usize, Vec<String>) {
    let recorded = fake.recorded();
    let recipients = recorded
        .first()
        .map(|message| message.envelope().recipients().to_vec())
        .unwrap_or_default();
    (fake.count(), recipients)
}
```

Register it the same way the provider registers the real driver, with `app.mail().extend("smtp", |_app, _definition| async { Ok(SmtpFake::new()) })`, or construct it directly where code under test takes a transport. Each `RecordedMessage` gives you `envelope()`, `mime()`, and `mime_text()`. `clear()` forgets every recorded message.

**Note:** The tests in this crate run against a fake SMTP server that speaks TLS and AUTH itself. No live provider submission service has been tested.

## Configuration

The environment section is `SmtpConfig` in `src/config.rs`. Every variable:

| Setting | Env var | Default | What it does |
|---|---|---|---|
| framework | `MAIL_MAILER` | `log` | Set to `smtp` to make SMTP the default mailer. |
| `host` | `MAIL_HOST` | `127.0.0.1` | SMTP server hostname or IP address. |
| `port` | `MAIL_PORT` | `0` | Server port. `0` means 587 for `tls`, 465 for `ssl`, 25 for `none`. |
| `username` | `MAIL_USERNAME` | empty | AUTH username. Empty means no authentication. |
| `password` | `MAIL_PASSWORD` | empty | AUTH password, or the OAuth access token for XOAUTH2. |
| `encryption` | `MAIL_ENCRYPTION` | `tls` | `tls` (STARTTLS), `ssl` (implicit TLS), or `none`. |
| `auth` | `MAIL_AUTH` | `auto` | `auto`, `plain`, `login`, `cram-md5`, or `xoauth2`. |
| `ehlo_domain` | `MAIL_EHLO_DOMAIN` | empty | Domain sent in `EHLO`. Empty sends `localhost`; set your public hostname in production. |
| `timeout_seconds` | `MAIL_SMTP_TIMEOUT` | `30` | Connect and per-reply timeout, in seconds. |
| `reuse_connections` | `MAIL_SMTP_REUSE` | `true` | Keep and reuse one connection across sends. |
| `verify_tls` | `MAIL_SMTP_VERIFY_TLS` | `true` | Verify the server certificate. Off only for local self-signed servers. |
| `allow_insecure_auth` | `MAIL_SMTP_ALLOW_INSECURE_AUTH` | `false` | Allow credentials over plaintext to a non-loopback host. |
| `max_message_bytes` | `MAIL_SMTP_MAX_MESSAGE_BYTES` | `33554432` | Largest message, MIME included, in bytes. |

`MAIL_FROM_ADDRESS` and `MAIL_FROM_NAME` are framework variables for the default sender. A message larger than the cap, or larger than the server's advertised `SIZE` limit, fails before `DATA` is sent. The timeout bounds connecting and each reply, so a silent server fails instead of hanging a worker.

You override the section in `src/config/` like any other section, or give one mailer its own `SmtpSettings` with `SmtpMailer::config`. `SmtpConfig::settings()` turns the section into validated settings.

## API Reference

### SmtpSettings methods

| Method | What it does |
|---|---|
| `SmtpSettings::new(host)` | Settings for a host, with the defaults below. |
| `port(port)` | The server port. Without it, the port follows the TLS mode. |
| `tls(mode)` | `TlsMode::StartTls`, `TlsMode::ImplicitTls`, or `TlsMode::None`. A requirement, never a preference. |
| `credentials(username, password)` | Authenticate with these credentials. For XOAUTH2, the password is the access token. |
| `with_credentials(credentials)` | Set a `Credentials` value built elsewhere. |
| `auth(mechanism)` | Pin an `AuthMechanism` instead of `Auto`. |
| `ehlo_domain(domain)` | The domain sent in `EHLO`. |
| `timeout(duration)` | Connect and per-reply timeout. Default 30 seconds. |
| `reuse_connections(bool)` | Keep one connection across sends. On by default. |
| `verify_tls(bool)` | Verify the server certificate. On by default. |
| `tls_server_name(name)` | The name the certificate must be valid for, when it differs from the host. |
| `tls_ca_pem(pem)` | Trust these PEM CA certificates instead of the Mozilla root store. |
| `allow_insecure_auth(bool)` | Allow credentials over plaintext to a non-loopback host. Off by default. |
| `max_message_bytes(bytes)` | Cap one message, MIME included. Default 32 MiB. |
| `validate()` | Check the settings now, as transport construction does. |

Getters mirror the builders: `host()`, `port_number()`, `tls_mode()`, `credentials_ref()`, `auth_mechanism()`, `ehlo()`, `timeout_duration()`, `reuses_connections()`, `verifies_tls()`, `tls_name()`, `tls_ca()`, `allows_insecure_auth()`, `message_byte_cap()`, and `host_is_loopback()`. `TlsMode::parse` and `AuthMechanism::parse` read the environment spellings, and `TlsMode::default_port` gives 587, 465, or 25.

### Transport and envelope

| Type or method | What it does |
|---|---|
| `SmtpTransport::new(settings)` | Build a transport, validating the settings now. No connection is opened yet. |
| `transport.send_raw(&envelope, mime)` | Send raw MIME with an explicit envelope. Returns the queue id when the reply names one. |
| `transport.settings()` | The settings the transport sends with. |
| `transport.close()` | Close the pooled connection with `QUIT`. |
| `Envelope::new(from, recipients)` | An envelope with checked addresses, deduplicated. |
| `Envelope::from_email(&email)` | The envelope for a rendered framework email, blind copies included. |
| `envelope.from()` / `envelope.recipients()` | The `MAIL FROM` address and every `RCPT TO` address. |
| `SmtpMailer::DRIVER` | The driver name mailers reference: `"smtp"`. |
| `SmtpMailer::config(settings)` | A mailer configuration sending through SMTP with these settings. |
| `SmtpMailer::register(app)` | Register the driver factory by hand, when you wire drivers yourself. |
| `SmtpFake::new()` | A recording transport for tests. |
| `fake.recorded()` / `fake.count()` / `fake.clear()` | Recorded messages, their count, and forgetting them. |
| `SmtpError::stage()` / `code()` | Where the conversation failed, and the SMTP reply code when there is one. |
| `SmtpError::is_transient()` / `may_have_delivered()` | Whether a retry can help, and whether one could duplicate delivery. |

## Troubleshooting

**Startup fails on the mail settings.** When the default mailer sends through SMTP, the provider validates at boot. Check `MAIL_ENCRYPTION` is `tls`, `ssl`, or `none`, `MAIL_AUTH` is a known mechanism, and the username and password are set together or not at all.

**Sending fails because the server does not offer STARTTLS.** That is the downgrade protection working. Either the server needs STARTTLS enabled, or the mode is wrong for that port: use `ssl` for implicit TLS, usually port 465, and `none` only for a local development server.

**Credentials are refused.** Over plaintext, credentials to a non-loopback host are refused. Use TLS, or set `MAIL_SMTP_ALLOW_INSECURE_AUTH=true` only on a network you trust.

**Authentication fails with 535.** The credentials are wrong, or the mechanism is pinned to one the server does not offer. Try `MAIL_AUTH=auto`, and check whether the provider wants an app password or, for XOAUTH2, a fresh access token in `MAIL_PASSWORD`.

**One recipient blocks the whole message.** Delivery is all-or-nothing by design. Fix or remove the rejected address and send again; split bulk mail yourself when partial delivery is acceptable.

**A retry might have duplicated a message.** Check `may_have_delivered()` before retrying. It is true only when the reply after the message body was lost, which is the one case where the server may already have accepted it.

## Limitations

- One pooled connection per mailer; concurrent sends open extra connections rather than queueing on a pool.
- No client-certificate (mTLS) authentication and no DSN delivery-status requests.
- Addresses must be ASCII; internationalized domains are sent in punycode by the framework, and SMTPUTF8 is not requested.
- A message is delivered to every recipient or none: one rejected recipient aborts the send, so split bulk mail yourself.
- At most 1000 recipients per message.
- No live provider submission service has been tested. The tests run against a fake SMTP server that speaks TLS and AUTH itself.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/rupirate-smtp/LICENSE).
