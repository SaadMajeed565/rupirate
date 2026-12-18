# rupirate-translatable — deprecated, merged

Per-locale model attributes merged into [rupirate-localization](https://crates.io/crates/rupirate-localization) 0.2.0 behind its `translatable` feature, on one `Locale` type. This crate is a re-export shim over it.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-translatable = "0.2"

# After
rupirate-localization = { version = "0.2", features = ["translatable"] }
```

Through the facade, `localization_translatable` replaces `translatable`. `TranslatableConfig`/`TranslatableError`/`TranslatableResult`/`TranslatableServiceProvider` are deprecated aliases of the `Localization*` names in this shim.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-translatable/LICENSE).
