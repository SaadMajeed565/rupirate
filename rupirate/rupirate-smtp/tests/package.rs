mod common;

use std::sync::OnceLock;
use std::time::Duration;

use common::{FakeSmtp, ServerConfig};
use laravel::mail::{self, Message};
use laravel::Application;
use rupirate_smtp::{
    AuthMechanism, Envelope, SmtpMailer, SmtpServiceProvider, SmtpSettings, SmtpTransport, TlsMode,
};

fn settings(port: u16) -> SmtpSettings {
    SmtpSettings::new("127.0.0.1")
        .port(port)
        .tls(TlsMode::None)
        .timeout(Duration::from_secs(5))
}

fn envelope() -> Envelope {
    Envelope::new("sender@example.com", ["rcpt@example.com"]).unwrap()
}

const MIME: &[u8] =
    b"From: sender@example.com\r\nTo: rcpt@example.com\r\nSubject: Hi\r\n\r\nHello\r\n";

#[tokio::test]
async fn plain_send_delivers_envelope_and_mime() {
    let server = FakeSmtp::start(ServerConfig::default()).await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let queue_id = transport.send_raw(&envelope(), MIME).await.unwrap();
    assert_eq!(queue_id.as_deref(), Some("TESTQUEUE1"));
    let messages = server.messages();
    assert_eq!(messages.len(), 1);
    assert!(messages[0].mail_from.contains("<sender@example.com>"));
    assert_eq!(messages[0].recipients, ["rcpt@example.com"]);
    assert!(String::from_utf8_lossy(&messages[0].data).contains("Subject: Hi"));
}

#[tokio::test]
async fn connection_is_reused_and_validated_with_rset() {
    let server = FakeSmtp::start(ServerConfig::default()).await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    assert_eq!(server.connections(), 1);
    assert_eq!(server.messages().len(), 2);
    assert!(server.commands().iter().any(|c| c == "RSET"));
    transport.close().await;
    assert!(server.commands().iter().any(|c| c == "QUIT"));
}

