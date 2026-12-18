//! Per-tenant key-value storage, backed by the tenant's own database.
//!
//! [`TenantStore`] is a string key-value store on a lazily-created
//! `tenant_data` table (`key TEXT PRIMARY KEY, value TEXT`) in the
//! current tenant's database, created with `CREATE TABLE IF NOT
//! EXISTS` on first use. Each tenant's table lives in its own
//! database file, so tenants can never read each other's values, and
//! deleting a tenant's database deletes its stored data with it.
//!
//! Unlike cache and storage, which fall back to central when no tenant
//! is current, the store errors when no tenant is current: a key-value
//! store with no tenant has no database to live in.
//!
//! Values are strings. [`TenantStore::put_json`] and
//! [`TenantStore::get_json`] serialize typed values with `serde_json`
//! for callers that want more than strings.
//!
//! The tenant's runtime connection must be registered before the
//! store is used — [`crate::TenantContext::initialize`] (or
//! [`crate::TenantContext::run_as`], which calls it) registers it. Using
//! the store for a tenant that was never initialized fails with the
//! framework's unknown-connection error.

use laravel::db;
use serde::{Deserialize, Serialize};

use crate::context::TenantContext;
use crate::Tenancy;

/// The `tenant_data` table, created lazily on first use against the
/// tenant connection, in the driver's dialect. SQLite and PostgreSQL
/// take a `TEXT` primary key and `ON CONFLICT` upserts; MySQL and
/// MariaDB reject both (a `TEXT` key needs a length, and their upsert
/// is `ON DUPLICATE KEY UPDATE`), so they get a `VARCHAR(191)` key —
/// store keys there are at most 191 characters — and their own upsert.
/// The MySQL/MariaDB dialect is standard SQL but has not been proven
/// against a live server; SQLite and PostgreSQL are verified live.
fn create_table_sql(driver: db::Driver) -> &'static str {
    match driver {
        db::Driver::MySql | db::Driver::MariaDb => {
            "CREATE TABLE IF NOT EXISTS tenant_data \
             (`key` VARCHAR(191) PRIMARY KEY, value TEXT NOT NULL)"
        }
        _ => "CREATE TABLE IF NOT EXISTS tenant_data (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
    }
}

/// The upsert for `put`, in the driver's dialect (see
/// [`create_table_sql`]).
fn put_sql(driver: db::Driver) -> &'static str {
    match driver {
        db::Driver::Postgres => {
            "INSERT INTO tenant_data (key, value) VALUES ($1, $2) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value"
        }
        db::Driver::MySql | db::Driver::MariaDb => {
            "INSERT INTO tenant_data (`key`, value) VALUES (?, ?) \
             ON DUPLICATE KEY UPDATE value = VALUES(value)"
        }
        _ => {
            "INSERT INTO tenant_data (key, value) VALUES (?, ?) \
             ON CONFLICT (key) DO UPDATE SET value = excluded.value"
        }
    }
}

/// A string key-value store on the current tenant's database.
pub struct TenantStore {
    /// The prefix for runtime tenant connections
    /// (`tenant_` by default), captured from the [`Tenancy`] config at
    /// construction.
    connection_prefix: String,
}

impl TenantStore {
    /// A store for the tenants of `tenancy`, using its configured
    /// connection prefix.
    pub fn new(tenancy: &Tenancy) -> Self {
        Self::with_connection_prefix(tenancy.config().connection_prefix.clone())
    }

    /// A store with an explicit connection prefix, without a
    /// [`Tenancy`] service.
    pub fn with_connection_prefix(prefix: impl Into<String>) -> Self {
        Self {
            connection_prefix: prefix.into(),
        }
    }

    /// The connection prefix this store resolves tenant connections with.
    pub fn connection_prefix(&self) -> &str {
        &self.connection_prefix
    }

    /// The tenant connection for the current tenant, or an error when
    /// no tenant is current. The connection must already be registered
    /// (see the module docs); an unregistered tenant fails here.
    fn connection(&self) -> laravel::Result<db::Connection> {
        let Some(id) = TenantContext::current_id() else {
            return Err(laravel::Error::msg(
                "tenancy: no tenant is current; `TenantStore` needs a tenant \
                 (a key-value store with no tenant has no database)",
            ));
        };
        let name = format!("{}{}", self.connection_prefix, id);
        db::connection(&name)
    }

