use std::collections::HashMap;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::Md5;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader, ReadBuf};
use tokio::net::TcpStream;
use tokio_rustls::client::TlsStream;
use tokio_rustls::TlsConnector;

use crate::envelope::Envelope;
use crate::error::{SmtpError, Stage};
use crate::settings::{AuthMechanism, SmtpSettings, TlsMode};

const MAX_REPLY_LINE: usize = 8192;
const MAX_REPLY_LINES: usize = 100;

/// One live SMTP connection, already greeted, encrypted as the
/// settings require, and authenticated.
///
/// The protocol is implemented here rather than through a general
/// mail crate so two guarantees hold by construction: TLS is never
/// downgraded (a missing `STARTTLS` extension is an error, and no
/// credential is sent before the upgrade), and no error message can
/// contain the password (server text is scrubbed before it is used).
pub(crate) struct SmtpClient {
    stream: BufReader<Stream>,
    settings: SmtpSettings,
    extensions: HashMap<String, String>,
    secrets: Vec<String>,
}

enum Stream {
    Plain(TcpStream),
    Tls(Box<TlsStream<TcpStream>>),
}

impl AsyncRead for Stream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn text(&self) -> String {
        self.lines.join(" ")
    }
}

impl SmtpClient {
    /// Connect, greet, encrypt, and authenticate, ready to send.
    pub(crate) async fn connect(settings: &SmtpSettings) -> Result<Self, SmtpError> {
        settings.validate()?;
        let timeout = settings.timeout_duration();
        let host = settings.host().trim_matches(['[', ']']);
        let tcp = tokio::time::timeout(timeout, TcpStream::connect((host, settings.port_number())))
            .await
            .map_err(|_| {
                SmtpError::new(
                    Stage::Connect,
                    format!(
                        "timed out connecting to SMTP server {}:{}",
                        settings.host(),
                        settings.port_number()
                    ),
                )
            })?
            .map_err(|error| {
                SmtpError::new(
                    Stage::Connect,
                    format!(
                        "could not connect to SMTP server {}:{}: {error}",
                        settings.host(),
                        settings.port_number()
                    ),
                )
            })?;
        let _ = tcp.set_nodelay(true);

        let secrets = secrets_of(settings);
        let stream = if settings.tls_mode() == TlsMode::ImplicitTls {
            Stream::Tls(Box::new(tls_upgrade(tcp, settings).await?))
        } else {
            Stream::Plain(tcp)
        };
        let mut client = Self {
            stream: BufReader::new(stream),
            settings: settings.clone(),
            extensions: HashMap::new(),
            secrets,
        };

        let greeting = client.read_reply(Stage::Connect).await?;
        if greeting.code != 220 {
            return Err(client.reply_error(Stage::Connect, &greeting, "SMTP greeting refused"));
        }
        client.ehlo().await?;

        if settings.tls_mode() == TlsMode::StartTls {
            if !client.extensions.contains_key("STARTTLS") {
                return Err(SmtpError::permanent(
                    Stage::Connect,
                    format!(
                        "SMTP server {} does not offer STARTTLS, and MAIL_ENCRYPTION=tls \
                         requires it; refusing to continue in plaintext",
                        settings.host()
                    ),
                ));
            }
            client.command(Stage::Connect, "STARTTLS").await?;
            let reply = client.read_reply(Stage::Connect).await?;
            if reply.code != 220 {
                return Err(client.reply_error(Stage::Connect, &reply, "STARTTLS refused"));
            }
            // Any plaintext bytes the server pipelined before the
            // upgrade must not be read as TLS or as a reply. The
            // buffered reader is discarded with the plain stream.
            let plain = match client.stream.into_inner() {
                Stream::Plain(tcp) => tcp,
                Stream::Tls(_) => unreachable!("STARTTLS starts from plaintext"),
            };
            let tls = tls_upgrade(plain, settings).await?;
            client.stream = BufReader::new(Stream::Tls(Box::new(tls)));
            // Extensions from before the upgrade are void (RFC 3207);
            // EHLO again and use only the new list.
            client.extensions.clear();
            client.ehlo().await?;
        }

        client.authenticate().await?;
        Ok(client)
    }

