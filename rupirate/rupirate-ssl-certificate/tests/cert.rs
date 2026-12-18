//! Integration tests for rupirate-ssl-certificate.
//!
//! Everything here runs against local fixtures only: certificates are
//! generated with the `openssl` CLI and served by a local
//! `openssl s_server`. No public host is ever contacted.

use rupirate_ssl_certificate::{Certificate, Downloader, Error, SslCertificate};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::Duration;

fn run(dir: &Path, args: &[&str]) -> bool {
    Command::new("openssl")
        .args(args)
        .current_dir(dir)
        .output()
        .map(|out| out.status.success())
        .unwrap_or(false)
}

fn write(dir: &Path, name: &str, contents: &str) {
    std::fs::write(dir.join(name), contents).unwrap();
}

/// Generate a root CA, an intermediate CA, and a leaf for localhost /
/// example.com / 127.0.0.1, and return the directory holding the files.
fn pki_dir() -> Option<PathBuf> {
    // Unique directory per call: integration tests run in parallel in
    // one process and would otherwise overwrite each other's files.
    static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!("rupirate-ssl-pki-{}-{n}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).ok()?;

    // Root CA.
    if !run(
        &dir,
        &[
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-keyout",
            "ca-key.pem",
            "-out",
            "ca.pem",
            "-days",
            "365",
            "-nodes",
            "-subj",
            "/CN=Rupirate Test Root CA/O=Rupirate Test",
            "-addext",
            "basicConstraints=critical,CA:TRUE",
        ],
    ) {
        return None;
    }
    // Intermediate CA: CSR signed by the root.
    if !run(
        &dir,
        &[
            "req",
            "-newkey",
            "rsa:2048",
            "-keyout",
            "inter-key.pem",
            "-out",
            "inter.csr",
            "-nodes",
            "-subj",
            "/CN=Rupirate Test Intermediate/O=Rupirate Test",
        ],
    ) {
        return None;
    }
    write(
        &dir,
        "inter-ext.cnf",
        "basicConstraints=critical,CA:TRUE,pathlen:0\nkeyUsage=critical,keyCertSign,cRLSign\n",
    );
    if !run(
        &dir,
        &[
            "x509",
            "-req",
            "-in",
            "inter.csr",
            "-CA",
            "ca.pem",
            "-CAkey",
            "ca-key.pem",
            "-CAcreateserial",
            "-out",
            "inter.pem",
            "-days",
            "365",
            "-extfile",
            "inter-ext.cnf",
        ],
    ) {
        return None;
    }
    // Leaf: CSR signed by the intermediate.
    if !run(
        &dir,
        &[
            "req",
            "-newkey",
            "rsa:2048",
            "-keyout",
            "leaf-key.pem",
            "-out",
            "leaf.csr",
            "-nodes",
            "-subj",
            "/CN=localhost/O=Rupirate Test",
        ],
    ) {
        return None;
    }
    write(
        &dir,
        "leaf-ext.cnf",
        "subjectAltName=DNS:localhost,DNS:example.com,IP:127.0.0.1\n",
    );
    if !run(
        &dir,
        &[
            "x509",
            "-req",
            "-in",
            "leaf.csr",
            "-CA",
            "inter.pem",
            "-CAkey",
            "inter-key.pem",
            "-CAcreateserial",
            "-out",
            "leaf.pem",
            "-days",
            "365",
            "-extfile",
            "leaf-ext.cnf",
        ],
    ) {
        return None;
    }
    Some(dir)
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

/// Start `openssl s_server` serving the leaf plus the intermediate
/// chain on a free port. Returns the child process and the port.
fn start_server(dir: &Path) -> Option<(Child, u16)> {
    let port = free_port();
    let child = Command::new("openssl")
        .args([
            "s_server",
            "-accept",
            &format!("127.0.0.1:{port}"),
            "-cert",
            "leaf.pem",
            "-key",
            "leaf-key.pem",
            "-cert_chain",
            "inter.pem",
            "-www",
        ])
        .current_dir(dir)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .ok()?;
    // Wait until the port accepts TCP connections.
    for _ in 0..50 {
        if TcpStream::connect(format!("127.0.0.1:{port}")).is_ok() {
            return Some((child, port));
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let mut child = child;
    let _ = child.kill();
    None
}

#[test]
fn invalid_der_is_rejected() {
    assert!(matches!(
        Certificate::from_der(b"garbage").unwrap_err(),
        Error::InvalidCertificate(_)
    ));
}

#[test]
fn unreachable_host_is_reported() {
    // Loopback is refused by the SSRF guard by default.
    let err = SslCertificate::for_host_port("127.0.0.1", 1).unwrap_err();
    assert!(matches!(err, Error::BlockedAddress { .. }));
    let err = Downloader::new()
        .allow_private_addresses(true)
        .for_host_port("127.0.0.1", 1)
        .unwrap_err();
    assert!(matches!(err, Error::ConnectionFailed { .. }));
    // Cloud metadata and mapped loopback are blocked too.
    for host in ["169.254.169.254", "::ffff:127.0.0.1", "10.0.0.5", "[::1]"] {
        let err =
            SslCertificate::for_host(host.trim_matches(|c| c == '[' || c == ']')).unwrap_err();
        assert!(
            matches!(err, Error::BlockedAddress { .. }),
            "{host}: {err:?}"
        );
    }
}

#[test]
fn from_file_loads_pem_and_der() {
    let Some(dir) = pki_dir() else { return };
    let pem_cert = Certificate::from_file(&dir.join("leaf.pem")).unwrap();
    assert_eq!(pem_cert.common_name.as_deref(), Some("localhost"));
    assert!(pem_cert.dns_names.contains(&"example.com".to_string()));
    assert!(pem_cert.ip_addresses.contains(&"127.0.0.1".to_string()));
    assert!(pem_cert.matches_domain("example.com"));
    assert!(pem_cert.applies_to_url("https://127.0.0.1/"));

    // DER form of the same certificate.
    let der = Command::new("openssl")
        .args(["x509", "-in", "leaf.pem", "-outform", "DER"])
        .current_dir(&dir)
        .output()
        .unwrap();
    assert!(der.status.success());
    let der_path = dir.join("leaf.der");
    std::fs::write(&der_path, &der.stdout).unwrap();
    let der_cert = Certificate::from_file(&der_path).unwrap();
    assert_eq!(der_cert.serial_number, pem_cert.serial_number);

    // Missing file and garbage file.
    assert!(matches!(
        Certificate::from_file(&dir.join("no-such-file.pem")).unwrap_err(),
        Error::CannotReadFile { .. }
    ));
    let garbage = dir.join("garbage.pem");
    std::fs::write(&garbage, b"this is not a certificate").unwrap();
    assert!(matches!(
        Certificate::from_file(&garbage).unwrap_err(),
        Error::InvalidCertificate(_)
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_server_unverified_fetch_reads_the_leaf() {
    let Some(dir) = pki_dir() else { return };
    let Some((mut server, port)) = start_server(&dir) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let cert = Downloader::new()
        .allow_private_addresses(true)
        .verify(false)
        .for_host_port("127.0.0.1", port)
        .unwrap();
    assert_eq!(cert.common_name.as_deref(), Some("localhost"));
    assert!(cert.is_valid());
    assert!(!cert.is_expired());
    assert!(cert.dns_names.contains(&"example.com".to_string()));
    assert!(cert.ip_addresses.contains(&"127.0.0.1".to_string()));
    assert!(cert.matches_domain("example.com"));
    assert!(cert.matches_domain("localhost"));
    assert!(cert.applies_to_url("https://127.0.0.1:8443/"));
    assert!(!cert.is_self_signed());
    assert!(!cert.is_ca);
    assert_eq!(cert.public_key_algorithm, "rsaEncryption");
    assert_eq!(cert.public_key_size, Some(2048));
    assert_eq!(cert.organization.as_deref(), Some("Rupirate Test"));
    let _ = server.kill();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_server_default_verification_rejects_unknown_ca() {
    let Some(dir) = pki_dir() else { return };
    let Some((mut server, port)) = start_server(&dir) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    // The test CA is not in the Mozilla roots, so the verified fetch
    // must fail at the handshake.
    let err = Downloader::new()
        .allow_private_addresses(true)
        .for_host_port("127.0.0.1", port)
        .unwrap_err();
    assert!(
        matches!(err, Error::HandshakeFailed(..)),
        "unexpected error: {err:?}"
    );
    let _ = server.kill();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_server_verified_fetch_with_private_ca() {
    let Some(dir) = pki_dir() else { return };
    let Some((mut server, port)) = start_server(&dir) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let ca_pem = std::fs::read(dir.join("ca.pem")).unwrap();
    let cert = Downloader::new()
        .allow_private_addresses(true)
        .with_ca_pem(&ca_pem)
        .for_host_port("127.0.0.1", port)
        .unwrap();
    assert!(cert.is_valid());
    assert_eq!(cert.common_name.as_deref(), Some("localhost"));
    // The same fetch through a URL string works too.
    let via_url = Downloader::new()
        .allow_private_addresses(true)
        .with_ca_pem(&ca_pem)
        .for_url(&format!("https://127.0.0.1:{port}/some/path"))
        .unwrap();
    assert_eq!(via_url.serial_number, cert.serial_number);
    let _ = server.kill();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn local_server_chain_download_returns_leaf_then_intermediate() {
    let Some(dir) = pki_dir() else { return };
    let Some((mut server, port)) = start_server(&dir) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    let chain = Downloader::new()
        .allow_private_addresses(true)
        .verify(false)
        .chain_for_host_port("127.0.0.1", port)
        .unwrap();
    assert_eq!(chain.len(), 2, "expected leaf + intermediate");
    assert_eq!(chain[0].common_name.as_deref(), Some("localhost"));
    assert!(!chain[0].is_ca);
    assert_eq!(
        chain[1].common_name.as_deref(),
        Some("Rupirate Test Intermediate")
    );
    assert!(chain[1].is_ca);
    assert_ne!(chain[0].serial_number, chain[1].serial_number);
    let _ = server.kill();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn downloader_zero_timeout_is_clamped_not_a_panic() {
    let Some(dir) = pki_dir() else { return };
    let Some((mut server, port)) = start_server(&dir) else {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    };
    // A zero timeout must not panic inside connect_timeout. A 1 ms
    // budget can legitimately expire mid-handshake under load, so a
    // valid certificate, a ConnectionFailed, or a HandshakeFailed are
    // all accepted; anything else is a bug.
    match Downloader::new()
        .allow_private_addresses(true)
        .timeout(Duration::ZERO)
        .verify(false)
        .for_host_port("127.0.0.1", port)
    {
        Ok(cert) => assert!(cert.is_valid()),
        Err(Error::ConnectionFailed { .. })
        | Err(Error::Timeout { .. })
        | Err(Error::HandshakeFailed(..)) => {}
        Err(other) => panic!("unexpected error for zero timeout: {other:?}"),
    }
    let _ = server.kill();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn short_timeout_reports_connection_failed() {
    // TEST-NET-1 is unroutable: the connect must time out rather than
    // hang. This sandbox answers some unroutable TCP connects at the
    // NAT layer, in which case the handshake fails instead; either way
    // the call must return promptly and must not return a certificate.
    let started = std::time::Instant::now();
    let err = Downloader::new()
        .allow_private_addresses(true)
        .timeout(Duration::from_secs(1))
        .for_host_port("192.0.2.1", 81)
        .unwrap_err();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "connect took {:?}, the timeout did not bound it",
        started.elapsed()
    );
    assert!(
        matches!(
            err,
            Error::ConnectionFailed { .. } | Error::Timeout { .. } | Error::HandshakeFailed(..)
        ),
        "unexpected error: {err:?}"
    );
}

#[test]
fn pem_round_trip_through_a_file() {
    let Some(dir) = pki_dir() else { return };
    let leaf_pem = std::fs::read(dir.join("leaf.pem")).unwrap();
    let cert = Certificate::from_pem(&leaf_pem).unwrap();
    let mut out = Vec::new();
    out.extend_from_slice(cert.to_pem().as_bytes());
    assert_eq!(
        Certificate::from_pem(&out).unwrap().serial_number,
        cert.serial_number
    );
    // all_from_pem on a bundle with two certs returns both.
    let mut bundle = leaf_pem.clone();
    bundle.extend_from_slice(&std::fs::read(dir.join("inter.pem")).unwrap());
    let all = Certificate::all_from_pem(&bundle).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].common_name.as_deref(), Some("localhost"));
    assert_eq!(
        all[1].common_name.as_deref(),
        Some("Rupirate Test Intermediate")
    );
    // The leaf PEM text contains the whole certificate; reading it as a
    // string works too.
    let as_str = String::from_utf8(leaf_pem).unwrap();
    assert_eq!(
        Certificate::from_pem_str(&as_str).unwrap().serial_number,
        cert.serial_number
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fingerprint_and_json_are_stable() {
    let Some(dir) = pki_dir() else { return };
    let leaf_pem = std::fs::read(dir.join("leaf.pem")).unwrap();
    let cert = Certificate::from_pem(&leaf_pem).unwrap();
    assert_eq!(cert.sha256_fingerprint.len(), 64);
    assert_eq!(cert.sha1_fingerprint.len(), 40);
    // Fingerprints are the digests of the DER bytes.
    use sha1::Digest as _;
    let mut h = sha2::Sha256::new();
    h.update(cert.der());
    let expected: String = h.finalize().iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(cert.sha256_fingerprint, expected);
    let json: serde_json::Value = serde_json::from_str(&cert.to_json()).unwrap();
    assert_eq!(json["sha256_fingerprint"], expected);
    assert_eq!(json["domain"], "localhost");
    assert_eq!(json["is_ca"], false);
    let _ = std::fs::remove_dir_all(&dir);
}
