//! The `mailcoach` mail transport (the `mailer` feature).
//!
//! Formerly the separate `rupirate-mailcoach-mailer` crate, merged into
//! this crate in 0.4.0: one Mailcoach package, one configuration
//! section, one provider, one HTTP core. The transport posts rendered
//! email to `POST /api/transactional-mails/send` through the same
//! internal client primitive as `transactional_api().send(..)`, keeping
//! its own send-result semantics (message UUID, 204/empty-body
//! acceptance) and queue error semantics (the framework HTTP error
//! stays the error source, so 4xx other than 408/409/429 classifies as
//! a permanent rejection).

pub mod commands;
pub mod options;
pub mod payload;
pub mod transport;

pub use options::{MailcoachOptions, MAX_REPLACEMENTS, MAX_REPLACEMENTS_BYTES};
pub use payload::{build_payload_from, format_address, PayloadParts};
pub use transport::{MailcoachTransport, MAX_ADDRESSES, MAX_ATTACHMENTS_BYTES};
