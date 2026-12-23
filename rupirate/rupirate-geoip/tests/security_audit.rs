use rupirate_geoip::LocationCache;
use std::time::Duration;
#[test]
fn huge_cache_ttl_does_not_panic() {
    let c = LocationCache::new(10, Duration::MAX, Duration::MAX);
    c.put_not_found("8.8.8.8".parse().unwrap());
}

#[test]
fn special_ranges_are_not_public() {
    use rupirate_geoip::{classify, IpClass};
    for text in [
        "241.0.0.1",
        "250.1.2.3",
        "2002:7f00:1::1",
        "2001:0:808:808::1",
        "2001:10::1",
        "2001:20::1",
        "3fff::1",
    ] {
        assert_ne!(classify(text.parse().unwrap()), IpClass::Public, "{text}");
    }
}
