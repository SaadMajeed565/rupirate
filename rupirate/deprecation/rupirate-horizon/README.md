# rupirate-horizon — deprecated, merged

Queue monitoring merged into [rupirate-pulse](https://crates.io/crates/rupirate-pulse) 0.2.0 as its `queues` feature: one dashboard for performance and queue operations. This crate is a re-export shim over the queue-only pulse install, with `Horizon*` names as deprecated aliases.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-horizon = "0.2"

# After (queue-only; drop default-features = false for the full dashboard)
rupirate-pulse = { version = "0.2", default-features = false, features = ["queues"] }
```

Through the facade, `pulse_queues` replaces `horizon`. The old metrics vocabulary (`MetricBucket`, `ThroughputPoint`, `Totals`, `summarize`) unified into pulse aggregates and is not re-exported.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-horizon/LICENSE).
