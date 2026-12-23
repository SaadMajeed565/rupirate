//! Regression tests from the 2026-12-23 wild-attacker audit (group C).

use rupirate_socialite::SocialiteConfig;

fn gitlab(url: &str) -> SocialiteConfig {
    SocialiteConfig {
        gitlab_url: url.to_string(),
        ..Default::default()
    }
}

#[test]
fn gitlab_base_url_rejects_encoded_traversal_and_bad_hosts() {
    for bad in [
        "https://git.example.com/%2e%2e/admin",
        "https://git.example.com/%2E%2E%2fadmin",
        "https://.example.com",
        "https://example..com",
        "https://-example.com",
        "https://example-.com",
        "https://git.example.com:0",
        "https://git_example.com",
    ] {
        assert!(gitlab(bad).gitlab_base_url().is_err(), "accepted {bad}");
    }
    assert!(gitlab("https://git.example.com/gitlab")
        .gitlab_base_url()
        .is_ok());
    assert!(gitlab("http://127.0.0.1:8080").gitlab_base_url().is_ok());
}
