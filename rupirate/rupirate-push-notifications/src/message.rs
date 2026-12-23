use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::error::{PushError, Result};

/// The largest title, in characters.
pub const MAX_TITLE_CHARS: usize = 256;
/// The largest body, in characters.
pub const MAX_BODY_CHARS: usize = 2048;
/// The most custom data entries one message carries.
pub const MAX_DATA_ENTRIES: usize = 32;
/// The largest custom data key or value, in characters.
pub const MAX_DATA_CHARS: usize = 1024;

/// How urgently the provider should deliver. Maps to each
/// provider's own priority or urgency field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Priority {
    /// Deliver when convenient; may be batched by the OS.
    Low,
    /// The default.
    #[default]
    Normal,
    /// Wake the device now. Providers throttle abuse of this.
    High,
}

/// One push message, provider-neutral.
///
/// The same message renders into each provider's payload shape:
/// FCM's `notification` plus `data`, APNs' `aps.alert` plus custom
/// keys, and the JSON a Web Push service worker receives. Fields a
/// provider does not support are dropped for that provider, and
/// the per-provider payload caps (4 KiB for FCM and APNs, about
/// 4 KiB encrypted for Web Push) are enforced before sending, so
/// an oversized message fails here with the limit named instead of
/// at the provider.
///
/// Push payloads travel through Apple, Google, and browser push
/// infrastructure and sit on lock screens. Keep personal data out
/// of the title, body, and data: send an identifier and fetch the
/// details in the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PushMessage {
    title: Option<String>,
    body: Option<String>,
    data: BTreeMap<String, String>,
    badge: Option<u32>,
    sound: Option<String>,
    ttl_seconds: Option<u64>,
    priority: Priority,
    collapse_id: Option<String>,
    silent: bool,
    image_url: Option<String>,
    click_action: Option<String>,
}

impl Default for PushMessage {
    fn default() -> Self {
        Self::new()
    }
}

impl PushMessage {
    /// An empty message. Add a title and body, or make it
    /// [`silent`](PushMessage::silent) with data only.
    #[must_use]
    pub fn new() -> Self {
        Self {
            title: None,
            body: None,
            data: BTreeMap::new(),
            badge: None,
            sound: None,
            ttl_seconds: None,
            priority: Priority::Normal,
            collapse_id: None,
            silent: false,
            image_url: None,
            click_action: None,
        }
    }

    /// A message with a title and body, the common case.
    #[must_use]
    pub fn alert(title: impl Into<String>, body: impl Into<String>) -> Self {
        Self::new().title(title).body(body)
    }

    /// The notification title.
    #[must_use]
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// The notification body text.
    #[must_use]
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// One custom data entry, delivered to the app or service
    /// worker alongside the alert. Keys must not collide with
    /// provider-reserved names (`aps`, `notification`, `data`,
    /// `from`, `message_type`, `collapse_key`, or anything starting
    /// with `google` or `gcm`); validation refuses those.
    #[must_use]
    pub fn data(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.data.insert(key.into(), value.into());
        self
    }

    /// The app badge count (iOS, and Android launchers that support
    /// it). At most 9999.
    #[must_use]
    pub fn badge(mut self, badge: u32) -> Self {
        self.badge = Some(badge);
        self
    }

    /// The sound to play: a bundled sound file name, or `default`.
    #[must_use]
    pub fn sound(mut self, sound: impl Into<String>) -> Self {
        self.sound = Some(sound.into());
        self
    }

    /// How long the provider keeps the message for an offline
    /// device, in seconds. At most 28 days. `0` means deliver now
    /// or drop.
    #[must_use]
    pub fn ttl_seconds(mut self, seconds: u64) -> Self {
        self.ttl_seconds = Some(seconds);
        self
    }

    /// Delivery priority. Default [`Priority::Normal`].
    #[must_use]
    pub fn priority(mut self, priority: Priority) -> Self {
        self.priority = priority;
        self
    }

