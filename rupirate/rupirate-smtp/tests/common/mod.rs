//! A scriptable fake SMTP server for tests: real sockets, real TLS,
//! recorded commands and message data, and knobs for the hostile
//! cases (missing STARTTLS, rejected recipients, echoing secrets).

#![allow(dead_code)]

pub mod certs;

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use hmac::{Hmac, Mac};
use md5::Md5;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio_rustls::TlsAcceptor;

#[derive(Debug, Clone, Default)]
pub struct RecordedData {
    pub mail_from: String,
    pub recipients: Vec<String>,
    pub data: Vec<u8>,
}

#[derive(Debug, Default)]
pub struct State {
    pub connections: usize,
    pub commands: Vec<String>,
    pub messages: Vec<RecordedData>,
    /// AUTH lines exactly as received, for credential assertions.
    pub auth_lines: Vec<String>,
}

#[derive(Clone)]
pub struct ServerConfig {
    pub greeting: String,
    /// Extensions advertised after the EHLO greeting line.
    pub extensions: Vec<String>,
    /// Extensions advertised after a STARTTLS upgrade, when set.
    pub extensions_after_tls: Option<Vec<String>>,
    /// Accept AUTH for this username/password (or XOAUTH2 token).
    pub credentials: Option<(String, String)>,
    /// Recipients to reject with 550.
    pub reject_recipients: Vec<String>,
    /// Reply after the DATA terminator.
    pub data_reply: String,
    /// Wrap the connection in TLS immediately (implicit TLS).
    pub implicit_tls: bool,
    /// Close the connection after this many messages on it, to test
    /// stale-connection recovery. `None` keeps it open.
    pub close_after_messages: Option<usize>,
    /// Raw bytes sent instead of a greeting, for malformed-reply tests.
    pub raw_greeting: Option<Vec<u8>>,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            greeting: "220 fake.example.com ESMTP ready".into(),
            extensions: vec![
                "AUTH PLAIN LOGIN CRAM-MD5 XOAUTH2".into(),
                "SIZE 35882577".into(),
                "8BITMIME".into(),
            ],
            extensions_after_tls: None,
            credentials: None,
            reject_recipients: Vec::new(),
            data_reply: "250 2.0.0 Ok: queued as TESTQUEUE1".into(),
            implicit_tls: false,
            close_after_messages: None,
            raw_greeting: None,
        }
    }
}

pub struct FakeSmtp {
    pub port: u16,
    pub state: Arc<Mutex<State>>,
}

impl FakeSmtp {
    pub async fn start(config: ServerConfig) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        tokio::spawn(async move {
            loop {
                let Ok((socket, _)) = listener.accept().await else {
                    return;
                };
                shared.lock().unwrap().connections += 1;
                let config = config.clone();
                let state = Arc::clone(&shared);
                tokio::spawn(async move {
                    let _ = handle(socket, config, state).await;
                });
            }
        });
        Self { port, state }
    }

    pub fn commands(&self) -> Vec<String> {
        self.state.lock().unwrap().commands.clone()
    }

    pub fn messages(&self) -> Vec<RecordedData> {
        self.state.lock().unwrap().messages.clone()
    }

    pub fn connections(&self) -> usize {
        self.state.lock().unwrap().connections
    }
}

fn tls_acceptor() -> TlsAcceptor {
    use rustls::pki_types::pem::PemObject as _;
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let certs: Vec<_> =
        rustls::pki_types::CertificateDer::pem_slice_iter(certs::SERVER_CERT_PEM.as_bytes())
            .collect::<Result<_, _>>()
            .unwrap();
    let key =
        rustls::pki_types::PrivateKeyDer::from_pem_slice(certs::SERVER_KEY_PEM.as_bytes()).unwrap();
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13, &rustls::version::TLS12])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    TlsAcceptor::from(Arc::new(config))
}

enum ServerStream {
    Plain(TcpStream),
    Tls(Box<tokio_rustls::server::TlsStream<TcpStream>>),
}

