use rupirate_ssl_certificate::SslCertificate;
#[test]
fn huge_timeout_does_not_panic() {
    let r = SslCertificate::download()
        .timeout(std::time::Duration::MAX)
        .for_host("8.8.8.8");
    assert!(r.is_err());
}