    /// A collapse identifier: a newer message with the same id
    /// replaces an undelivered older one. At most 64 characters of
    /// letters, digits, `-`, and `_`.
    #[must_use]
    pub fn collapse_id(mut self, collapse_id: impl Into<String>) -> Self {
        self.collapse_id = Some(collapse_id.into());
        self
    }

    /// A silent, data-only message: no alert is shown; the app or
    /// service worker wakes in the background. Title and body are
    /// ignored by providers for silent messages, and validation
    /// refuses the combination so nothing is silently dropped.
    /// Note that browsers require a visible notification for Web
    /// Push in most cases; silent Web Push may be throttled or
    /// shown as a generic alert by the browser.
    #[must_use]
    pub fn silent(mut self, silent: bool) -> Self {
        self.silent = silent;
        self
    }

    /// An image to show with the notification, as an `https` URL.
    /// Supported by FCM and APNs (mutable content); Web Push
    /// service workers receive it in the payload.
    #[must_use]
    pub fn image_url(mut self, url: impl Into<String>) -> Self {
        self.image_url = Some(url.into());
        self
    }

    /// Where a tap leads: an in-app route or an `https` URL,
    /// delivered to the app or service worker as data.
    #[must_use]
    pub fn click_action(mut self, action: impl Into<String>) -> Self {
        self.click_action = Some(action.into());
        self
    }

    /// The title, when set.
    #[must_use]
    pub fn title_text(&self) -> Option<&str> {
        self.title.as_deref()
    }

    /// The body, when set.
    #[must_use]
    pub fn body_text(&self) -> Option<&str> {
        self.body.as_deref()
    }

    /// The custom data entries.
    #[must_use]
    pub fn data_entries(&self) -> &BTreeMap<String, String> {
        &self.data
    }

    /// The badge count, when set.
    #[must_use]
    pub fn badge_count(&self) -> Option<u32> {
        self.badge
    }

    /// The sound, when set.
    #[must_use]
    pub fn sound_name(&self) -> Option<&str> {
        self.sound.as_deref()
    }

    /// The time to live in seconds, when set.
    #[must_use]
    pub fn ttl(&self) -> Option<u64> {
        self.ttl_seconds
    }

    /// The delivery priority.
    #[must_use]
    pub fn priority_value(&self) -> Priority {
        self.priority
    }

    /// The collapse identifier, when set.
    #[must_use]
    pub fn collapse_key(&self) -> Option<&str> {
        self.collapse_id.as_deref()
    }

    /// Whether this is a silent, data-only message.
    #[must_use]
    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// The image URL, when set.
    #[must_use]
    pub fn image(&self) -> Option<&str> {
        self.image_url.as_deref()
    }

    /// The click action, when set.
    #[must_use]
    pub fn action(&self) -> Option<&str> {
        self.click_action.as_deref()
    }