    async fn ehlo(&mut self) -> Result<(), SmtpError> {
        let domain = self.settings.ehlo().to_owned();
        self.command(Stage::Connect, &format!("EHLO {domain}"))
            .await?;
        let reply = self.read_reply(Stage::Connect).await?;
        if reply.code == 250 {
            self.extensions = parse_extensions(&reply.lines);
            return Ok(());
        }
        if matches!(reply.code, 500 | 502 | 504) {
            // A very old server: HELO, and no extensions. STARTTLS
            // and AUTH then fail closed in their own checks.
            self.command(Stage::Connect, &format!("HELO {domain}"))
                .await?;
            let reply = self.read_reply(Stage::Connect).await?;
            if reply.code == 250 {
                self.extensions.clear();
                return Ok(());
            }
            return Err(self.reply_error(Stage::Connect, &reply, "HELO refused"));
        }
        Err(self.reply_error(Stage::Connect, &reply, "EHLO refused"))
    }

    async fn authenticate(&mut self) -> Result<(), SmtpError> {
        let Some(credentials) = self.settings.credentials_ref().cloned() else {
            return Ok(());
        };
        let advertised: Vec<String> = self
            .extensions
            .get("AUTH")
            .map(|value| {
                value
                    .split_whitespace()
                    .map(|m| m.to_ascii_uppercase())
                    .collect()
            })
            .unwrap_or_default();
        if advertised.is_empty() {
            return Err(SmtpError::permanent(
                Stage::Auth,
                "SMTP credentials are configured but the server does not offer AUTH; \
                 refusing to send unauthenticated",
            ));
        }
        let mechanism = match self.settings.auth_mechanism() {
            AuthMechanism::Auto => [
                AuthMechanism::Plain,
                AuthMechanism::Login,
                AuthMechanism::CramMd5,
            ]
            .into_iter()
            .find(|candidate| advertised.iter().any(|m| m == candidate.wire_name()))
            .ok_or_else(|| {
                SmtpError::permanent(
                    Stage::Auth,
                    format!(
                        "SMTP server offers AUTH {} but none of PLAIN, LOGIN, or CRAM-MD5",
                        advertised.join(", ")
                    ),
                )
            })?,
            chosen => {
                if !advertised.iter().any(|m| m == chosen.wire_name()) {
                    return Err(SmtpError::permanent(
                        Stage::Auth,
                        format!(
                            "SMTP server does not offer AUTH {}; it offers {}",
                            chosen.wire_name(),
                            advertised.join(", ")
                        ),
                    ));
                }
                chosen
            }
        };

        let username = credentials.username().to_owned();
        let password = credentials.password().to_owned();
        let engine = base64::engine::general_purpose::STANDARD;
        let reply = match mechanism {
            AuthMechanism::Plain => {
                let initial = engine.encode(format!("\0{username}\0{password}"));
                self.command(Stage::Auth, &format!("AUTH PLAIN {initial}"))
                    .await?;
                let mut reply = self.read_reply(Stage::Auth).await?;
                if reply.code == 334 {
                    self.command(Stage::Auth, &initial).await?;
                    reply = self.read_reply(Stage::Auth).await?;
                }
                reply
            }
            AuthMechanism::Login => {
                self.command(Stage::Auth, "AUTH LOGIN").await?;
                let mut reply = self.read_reply(Stage::Auth).await?;
                if reply.code == 334 {
                    self.command(Stage::Auth, &engine.encode(&username)).await?;
                    reply = self.read_reply(Stage::Auth).await?;
                }
                if reply.code == 334 {
                    self.command(Stage::Auth, &engine.encode(&password)).await?;
                    reply = self.read_reply(Stage::Auth).await?;
                }
                reply
            }
            AuthMechanism::CramMd5 => {
                self.command(Stage::Auth, "AUTH CRAM-MD5").await?;
                let mut reply = self.read_reply(Stage::Auth).await?;
                if reply.code == 334 {
                    let challenge = engine.decode(reply.text().trim()).map_err(|_| {
                        SmtpError::permanent(
                            Stage::Auth,
                            "SMTP server sent an invalid CRAM-MD5 challenge",
                        )
                    })?;
                    let mut mac = <Hmac<Md5> as Mac>::new_from_slice(password.as_bytes())
                        .expect("HMAC accepts any key length");
                    mac.update(&challenge);
                    let digest = hex(&mac.finalize().into_bytes());
                    let response = engine.encode(format!("{username} {digest}"));
                    self.command(Stage::Auth, &response).await?;
                    reply = self.read_reply(Stage::Auth).await?;
                }
                reply
            }
            AuthMechanism::XOAuth2 => {
                let initial =
                    engine.encode(format!("user={username}\x01auth=Bearer {password}\x01\x01"));
                self.command(Stage::Auth, &format!("AUTH XOAUTH2 {initial}"))
                    .await?;
                let mut reply = self.read_reply(Stage::Auth).await?;
                if reply.code == 334 {
                    // The challenge carries a JSON error; an empty
                    // response asks for the final verdict.
                    self.command(Stage::Auth, "").await?;
                    reply = self.read_reply(Stage::Auth).await?;
                }
                reply
            }
            AuthMechanism::Auto => unreachable!("Auto is resolved above"),
        };
        if reply.code == 235 {
            return Ok(());
        }
        Err(self.reply_error(
            Stage::Auth,
            &reply,
            &format!("SMTP authentication ({}) failed", mechanism.wire_name()),
        ))
    }

