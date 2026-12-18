# rupirate-og-image — deprecated, merged

Open Graph images merged into [rupirate-image](https://crates.io/crates/rupirate-image) 0.5.0 as its `og` feature, with the serving shell behind `laravel`. This crate is a re-export shim over `rupirate_image::og`.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-og-image = "0.4"

# After
rupirate-image = { version = "0.5", default-features = false, features = ["og", "laravel"] }
```

Through the facade, `image_og` replaces `og_image`. `Align`/`OutputFormat`/`OgImageError` unified into `TextAlign`/`Format`/`ImageError` (deprecated aliases in this shim).

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-og-image/LICENSE).
