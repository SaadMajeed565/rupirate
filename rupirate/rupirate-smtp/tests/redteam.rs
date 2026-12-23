//! Hostile cases: downgrade attacks, credential leakage, command
//! injection, and malformed or endless server replies. Every test
//! here is a server or a caller trying to break the transport.

mod common;

use std::time::Duration;

use common::{FakeSmtp, ServerConfig};
use rupirate_smtp::{Envelope, SmtpSettings, SmtpTransport, Stage, TlsMode};

fn envelope() -> Envelope {
    Envelope::new("sender@example.com", ["rcpt@example.com"]).unwrap()
}

const MIME: &[u8] = b"Subject: Hi\r\n\r\nHello\r\n";

fn settings(port: u16) -> SmtpSettings {
    SmtpSettings::new("127.0.0.1")
        .port(port)
        .tls(TlsMode::None)
        .timeout(Duration::from_secs(5))
}

#[tokio::test]
async fn missing_starttls_is_a_downgrade_and_fails_closed() {
    // The server (or a machine in the middle) strips STARTTLS. The
    // transport must refuse, and must not send AUTH or MAIL in
    // plaintext.
    let server = FakeSmtp::start(ServerConfig {
        extensions: vec!["AUTH PLAIN".into()],
        credentials: Some(("user@example.com".into(), "s3cret".into())),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(
        SmtpSettings::new("127.0.0.1")
            .port(server.port)
            .tls(TlsMode::StartTls)
            .credentials("user@example.com", "s3cret")
            .timeout(Duration::from_secs(5)),
    )
    .unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(error.to_string().contains("STARTTLS"), "{error}");
    let commands = server.commands();
    assert!(
        !commands.iter().any(|c| c.starts_with("AUTH")),
        "credentials sent in plaintext: {commands:?}"
    );
    assert!(
        !commands.iter().any(|c| c.starts_with("MAIL")),
        "{commands:?}"
    );
    assert!(server.messages().is_empty());
}

#[tokio::test]
async fn credentials_without_auth_extension_fail_closed() {
    let server = FakeSmtp::start(ServerConfig {
        extensions: vec!["SIZE 1024".into()],
        ..Default::default()
    })
    .await;
    let transport =
        SmtpTransport::new(settings(server.port).credentials("user@example.com", "s3cret"))
            .unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert_eq!(error.stage(), Stage::Auth);
    assert!(server.messages().is_empty());
}

#[tokio::test]
async fn server_echoing_the_password_cannot_leak_it_into_errors() {
    // A hostile server puts the password (and its base64 form) in
    // its refusal. The error must scrub both.
    let password = "echo-me-secret";
    let encoded = {
        use base64::Engine as _;
        base64::engine::general_purpose::STANDARD.encode(password)
    };
    let server = FakeSmtp::start(ServerConfig {
        credentials: Some(("user@example.com".into(), password.into())),
        data_reply: format!("550 5.7.1 rejected, password was {password} ({encoded})"),
        ..Default::default()
    })
    .await;
    let transport =
        SmtpTransport::new(settings(server.port).credentials("user@example.com", password))
            .unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    let message = error.to_string();
    assert!(!message.contains(password), "password leaked: {message}");
    assert!(
        !message.contains(&encoded),
        "base64 password leaked: {message}"
    );
    assert!(message.contains("[redacted]"), "{message}");
    assert_eq!(error.stage(), Stage::Accepted);
    // An explicit refusal means the message was not delivered.
    assert!(!error.may_have_delivered());
}

#[tokio::test]
async fn malformed_greeting_is_an_error_not_a_hang() {
    let server = FakeSmtp::start(ServerConfig {
        raw_greeting: Some(b"HELLO THIS IS NOT SMTP\r\n".to_vec()),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(error.to_string().contains("malformed"), "{error}");
}

#[tokio::test]
async fn endless_reply_line_is_capped() {
    let mut raw = b"220-".to_vec();
    raw.extend(std::iter::repeat_n(b'x', 64 * 1024));
    let server = FakeSmtp::start(ServerConfig {
        raw_greeting: Some(raw),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(error.to_string().contains("overlong"), "{error}");
}

#[tokio::test]
async fn silent_server_times_out() {
    let server = FakeSmtp::start(ServerConfig {
        raw_greeting: Some(Vec::new()),
        ..Default::default()
    })
    .await;
    let transport =
        SmtpTransport::new(settings(server.port).timeout(Duration::from_millis(300))).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(error.to_string().contains("timed out"), "{error}");
    assert!(error.is_transient());
}

#[tokio::test]
async fn greeting_refusal_is_reported_with_its_code() {
    let server = FakeSmtp::start(ServerConfig {
        greeting: "554 5.7.1 Service unavailable".into(),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert_eq!(error.code(), Some(554));
    assert!(!error.is_transient());
}

#[tokio::test]
async fn oversized_message_fails_before_data() {
    let server = FakeSmtp::start(ServerConfig {
        extensions: vec!["SIZE 100".into()],
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let mime = vec![b'x'; 500];
    let error = transport.send_raw(&envelope(), &mime).await.unwrap_err();
    assert!(error.to_string().contains("at most 100"), "{error}");
    assert!(
        !server.commands().iter().any(|c| c == "DATA"),
        "{:?}",
        server.commands()
    );
}

#[tokio::test]
async fn configured_cap_fails_before_connecting() {
    // Port 1 has no server; the cap must trip before any connection.
    let transport = SmtpTransport::new(settings(1).max_message_bytes(10)).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(error.to_string().contains("cap is 10"), "{error}");
}

#[test]
fn injection_through_settings_and_envelope_is_refused() {
    assert!(SmtpTransport::new(
        SmtpSettings::new("127.0.0.1\r\nMAIL FROM:<evil@example.com>").tls(TlsMode::None)
    )
    .is_err());
    assert!(Envelope::new("a@example.com\r\nDATA", ["b@example.com"]).is_err());
    assert!(Envelope::new("a@example.com", ["b@example.com>\r\nQUIT"]).is_err());
    assert!(Envelope::new("a@example.com", Vec::<String>::new()).is_err());
}

#[test]
fn plaintext_credentials_to_a_remote_host_need_explicit_opt_in() {
    let refused = SmtpTransport::new(
        SmtpSettings::new("smtp.example.com")
            .tls(TlsMode::None)
            .credentials("user", "secret"),
    );
    assert!(refused.is_err());
    let allowed = SmtpTransport::new(
        SmtpSettings::new("smtp.example.com")
            .tls(TlsMode::None)
            .credentials("user", "secret")
            .allow_insecure_auth(true),
    );
    assert!(allowed.is_ok());
}

#[tokio::test]
async fn transient_data_refusal_is_marked_transient() {
    let server = FakeSmtp::start(ServerConfig {
        data_reply: "451 4.3.0 Try again later".into(),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert_eq!(error.code(), Some(451));
    assert!(error.is_transient());
    assert_eq!(error.status(), 503);
}

// --- Security audit 2026-12-23 (group G) ---

#[tokio::test]
async fn audit_multibyte_reply_separator_does_not_panic() {
    // "220" + a two-byte char where the separator belongs: slicing
    // the reply text at byte 4 lands inside the character.
    let server = FakeSmtp::start(ServerConfig {
        raw_greeting: Some("220é evil\r\n".as_bytes().to_vec()),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let result = transport.send_raw(&envelope(), MIME).await;
    assert!(result.is_err(), "malformed greeting must fail, not panic");
}

#[test]
fn audit_envelope_recipient_flood_is_capped_early() {
    // 200k duplicates of one address: dedupe must not chew through
    // an unbounded iterator before the recipient cap applies.
    let flood = std::iter::repeat_n("rcpt@example.com".to_string(), 200_000);
    assert!(Envelope::new("sender@example.com", flood).is_err());
}