    /// Send one message. Returns the server's queue id when its
    /// `250` reply names one.
    pub(crate) async fn send(
        &mut self,
        envelope: &Envelope,
        mime: &[u8],
    ) -> Result<Option<String>, SmtpError> {
        if mime.len() > self.settings.message_byte_cap() {
            return Err(SmtpError::permanent(
                Stage::Data,
                format!(
                    "message is {} bytes; the configured cap is {} bytes",
                    mime.len(),
                    self.settings.message_byte_cap()
                ),
            ));
        }
        if let Some(limit) = self
            .extensions
            .get("SIZE")
            .and_then(|value| value.trim().parse::<usize>().ok())
        {
            if limit > 0 && mime.len() > limit {
                return Err(SmtpError::permanent(
                    Stage::Data,
                    format!(
                        "message is {} bytes; the server accepts at most {limit} bytes",
                        mime.len()
                    ),
                ));
            }
        }

        let mut mail_from = format!("MAIL FROM:<{}>", envelope.from());
        if self.extensions.contains_key("SIZE") {
            mail_from.push_str(&format!(" SIZE={}", mime.len()));
        }
        if self.extensions.contains_key("8BITMIME") && mime.iter().any(|b| *b >= 0x80) {
            mail_from.push_str(" BODY=8BITMIME");
        }
        self.command(Stage::Envelope, &mail_from).await?;
        let reply = self.read_reply(Stage::Envelope).await?;
        if reply.code != 250 {
            return Err(self.reply_error(Stage::Envelope, &reply, "MAIL FROM refused"));
        }

        for recipient in envelope.recipients() {
            self.command(Stage::Envelope, &format!("RCPT TO:<{recipient}>"))
                .await?;
            let reply = self.read_reply(Stage::Envelope).await?;
            if !matches!(reply.code, 250 | 251) {
                // Abort the whole message: delivering to a subset
                // silently would lose the rest. RSET leaves the
                // connection clean, but the caller drops it anyway.
                let _ = self.command(Stage::Envelope, "RSET").await;
                let _ = self.read_reply(Stage::Envelope).await;
                return Err(self.reply_error(
                    Stage::Envelope,
                    &reply,
                    &format!("recipient {recipient} refused"),
                ));
            }
        }

        self.command(Stage::Data, "DATA").await?;
        let reply = self.read_reply(Stage::Data).await?;
        if reply.code != 354 {
            return Err(self.reply_error(Stage::Data, &reply, "DATA refused"));
        }
        let stuffed = dot_stuff(mime);
        self.write_all(&stuffed, Stage::Data).await?;
        // From here the server may accept the message even if the
        // reply is lost, so failures are Stage::Accepted and are
        // never retried automatically.
        self.write_all(b".\r\n", Stage::Accepted).await?;
        let reply = self.read_reply(Stage::Accepted).await?;
        if reply.code != 250 {
            return Err(self.reply_error(Stage::Accepted, &reply, "message refused"));
        }
        Ok(queue_id(&reply.text()))
    }

    /// Validate a reused connection and clear any transaction state.
    pub(crate) async fn reset(&mut self) -> Result<(), SmtpError> {
        self.command(Stage::Connect, "RSET").await?;
        let reply = self.read_reply(Stage::Connect).await?;
        if reply.code == 250 {
            Ok(())
        } else {
            Err(self.reply_error(Stage::Connect, &reply, "RSET refused"))
        }
    }

