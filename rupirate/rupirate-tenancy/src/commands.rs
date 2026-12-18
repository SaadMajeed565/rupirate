//! Tenant commands: `tenants:list`, `tenants:create`, `tenants:delete`,
//! `tenants:migrate`, and `tenants:seed`.
//!
//! `tenants:rollback` is deliberately absent (blocked, not forgotten).
//! The framework's migrator only runs forward: in laravel-rust-database
//! 0.3.0 (`src/db/migrations.rs`), `Migrator` exposes only `migrate()`
//! (line 238), `ran()` (252), `has_run()` (220), and `load_schema()`
//! (226); a `Migration` (line 140) holds only a name and a single `Step`
//! (line 159)
//! wrapping the migration file's `migrate` function, with no `down`
//! step; and the only migration commands are `migrate`,
//! `migrate:fresh`, and `migrate:status`. The framework docs say
//! "Migrations only run forward, so to undo a change, add a new
//! migration." There is nothing for a rollback to run, and
//! `migrate:fresh` (drop every table, then migrate) is not a rollback,
//! so it is not shipped under that name. A rollback needs a framework
//! `down` step first.

use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::models::Tenant;
use crate::Tenancy;

/// List every tenant.
#[laravel::console::command("tenants:list")]
pub async fn list_tenants(console: &mut Console, tenancy: Inject<Tenancy>) -> laravel::Result<()> {
    let tenants = tenancy.tenants().all().await?;
    if tenants.is_empty() {
        console.info("No tenants found.");
        return Ok(());
    }
    console.table(
        ["ID", "Domain", "Database"],
        tenants.iter().map(|tenant| {
            [
                tenant.id.clone(),
                tenant.domain.clone(),
                redact_database_url(tenant.database.as_str()),
            ]
        }),
    );
    Ok(())
}

/// Redact the password in a database connection URL, if one is embedded
/// (`postgres://user:pass@host/db` → `postgres://user:***@host/db`).
/// URLs without credentials are returned unchanged. Used wherever a
/// database URL is shown to a human (notably `tenants:list`) so a
/// password is never printed to a terminal or captured in logs.
fn redact_database_url(url: &str) -> String {
    let Some(scheme_end) = url.find("://") else {
        return url.to_owned();
    };
    let rest = &url[scheme_end + 3..];
    // Authority ends at the first '/', '?' or '#'.
    let authority_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..authority_end];
    let Some(at) = authority.rfind('@') else {
        return url.to_owned();
    };
    let userinfo = &authority[..at];
    let Some(colon) = userinfo.find(':') else {
        return url.to_owned();
    };
    let mut out = String::with_capacity(url.len());
    out.push_str(&url[..scheme_end + 3]);
    out.push_str(&userinfo[..colon]);
    out.push_str(":***");
    out.push_str(&url[scheme_end + 3 + at..]);
    out
}

/// Validate a `--database` URL before `tenants:create` stores it (L9).
///
/// A SQLite URL without `?mode=rwc` used to be stored happily and only
/// fail later with SQLite error 14 at first use, so the check is strict
/// for SQLite: a non-empty file path plus `mode=rwc` in the query. Other
/// drivers need a scheme and something after `://`. A bare name (a
/// configured template name, per the `--database` help) is rejected here —
/// template names are resolved elsewhere, and storing one as a URL would
/// fail the same way at first use.
pub fn validate_database_url(url: &str) -> Result<(), String> {
    // The in-memory database is a valid tenant database.
    if url == "sqlite::memory:" {
        return Ok(());
    }
    let Some(scheme_end) = url.find("://") else {
        return Err(format!(
            "invalid database URL `{url}`: expected a URL such as \
             sqlite:///data/acme.db?mode=rwc"
        ));
    };
    let scheme = &url[..scheme_end];
    if scheme.is_empty()
        || !scheme
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '-' || c == '.')
    {
        return Err(format!("invalid database URL `{url}`: bad scheme"));
    }
    let rest = &url[scheme_end + 3..];
    if rest.is_empty() {
        return Err(format!("invalid database URL `{url}`: nothing after `://`"));
    }
    if scheme == "sqlite" {
        let path = rest.split(['?', '#']).next().unwrap_or("");
        if path.is_empty() {
            return Err(format!("invalid SQLite database URL `{url}`: no file path"));
        }
        // An in-memory database needs no file and no mode.
        if path == ":memory:" {
            return Ok(());
        }
        let query = rest.split('?').nth(1).unwrap_or("");
        let has_rwc = query.split('&').any(|pair| pair == "mode=rwc");
        if !has_rwc {
            return Err(format!(
                "invalid SQLite database URL `{url}`: SQLite tenant files \
                 need `?mode=rwc` (e.g. sqlite:///data/acme.db?mode=rwc), \
                 otherwise the first use fails with SQLite error 14"
            ));
        }
    }
    Ok(())
}

