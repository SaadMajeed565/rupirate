//! Suspicious Login — detect logins from new devices or locations.
//!
//! Spatie `spatie/laravel-suspicious-login` v1 style: record every
//! login attempt, score successes with the default policy (new device
//! 25, new IP 10, new country 30, impossible travel 60, failed
//! attempts 30, credential stuffing 40, suspicious user agent 20;
//! medium from 40, high from 70), and notify or block by risk level.
//!
//! ```ignore
//! use rupirate_suspicious_login::{LoginContext, LoginOptions, SuspiciousLoginMonitor};
//!
//! let assessment = monitor
//!     .record_success("user-42", &LoginContext::new(ip, user_agent), LoginOptions::new())
//!     .await?;
//! if assessment.blocked {
//!     // end the session: this login was blocked
//! }
//! ```

pub mod actions;
pub mod attempt;
pub mod checks;
pub mod commands;
pub mod config;
pub mod device_cookie;
pub mod events;
pub mod location;
pub mod mail;
pub mod monitor;
pub mod policy;
pub mod provider;
pub mod reputation;
pub mod store;
pub mod suspicious_login;

pub use actions::{Action, ActionContext, LoginAction};
pub use attempt::{is_valid_email, sanitize_text, LoginAttempt, NewAttempt, Reason};
pub use checks::{
    Check, CheckContext, CountryCheck, CredentialStuffingCheck, FailedAttemptsCheck, FnCheck,
    ImpossibleTravelCheck, IpReputationCheck, MultipleCountriesCheck, NewCountryCheck,
    NewDeviceCheck, NewIpCheck, SuspiciousUserAgentCheck, UnusualTimeCheck,
};
pub use config::SuspiciousLoginConfig;
pub use device_cookie::DeviceCookie;
pub use events::{LoginAttemptRecorded, SuspiciousLoginBlocked, SuspiciousLoginDetected};
pub use location::{is_public_ip, Location, Locator, NullLocator, StaticLocator};
pub use mail::SuspiciousLoginMail;
pub use monitor::{
    normalize_identifier, LoginOptions, LoginOutcome, LoginUser, SuspiciousLoginMonitor,
};
pub use policy::{Assessment, Policy, RiskLevel};
pub use provider::SuspiciousLoginServiceProvider;
pub use reputation::{NullReputationLookup, Reputation, ReputationLookup, StaticReputationLookup};
pub use store::{AttemptStore, DatabaseAttemptStore, InMemoryAttemptStore};
pub use suspicious_login::{
    network_of, parse_device, LoginContext, LoginRecord, LoginStore, SuspiciousLogin, Verdict,
};