    /// Say goodbye, briefly. Failure is ignored; the socket closes
    /// either way.
    pub(crate) async fn quit(&mut self) {
        let _ = self.command(Stage::Connect, "QUIT").await;
        let _ = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            self.read_reply(Stage::Connect),
        )
        .await;
    }

    async fn command(&mut self, stage: Stage, command: &str) -> Result<(), SmtpError> {
        let mut line = command.as_bytes().to_vec();
        line.extend_from_slice(b"\r\n");
        self.write_all(&line, stage).await
    }

    async fn write_all(&mut self, bytes: &[u8], stage: Stage) -> Result<(), SmtpError> {
        let timeout = self.settings.timeout_duration();
        let stream = self.stream.get_mut();
        tokio::time::timeout(timeout, async {
            stream.write_all(bytes).await?;
            stream.flush().await
        })
        .await
        .map_err(|_| SmtpError::new(stage, "timed out writing to the SMTP server"))?
        .map_err(|error| {
            SmtpError::new(
                stage,
                format!("could not write to the SMTP server: {error}"),
            )
        })
    }

    async fn read_reply(&mut self, stage: Stage) -> Result<Reply, SmtpError> {
        let timeout = self.settings.timeout_duration();
        tokio::time::timeout(timeout, self.read_reply_inner(stage))
            .await
            .map_err(|_| SmtpError::new(stage, "timed out waiting for the SMTP server"))?
    }

    async fn read_reply_inner(&mut self, stage: Stage) -> Result<Reply, SmtpError> {
        let mut code: Option<u16> = None;
        let mut lines = Vec::new();
        loop {
            if lines.len() >= MAX_REPLY_LINES {
                return Err(SmtpError::permanent(
                    stage,
                    "SMTP server sent an endless multiline reply",
                ));
            }
            let line = self.read_line(stage).await?;
            let text = String::from_utf8_lossy(&line).into_owned();
            let bytes = text.as_bytes();
            if bytes.len() < 3 || !bytes[..3].iter().all(u8::is_ascii_digit) {
                return Err(SmtpError::permanent(
                    stage,
                    format!("SMTP server sent a malformed reply: {}", self.scrub(&text)),
                ));
            }
            let line_code: u16 = text[..3].parse().expect("three digits parse");
            match code {
                None => code = Some(line_code),
                Some(first) if first != line_code => {
                    return Err(SmtpError::permanent(
                        stage,
                        "SMTP server changed the reply code mid-reply",
                    ));
                }
                _ => {}
            }
            let separator = bytes.get(3).copied();
            let rest = if text.len() > 4 { &text[4..] } else { "" };
            lines.push(rest.to_owned());
            match separator {
                Some(b'-') => continue,
                Some(b' ') | None => break,
                _ => {
                    return Err(SmtpError::permanent(
                        stage,
                        format!("SMTP server sent a malformed reply: {}", self.scrub(&text)),
                    ));
                }
            }
        }
        Ok(Reply {
            code: code.expect("at least one line was read"),
            lines,
        })
    }

    /// Read one line, capped, so a hostile server cannot grow memory
    /// without bound by never sending a newline.
    async fn read_line(&mut self, stage: Stage) -> Result<Vec<u8>, SmtpError> {
        let mut line = Vec::new();
        loop {
            let available = self.stream.fill_buf().await.map_err(|error| {
                SmtpError::new(
                    stage,
                    format!("could not read from the SMTP server: {error}"),
                )
            })?;
            if available.is_empty() {
                return Err(SmtpError::new(
                    stage,
                    "SMTP server closed the connection unexpectedly",
                ));
            }
            let (chunk, done) = match available.iter().position(|b| *b == b'\n') {
                Some(index) => (&available[..=index], true),
                None => (available, false),
            };
            if line.len() + chunk.len() > MAX_REPLY_LINE {
                return Err(SmtpError::permanent(
                    stage,
                    "SMTP server sent an overlong reply line",
                ));
            }
            line.extend_from_slice(chunk);
            let consumed = chunk.len();
            self.stream.consume(consumed);
            if done {
                break;
            }
        }
        while matches!(line.last(), Some(b'\n' | b'\r')) {
            line.pop();
        }
        Ok(line)
    }

    fn reply_error(&self, stage: Stage, reply: &Reply, context: &str) -> SmtpError {
        SmtpError::reply(stage, reply.code, &self.scrub(&reply.text()), context)
    }

    /// Make server text safe for an error message: credentials out,
    /// control characters out, length capped.
    fn scrub(&self, text: &str) -> String {
        let mut scrubbed = text.to_owned();
        for secret in &self.secrets {
            if !secret.is_empty() {
                scrubbed = scrubbed.replace(secret.as_str(), "[redacted]");
            }
        }
        scrubbed
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .take(200)
            .collect::<String>()
            .trim()
            .to_owned()
    }
}