/// Create a tenant record on the central database.
///
/// ```text
/// laravel tenants:create acme acme.example.com --database=sqlite:///data/acme.db
/// laravel tenants:create acme acme.example.com --derive-database --migrate
/// ```
///
/// With `--derive-database`, the database URL is derived from the
/// tenant id (see [`TenantDatabases::derived_url`](crate::TenantDatabases::derived_url)) and `--database`
/// must be omitted. With `--migrate`, the application's migrations run
/// on the new tenant's database after the create, by re-invoking the
/// application binary (`migrate --database=tenant_<id> --force`); for
/// Postgres/MySQL the database must already exist, because the crate
/// cannot create server-side databases. SQLite files are created on
/// first use (`mode=rwc`); the `--migrate` step is what populates the
/// new database. The migrate step lives in the CLI layer only, since it
/// needs the application binary: there is no migrate option on the
/// [`Tenants::create`](crate::Tenants::create) service method.
#[derive(clap::Parser)]
#[command(name = "tenants:create")]
pub struct CreateTenant {
    /// The tenant's id, e.g. `acme`.
    id: String,
    /// The domain that identifies the tenant, e.g. `acme.example.com`.
    domain: String,
    /// The tenant database's connection URL, e.g. `sqlite:///data/acme.db?mode=rwc`.
    /// A bare template name is rejected here; use the service method to create
    /// a tenant from a template name. Optional when `--derive-database` is set.
    #[arg(long)]
    database: Option<String>,
    /// Derive the database URL from the tenant id instead of passing
    /// `--database` (see [`TenantDatabases::derived_url`](crate::TenantDatabases::derived_url)).
    #[arg(long)]
    derive_database: bool,
    /// Run the application's migrations on the new tenant's database
    /// after creating it. For Postgres/MySQL the database must already
    /// exist; the crate cannot create server-side databases.
    #[arg(long)]
    migrate: bool,
    /// Print the migrate command instead of running it (only used with
    /// `--migrate`).
    #[arg(long)]
    dry_run: bool,
    /// Allow a SQLite database file outside the configured tenant
    /// database directory (`TENANCY_DATABASE_DIRECTORY`). The file must
    /// still not be another tenant's database.
    #[arg(long)]
    allow_outside_directory: bool,
}

