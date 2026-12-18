# rupirate-socialite-providers — deprecated, merged

The extra social-login drivers merged into [rupirate-socialite](https://crates.io/crates/rupirate-socialite) 0.4.0 as per-driver features. This crate is a re-export shim over it; the driver types are the survivor's own.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-socialite-providers = { version = "0.2", features = ["discord"] }

# After (feature names unchanged; routes/facebook are the survivor's
# defaults and stay off unless you enable them)
rupirate-socialite = { version = "0.4", default-features = false, features = ["discord"] }
```

Through the facade, `socialite_discord` replaces `socialite_providers_discord` (likewise gitlab, linkedin, spotify, twitch, bitbucket). The old `Providers` registry type did not survive: register `SocialiteServiceProvider`. `SocialiteProvidersConfig`/`SocialiteProvidersServiceProvider` are deprecated aliases in this shim.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-socialite-providers/LICENSE).
