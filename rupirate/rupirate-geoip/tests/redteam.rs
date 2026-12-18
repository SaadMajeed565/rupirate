mod common;

use std::net::IpAddr;
use std::sync::Arc;

use rupirate_geoip::drivers::{GeoIpDriver, IpApi, Ipinfo};
use rupirate_geoip::{
    ApiKey, FakeDriver, GeoIp, GeoIpConfig, GeoIpError, GeoIpFake, MaxMindUpdater, ProviderAnswer,
};

fn ip(text: &str) -> IpAddr {
    text.parse().expect("test ip")
}

#[tokio::test]
async fn api_key_never_leaks() {
    let key = ApiKey::new("super-secret-key-123").expect("key");
    assert!(!format!("{key:?}").contains("super-secret"));

    let fake = Arc::new(GeoIpFake::new());
    fake.queue_status(401);
    let driver = IpApi::pro(key).with_transport(fake.clone());
    let error = driver.lookup(ip("1.2.3.4")).await.expect_err("refused");
    assert_eq!(error, GeoIpError::InvalidApiKey);
    assert!(!error.to_string().contains("super-secret"));
    let sent = fake.sent();
    assert!(!sent[0].url().contains("super-secret"));
    assert!(!format!("{:?}", sent[0]).contains("super-secret"));
    assert!(sent[0].url().contains("key=[redacted]"));
}