impl AsyncRead for ServerStream {
    fn poll_read(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => std::pin::Pin::new(stream).poll_read(cx, buf),
            Self::Tls(stream) => std::pin::Pin::new(stream.as_mut()).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for ServerStream {
    fn poll_write(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        match self.get_mut() {
            Self::Plain(stream) => std::pin::Pin::new(stream).poll_write(cx, buf),
            Self::Tls(stream) => std::pin::Pin::new(stream.as_mut()).poll_write(cx, buf),
        }
    }

    fn poll_flush(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => std::pin::Pin::new(stream).poll_flush(cx),
            Self::Tls(stream) => std::pin::Pin::new(stream.as_mut()).poll_flush(cx),
        }
    }

    fn poll_shutdown(
        self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        match self.get_mut() {
            Self::Plain(stream) => std::pin::Pin::new(stream).poll_shutdown(cx),
            Self::Tls(stream) => std::pin::Pin::new(stream.as_mut()).poll_shutdown(cx),
        }
    }
}

async fn handle(
    socket: TcpStream,
    config: ServerConfig,
    state: Arc<Mutex<State>>,
) -> std::io::Result<()> {
    if config.implicit_tls {
        let stream = tls_acceptor().accept(socket).await?;
        return session(ServerStream::Tls(Box::new(stream)), config, state, true).await;
    }
    session(ServerStream::Plain(socket), config, state, false).await
}

async fn session(
    stream: ServerStream,
    config: ServerConfig,
    state: Arc<Mutex<State>>,
    mut encrypted: bool,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream);
    if let Some(raw) = &config.raw_greeting {
        reader.get_mut().write_all(raw).await?;
        reader.get_mut().flush().await?;
        // Hold the connection so the client reads the garbage.
        tokio::time::sleep(std::time::Duration::from_secs(5)).await;
        return Ok(());
    }
    write_line(&mut reader, &config.greeting).await?;
    let mut current = RecordedData::default();
    let mut messages_on_connection = 0usize;
    loop {
        let Some(line) = read_line(&mut reader).await? else {
            return Ok(());
        };
        let upper = line.to_ascii_uppercase();
        state.lock().unwrap().commands.push(line.clone());
        if upper.starts_with("EHLO") || upper.starts_with("HELO") {
            let extensions = if encrypted {
                config
                    .extensions_after_tls
                    .clone()
                    .unwrap_or_else(|| config.extensions.clone())
            } else {
                config.extensions.clone()
            };
            if extensions.is_empty() {
                write_line(&mut reader, "250 fake.example.com").await?;
            } else {
                write_line(&mut reader, "250-fake.example.com greets you").await?;
                let last = extensions.len() - 1;
                for (index, extension) in extensions.iter().enumerate() {
                    let separator = if index == last { ' ' } else { '-' };
                    write_line(&mut reader, &format!("250{separator}{extension}")).await?;
                }
            }
        } else if upper == "STARTTLS" {
            write_line(&mut reader, "220 2.0.0 Ready to start TLS").await?;
            let plain = match reader.into_inner() {
                ServerStream::Plain(socket) => socket,
                ServerStream::Tls(_) => return Ok(()),
            };
            let stream = tls_acceptor().accept(plain).await?;
            reader = BufReader::new(ServerStream::Tls(Box::new(stream)));
            encrypted = true;
        } else if upper.starts_with("AUTH") {
            if !auth(&mut reader, &line, &config, &state).await? {
                return Ok(());
            }
        } else if upper.starts_with("MAIL FROM:") {
            current = RecordedData {
                mail_from: line.clone(),
                ..Default::default()
            };
            write_line(&mut reader, "250 2.1.0 Ok").await?;
        } else if upper.starts_with("RCPT TO:") {
            let recipient = extract_address(&line);
            if config
                .reject_recipients
                .iter()
                .any(|rejected| rejected.eq_ignore_ascii_case(&recipient))
            {
                write_line(&mut reader, "550 5.1.1 No such user").await?;
            } else {
                current.recipients.push(recipient);
                write_line(&mut reader, "250 2.1.5 Ok").await?;
            }
        } else if upper == "DATA" {
            write_line(&mut reader, "354 End data with <CR><LF>.<CR><LF>").await?;
            let mut data = Vec::new();
            loop {
                let Some(data_line) = read_line(&mut reader).await? else {
                    return Ok(());
                };
                if data_line == "." {
                    break;
                }
                // Undo dot-stuffing.
                let unstuffed = data_line.strip_prefix('.').unwrap_or(&data_line);
                data.extend_from_slice(unstuffed.as_bytes());
                data.extend_from_slice(b"\r\n");
            }
            current.data = data;
            state.lock().unwrap().messages.push(current.clone());
            current = RecordedData::default();
            messages_on_connection += 1;
            write_line(&mut reader, &config.data_reply).await?;
            if config.close_after_messages == Some(messages_on_connection) {
                return Ok(());
            }
        } else if upper == "RSET" || upper == "NOOP" {
            current = RecordedData::default();
            write_line(&mut reader, "250 2.0.0 Ok").await?;
        } else if upper == "QUIT" {
            write_line(&mut reader, "221 2.0.0 Bye").await?;
            return Ok(());
        } else {
            write_line(&mut reader, "502 5.5.2 Command not recognized").await?;
        }
    }
}

