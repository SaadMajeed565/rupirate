# rupirate-honeypot — deprecated, merged

Honeypot spam protection merged into [rupirate-captcha](https://crates.io/crates/rupirate-captcha) 0.2.0 as its self-hosted `honeypot` strategy. This crate is a re-export shim over `rupirate_captcha::honeypot`.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-honeypot = "0.4"

# After (honeypot only)
rupirate-captcha = { version = "0.2", default-features = false, features = ["honeypot"] }
```

Through the facade, `captcha_honeypot` replaces `honeypot`. `Fields` is now `HoneypotFields`; the `RejectSpam` alias is gone; `HoneypotServiceProvider` is a deprecated alias of `CaptchaServiceProvider` in this shim.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-honeypot/LICENSE).
