//! Console commands: `settings:list`, `settings:get`, `settings:set`,
//! `settings:forget`, `settings:lock`, `settings:unlock`.
//!
//! Encrypted values are never printed: `settings:list` and
//! `settings:get` show `[encrypted]` for them instead of the value.

use laravel::console::{clap, command, Console};
use laravel::container::Inject;

use crate::encrypted;
use crate::settings::Settings;

/// List every setting as `key = value`.
#[derive(clap::Parser)]
#[command(name = "settings:list", about = "List all settings")]
pub struct ListSettings;

#[command]
impl ListSettings {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        let all = settings.all().await?;
        if all.is_empty() {
            console.info("No settings stored yet.");
            return Ok(());
        }
        let mut keys: Vec<_> = all.keys().collect();
        keys.sort();
        for key in keys {
            let value = &all[key];
            if encrypted::is_encrypted_value(value) {
                console.line(format!("{key} = [encrypted]"));
            } else {
                console.line(format!("{key} = {value}"));
            }
        }
        Ok(())
    }
}

/// Print one setting's value as JSON.
#[derive(clap::Parser)]
#[command(name = "settings:get", about = "Print one setting's value")]
pub struct GetSetting {
    /// The setting's key, such as `site.name`.
    key: String,
}

#[command]
impl GetSetting {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        match settings.get_raw(&self.key).await? {
            Some(value) if encrypted::is_encrypted_value(&value) => {
                console.info(format!("Setting `{}` is encrypted.", self.key))
            }
            Some(value) => console.line(value.to_string()),
            None => console.info(format!("Setting `{}` is not set.", self.key)),
        }
        Ok(())
    }
}

/// Store a setting. The value is parsed as JSON when it parses
/// (`settings:set site.users 42`, `settings:set site.open true`,
/// `settings:set site.tags '["a","b"]'`); otherwise it's stored as a string.
#[derive(clap::Parser)]
#[command(name = "settings:set", about = "Store a setting")]
pub struct SetSetting {
    /// The setting's key, such as `site.name`.
    key: String,
    /// The value, as JSON or a plain string.
    value: String,
}

#[command]
impl SetSetting {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        let value: serde_json::Value = serde_json::from_str(&self.value)
            .unwrap_or_else(|_| serde_json::Value::String(self.value.clone()));
        settings.set(&self.key, value).await?;
        console.info(format!("Setting `{}` stored.", self.key));
        Ok(())
    }
}

/// Delete one setting.
#[derive(clap::Parser)]
#[command(name = "settings:forget", about = "Delete a setting")]
pub struct ForgetSetting {
    /// The setting's key, such as `site.name`.
    key: String,
}

#[command]
impl ForgetSetting {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        if settings.forget(&self.key).await? {
            console.info(format!("Setting `{}` deleted.", self.key));
        } else {
            console.info(format!("Setting `{}` was not set.", self.key));
        }
        Ok(())
    }
}

/// Lock a setting so it can't be written or deleted until unlocked.
#[derive(clap::Parser)]
#[command(name = "settings:lock", about = "Lock a setting against writes")]
pub struct LockSetting {
    /// The setting's key, such as `site.name`.
    key: String,
}

#[command]
impl LockSetting {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        if settings.lock(&self.key).await? {
            console.info(format!("Setting `{}` locked.", self.key));
        } else {
            console.info(format!("Setting `{}` is not set.", self.key));
        }
        Ok(())
    }
}

/// Unlock a setting locked with `settings:lock`.
#[derive(clap::Parser)]
#[command(name = "settings:unlock", about = "Unlock a setting")]
pub struct UnlockSetting {
    /// The setting's key, such as `site.name`.
    key: String,
}

#[command]
impl UnlockSetting {
    async fn handle(
        self,
        console: &mut Console,
        settings: Inject<Settings>,
    ) -> laravel::Result<()> {
        if settings.unlock(&self.key).await? {
            console.info(format!("Setting `{}` unlocked.", self.key));
        } else {
            console.info(format!("Setting `{}` is not set.", self.key));
        }
        Ok(())
    }
}
