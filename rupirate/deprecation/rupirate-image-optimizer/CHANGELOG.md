# Changelog

## 0.2.0

- Final deprecation release. Re-export shim over `rupirate-image` 0.5.0 in the light optimize-only configuration (`default-features = false, features = ["optimize"]`).
- This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.
