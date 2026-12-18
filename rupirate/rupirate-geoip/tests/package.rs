mod common;

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::sync::Arc;

use rupirate_geoip::drivers::{GeoIpDriver, IpApi, IpapiCo, Ipinfo, MaxMind};
use rupirate_geoip::{
    classify, parse_ip, ApiKey, FakeDriver, GeoIp, GeoIpConfig, GeoIpError, GeoIpFake, IpClass,
    LocationSource,
};

fn ip(text: &str) -> IpAddr {
    text.parse().expect("test ip")
}

#[test]
fn classification_covers_the_ranges() {
    let cases = [
        ("8.8.8.8", IpClass::Public),
        ("203.0.113.5", IpClass::Reserved),
        ("192.168.1.1", IpClass::Private),
        ("10.0.0.5", IpClass::Private),
        ("172.16.0.9", IpClass::Private),
        ("100.64.1.1", IpClass::Shared),
        ("127.0.0.1", IpClass::Loopback),
        ("169.254.1.1", IpClass::LinkLocal),
        ("224.0.0.1", IpClass::Multicast),
        ("0.0.0.0", IpClass::Unspecified),
        ("255.255.255.255", IpClass::Broadcast),
        ("198.18.0.1", IpClass::Reserved),
        ("::1", IpClass::Loopback),
        ("fe80::1", IpClass::LinkLocal),
        ("fd00::1", IpClass::Private),
        ("ff02::1", IpClass::Multicast),
        ("2001:db8::1", IpClass::Reserved),
        ("2606:4700:4700::1111", IpClass::Public),
        ("::ffff:192.168.0.1", IpClass::Private),
        ("::ffff:8.8.8.8", IpClass::Public),
    ];
    for (text, expected) in cases {
        assert_eq!(classify(ip(text)), expected, "{text}");
    }
}

#[test]
fn parsing_is_strict_and_normalizes() {
    assert_eq!(
        parse_ip("::ffff:203.0.113.5").expect("mapped"),
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, 5))
    );
    assert_eq!(
        parse_ip("[2606:4700:4700::1111]").expect("bracketed"),
        IpAddr::V6("2606:4700:4700::1111".parse::<Ipv6Addr>().expect("v6"))
    );
    for bad in [
        "",
        "example.com",
        "203.0.113.999",
        "203.0.113",
        "0203.0.113.5",
        "fe80::1%eth0",
        "203.0.113.5/32",
        "203.0.113.5:80",
    ] {
        assert!(
            matches!(parse_ip(bad), Err(GeoIpError::InvalidIp(_))),
            "{bad}"
        );
    }
}

