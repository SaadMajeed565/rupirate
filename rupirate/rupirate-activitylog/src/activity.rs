//! The `Activity` row and the change-diff helper — pure logic.

use serde_json::{Map, Value};

/// One logged activity: who did what to which model, when, with which
/// properties (usually the changed attributes).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, laravel::db::FromRow)]
pub struct Activity {
    pub id: i64,
    pub log_name: Option<String>,
    pub description: String,
    pub subject_type: Option<String>,
    pub subject_id: Option<i64>,
    pub causer_type: Option<String>,
    pub causer_id: Option<i64>,
    /// Arbitrary JSON properties, e.g. `{"attributes": {...}, "old": {...}}`.
    #[db(json)]
    pub properties: Option<Value>,
    pub event: Option<String>,
    /// Groups entries logged together, e.g. one request that touched
    /// several models. `None` when the entry was not put in a batch.
    pub batch_uuid: Option<String>,
    pub created_at: laravel::time::Timestamp,
    pub updated_at: laravel::time::Timestamp,
}

impl Activity {
    /// One custom property by key, e.g. `activity.property("ip")`.
    pub fn property(&self, key: &str) -> Option<&Value> {
        self.properties.as_ref()?.get(key)
    }
    /// The `attributes` part of `properties`, if the entry stored one.
    pub fn attributes(&self) -> Option<&Map<String, Value>> {
        self.properties.as_ref()?.get("attributes")?.as_object()
    }

    /// The `old` part of `properties`, if the entry stored one.
    pub fn old(&self) -> Option<&Map<String, Value>> {
        self.properties.as_ref()?.get("old")?.as_object()
    }
}

/// Compute the diff between two attribute maps, in Spatie's shape:
///
/// ```json
/// { "attributes": { "title": "New" }, "old": { "title": "Old" } }
/// ```
///
/// Only keys whose value changed (or was added/removed) appear.
pub fn diff(old: &Map<String, Value>, new: &Map<String, Value>) -> Value {
    let mut attributes = Map::new();
    let mut old_values = Map::new();
    for (key, new_value) in new {
        match old.get(key) {
            Some(old_value) if old_value == new_value => {}
            Some(old_value) => {
                attributes.insert(key.clone(), new_value.clone());
                old_values.insert(key.clone(), old_value.clone());
            }
            None => {
                attributes.insert(key.clone(), new_value.clone());
            }
        }
    }
    for (key, old_value) in old {
        if !new.contains_key(key) {
            old_values.insert(key.clone(), old_value.clone());
        }
    }
    serde_json::json!({ "attributes": attributes, "old": old_values })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(value: Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    #[test]
    fn diff_reports_only_changed_keys() {
        let old = map(json!({ "title": "Old", "views": 1, "gone": true }));
        let new = map(json!({ "title": "New", "views": 1, "added": 2 }));
        let d = diff(&old, &new);
        assert_eq!(d["attributes"], json!({ "title": "New", "added": 2 }));
        assert_eq!(d["old"], json!({ "title": "Old", "gone": true }));
    }

    #[test]
    fn diff_of_identical_maps_is_empty() {
        let old = map(json!({ "title": "Same" }));
        let new = map(json!({ "title": "Same" }));
        let d = diff(&old, &new);
        assert_eq!(d["attributes"], json!({}));
        assert_eq!(d["old"], json!({}));
    }
}
