//! Typed settings groups: the spatie/laravel-settings classes, in Rust.
//!
//! A group is a struct whose fields are the settings of one area of
//! your app, stored under keys `group.field`:
//!
//! ```rust
//! use rupirate_settings::SettingsGroup;
//! use serde::{Deserialize, Serialize};
//!
//! #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
//! pub struct GeneralSettings {
//!     pub site_name: String,
//!     pub site_active: bool,
//! }
//!
//! impl SettingsGroup for GeneralSettings {
//!     fn group() -> &'static str {
//!         "general"
//!     }
//! }
//! ```
//!
//! Load one with [`Settings::load_group`](crate::Settings::load_group)
//! and save it with [`Settings::save_group`](crate::Settings::save_group).
//! Missing keys fall back to the struct's `Default` values, so a group
//! works before any of its settings are stored, and a new field added
//! later gets its default until it is saved. Nested structs are stored
//! as one JSON value under their field key (`general.mail`), and single
//! keys set by hand (`general.mail.from`) overlay into the matching
//! nested field on load.
//!
//! A field that holds a secret does not belong in a group: encrypted
//! values can't be decrypted during deserialization, so loading a
//! group whose stored field is encrypted fails. Keep secrets on
//! `set_encrypted` / `get_encrypted` instead.

use serde::de::DeserializeOwned;
use serde::Serialize;

/// A typed settings group: one struct for one area of the app.
///
/// Implement it on a struct that derives `Serialize`, `Deserialize`
/// and `Default`. The group name is the key prefix: a `GeneralSettings`
/// with `group() == "general"` stores `site_name` under
/// `general.site_name`.
pub trait SettingsGroup: Serialize + DeserializeOwned + Default {
    /// The group's key prefix, one path segment such as `"general"`.
    fn group() -> &'static str;
}

/// Build the JSON object a group deserializes from: the struct's
/// defaults, overlaid with the stored values under `prefix.`.
///
/// Stored keys are sorted first, so a whole-field value
/// (`general.mail`) and a leaf value (`general.mail.from`) combine
/// deterministically: the leaf wins for its own path.
pub(crate) fn group_object<G: SettingsGroup>(
    stored: &std::collections::HashMap<String, serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let default = serde_json::to_value(G::default()).map_err(|_| {
        format!(
            "settings group `{}` default can't be stored as JSON",
            G::group()
        )
    })?;
    let mut object = default.as_object().cloned().ok_or_else(|| {
        format!(
            "settings group `{}` didn't serialize to an object",
            G::group()
        )
    })?;
    let prefix = format!("{}.", G::group());
    let mut keys: Vec<&String> = stored
        .keys()
        .filter(|key| key.starts_with(&prefix))
        .collect();
    keys.sort();
    for key in keys {
        let path = &key[prefix.len()..];
        if path.is_empty() {
            continue;
        }
        let value = stored[key].clone();
        set_path(&mut object, path, value);
    }
    Ok(serde_json::Value::Object(object))
}

/// Insert `value` at dotted `path` inside `object`, creating nested
/// objects as needed. A leaf overwrites whatever was at its path; an
/// object value stored at a path that already holds a leaf replaces
/// the leaf.
fn set_path(
    object: &mut serde_json::Map<String, serde_json::Value>,
    path: &str,
    value: serde_json::Value,
) {
    let mut segments = path.split('.');
    let Some(first) = segments.next() else {
        return;
    };
    let rest: Vec<&str> = segments.collect();
    if rest.is_empty() {
        object.insert(first.to_owned(), value);
        return;
    }
    let child = object
        .entry(first.to_owned())
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
    if !child.is_object() {
        *child = serde_json::Value::Object(serde_json::Map::new());
    }
    let mut current = child.as_object_mut().expect("just made it an object");
    for (index, segment) in rest.iter().enumerate() {
        if index == rest.len() - 1 {
            current.insert((*segment).to_owned(), value);
            return;
        }
        let next = current
            .entry((*segment).to_owned())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        if !next.is_object() {
            *next = serde_json::Value::Object(serde_json::Map::new());
        }
        current = next.as_object_mut().expect("just made it an object");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use serde::Deserialize;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    struct Nested {
        from: String,
        host: String,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    struct General {
        site_name: String,
        site_active: bool,
        mail: Nested,
    }

    impl SettingsGroup for General {
        fn group() -> &'static str {
            "general"
        }
    }

    fn group_from(stored: HashMap<String, serde_json::Value>) -> General {
        serde_json::from_value(group_object::<General>(&stored).unwrap()).unwrap()
    }

    #[test]
    fn defaults_fill_missing_keys() {
        let group = group_from(HashMap::new());
        assert_eq!(group, General::default());
    }

    #[test]
    fn stored_values_overlay_defaults() {
        let stored = HashMap::from([
            (
                "general.site_name".to_owned(),
                serde_json::Value::String("Acme".into()),
            ),
            (
                "general.site_active".to_owned(),
                serde_json::Value::Bool(true),
            ),
        ]);
        let group = group_from(stored);
        assert_eq!(group.site_name, "Acme");
        assert!(group.site_active);
        assert_eq!(group.mail, Nested::default());
    }

    #[test]
    fn whole_field_and_leaf_keys_combine() {
        let stored = HashMap::from([
            (
                "general.mail".to_owned(),
                serde_json::json!({"from": "a@example.com", "host": "smtp"}),
            ),
            (
                "general.mail.host".to_owned(),
                serde_json::Value::String("relay".into()),
            ),
        ]);
        let group = group_from(stored);
        assert_eq!(group.mail.from, "a@example.com");
        assert_eq!(group.mail.host, "relay");
    }

    #[test]
    fn keys_outside_the_group_are_ignored() {
        let stored = HashMap::from([(
            "other.site_name".to_owned(),
            serde_json::Value::String("Nope".into()),
        )]);
        let group = group_from(stored);
        assert_eq!(group.site_name, "");
    }
}
