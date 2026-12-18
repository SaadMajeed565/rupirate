# rupirate-image-optimizer — deprecated, merged

Image optimization merged into [rupirate-image](https://crates.io/crates/rupirate-image) 0.5.0 as its `optimize` feature. This crate is a re-export shim over `rupirate_image::optimize` in the light optimize-only configuration, so the dependency tree stays small.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-image-optimizer = "0.2"

# After (light: default-features = false is what keeps it light)
rupirate-image = { version = "0.5", default-features = false, features = ["optimize"] }
```

Through the facade, `image_optimize` replaces `image_optimizer`. `ImageFormat`/`ImageOptimizerError` are deprecated aliases of `Format`/`ImageError` (`Format::WebP`, not `Webp`); the standalone `detect_format` helper did not survive.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-image-optimizer/LICENSE).
