//! Settings migrations: bring stored settings in step with the code
//! that reads them.
//!
//! A migrator runs against a [`Settings`] service, so it works on
//! whichever store the service uses:
//!
//! ```rust,no_run
//! use rupirate_settings::Settings;
//!
//! # async fn run(settings: &Settings) -> laravel::Result<()> {
//! let migrator = settings.migrator();
//! migrator.add("general.site_name", "Acme").await?;
//! migrator.rename("general.site_name", "general.name").await?;
//! migrator
//!     .update("general.users", |value| {
//!         let n = value.as_i64().unwrap_or(0);
//!         serde_json::json!(n + 1)
//!     })
//!     .await?;
//! # Ok(())
//! # }
//! ```
//!
//! Adding a key that already exists fails with
//! [`SettingsError::AlreadyExists`](crate::SettingsError::AlreadyExists),
//! and renaming, updating, or deleting a key that isn't there fails
//! with [`SettingsError::NotFound`](crate::SettingsError::NotFound), so
//! a migration that runs twice fails loudly instead of silently
//! overwriting data. Locked keys refuse every mutating operation
//! until they are unlocked.

use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::Value;

use crate::encrypted;
use crate::settings::{validate_key, Settings, SettingsError};

/// A settings migrator, bound to a [`Settings`] service.
pub struct SettingsMigrator<'a> {
    settings: &'a Settings,
}

/// A migrator scoped to one group: every key is prefixed with
/// `group.` before it runs.
pub struct GroupMigrator<'a> {
    settings: &'a Settings,
    group: String,
}

impl<'a> SettingsMigrator<'a> {
    pub(crate) fn new(settings: &'a Settings) -> Self {
        Self { settings }
    }

    /// Store `value` under `key`, failing when the key already exists.
    pub async fn add<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        validate_key(key)?;
        if self.settings.has(key).await? {
            return Err(SettingsError::AlreadyExists(key.to_owned()).into());
        }
        self.settings.set(key, value).await?;
        Ok(())
    }

    /// Store `value` under `key` encrypted, failing when the key
    /// already exists.
    pub async fn add_encrypted<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        validate_key(key)?;
        if self.settings.has(key).await? {
            return Err(SettingsError::AlreadyExists(key.to_owned()).into());
        }
        self.settings.set_encrypted(key, value).await?;
        Ok(())
    }

    /// Move a setting from `from` to `to`, keeping its value.
    ///
    /// Fails when `from` isn't set, when `to` already exists, or when
    /// `from` is locked. The move is two writes, not one transaction:
    /// if the delete fails after the new key is written, the value
    /// exists under both keys.
    pub async fn rename(&self, from: &str, to: &str) -> laravel::Result<()> {
        validate_key(from)?;
        validate_key(to)?;
        if from == to {
            // Renaming a key onto itself is a no-op, never a
            // delete of the value it holds.
            return if self.settings.has(from).await? {
                Ok(())
            } else {
                Err(SettingsError::NotFound(from.to_owned()).into())
            };
        }
        let value = match self.settings.get_raw(from).await? {
            None => return Err(SettingsError::NotFound(from.to_owned()).into()),
            Some(value) => value,
        };
        if self.settings.has(to).await? {
            return Err(SettingsError::AlreadyExists(to.to_owned()).into());
        }
        if self.settings.is_locked(from).await? {
            return Err(SettingsError::Locked(from.to_owned()).into());
        }
        // `forget` refuses locked keys, so the lock check above is the
        // only guard needed before the move.
        self.settings.set_raw(to, value).await?;
        self.settings.forget(from).await?;
        Ok(())
    }

    /// Rewrite the value at `key` with `update`, which sees the
    /// current JSON value and returns the new one.
    ///
    /// Fails when the key isn't set or is locked. The closure runs
    /// after the value is read, so a concurrent write between the
    /// read and the save can be overwritten; migrations run once, at
    /// deploy time, where that does not happen in practice.
    pub async fn update(
        &self,
        key: &str,
        update: impl FnOnce(Value) -> Value,
    ) -> laravel::Result<()> {
        validate_key(key)?;
        let value = match self.settings.get_raw(key).await? {
            None => return Err(SettingsError::NotFound(key.to_owned()).into()),
            Some(value) => value,
        };
        if encrypted::is_encrypted_value(&value) {
            // The closure would see the marker object, not the
            // plaintext, and could corrupt the ciphertext.
            return Err(SettingsError::AlreadyEncrypted(key.to_owned()).into());
        }
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        let value = update(value);
        self.settings.set_raw(key, value).await?;
        Ok(())
    }

    /// Rewrite a typed value at `key` with `update`, which sees the
    /// current `T` and returns the new one. Fails when the key isn't
    /// set, isn't a `T`, or is locked.
    pub async fn update_typed<T: Serialize + DeserializeOwned>(
        &self,
        key: &str,
        update: impl FnOnce(T) -> T,
    ) -> laravel::Result<()> {
        validate_key(key)?;
        if self.settings.is_encrypted(key).await? {
            return Err(SettingsError::AlreadyEncrypted(key.to_owned()).into());
        }
        let current = match self.settings.get::<T>(key).await? {
            None => return Err(SettingsError::NotFound(key.to_owned()).into()),
            Some(current) => current,
        };
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        self.settings.set(key, update(current)).await?;
        Ok(())
    }

    /// Rewrite an encrypted value at `key` with `update`, which sees
    /// the current `T` and returns the new one. Fails when the key
    /// isn't set, isn't encrypted, or is locked.
    pub async fn update_encrypted<T: Serialize + DeserializeOwned>(
        &self,
        key: &str,
        update: impl FnOnce(T) -> T,
    ) -> laravel::Result<()> {
        validate_key(key)?;
        let current = match self.settings.get_encrypted::<T>(key).await? {
            None => return Err(SettingsError::NotFound(key.to_owned()).into()),
            Some(current) => current,
        };
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        self.settings.set_encrypted(key, update(current)).await?;
        Ok(())
    }

    /// Delete `key`. Returns whether anything was there. Fails on a
    /// locked key.
    pub async fn delete(&self, key: &str) -> laravel::Result<bool> {
        validate_key(key)?;
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        self.settings.forget(key).await
    }

    /// Encrypt the plain value at `key` in place. Fails when the key
    /// isn't set, is already encrypted, or is locked.
    pub async fn encrypt(&self, key: &str) -> laravel::Result<()> {
        validate_key(key)?;
        let value = match self.settings.get_raw(key).await? {
            None => return Err(SettingsError::NotFound(key.to_owned()).into()),
            Some(value) => value,
        };
        if encrypted::is_encrypted_value(&value) {
            return Err(SettingsError::AlreadyEncrypted(key.to_owned()).into());
        }
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        let encrypted_value = encrypted::encrypt_value(&value)?;
        self.settings.set_raw(key, encrypted_value).await?;
        Ok(())
    }

    /// Decrypt the encrypted value at `key` back to plain text in
    /// place. Fails when the key isn't set, isn't encrypted, or is
    /// locked.
    pub async fn decrypt(&self, key: &str) -> laravel::Result<()> {
        validate_key(key)?;
        let value = match self.settings.get_raw(key).await? {
            None => return Err(SettingsError::NotFound(key.to_owned()).into()),
            Some(value) => value,
        };
        if !encrypted::is_encrypted_value(&value) {
            return Err(SettingsError::NotEncrypted(key.to_owned()).into());
        }
        if self.settings.is_locked(key).await? {
            return Err(SettingsError::Locked(key.to_owned()).into());
        }
        let plain = encrypted::decrypt_value(key, &value)?;
        self.settings.set_raw_after_decrypt(key, plain).await?;
        Ok(())
    }

    /// Scope the migrator to one group: every key is prefixed with
    /// `group.` before it runs.
    pub fn in_group(&self, group: &str) -> laravel::Result<GroupMigrator<'a>> {
        validate_group(group)?;
        Ok(GroupMigrator {
            settings: self.settings,
            group: group.to_owned(),
        })
    }
}

