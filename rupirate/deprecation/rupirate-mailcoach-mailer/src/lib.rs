//! Deprecated: `rupirate-mailcoach-mailer` merged into `rupirate-mailcoach-sdk` and is removed.
//!
//! This final 0.4.0 release is a pointer only: it carries no
//! API. The mail transport lives in `rupirate-mailcoach-sdk` 0.4.0 behind its `mailer` feature (`MailcoachTransport`, `MailcoachOptions`, the send-test command, and the provider registration). No re-export shim is offered: the mailer was an adapter over an endpoint the SDK already exposes, and a shim would keep the duplicate vocabulary alive. Through the facade, `mailcoach_sdk_mailer` replaces `mailcoach_mailer`.
//!
//! This is the final release. After a ~90-day grace window from the unified publish, all versions of this crate will be yanked on the maintainer's word. Yanking stops new resolutions; existing `Cargo.lock` files keep building. Crates.io names cannot be deleted, so the yanked tombstone is the floor — there will be no new releases, fixes, or maintenance here.