#[tokio::test]
async fn ip_api_driver_parses_success_and_failure() {
    let fake = Arc::new(GeoIpFake::new());
    fake.queue_json(
        r#"{"status":"success","country":"Pakistan","countryCode":"PK","region":"SD","regionName":"Sindh","city":"Karachi","zip":"75500","lat":24.8608,"lon":67.0011,"timezone":"Asia/Karachi","isp":"Example ISP","org":"Example Org","as":"AS12345 Example"}"#,
    );
    let driver = IpApi::free().with_transport(fake.clone());
    let location = driver.lookup(ip("1.2.3.4")).await.expect("lookup");
    assert_eq!(location.country_code.as_deref(), Some("PK"));
    assert_eq!(location.city.as_deref(), Some("Karachi"));
    assert_eq!(location.asn, Some(12345));
    assert_eq!(location.timezone.as_deref(), Some("Asia/Karachi"));
    assert!(fake.sent()[0]
        .url()
        .starts_with("http://ip-api.com/json/1.2.3.4"));

    fake.queue_json(r#"{"status":"fail","message":"reserved range"}"#);
    assert_eq!(
        driver.lookup(ip("1.2.3.5")).await.err(),
        Some(GeoIpError::NotFound { ip: ip("1.2.3.5") })
    );
}

#[tokio::test]
async fn ipinfo_driver_uses_header_auth_and_parses_org() {
    let fake = Arc::new(GeoIpFake::new());
    fake.queue_json(
        r#"{"ip":"1.2.3.4","city":"Karachi","region":"Sindh","country":"PK","loc":"24.8608,67.0011","org":"AS12345 Example Org","postal":"75500","timezone":"Asia/Karachi"}"#,
    );
    let driver =
        Ipinfo::new(Some(ApiKey::new("test-token").expect("key"))).with_transport(fake.clone());
    let location = driver.lookup(ip("1.2.3.4")).await.expect("lookup");
    assert_eq!(location.country_code.as_deref(), Some("PK"));
    assert_eq!(location.latitude, Some(24.8608));
    assert_eq!(location.asn, Some(12345));
    assert_eq!(location.organization.as_deref(), Some("Example Org"));
    let sent = fake.sent();
    assert!(!sent[0].url().contains("test-token"));
    assert!(!format!("{:?}", sent[0]).contains("test-token"));

    fake.queue_json(r#"{"ip":"192.168.1.1","bogon":true}"#);
    assert_eq!(
        driver.lookup(ip("1.2.3.6")).await.err(),
        Some(GeoIpError::NotFound { ip: ip("1.2.3.6") })
    );
}

#[tokio::test]
async fn ipapi_driver_parses_and_maps_errors() {
    let fake = Arc::new(GeoIpFake::new());
    fake.queue_json(
        r#"{"ip":"1.2.3.4","city":"Karachi","region":"Sindh","region_code":"SD","country_code":"PK","country_name":"Pakistan","continent_code":"AS","in_eu":false,"postal":"75500","latitude":24.8608,"longitude":67.0011,"timezone":"Asia/Karachi","org":"Example Org","asn":"AS12345"}"#,
    );
    let driver = IpapiCo::new(None).with_transport(fake.clone());
    let location = driver.lookup(ip("1.2.3.4")).await.expect("lookup");
    assert_eq!(location.continent_code.as_deref(), Some("AS"));
    assert_eq!(location.is_eu, Some(false));
    assert_eq!(location.asn, Some(12345));

    fake.queue_json(r#"{"error":true,"reason":"Reserved IP Address"}"#);
    assert_eq!(
        driver.lookup(ip("1.2.3.7")).await.err(),
        Some(GeoIpError::NotFound { ip: ip("1.2.3.7") })
    );
}

#[tokio::test]
async fn maxmind_driver_reads_synthetic_database() {
    let driver =
        MaxMind::from_bytes(common::synthetic_mmdb("GeoLite2-City")).expect("open database");
    let info = driver.info();
    assert_eq!(info.database_type, "GeoLite2-City");
    assert_eq!(info.ip_version, 4);
    let location = driver.lookup(ip("1.2.3.4")).await.expect("lookup");
    assert_eq!(location.country_code.as_deref(), Some("PK"));
    assert_eq!(location.country.as_deref(), Some("Pakistan"));
    assert_eq!(location.city.as_deref(), Some("Karachi"));
    assert_eq!(location.region.as_deref(), Some("Sindh"));
    assert_eq!(location.continent_code.as_deref(), Some("AS"));
    assert_eq!(location.timezone.as_deref(), Some("Asia/Karachi"));
    assert_eq!(location.accuracy_radius_km, Some(50));
    assert_eq!(
        driver.lookup(ip("200.1.1.1")).await.err(),
        Some(GeoIpError::NotFound {
            ip: ip("200.1.1.1")
        })
    );
    assert!(MaxMind::from_bytes(b"not a database".to_vec()).is_err());
}

#[tokio::test]
async fn geoip_caches_and_answers_non_public_locally() {
    let fake = Arc::new(FakeDriver::new());
    fake.insert_country(ip("1.2.3.4"), "PK", "Pakistan");
    let config = GeoIpConfig {
        fallback_country_code: "US".to_owned(),
        ..GeoIpConfig::default()
    };
    let geoip = GeoIp::with_driver(Some(fake.clone()), config);

    let first = geoip.lookup(ip("1.2.3.4")).await.expect("first");
    assert_eq!(first.source, LocationSource::Driver);
    let second = geoip.lookup(ip("::ffff:1.2.3.4")).await.expect("cached");
    assert_eq!(second.source, LocationSource::Cache);
    assert_eq!(fake.asked().len(), 1);
    assert_eq!(geoip.cache_stats().hits, 1);

    // Private addresses never reach the driver.
    let private = geoip.lookup(ip("192.168.1.10")).await.expect("private");
    assert_eq!(private.class, IpClass::Private);
    assert_eq!(private.source, LocationSource::NonPublic);
    assert_eq!(private.country_code.as_deref(), Some("US"));
    assert_eq!(fake.asked().len(), 1);

    // Fail-open locate answers the fallback on provider failure.
    fake.insert_error(ip("5.6.7.8"), GeoIpError::Unavailable);
    let located = geoip.locate(ip("5.6.7.8")).await;
    assert_eq!(located.source, LocationSource::Fallback);
    assert_eq!(located.country_code.as_deref(), Some("US"));
    assert_eq!(
        geoip.lookup(ip("5.6.7.8")).await.err(),
        Some(GeoIpError::Unavailable)
    );
}

#[test]
fn configuration_validation_fails_closed() {
    // No driver: builds, lookups refuse.
    let geoip = GeoIp::from_config(&GeoIpConfig::default()).expect("unconfigured builds");
    assert_eq!(geoip.driver_name(), None);

    for config in [
        GeoIpConfig {
            driver: "unknown".to_owned(),
            ..GeoIpConfig::default()
        },
        GeoIpConfig {
            driver: "maxmind".to_owned(),
            ..GeoIpConfig::default()
        },
        GeoIpConfig {
            driver: "maxmind".to_owned(),
            maxmind_path: "/nonexistent/geoip.mmdb".to_owned(),
            ..GeoIpConfig::default()
        },
        GeoIpConfig {
            timeout_seconds: 0,
            ..GeoIpConfig::default()
        },
        GeoIpConfig {
            fallback_country_code: "USA".to_owned(),
            ..GeoIpConfig::default()
        },
        GeoIpConfig {
            driver: "ipinfo".to_owned(),
            api_key: "bad key with spaces".to_owned(),
            ..GeoIpConfig::default()
        },
    ] {
        assert!(GeoIp::from_config(&config).is_err());
    }
}