#[laravel::console::command]
impl CreateTenant {
    async fn handle(self, console: &mut Console, tenancy: Inject<Tenancy>) -> laravel::Result<()> {
        if let Err(error) = crate::tenancy::validate_tenant_id(&self.id) {
            return Err(laravel::Error::msg(error));
        }
        if self.derive_database && self.database.is_some() {
            return Err(laravel::Error::msg(
                "tenants:create takes either --database or --derive-database, not both",
            ));
        }
        let tenant = if self.derive_database {
            tenancy
                .tenants()
                .create_with_derived_database(&self.id, &self.domain)
                .await?
        } else {
            let Some(database) = &self.database else {
                return Err(laravel::Error::msg(
                    "tenants:create needs --database or --derive-database",
                ));
            };
            if let Err(error) = validate_database_url(database) {
                return Err(laravel::Error::msg(error));
            }
            tenancy
                .tenants()
                .create_with_options(
                    &self.id,
                    &self.domain,
                    database,
                    crate::tenancy::CreateOptions {
                        allow_outside_directory: self.allow_outside_directory,
                    },
                )
                .await?
        };
        console.success(format!(
            "Tenant `{}` created ({} → {}).",
            tenant.id,
            tenant.domain,
            redact_database_url(&tenant.database)
        ));
        if self.migrate {
            console.step(format!("Migrating tenant `{}`...", tenant.id));
            let args = migrate_args(&tenancy, &tenant);
            let label = format!("Migrating tenant `{}`", tenant.id);
            if !run_app_command(console, &args, self.dry_run, &label).await? {
                return Err(laravel::Error::msg(format!(
                    "migrating tenant `{}` failed",
                    tenant.id
                )));
            }
            if !self.dry_run {
                console.success(format!("Tenant `{}` migrated.", tenant.id));
                if let Err(error) = laravel::event::dispatch(crate::events::TenantMigrated {
                    tenant: tenant.clone(),
                })
                .await
                {
                    log::warn!("tenancy: TenantMigrated dispatch failed: {error}");
                }
            }
        }
        Ok(())
    }
}

/// Delete a tenant record (and drop its runtime connection).
///
/// The tenant's database itself is left alone.
#[derive(clap::Parser)]
#[command(name = "tenants:delete")]
pub struct DeleteTenant {
    /// The tenant's id.
    id: String,
    /// Skip the confirmation prompt.
    #[arg(long)]
    force: bool,
}

#[laravel::console::command]
impl DeleteTenant {
    async fn handle(self, console: &mut Console, tenancy: Inject<Tenancy>) -> laravel::Result<()> {
        let Some(tenant) = tenancy.tenants().find(&self.id).await? else {
            return Err(laravel::Error::msg(format!(
                "no tenant with id `{}`",
                self.id
            )));
        };
        if !self.force
            && !console
                .confirm(format!(
                    "Delete tenant `{}` ({}). Its database is left alone.",
                    tenant.id, tenant.domain
                ))
                .default(false)
                .await?
        {
            console.info("Aborted.");
            return Ok(());
        }
        let id = tenant.id.clone();
        tenancy.tenants().delete(&tenant).await?;
        log::info!("tenancy: tenant `{id}` deleted");
        console.success(format!("Tenant `{id}` deleted."));
        Ok(())
    }
}

/// Run the application's migrations on every tenant database (or one
/// `--tenant`).
///
/// Each tenant's migrations run in a fresh process of the application
/// binary (`migrate --database=tenant_<id> --force`), because the
/// framework runs migrations on one named connection at a time. The
/// provider pre-registers every tenant's connection at boot, so the
/// subprocess finds it. `--dry-run` prints the commands instead of
/// running them.
#[derive(clap::Parser)]
#[command(name = "tenants:migrate")]
pub struct MigrateTenants {
    /// Migrate only this tenant.
    #[arg(long)]
    tenant: Option<String>,
    /// Print the migrate commands instead of running them.
    #[arg(long)]
    dry_run: bool,
}

#[laravel::console::command]
impl MigrateTenants {
    async fn handle(self, console: &mut Console, tenancy: Inject<Tenancy>) -> laravel::Result<()> {
        let tenants: Vec<Tenant> = match &self.tenant {
            Some(id) => match tenancy.tenants().find(id).await? {
                Some(tenant) => vec![tenant],
                None => {
                    return Err(laravel::Error::msg(format!("no tenant with id `{id}`")));
                }
            },
            None => tenancy.tenants().all().await?,
        };
        if tenants.is_empty() {
            console.info("No tenants found.");
            return Ok(());
        }

        let mut failures = 0;
        for tenant in &tenants {
            let args = migrate_args(&tenancy, tenant);
            let label = format!("Migrating tenant `{}`", tenant.id);
            if self.dry_run {
                run_app_command(console, &args, true, &label).await?;
                continue;
            }
            console.step(format!("Migrating tenant `{}`...", tenant.id));
            if run_app_command(console, &args, false, &label).await? {
                console.success(format!("Tenant `{}` migrated.", tenant.id));
                if let Err(error) = laravel::event::dispatch(crate::events::TenantMigrated {
                    tenant: tenant.clone(),
                })
                .await
                {
                    log::warn!("tenancy: TenantMigrated dispatch failed: {error}");
                }
            } else {
                failures += 1;
            }
        }
        if failures > 0 {
            return Err(laravel::Error::msg(format!(
                "{failures} tenant migration(s) failed"
            )));
        }
        Ok(())
    }
}