impl<'a> GroupMigrator<'a> {
    fn key(&self, key: &str) -> Result<String, SettingsError> {
        validate_key(key)?;
        Ok(format!("{}.{}", self.group, key))
    }

    /// Add a key inside the group, failing when it already exists.
    pub async fn add<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().add(&key, value).await
    }

    /// Add an encrypted key inside the group, failing when it already
    /// exists.
    pub async fn add_encrypted<T: Serialize>(&self, key: &str, value: T) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().add_encrypted(&key, value).await
    }

    /// Rename a key inside the group, keeping its value.
    pub async fn rename(&self, from: &str, to: &str) -> laravel::Result<()> {
        let from = self.key(from)?;
        let to = self.key(to)?;
        self.settings.migrator().rename(&from, &to).await
    }

    /// Rewrite the value at a key inside the group.
    pub async fn update(
        &self,
        key: &str,
        update: impl FnOnce(Value) -> Value,
    ) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().update(&key, update).await
    }

    /// Rewrite a typed value at a key inside the group.
    pub async fn update_typed<T: Serialize + DeserializeOwned>(
        &self,
        key: &str,
        update: impl FnOnce(T) -> T,
    ) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().update_typed(&key, update).await
    }

    /// Rewrite an encrypted value at a key inside the group.
    pub async fn update_encrypted<T: Serialize + DeserializeOwned>(
        &self,
        key: &str,
        update: impl FnOnce(T) -> T,
    ) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings
            .migrator()
            .update_encrypted(&key, update)
            .await
    }

    /// Delete a key inside the group. Returns whether anything was
    /// there.
    pub async fn delete(&self, key: &str) -> laravel::Result<bool> {
        let key = self.key(key)?;
        self.settings.migrator().delete(&key).await
    }

    /// Encrypt the plain value at a key inside the group, in place.
    pub async fn encrypt(&self, key: &str) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().encrypt(&key).await
    }

    /// Decrypt the encrypted value at a key inside the group, in place.
    pub async fn decrypt(&self, key: &str) -> laravel::Result<()> {
        let key = self.key(key)?;
        self.settings.migrator().decrypt(&key).await
    }
}

/// A group name is one key segment: letters, digits, `_` or `-`, no
/// dots, no empty segments.
pub(crate) fn validate_group(group: &str) -> Result<(), SettingsError> {
    let valid = !group.is_empty()
        && group.len() <= 128
        && !group.contains('.')
        && group
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if valid {
        Ok(())
    } else {
        Err(SettingsError::InvalidKey(format!(
            "{group} isn't a valid group name: one segment of letters, digits, `_` and `-`"
        )))
    }
}