async fn auth(
    reader: &mut BufReader<ServerStream>,
    line: &str,
    config: &ServerConfig,
    state: &Arc<Mutex<State>>,
) -> std::io::Result<bool> {
    let engine = base64::engine::general_purpose::STANDARD;
    state.lock().unwrap().auth_lines.push(line.to_owned());
    let parts: Vec<&str> = line.split_whitespace().collect();
    let mechanism = parts
        .get(1)
        .map(|m| m.to_ascii_uppercase())
        .unwrap_or_default();
    let expected = config.credentials.clone();
    let accepted = match mechanism.as_str() {
        "PLAIN" => {
            let initial = match parts.get(2) {
                Some(initial) => (*initial).to_owned(),
                None => {
                    write_line(reader, "334 ").await?;
                    let Some(response) = read_line(reader).await? else {
                        return Ok(false);
                    };
                    state.lock().unwrap().auth_lines.push(response.clone());
                    response
                }
            };
            let decoded = engine.decode(initial.trim()).unwrap_or_default();
            let fields: Vec<&[u8]> = decoded.split(|b| *b == 0).collect();
            match (&expected, fields.as_slice()) {
                (Some((user, pass)), [_, u, p]) => *u == user.as_bytes() && *p == pass.as_bytes(),
                _ => false,
            }
        }
        "LOGIN" => {
            write_line(reader, "334 VXNlcm5hbWU6").await?;
            let Some(user) = read_line(reader).await? else {
                return Ok(false);
            };
            state.lock().unwrap().auth_lines.push(user.clone());
            write_line(reader, "334 UGFzc3dvcmQ6").await?;
            let Some(pass) = read_line(reader).await? else {
                return Ok(false);
            };
            state.lock().unwrap().auth_lines.push(pass.clone());
            match &expected {
                Some((u, p)) => {
                    engine.decode(user.trim()).unwrap_or_default() == u.as_bytes()
                        && engine.decode(pass.trim()).unwrap_or_default() == p.as_bytes()
                }
                None => false,
            }
        }
        "CRAM-MD5" => {
            let challenge = b"<12345.67890@fake.example.com>";
            write_line(reader, &format!("334 {}", engine.encode(challenge))).await?;
            let Some(response) = read_line(reader).await? else {
                return Ok(false);
            };
            state.lock().unwrap().auth_lines.push(response.clone());
            let decoded = engine.decode(response.trim()).unwrap_or_default();
            let text = String::from_utf8_lossy(&decoded).into_owned();
            match (&expected, text.split_once(' ')) {
                (Some((user, pass)), Some((u, digest))) => {
                    let mut mac = <Hmac<Md5> as Mac>::new_from_slice(pass.as_bytes()).unwrap();
                    mac.update(challenge);
                    let expected_digest: String = mac
                        .finalize()
                        .into_bytes()
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect();
                    u == user && digest == expected_digest
                }
                _ => false,
            }
        }
        "XOAUTH2" => {
            let initial = parts.get(2).copied().unwrap_or_default();
            let decoded = engine.decode(initial.trim()).unwrap_or_default();
            let text = String::from_utf8_lossy(&decoded).into_owned();
            let ok = match &expected {
                Some((user, token)) => {
                    text == format!("user={user}\x01auth=Bearer {token}\x01\x01")
                }
                None => false,
            };
            if !ok {
                // Google-style: 334 with a JSON error, then 535 after
                // the client's empty response.
                write_line(
                    reader,
                    &format!("334 {}", engine.encode(r#"{"status":"401"}"#)),
                )
                .await?;
                let Some(response) = read_line(reader).await? else {
                    return Ok(false);
                };
                state.lock().unwrap().auth_lines.push(response);
            }
            ok
        }
        _ => false,
    };
    if accepted {
        write_line(reader, "235 2.7.0 Authentication successful").await?;
    } else {
        // Deliberately echo nothing; a separate hostile test covers
        // servers that echo the password back.
        write_line(reader, "535 5.7.8 Authentication credentials invalid").await?;
    }
    Ok(true)
}

fn extract_address(line: &str) -> String {
    match (line.find('<'), line.find('>')) {
        (Some(start), Some(end)) if end > start => line[start + 1..end].to_owned(),
        _ => line.to_owned(),
    }
}

async fn read_line(reader: &mut BufReader<ServerStream>) -> std::io::Result<Option<String>> {
    let mut line = String::new();
    let read = reader.read_line(&mut line).await?;
    if read == 0 {
        return Ok(None);
    }
    Ok(Some(line.trim_end_matches(['\r', '\n']).to_owned()))
}

async fn write_line(reader: &mut BufReader<ServerStream>, line: &str) -> std::io::Result<()> {
    reader.get_mut().write_all(line.as_bytes()).await?;
    reader.get_mut().write_all(b"\r\n").await?;
    reader.get_mut().flush().await
}