/// The strings that must never appear in an error or log line: the
/// password and every base64 form it crosses the wire in.
fn secrets_of(settings: &SmtpSettings) -> Vec<String> {
    let Some(credentials) = settings.credentials_ref() else {
        return Vec::new();
    };
    let engine = base64::engine::general_purpose::STANDARD;
    let username = credentials.username();
    let password = credentials.password();
    vec![
        password.to_owned(),
        engine.encode(password),
        engine.encode(format!("\0{username}\0{password}")),
        engine.encode(format!("user={username}\x01auth=Bearer {password}\x01\x01")),
    ]
}

fn parse_extensions(lines: &[String]) -> HashMap<String, String> {
    let mut extensions: HashMap<String, String> = HashMap::new();
    // The first line is the server's greeting name, not an extension.
    for line in lines.iter().skip(1) {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (keyword, value) = match line.split_once([' ', '=']) {
            Some((keyword, value)) => (keyword, value.trim()),
            None => (line, ""),
        };
        let keyword = keyword.to_ascii_uppercase();
        // Some servers split AUTH across two lines; merge those
        // instead of letting the second hide the first.
        if keyword == "AUTH" {
            if let Some(existing) = extensions.get_mut("AUTH") {
                if !value.is_empty() {
                    existing.push(' ');
                    existing.push_str(value);
                }
                continue;
            }
        }
        extensions.insert(keyword, value.to_owned());
    }
    extensions
}