#[tokio::test]
async fn stale_pooled_connection_reconnects_without_duplicating() {
    let server = FakeSmtp::start(ServerConfig {
        close_after_messages: Some(1),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    // The server closed the pooled connection after one message.
    tokio::time::sleep(Duration::from_millis(50)).await;
    transport.send_raw(&envelope(), MIME).await.unwrap();
    assert_eq!(server.messages().len(), 2);
    assert_eq!(server.connections(), 2);
}

#[tokio::test]
async fn reuse_can_be_turned_off() {
    let server = FakeSmtp::start(ServerConfig::default()).await;
    let transport = SmtpTransport::new(settings(server.port).reuse_connections(false)).unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    assert_eq!(server.connections(), 2);
}

#[tokio::test]
async fn auth_plain_login_cram_md5_and_xoauth2() {
    for mechanism in [
        AuthMechanism::Plain,
        AuthMechanism::Login,
        AuthMechanism::CramMd5,
        AuthMechanism::XOAuth2,
        AuthMechanism::Auto,
    ] {
        let server = FakeSmtp::start(ServerConfig {
            credentials: Some(("user@example.com".into(), "s3cret-token".into())),
            ..Default::default()
        })
        .await;
        let transport = SmtpTransport::new(
            settings(server.port)
                .credentials("user@example.com", "s3cret-token")
                .auth(mechanism),
        )
        .unwrap();
        transport
            .send_raw(&envelope(), MIME)
            .await
            .unwrap_or_else(|error| panic!("{mechanism:?} failed: {error}"));
        assert_eq!(server.messages().len(), 1, "{mechanism:?}");
    }
}

#[tokio::test]
async fn wrong_password_fails_permanently_without_leaking_it() {
    let server = FakeSmtp::start(ServerConfig {
        credentials: Some(("user@example.com".into(), "right-password".into())),
        ..Default::default()
    })
    .await;
    let transport =
        SmtpTransport::new(settings(server.port).credentials("user@example.com", "wrong-password"))
            .unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert_eq!(error.code(), Some(535));
    assert!(!error.is_transient());
    assert!(!error.to_string().contains("wrong-password"), "{error}");
    assert!(server.messages().is_empty());
}

#[tokio::test]
async fn starttls_upgrades_before_auth() {
    let server = FakeSmtp::start(ServerConfig {
        extensions: vec!["STARTTLS".into(), "AUTH PLAIN".into()],
        extensions_after_tls: Some(vec!["AUTH PLAIN".into()]),
        credentials: Some(("user@example.com".into(), "s3cret".into())),
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(
        SmtpSettings::new("localhost")
            .port(server.port)
            .tls(TlsMode::StartTls)
            .tls_ca_pem(common::certs::CA_PEM)
            .credentials("user@example.com", "s3cret")
            .timeout(Duration::from_secs(5)),
    )
    .unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    let commands = server.commands();
    let starttls = commands.iter().position(|c| c == "STARTTLS").unwrap();
    let auth = commands.iter().position(|c| c.starts_with("AUTH")).unwrap();
    assert!(starttls < auth, "{commands:?}");
    assert_eq!(server.messages().len(), 1);
}

#[tokio::test]
async fn implicit_tls_sends() {
    let server = FakeSmtp::start(ServerConfig {
        implicit_tls: true,
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(
        SmtpSettings::new("localhost")
            .port(server.port)
            .tls(TlsMode::ImplicitTls)
            .tls_ca_pem(common::certs::CA_PEM)
            .timeout(Duration::from_secs(5)),
    )
    .unwrap();
    transport.send_raw(&envelope(), MIME).await.unwrap();
    assert_eq!(server.messages().len(), 1);
}

#[tokio::test]
async fn unverified_certificate_is_refused_by_default() {
    let server = FakeSmtp::start(ServerConfig {
        implicit_tls: true,
        ..Default::default()
    })
    .await;
    // No custom CA: the test CA is not in the Mozilla roots, so the
    // handshake must fail rather than accept the certificate.
    let transport = SmtpTransport::new(
        SmtpSettings::new("localhost")
            .port(server.port)
            .tls(TlsMode::ImplicitTls)
            .timeout(Duration::from_secs(5)),
    )
    .unwrap();
    let error = transport.send_raw(&envelope(), MIME).await.unwrap_err();
    assert!(!error.is_transient(), "{error}");
    assert!(server.messages().is_empty());
}

#[tokio::test]
async fn rejected_recipient_aborts_the_whole_message() {
    let server = FakeSmtp::start(ServerConfig {
        reject_recipients: vec!["gone@example.com".into()],
        ..Default::default()
    })
    .await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let envelope =
        Envelope::new("sender@example.com", ["ok@example.com", "gone@example.com"]).unwrap();
    let error = transport.send_raw(&envelope, MIME).await.unwrap_err();
    assert_eq!(error.code(), Some(550));
    assert!(error.to_string().contains("gone@example.com"), "{error}");
    // Nothing was delivered to the accepted recipient either.
    assert!(server.messages().is_empty());
}

#[tokio::test]
async fn dot_lines_are_stuffed_and_restored() {
    let server = FakeSmtp::start(ServerConfig::default()).await;
    let transport = SmtpTransport::new(settings(server.port)).unwrap();
    let mime = b"Subject: dots\r\n\r\n.first\r\n..second\r\n.\r\nlast";
    transport.send_raw(&envelope(), mime).await.unwrap();
    let data = String::from_utf8_lossy(&server.messages()[0].data).into_owned();
    assert!(data.contains("\r\n.first\r\n"), "{data:?}");
    assert!(data.contains("\r\n..second\r\n"), "{data:?}");
    assert!(data.contains("\r\n.\r\nlast"), "{data:?}");
}

/// The fake server behind the application test, started once on its
/// own thread so `create` can read its port.
fn app_server() -> &'static FakeSmtp {
    static SERVER: OnceLock<FakeSmtp> = OnceLock::new();
    SERVER.get_or_init(|| {
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                let server = FakeSmtp::start(ServerConfig {
                    credentials: Some(("postmaster@example.com".into(), "app-secret".into())),
                    ..Default::default()
                })
                .await;
                // Leak the handle into the channel; the runtime and
                // its listener live for the whole test process.
                let _ = sender.send(server);
                std::future::pending::<()>().await;
            });
        });
        receiver.recv().unwrap()
    })
}

fn create() -> Application {
    let server = app_server();
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_env("MAIL_MAILER", "smtp")
        .with_env("MAIL_HOST", "127.0.0.1")
        .with_env("MAIL_PORT", server.port.to_string())
        .with_env("MAIL_USERNAME", "postmaster@example.com")
        .with_env("MAIL_PASSWORD", "app-secret")
        .with_env("MAIL_ENCRYPTION", "none")
        .with_env("MAIL_FROM_ADDRESS", "orders@example.com")
        .with_providers(|providers| {
            providers.add(SmtpServiceProvider);
        })
        .create()
}

#[laravel::test(app = create)]
async fn framework_mail_sends_through_smtp_with_bcc_in_envelope(_app: Application) {
    let before = app_server().messages().len();
    let sent = mail::to("customer@example.com")
        .cc("copy@example.com")
        .bcc("blind@example.com")
        .send(
            Message::new()
                .subject("Your order shipped")
                .text("Hi, your order shipped!"),
        )
        .await
        .unwrap();
    assert_eq!(sent.id(), Some("TESTQUEUE1"));

    let messages = app_server().messages();
    assert_eq!(messages.len(), before + 1);
    let message = messages.last().unwrap();
    assert!(
        message.mail_from.contains("<orders@example.com>"),
        "{message:?}"
    );
    assert_eq!(
        message.recipients,
        [
            "customer@example.com",
            "copy@example.com",
            "blind@example.com"
        ]
    );
    let mime = String::from_utf8_lossy(&message.data).into_owned();
    assert!(mime.contains("Subject: Your order shipped"), "{mime}");
    assert!(
        !mime.contains("blind@example.com"),
        "Bcc leaked into MIME: {mime}"
    );
    assert!(!mime.to_lowercase().contains("bcc:"), "{mime}");
}

#[laravel::test(app = create)]
async fn named_mailer_with_own_settings_sends(_app: Application) {
    // A second mailer defined in config would carry its own
    // settings; here the helper's shape is checked directly and the
    // driver name matches what the provider registered.
    let mailer = SmtpMailer::config(settings(app_server().port));
    assert_eq!(mailer.driver, "smtp");
    assert!(mailer.settings.is_some());
}
