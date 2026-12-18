use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::permissions::Permissions;
use crate::roles::Roles;

/// Create a role.
///
/// ```console
/// $ cargo run -- permission:create-role admin
/// Created role 'admin' (id 1).
/// $ cargo run -- permission:create-role admin --guard api
/// Created role 'admin' (id 2).
/// ```
#[derive(clap::Parser)]
#[command(name = "permission:create-role", about = "Create a role")]
pub struct CreateRole {
    /// The role name.
    pub name: String,

    /// The guard to create it under (default: the package's default
    /// guard).
    #[arg(long)]
    pub guard: Option<String>,
}

#[laravel::console::command]
impl CreateRole {
    async fn handle(self, console: &mut Console, roles: Inject<Roles>) -> laravel::Result<()> {
        let role = roles.create(&self.name, self.guard.as_deref()).await?;
        console.line(format!("Created role '{}' (id {}).", role.name, role.id));
        Ok(())
    }
}

/// Create a permission.
///
/// ```console
/// $ cargo run -- permission:create-permission "edit posts"
/// Created permission 'edit posts' (id 1).
/// ```
#[derive(clap::Parser)]
#[command(name = "permission:create-permission", about = "Create a permission")]
pub struct CreatePermission {
    /// The permission name.
    pub name: String,

    /// The guard to create it under (default: the package's default
    /// guard).
    #[arg(long)]
    pub guard: Option<String>,
}

#[laravel::console::command]
impl CreatePermission {
    async fn handle(
        self,
        console: &mut Console,
        permissions: Inject<Permissions>,
    ) -> laravel::Result<()> {
        let permission = permissions
            .create(&self.name, self.guard.as_deref())
            .await?;
        console.line(format!(
            "Created permission '{}' (id {}).",
            permission.name, permission.id
        ));
        Ok(())
    }
}

/// Clear the cached permissions.
#[laravel::console::command("permission:cache-reset")]
pub async fn cache_reset(
    console: &mut Console,
    permissions: Inject<Permissions>,
) -> laravel::Result<()> {
    permissions.forget_cached().await;
    console.line("Permission cache cleared.");
    Ok(())
}

/// List all roles and permissions, with their guards (and their team,
/// when teams are enabled).
///
/// ```console
/// $ cargo run -- permission:show
/// Roles:
///   admin (guard: web)
///   editor (guard: web)
/// Permissions:
///   delete posts (guard: web)
///   edit posts (guard: web)
/// ```
#[laravel::console::command("permission:show")]
pub async fn show(
    console: &mut Console,
    roles: Inject<Roles>,
    permissions: Inject<Permissions>,
) -> laravel::Result<()> {
    let teams = permissions.teams_enabled();
    let roles = roles.all().await?;
    console.line("Roles:");
    if roles.is_empty() {
        console.line("  (none)");
    } else {
        for role in &roles {
            if teams {
                let team = role
                    .team_id
                    .map_or_else(|| "global".to_string(), |id| id.to_string());
                console.line(format!(
                    "  {} (guard: {}, team: {})",
                    role.name, role.guard_name, team
                ));
            } else {
                console.line(format!("  {} (guard: {})", role.name, role.guard_name));
            }
        }
    }
    let all = permissions.all().await?;
    console.line("Permissions:");
    if all.is_empty() {
        console.line("  (none)");
    } else {
        for permission in &all {
            console.line(format!(
                "  {} (guard: {})",
                permission.name, permission.guard_name
            ));
        }
    }
    Ok(())
}