/// Run the application's seeders on every tenant database (or one
/// `--tenant`).
///
/// Each tenant's seeders run in a fresh process of the application
/// binary (`db:seed [seeder] --database=tenant_<id> [--force]`), because
/// the framework runs seeders on one named connection at a time. The
/// provider pre-registers every tenant's connection at boot, so the
/// subprocess finds it. Without `--force`, the `db:seed` subprocess
/// asks for confirmation, so non-interactive runs need `--force`.
/// `--dry-run` prints the commands instead of running them.
#[derive(clap::Parser)]
#[command(name = "tenants:seed")]
pub struct SeedTenants {
    /// Seed only this tenant.
    #[arg(long)]
    tenant: Option<String>,
    /// The seeder to run, instead of the default.
    #[arg(long)]
    seeder: Option<String>,
    /// Run without asking for confirmation in production (passed
    /// through to `db:seed`).
    #[arg(long)]
    force: bool,
    /// Print the seed commands instead of running them.
    #[arg(long)]
    dry_run: bool,
}

#[laravel::console::command]
impl SeedTenants {
    async fn handle(self, console: &mut Console, tenancy: Inject<Tenancy>) -> laravel::Result<()> {
        let tenants: Vec<Tenant> = match &self.tenant {
            Some(id) => match tenancy.tenants().find(id).await? {
                Some(tenant) => vec![tenant],
                None => {
                    return Err(laravel::Error::msg(format!("no tenant with id `{id}`")));
                }
            },
            None => tenancy.tenants().all().await?,
        };
        if tenants.is_empty() {
            console.info("No tenants found.");
            return Ok(());
        }

        let mut failures = 0;
        for tenant in &tenants {
            let mut args = vec!["db:seed".to_owned()];
            if let Some(seeder) = &self.seeder {
                args.push(seeder.clone());
            }
            args.push(format!(
                "--database={}",
                tenancy.databases().connection_name(tenant)
            ));
            if self.force {
                args.push("--force".to_owned());
            }
            let label = format!("Seeding tenant `{}`", tenant.id);
            if self.dry_run {
                run_app_command(console, &args, true, &label).await?;
                continue;
            }
            console.step(format!("Seeding tenant `{}`...", tenant.id));
            if run_app_command(console, &args, false, &label).await? {
                console.success(format!("Tenant `{}` seeded.", tenant.id));
            } else {
                failures += 1;
            }
        }
        if failures > 0 {
            return Err(laravel::Error::msg(format!(
                "{failures} tenant seed(s) failed"
            )));
        }
        Ok(())
    }
}

/// The `migrate` subprocess arguments for one tenant:
/// `migrate --database=tenant_<id> --force`.
fn migrate_args(tenancy: &Tenancy, tenant: &Tenant) -> Vec<String> {
    vec![
        "migrate".to_owned(),
        format!("--database={}", tenancy.databases().connection_name(tenant)),
        "--force".to_owned(),
    ]
}

