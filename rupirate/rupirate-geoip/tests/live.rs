//! Live provider checks. Ignored by default: they need real
//! accounts and network access. Run with, for example:
//!
//! `GEOIP_LIVE_DRIVER=ipinfo GEOIP_LIVE_KEY=... cargo test --test live -- --ignored`

use std::net::IpAddr;

use rupirate_geoip::{GeoIp, GeoIpConfig};

#[tokio::test]
#[ignore = "needs a real provider account; set GEOIP_LIVE_DRIVER and GEOIP_LIVE_KEY"]
async fn live_lookup() {
    let driver = std::env::var("GEOIP_LIVE_DRIVER").expect("GEOIP_LIVE_DRIVER");
    let config = GeoIpConfig {
        driver,
        api_key: std::env::var("GEOIP_LIVE_KEY").unwrap_or_default(),
        maxmind_path: std::env::var("GEOIP_LIVE_MAXMIND_PATH").unwrap_or_default(),
        ..GeoIpConfig::default()
    };
    let geoip = GeoIp::from_config(&config).expect("configured");
    let ip: IpAddr = "8.8.8.8".parse().expect("ip");
    let location = geoip.lookup(ip).await.expect("live lookup");
    assert!(location.is_located(), "{location:?}");
}