#[tokio::test]
async fn hostile_provider_answers_are_contained() {
    let fake = Arc::new(GeoIpFake::new());
    let driver = IpApi::free().with_transport(fake.clone());

    // Oversized body.
    fake.queue([Ok(ProviderAnswer {
        status: 200,
        retry_after_seconds: None,
        body: vec![b'x'; 200_000],
    })]);
    assert_eq!(
        driver.lookup(ip("1.2.3.4")).await.err(),
        Some(GeoIpError::MalformedResponse)
    );

    // Non-JSON and non-object JSON.
    fake.queue_json("<html>not json</html>");
    assert_eq!(
        driver.lookup(ip("1.2.3.4")).await.err(),
        Some(GeoIpError::MalformedResponse)
    );
    fake.queue_json(r#"["array","not","object"]"#);
    assert_eq!(
        driver.lookup(ip("1.2.3.4")).await.err(),
        Some(GeoIpError::MalformedResponse)
    );

    // Redirects and server errors are unavailable, never followed.
    for status in [301, 302, 500, 503] {
        fake.queue_status(status);
        assert_eq!(
            driver.lookup(ip("1.2.3.4")).await.err(),
            Some(GeoIpError::Unavailable),
            "status {status}"
        );
    }

    // Rate limiting carries the provider's retry hint.
    fake.queue([Ok(ProviderAnswer {
        status: 429,
        retry_after_seconds: Some(60),
        body: Vec::new(),
    })]);
    assert_eq!(
        driver.lookup(ip("1.2.3.4")).await.err(),
        Some(GeoIpError::RateLimited {
            retry_after_seconds: Some(60)
        })
    );

    // Garbage fields degrade to missing fields, never stored.
    let long = "x".repeat(5_000);
    fake.queue_json(format!(
        r#"{{"status":"success","countryCode":"P1","country":"Bad\u0007Country","city":"{long}","lat":999.0,"lon":-999.0,"timezone":"Not A Zone!"}}"#
    ));
    let location = driver.lookup(ip("1.2.3.4")).await.expect("degraded");
    assert_eq!(location.country_code, None);
    assert_eq!(location.country, None);
    assert_eq!(location.city, None);
    assert_eq!(location.latitude, None);
    assert_eq!(location.longitude, None);
    assert_eq!(location.timezone, None);
}

#[tokio::test]
async fn provider_error_messages_are_sanitized() {
    let fake = Arc::new(GeoIpFake::new());
    let driver = Ipinfo::new(None).with_transport(fake.clone());
    let nasty = format!("bad\u{7}message{}", "x".repeat(1_000));
    fake.queue_json(serde_json::json!({"error": {"title": "Nope", "message": nasty}}).to_string());
    match driver.lookup(ip("1.2.3.4")).await.err() {
        Some(GeoIpError::Provider { message }) => {
            assert!(message.len() <= 200);
            assert!(!message.chars().any(char::is_control));
        }
        other => panic!("expected provider error, got {other:?}"),
    }
}

#[tokio::test]
async fn cache_is_bounded_and_negative_answers_expire() {
    let fake = Arc::new(FakeDriver::new());
    for n in 0..20u8 {
        fake.insert_country(ip(&format!("1.2.3.{n}")), "PK", "Pakistan");
    }
    let config = GeoIpConfig {
        cache_capacity: 5,
        ..GeoIpConfig::default()
    };
    let geoip = GeoIp::with_driver(Some(fake.clone()), config);
    for n in 0..20u8 {
        geoip
            .lookup(ip(&format!("1.2.3.{n}")))
            .await
            .expect("lookup");
    }
    assert!(geoip.cache_stats().entries <= 5);

    // Not-found answers are cached too, so a missing address does
    // not hammer the provider.
    let asked_before = fake.asked().len();
    for _ in 0..3 {
        assert!(matches!(
            geoip.lookup(ip("9.9.9.9")).await,
            Err(GeoIpError::NotFound { .. })
        ));
    }
    assert_eq!(fake.asked().len(), asked_before + 1);
}

#[tokio::test]
async fn updater_installs_verified_database_atomically() {
    let directory =
        std::env::temp_dir().join(format!("rupirate-geoip-test-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("GeoLite2-City.mmdb");
    std::fs::write(&path, b"old database").expect("seed old file");

    let fake = Arc::new(GeoIpFake::new());
    let archive = common::tar_gz(&[
        (
            "GeoLite2-City_20261215/GeoLite2-City.mmdb",
            &common::synthetic_mmdb("GeoLite2-City"),
        ),
        ("GeoLite2-City_20261215/LICENSE.txt", b"license"),
    ]);
    fake.queue([Ok(ProviderAnswer {
        status: 200,
        retry_after_seconds: None,
        body: archive,
    })]);
    let updater = MaxMindUpdater::new(
        ApiKey::new("license-key-123").expect("key"),
        "GeoLite2-City",
    )
    .expect("updater")
    .with_transport(fake.clone());
    let info = updater.update(&path).await.expect("update");
    assert_eq!(info.database_type, "GeoLite2-City");
    let sent = fake.sent();
    assert!(!sent[0].url().contains("license-key-123"));
    let driver = rupirate_geoip::drivers::MaxMind::open(&path).expect("open updated");
    let location = driver.lookup(ip("1.2.3.4")).await.expect("lookup");
    assert_eq!(location.city.as_deref(), Some("Karachi"));
    std::fs::remove_dir_all(&directory).ok();
}

#[tokio::test]
async fn updater_refuses_hostile_archives_and_keeps_old_file() {
    let directory =
        std::env::temp_dir().join(format!("rupirate-geoip-hostile-{}", std::process::id()));
    std::fs::create_dir_all(&directory).expect("temp dir");
    let path = directory.join("GeoLite2-City.mmdb");
    std::fs::write(&path, b"old database").expect("seed old file");

    let cases: Vec<Vec<u8>> = vec![
        // Path traversal entry name.
        common::tar_gz_traversal(&common::synthetic_mmdb("GeoLite2-City")),
        // Two databases.
        common::tar_gz(&[
            (
                "a/GeoLite2-City.mmdb",
                &common::synthetic_mmdb("GeoLite2-City"),
            ),
            (
                "b/GeoLite2-City.mmdb",
                &common::synthetic_mmdb("GeoLite2-City"),
            ),
        ]),
        // Wrong edition family.
        common::tar_gz(&[(
            "GeoLite2-Country.mmdb",
            &common::synthetic_mmdb("GeoLite2-Country"),
        )]),
        // Not a database at all.
        common::tar_gz(&[("GeoLite2-City.mmdb", b"garbage bytes")]),
        // Not an archive.
        b"plain text, not gzip".to_vec(),
    ];
    for archive in cases {
        let fake = Arc::new(GeoIpFake::new());
        fake.queue([Ok(ProviderAnswer {
            status: 200,
            retry_after_seconds: None,
            body: archive,
        })]);
        let updater = MaxMindUpdater::new(
            ApiKey::new("license-key-123").expect("key"),
            "GeoLite2-City",
        )
        .expect("updater")
        .with_transport(fake);
        assert!(updater.update(&path).await.is_err());
        assert_eq!(
            std::fs::read(&path).expect("old file intact"),
            b"old database"
        );
    }

    // Rejected license key and unknown edition.
    let fake = Arc::new(GeoIpFake::new());
    fake.queue_status(401);
    let updater = MaxMindUpdater::new(ApiKey::new("bad-key").expect("key"), "GeoLite2-City")
        .expect("updater")
        .with_transport(fake);
    assert_eq!(
        updater.update(&path).await.err(),
        Some(GeoIpError::InvalidApiKey)
    );
    assert!(MaxMindUpdater::new(ApiKey::new("key").expect("key"), "../../etc/passwd").is_err());
    std::fs::remove_dir_all(&directory).ok();
}
