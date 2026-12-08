//! Events the monitor dispatches, in upstream's order:
//!
//! 1. `LoginAttemptRecorded`, after persistence, for successes and
//!    failures.
//! 2. `SuspiciousLoginDetected`, for medium/high successes, before
//!    actions.
//! 3. `SuspiciousLoginBlocked`, after the blocked status is saved,
//!    before the helper logs the session out.
//!
//! Payloads own snapshots: a recorded/detected snapshot is taken
//! before any later blocking changes the row.

use crate::attempt::{LoginAttempt, Reason};

/// A login attempt was recorded (success or failure).
#[derive(Clone, Debug)]
pub struct LoginAttemptRecorded {
    /// Snapshot of the recorded attempt.
    pub attempt: LoginAttempt,
}

/// A medium- or high-risk login was detected, before actions run.
#[derive(Clone, Debug)]
pub struct SuspiciousLoginDetected {
    pub user_id: String,
    pub ip: String,
    pub device: String,
    pub reason: String,
    /// Risk score (0-100), when the login was scored. The lightweight
    /// sync service does not score, so it leaves this empty.
    pub score: Option<u32>,
    /// The reasons the score is what it is.
    pub reasons: Vec<Reason>,
    /// The recorded attempt's id, when it was persisted.
    pub attempt_id: Option<i64>,
}

/// A login was blocked, after the blocked status was saved.
#[derive(Clone, Debug)]
pub struct SuspiciousLoginBlocked {
    pub user_id: String,
    pub ip: String,
    pub device: String,
    pub reason: String,
    /// Risk score (0-100).
    pub score: u32,
    /// The recorded attempt's id, when it was persisted.
    pub attempt_id: Option<i64>,
}
