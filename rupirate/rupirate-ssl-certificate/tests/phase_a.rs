//! Phase A hostile/DX tests (no network, no openssl fixtures).
use rupirate_ssl_certificate::{
    Certificate, Downloader, Error, SslCertificate, MAX_CERTIFICATE_BYTES,
};

#[test]
fn url_scheme_and_backslash_confusion_refused() {
    for url in [
        "ftp://example.com/",
        "gopher://127.0.0.1/",
        "https://example.com\\@evil.com/",
        "https://example.com:0/",
        "https://exa mple.com/",
    ] {
        assert!(SslCertificate::for_url(url).is_err(), "{url}");
    }
    assert!(matches!(
        Downloader::new()
            .for_host_port("example.com", 0)
            .unwrap_err(),
        Error::InvalidUrl(..)
    ));
}

#[test]
fn oversized_inputs_refused_before_parsing() {
    let big = vec![0u8; MAX_CERTIFICATE_BYTES + 1];
    assert!(matches!(
        Certificate::from_der(&big).unwrap_err(),
        Error::TooLarge { .. }
    ));
    assert!(matches!(
        Certificate::all_from_pem(&big).unwrap_err(),
        Error::TooLarge { .. }
    ));
}

#[test]
fn garbage_der_never_panics() {
    // Deterministic pseudo-random garbage of many shapes.
    let mut state = 0x1234_5678u32;
    for len in [1usize, 3, 17, 64, 255, 1024, 8192] {
        let mut buf = vec![0u8; len];
        for byte in &mut buf {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            *byte = (state >> 24) as u8;
        }
        buf[0] = 0x30; // SEQUENCE tag, to get past the first check
        let _ = Certificate::from_der(&buf);
    }
}

#[test]
fn transition_addresses_of_private_hosts_are_blocked() {
    use rupirate_ssl_certificate::{Downloader, Error};
    // NAT64, 6to4, and IPv4-compatible spellings of 127.0.0.1 must
    // hit the SSRF guard, not the network.
    for host in ["64:ff9b::7f00:1", "2002:7f00:1::1", "::7f00:1"] {
        let err = Downloader::new().for_host_port(host, 443).unwrap_err();
        assert!(
            matches!(err, Error::BlockedAddress { .. }),
            "{host}: {err:?}"
        );
    }
    assert!(matches!(
        Downloader::new().for_host_port(":443", 443).unwrap_err(),
        Error::InvalidHost(..) | Error::InvalidUrl(..)
    ));
}

#[test]
fn expiry_math_saturates_and_empty_labels_do_not_match() {
    use rupirate_ssl_certificate::Certificate;
    // Build via a real cert is covered elsewhere; here the public
    // fields are driven to extremes a hostile caller could set.
    let pem = include_str!("fixtures-leaf.pem");
    let mut cert = Certificate::from_pem(pem.as_bytes()).unwrap();
    cert.not_after = i64::MAX;
    cert.not_before = i64::MIN;
    assert!(cert.days_until_expiry_at(i64::MIN) > 0);
    assert!(cert.lifespan_in_days() > 0);
    assert!(cert.expires_within(std::time::Duration::MAX));
    assert!(!cert.matches_domain(".example.com"));
    assert!(!cert.matches_domain("example..com"));
}