    /// Check the message against this package's limits. Drivers
    /// call this before rendering a payload, and the notification
    /// channel calls it in its `check` hook, so a bad message
    /// fails in the code that sent it.
    ///
    /// # Errors
    ///
    /// [`PushError::InvalidMessage`] naming the field and limit.
    pub fn validate(&self) -> Result<()> {
        let bad = |message: String| PushError::invalid(message);
        if self.silent && (self.title.is_some() || self.body.is_some()) {
            return Err(bad(
                "a silent message must not carry a title or body; providers would drop them"
                    .to_string(),
            ));
        }
        if !self.silent && self.title.is_none() && self.body.is_none() {
            return Err(bad(
                "a push message needs a title, a body, or silent(true) with data".to_string(),
            ));
        }
        check_text("title", self.title.as_deref(), MAX_TITLE_CHARS)?;
        check_text("body", self.body.as_deref(), MAX_BODY_CHARS)?;
        if self.data.len() > MAX_DATA_ENTRIES {
            return Err(bad(format!(
                "a push message carries at most {MAX_DATA_ENTRIES} data entries"
            )));
        }
        for (key, value) in &self.data {
            if key.is_empty()
                || key.chars().count() > 128
                || !key
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
            {
                return Err(bad(format!(
                    "data key `{key}` must be letters, digits, `_`, `-`, or `.`"
                )));
            }
            let lower = key.to_ascii_lowercase();
            if matches!(
                lower.as_str(),
                "aps" | "notification" | "data" | "from" | "message_type" | "collapse_key"
            ) || lower.starts_with("google")
                || lower.starts_with("gcm")
            {
                return Err(bad(format!(
                    "data key `{key}` is reserved by a push provider"
                )));
            }
            check_text("data value", Some(value), MAX_DATA_CHARS)?;
        }
        if let Some(badge) = self.badge {
            if badge > 9999 {
                return Err(bad("badge must be at most 9999".to_string()));
            }
        }
        check_text("sound", self.sound.as_deref(), 128)?;
        if let Some(ttl) = self.ttl_seconds {
            if ttl > 28 * 24 * 3600 {
                return Err(bad("ttl_seconds must be at most 28 days".to_string()));
            }
        }
        if let Some(collapse) = &self.collapse_id {
            if collapse.is_empty()
                || collapse.chars().count() > 64
                || !collapse
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
            {
                return Err(bad(
                    "collapse_id must be at most 64 characters of letters, digits, `-`, or `_`"
                        .to_string(),
                ));
            }
        }
        if let Some(url) = &self.image_url {
            check_text("image_url", Some(url), 2048)?;
            // Parsed and policed like a Web Push endpoint, not
            // prefix-matched: https only, no credentials or
            // fragment, no private/local host, valid port. A
            // device or service worker fetches this URL, so a
            // private host here is the same SSRF shape.
            if crate::target::validate_endpoint(url).is_err() {
                return Err(bad(
                    "image_url must be a public https URL without credentials".to_string(),
                ));
            }
        }
        check_text("click_action", self.click_action.as_deref(), 2048)?;
        if let Some(action) = &self.click_action {
            if !click_action_allowed(action) {
                return Err(bad(
                    "click_action must be an https/http URL, an app route, or an app scheme"
                        .to_string(),
                ));
            }
        }
        Ok(())
    }
}

/// Whether a click action is safe to hand a device or service
/// worker. Allowed: `https`/`http` URLs, in-app routes (a path
/// or a plain route name, as FCM activity actions look), and
/// custom app schemes (`myapp://...`). Refused: script, data,
/// file, and intent schemes and their kin, scheme-relative
/// `//host` values, backslash tricks, and anything with
/// whitespace a parser might trim into a different scheme.
fn click_action_allowed(action: &str) -> bool {
    if action.is_empty()
        || action.trim() != action
        || action
            .chars()
            .any(|c| c.is_control() || c == ' ' || c == '\\')
        || action.starts_with("//")
    {
        return false;
    }
    // A scheme is present when a colon comes before any `/`,
    // `?`, or `#` and what precedes it is scheme-shaped.
    let scheme = action.split_once(':').and_then(|(head, _)| {
        let shaped = !head.is_empty()
            && head.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
            && head
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'));
        shaped.then(|| head.to_ascii_lowercase())
    });
    match scheme.as_deref() {
        // No scheme: an in-app route or activity name.
        None => true,
        Some("https" | "http") => action
            .split_once("://")
            .is_some_and(|(_, rest)| !rest.is_empty() && !rest.starts_with('/')),
        Some(
            "javascript" | "data" | "file" | "intent" | "vbscript" | "blob" | "about" | "content"
            | "chrome" | "view-source" | "android-app",
        ) => false,
        // Any other scheme is an app deep link.
        Some(_) => true,
    }
}

fn check_text(field: &str, value: Option<&str>, max_chars: usize) -> Result<()> {
    let Some(value) = value else {
        return Ok(());
    };
    if value.chars().any(char::is_control) {
        return Err(PushError::invalid(format!(
            "{field} must not contain control characters"
        )));
    }
    if value.chars().count() > max_chars {
        return Err(PushError::invalid(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    Ok(())
}