/// Re-invoke the application binary with `args` in a subprocess, the
/// shared mechanism `tenants:migrate`, `tenants:seed`, and
/// `tenants:create --migrate` all use. Each tenant's migrations and
/// seeders run in a fresh process because the framework runs them on
/// one named connection at a time.
///
/// With `dry_run`, prints the command instead of running it and returns
/// `true`. Otherwise returns `true` when the subprocess succeeded and
/// `false` when it failed, after printing `{failure} failed:` with the
/// subprocess's stderr, so the caller can count failures across
/// tenants instead of stopping at the first one.
async fn run_app_command(
    console: &mut Console,
    args: &[String],
    dry_run: bool,
    failure: &str,
) -> laravel::Result<bool> {
    if dry_run {
        console.line(format!("{} {}", exe_name(), args.join(" ")));
        return Ok(true);
    }
    let exe = exe_path()?;
    let output = tokio::task::spawn_blocking({
        let args = args.to_vec();
        move || std::process::Command::new(exe).args(&args).output()
    })
    .await??;
    if output.status.success() {
        Ok(true)
    } else {
        console.error(format!(
            "{failure} failed:\n{}",
            String::from_utf8_lossy(&output.stderr)
        ));
        Ok(false)
    }
}

/// The application binary's path, for re-invoking it. Returns an error
/// instead of panicking when the binary has no resolvable path.
fn exe_path() -> laravel::Result<std::path::PathBuf> {
    std::env::current_exe().map_err(|error| {
        laravel::Error::msg(format!(
            "tenancy: could not resolve the application binary's path: {error}"
        ))
    })
}

/// The binary's file name, for `--dry-run` output. Falls back to `app`
/// when the path cannot be resolved.
fn exe_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_else(|| "app".to_owned())
}

#[cfg(test)]
mod tests {
    use super::{redact_database_url, validate_database_url};

    #[test]
    fn list_redacts_passwords_in_database_urls() {
        // QA Phase 4: tenants:list must not print embedded DB credentials.
        assert_eq!(
            redact_database_url("postgres://bob:hunter2@db.internal:5432/app"),
            "postgres://bob:***@db.internal:5432/app"
        );
        assert_eq!(
            redact_database_url("mysql://root:s3cret@127.0.0.1:3306/app?charset=utf8"),
            "mysql://root:***@127.0.0.1:3306/app?charset=utf8"
        );
        // No credentials: unchanged.
        assert_eq!(
            redact_database_url("sqlite:///tmp/acme-test.db?mode=rwc"),
            "sqlite:///tmp/acme-test.db?mode=rwc"
        );
        assert_eq!(
            redact_database_url("postgres://bob@db.internal:5432/app"),
            "postgres://bob@db.internal:5432/app"
        );
    }

    /// L9 (QA-REPORT): `tenants:create` stored an unusable SQLite URL
    /// (`sqlite:///tmp/acme-test.db`, no `?mode=rwc`) that only failed
    /// later with SQLite error 14 at first use. The command must validate
    /// the URL up front.
    #[test]
    fn create_validates_database_urls() {
        // The exact QA case: a bare SQLite path is rejected and the error
        // tells the user what to add.
        let err = validate_database_url("sqlite:///tmp/acme-test.db").unwrap_err();
        assert!(err.contains("mode=rwc"), "unexpected error: {err}");

        // With the required query it is accepted.
        assert!(validate_database_url("sqlite:///tmp/acme-test.db?mode=rwc").is_ok());
        assert!(validate_database_url("sqlite://data/acme.db?mode=rwc").is_ok());

        // The in-memory database is valid too.
        assert!(validate_database_url("sqlite::memory:").is_ok());
        assert!(validate_database_url("sqlite://:memory:").is_ok());

        // SQLite with no file path is rejected.
        assert!(validate_database_url("sqlite://?mode=rwc").is_err());
        assert!(validate_database_url("sqlite:").is_err());

        // Not a URL at all.
        assert!(validate_database_url("not-a-url").is_err());
        assert!(validate_database_url("").is_err());

        // Other drivers: a well-formed URL is accepted.
        assert!(validate_database_url("postgres://user:pass@localhost:5432/testbed").is_ok());
        assert!(validate_database_url("mysql://root@127.0.0.1:3306/app").is_ok());
        // ...but a bare host with nothing after the scheme is not.
        assert!(validate_database_url("postgres://").is_err());
    }
}
