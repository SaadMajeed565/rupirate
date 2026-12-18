# rupirate-webhook-server — deprecated, merged

Sending webhooks merged into [rupirate-webhook](https://crates.io/crates/rupirate-webhook) 0.1.0 as its `send` side. This crate is a re-export shim over it.

This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.

## Migrate

```toml
# Before
rupirate-webhook-server = "0.2"

# After
rupirate-webhook = { version = "0.1", default-features = false, features = ["send", "laravel"] }
```

Through the facade, `webhook` replaces `webhook_server`. `WebhookServerConfig`/`WebhookServerServiceProvider` are deprecated aliases of `WebhookConfig`/`WebhookServiceProvider` in this shim.

## License

MIT. See [LICENSE](https://github.com/SaadMajeed565/rupirate/blob/main/rupirate/deprecation/rupirate-webhook-server/LICENSE).
