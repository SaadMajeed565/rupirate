# rupirate-mailcoach-mailer — deprecated, merged

Transactional mail through Mailcoach merged into [rupirate-mailcoach-sdk](https://crates.io/crates/rupirate-mailcoach-sdk) 0.4.0 behind its `mailer` feature. This final release is a pointer only and carries no API.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-mailcoach-mailer = "0.3"

# After
rupirate-mailcoach-sdk = { version = "0.4", features = ["mailer"] }
```

Through the facade, `mailcoach_sdk_mailer` replaces `mailcoach_mailer`. The deprecated 9-argument `build_payload` was not carried over; the SDK migration notes in its documentation cover the renamed surface.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-mailcoach-mailer/LICENSE).