    /// Create the `tenant_data` table if it does not exist yet, on the
    /// current tenant's connection.
    async fn ensure_table(&self) -> laravel::Result<()> {
        let connection = self.connection()?;
        connection
            .query(create_table_sql(connection.driver()))
            .statement()
            .await?;
        Ok(())
    }

    /// Read a value, or `None` on a miss. Errors when no tenant is
    /// current.
    pub async fn get(&self, key: &str) -> laravel::Result<Option<String>> {
        self.ensure_table().await?;
        let connection = self.connection()?;
        // Raw queries take the backend's own placeholders: `$1` on
        // PostgreSQL, `?` on SQLite and MySQL.
        let sql = match connection.driver() {
            db::Driver::Postgres => "SELECT value FROM tenant_data WHERE key = $1",
            db::Driver::MySql | db::Driver::MariaDb => {
                "SELECT value FROM tenant_data WHERE `key` = ?"
            }
            _ => "SELECT value FROM tenant_data WHERE key = ?",
        };
        let row = connection.query(sql).bind(key).select_one().await?;
        match row {
            Some(row) => Ok(Some(row.try_get::<String>("value")?)),
            None => Ok(None),
        }
    }

    /// Store a value, creating or replacing the row for `key`. Errors
    /// when no tenant is current.
    pub async fn put(&self, key: &str, value: &str) -> laravel::Result<()> {
        self.ensure_table().await?;
        let connection = self.connection()?;
        let sql = put_sql(connection.driver());
        connection
            .query(sql)
            .bind(key)
            .bind(value)
            .statement()
            .await?;
        Ok(())
    }

    /// Remove a key. Removing a key that does not exist is a no-op.
    /// Errors when no tenant is current.
    pub async fn forget(&self, key: &str) -> laravel::Result<()> {
        self.ensure_table().await?;
        let connection = self.connection()?;
        let sql = match connection.driver() {
            db::Driver::Postgres => "DELETE FROM tenant_data WHERE key = $1",
            db::Driver::MySql | db::Driver::MariaDb => "DELETE FROM tenant_data WHERE `key` = ?",
            _ => "DELETE FROM tenant_data WHERE key = ?",
        };
        connection.query(sql).bind(key).statement().await?;
        Ok(())
    }

    /// Whether a key exists. Errors when no tenant is current.
    pub async fn has(&self, key: &str) -> laravel::Result<bool> {
        Ok(self.get(key).await?.is_some())
    }

    /// Store a typed value as JSON. Errors when no tenant is current,
    /// or when the value cannot be serialized.
    pub async fn put_json<T: Serialize + Send + Sync>(
        &self,
        key: &str,
        value: &T,
    ) -> laravel::Result<()> {
        let json =
            serde_json::to_string(value).map_err(|error| laravel::Error::msg(error.to_string()))?;
        self.put(key, &json).await
    }

    /// Read a typed value stored with [`TenantStore::put_json`], or
    /// `None` on a miss. Errors when no tenant is current, or when the
    /// stored value is not valid JSON for `T`.
    pub async fn get_json<T: for<'de> Deserialize<'de>>(
        &self,
        key: &str,
    ) -> laravel::Result<Option<T>> {
        let Some(json) = self.get(key).await? else {
            return Ok(None);
        };
        serde_json::from_str(&json)
            .map(Some)
            .map_err(|error| laravel::Error::msg(error.to_string()))
    }
}

#[cfg(test)]
mod tests {
    use super::{create_table_sql, put_sql};
    use laravel::db::Driver;

    #[test]
    fn mysql_dialect_avoids_text_key_and_on_conflict() {
        for driver in [Driver::MySql, Driver::MariaDb] {
            assert!(create_table_sql(driver).contains("VARCHAR(191)"));
            assert!(put_sql(driver).contains("ON DUPLICATE KEY UPDATE"));
            assert!(!put_sql(driver).contains("ON CONFLICT"));
        }
        for driver in [Driver::Sqlite, Driver::Postgres] {
            assert!(create_table_sql(driver).contains("key TEXT PRIMARY KEY"));
            assert!(put_sql(driver).contains("ON CONFLICT"));
        }
        assert!(put_sql(Driver::Postgres).contains("$1"));
        assert!(put_sql(Driver::Sqlite).contains("?"));
    }
}