/// Normalize line endings to CRLF and dot-stuff lines that start
/// with a dot, ending with a final CRLF ready for the terminator.
fn dot_stuff(mime: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(mime.len() + 64);
    let mut at_line_start = true;
    let mut index = 0;
    while index < mime.len() {
        let byte = mime[index];
        if at_line_start && byte == b'.' {
            out.push(b'.');
        }
        match byte {
            b'\r' => {
                out.extend_from_slice(b"\r\n");
                if mime.get(index + 1) == Some(&b'\n') {
                    index += 1;
                }
                at_line_start = true;
            }
            b'\n' => {
                out.extend_from_slice(b"\r\n");
                at_line_start = true;
            }
            _ => {
                out.push(byte);
                at_line_start = false;
            }
        }
        index += 1;
    }
    if !at_line_start {
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Best-effort queue id from a `250` reply, such as
/// `2.0.0 Ok: queued as 4XyZ12` or `OK id=abc123`.
fn queue_id(text: &str) -> Option<String> {
    let clean = |token: &str| {
        let token = token.trim_matches(|c: char| matches!(c, '<' | '>' | '"' | '\'' | ','));
        (!token.is_empty()
            && token.len() <= 128
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@')))
        .then(|| token.to_owned())
    };
    if let Some((_, rest)) = text.split_once("queued as ") {
        if let Some(id) = rest.split_whitespace().next().and_then(clean) {
            return Some(id);
        }
    }
    if let Some((_, rest)) = text.split_once("id=") {
        if let Some(id) = rest.split_whitespace().next().and_then(clean) {
            return Some(id);
        }
    }
    None
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn tls_upgrade(
    tcp: TcpStream,
    settings: &SmtpSettings,
) -> Result<TlsStream<TcpStream>, SmtpError> {
    let config = tls_config(settings)?;
    let name = settings
        .tls_name()
        .unwrap_or_else(|| settings.host().trim_matches(['[', ']']))
        .trim_end_matches('.')
        .to_owned();
    let server_name = rustls::pki_types::ServerName::try_from(name.clone()).map_err(|_| {
        SmtpError::config(format!(
            "SMTP host `{}` cannot be a TLS server name; set a TLS server name",
            crate::settings::scrub_for_message(&name)
        ))
    })?;
    let connector = TlsConnector::from(Arc::new(config));
    tokio::time::timeout(
        settings.timeout_duration(),
        connector.connect(server_name, tcp),
    )
    .await
    .map_err(|_| SmtpError::new(Stage::Connect, "timed out during the TLS handshake"))?
    .map_err(|error| {
        SmtpError::permanent(
            Stage::Connect,
            format!("TLS handshake with the SMTP server failed: {error}"),
        )
    })
}

fn tls_config(settings: &SmtpSettings) -> Result<rustls::ClientConfig, SmtpError> {
    // Pin the crypto provider explicitly: feature unification across
    // the workspace can compile rustls with two providers, and the
    // process-global default then cannot pick one. Ring is chosen
    // deliberately over aws-lc-rs so the crate needs no C toolchain;
    // the deprecation is about post-quantum key exchange, which SMTP
    // submission servers do not negotiate yet.
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .expect("TLS 1.2 and 1.3 are always available");
    if settings.verifies_tls() {
        let mut roots = rustls::RootCertStore::empty();
        match settings.tls_ca() {
            Some(pem) => {
                use rustls::pki_types::pem::PemObject as _;
                let mut found = 0;
                for certificate in rustls::pki_types::CertificateDer::pem_slice_iter(pem) {
                    let certificate = certificate.map_err(|error| {
                        SmtpError::config(format!("custom TLS CA bundle is not valid PEM: {error}"))
                    })?;
                    roots.add(certificate).map_err(|error| {
                        SmtpError::config(format!("custom TLS CA certificate is invalid: {error}"))
                    })?;
                    found += 1;
                }
                if found == 0 {
                    return Err(SmtpError::config(
                        "custom TLS CA bundle holds no certificates",
                    ));
                }
            }
            None => {
                roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            }
        }
        Ok(builder.with_root_certificates(roots).with_no_client_auth())
    } else {
        let verifier = AcceptAllVerifier {
            schemes: provider
                .signature_verification_algorithms
                .supported_schemes(),
        };
        Ok(builder
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(verifier))
            .with_no_client_auth())
    }
}

/// Accepts any certificate. Only built when the application turned
/// verification off for a local development server.
#[derive(Debug)]
struct AcceptAllVerifier {
    schemes: Vec<rustls::SignatureScheme>,
}

impl rustls::client::danger::ServerCertVerifier for AcceptAllVerifier {
    fn verify_server_cert(
        &self,
        _end_entity: &rustls::pki_types::CertificateDer<'_>,
        _intermediates: &[rustls::pki_types::CertificateDer<'_>],
        _server_name: &rustls::pki_types::ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn verify_tls13_signature(
        &self,
        _message: &[u8],
        _cert: &rustls::pki_types::CertificateDer<'_>,
        _dss: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        Ok(rustls::client::danger::HandshakeSignatureValid::assertion())
    }

    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.schemes.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dot_stuffing_and_crlf_normalization() {
        assert_eq!(dot_stuff(b"hello\n.world\n"), b"hello\r\n..world\r\n");
        assert_eq!(dot_stuff(b"a\r\nb\rc"), b"a\r\nb\r\nc\r\n");
        assert_eq!(dot_stuff(b""), b"");
        assert_eq!(dot_stuff(b"."), b"..\r\n");
    }

    #[test]
    fn extensions_parse_both_spellings() {
        let lines = vec![
            "mail.example.com greets you".to_owned(),
            "STARTTLS".to_owned(),
            "AUTH PLAIN LOGIN".to_owned(),
            "AUTH=CRAM-MD5".to_owned(),
            "SIZE 35882577".to_owned(),
        ];
        let extensions = parse_extensions(&lines);
        assert!(extensions.contains_key("STARTTLS"));
        assert_eq!(extensions["SIZE"], "35882577");
        assert_eq!(extensions["AUTH"], "PLAIN LOGIN CRAM-MD5");
    }

    #[test]
    fn queue_ids_are_extracted() {
        assert_eq!(
            queue_id("2.0.0 Ok: queued as 4XyZ12").as_deref(),
            Some("4XyZ12")
        );
        assert_eq!(queue_id("OK id=abc-123").as_deref(), Some("abc-123"));
        assert_eq!(queue_id("2.0.0 OK"), None);
    }
}
