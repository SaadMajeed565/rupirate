//! Route middleware: keep users without a role or permission out of a
//! route, instead of checking `can()` in every handler.
//!
//! Upstream Spatie's `role` / `permission` middleware, for Laravel Rust.
//! Attach them after the authentication middleware, so guests never
//! reach them (a guest that does reach them gets a `403`, not a login
//! redirect: the redirect is `Authenticate`'s job):
//!
//! ```no_run
//! # use laravel::Application;
//! # use laravel::auth::{Authenticatable, Authenticate, RememberToken};
//! # use laravel::hash::PasswordHash;
//! # use laravel::model::model;
//! # use laravel::time::Timestamp;
//! # use rupirate_permission::{RequirePermission, RequireRole};
//! # #[model]
//! # #[derive(Authenticatable)]
//! # pub struct User {
//! #     pub id: i64,
//! #     pub email: String,
//! #     #[serde(skip)]
//! #     pub password: PasswordHash,
//! #     #[serde(skip)]
//! #     pub remember_token: Option<RememberToken>,
//! #     pub created_at: Timestamp,
//! #     pub updated_at: Timestamp,
//! # }
//! # async fn index() -> String { "ok".to_string() }
//! # async fn store() -> String { "ok".to_string() }
//! Application::configure()
//!     .with_routing(|routing, _| {
//!         routing.web(|route| {
//!             route
//!                 .middleware(Authenticate)
//!                 .middleware(RequireRole::<User>::new(["admin"]))
//!                 .group(|route| {
//!                     route.get("/admin", index);
//!                 });
//!             route
//!                 .middleware(Authenticate)
//!                 .middleware(RequirePermission::<User>::new(["edit posts"]))
//!                 .group(|route| {
//!                     route.post("/posts", store);
//!                 });
//!         });
//!     });
//! ```
//!
//! By default the middleware checks the `user` model type and any of
//! the listed roles or permissions, the Spatie reading, where a
//! pipe-separated list means "any of these". Use `.all()` to require
//! every listed role or permission instead, `.model_type("team")` when
//! the logged-in user is some other model type, and `.guard("api")`
//! to check under another guard (the default is the package's
//! default guard).
//!
//! The middleware resolves the logged-in user through the framework's
//! auth (`request.user::<U>()`), so the user type must be registered
//! with a guard (the session guard, or a request guard such as
//! sanctum's). Its id may be an integer or a string id (a UUID, a
//! ULID): the middleware passes it through as a [`ModelId`]. With
//! teams enabled, attach [`SetTeam`](crate::teams::SetTeam) before
//! these middleware, so the checks see the request's team. A denied
//! request is a `403` and is logged; a database error fails closed
//! with a `500`, never a pass.

use std::marker::PhantomData;

use laravel::auth::Authenticatable;
use laravel::http::{Middleware, Next, Request, Response};

use crate::model_id::ModelId;
use crate::permissions::Permissions;
use crate::roles::Roles;

/// Let through only requests whose user holds at least one of the
/// listed roles (`.all()` to require every one instead).
#[derive(Clone, Debug)]
pub struct RequireRole<U> {
    roles: Vec<String>,
    all: bool,
    model_type: String,
    guard: Option<String>,
    _user: PhantomData<U>,
}

impl<U> RequireRole<U> {
    /// Roles, any of which passes. An empty list denies everything.
    /// if a route needs no role check, do not attach this middleware.
    pub fn new(roles: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            roles: roles.into_iter().map(Into::into).collect(),
            all: false,
            model_type: "user".to_string(),
            guard: None,
            _user: PhantomData,
        }
    }

    /// Require every listed role instead of any one of them.
    pub fn all(mut self) -> Self {
        self.all = true;
        self
    }

    /// The model type the logged-in user is stored as (default
    /// `"user"`).
    pub fn model_type(mut self, model_type: impl Into<String>) -> Self {
        self.model_type = model_type.into();
        self
    }

    /// The guard to check under (default: the package's default guard).
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = Some(guard.into());
        self
    }
}

impl<U: Authenticatable> Middleware for RequireRole<U>
where
    U::Id: Into<ModelId>,
{
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let roles = laravel::resolve::<Roles>().await?;
        let user: Option<U> = request.user().await?;
        let Some(user) = user else {
            log::warn!(
                "permission: guest denied by role middleware (roles: {})",
                self.roles.join(", ")
            );
            return Err(laravel::abort(403));
        };
        let id: ModelId = user.auth_id().into();
        let allowed = if self.all {
            roles
                .has_all(
                    &self.model_type,
                    id.clone(),
                    &self.roles.iter().map(String::as_str).collect::<Vec<_>>(),
                    self.guard.as_deref(),
                )
                .await?
        } else {
            roles
                .has_any(
                    &self.model_type,
                    id.clone(),
                    &self.roles.iter().map(String::as_str).collect::<Vec<_>>(),
                    self.guard.as_deref(),
                )
                .await?
        };
        if !allowed {
            log::warn!(
                "permission: {} {} denied by role middleware (roles: {}, guard: {})",
                self.model_type,
                id,
                self.roles.join(", "),
                self.guard.as_deref().unwrap_or("default")
            );
            return Err(laravel::abort(403));
        }
        Ok(next.run(request).await)
    }
}

/// Let through only requests whose user holds at least one of the
/// listed permissions (`.all()` to require every one instead).
#[derive(Clone, Debug)]
pub struct RequirePermission<U> {
    permissions: Vec<String>,
    all: bool,
    model_type: String,
    guard: Option<String>,
    _user: PhantomData<U>,
}

impl<U> RequirePermission<U> {
    /// Permissions, any of which passes. An empty list denies
    /// everything, if a route needs no permission check, do not
    /// attach this middleware.
    pub fn new(permissions: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            permissions: permissions.into_iter().map(Into::into).collect(),
            all: false,
            model_type: "user".to_string(),
            guard: None,
            _user: PhantomData,
        }
    }

    /// Require every listed permission instead of any one of them.
    pub fn all(mut self) -> Self {
        self.all = true;
        self
    }

    /// The model type the logged-in user is stored as (default
    /// `"user"`).
    pub fn model_type(mut self, model_type: impl Into<String>) -> Self {
        self.model_type = model_type.into();
        self
    }

    /// The guard to check under (default: the package's default guard).
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = Some(guard.into());
        self
    }
}

impl<U: Authenticatable> Middleware for RequirePermission<U>
where
    U::Id: Into<ModelId>,
{
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let permissions = laravel::resolve::<Permissions>().await?;
        let user: Option<U> = request.user().await?;
        let Some(user) = user else {
            log::warn!(
                "permission: guest denied by permission middleware (permissions: {})",
                self.permissions.join(", ")
            );
            return Err(laravel::abort(403));
        };
        let id: ModelId = user.auth_id().into();
        let allowed = if self.all {
            permissions
                .has_all(
                    &self.model_type,
                    id.clone(),
                    &self
                        .permissions
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    self.guard.as_deref(),
                )
                .await?
        } else {
            permissions
                .has_any(
                    &self.model_type,
                    id.clone(),
                    &self
                        .permissions
                        .iter()
                        .map(String::as_str)
                        .collect::<Vec<_>>(),
                    self.guard.as_deref(),
                )
                .await?
        };
        if !allowed {
            log::warn!(
                "permission: {} {} denied by permission middleware (permissions: {}, guard: {})",
                self.model_type,
                id,
                self.permissions.join(", "),
                self.guard.as_deref().unwrap_or("default")
            );
            return Err(laravel::abort(403));
        }
        Ok(next.run(request).await)
    }
}

/// Let through only requests whose user holds at least one of the
/// listed names as a role **or** as a permission: the upstream Spatie
/// `role_or_permission` middleware. A name that is both a role and a
/// permission passes on either. `.all()` requires every listed name
/// as a role or a permission instead.
#[derive(Clone, Debug)]
pub struct RequireRoleOrPermission<U> {
    names: Vec<String>,
    all: bool,
    model_type: String,
    guard: Option<String>,
    _user: PhantomData<U>,
}

impl<U> RequireRoleOrPermission<U> {
    /// Names, any of which passes as a role or as a permission. An
    /// empty list denies everything, if a route needs no check, do not
    /// attach this middleware.
    pub fn new(names: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self {
            names: names.into_iter().map(Into::into).collect(),
            all: false,
            model_type: "user".to_string(),
            guard: None,
            _user: PhantomData,
        }
    }

    /// Require every listed name as a role or a permission instead of
    /// any one of them.
    pub fn all(mut self) -> Self {
        self.all = true;
        self
    }

    /// The model type the logged-in user is stored as (default
    /// `"user"`).
    pub fn model_type(mut self, model_type: impl Into<String>) -> Self {
        self.model_type = model_type.into();
        self
    }

    /// The guard to check under (default: the package's default guard).
    pub fn guard(mut self, guard: impl Into<String>) -> Self {
        self.guard = Some(guard.into());
        self
    }
}

impl<U: Authenticatable> Middleware for RequireRoleOrPermission<U>
where
    U::Id: Into<ModelId>,
{
    async fn handle(&self, request: Request, next: Next) -> laravel::Result<Response> {
        let roles = laravel::resolve::<Roles>().await?;
        let permissions = laravel::resolve::<Permissions>().await?;
        let user: Option<U> = request.user().await?;
        let Some(user) = user else {
            log::warn!(
                "permission: guest denied by role-or-permission middleware (names: {})",
                self.names.join(", ")
            );
            return Err(laravel::abort(403));
        };
        let id: ModelId = user.auth_id().into();
        let names: Vec<&str> = self.names.iter().map(String::as_str).collect();
        let allowed = if self.names.is_empty() {
            // An empty list denies: there is nothing to check, so
            // there is nothing that could pass.
            false
        } else if self.all {
            let mut ok = true;
            for name in &names {
                if !roles
                    .has(&self.model_type, id.clone(), name, self.guard.as_deref())
                    .await?
                    && !permissions
                        .has(&self.model_type, id.clone(), name, self.guard.as_deref())
                        .await?
                {
                    ok = false;
                    break;
                }
            }
            ok
        } else {
            roles
                .has_any(&self.model_type, id.clone(), &names, self.guard.as_deref())
                .await?
                || permissions
                    .has_any(&self.model_type, id.clone(), &names, self.guard.as_deref())
                    .await?
        };
        if !allowed {
            log::warn!(
                "permission: {} {} denied by role-or-permission middleware (names: {}, guard: {})",
                self.model_type,
                id,
                self.names.join(", "),
                self.guard.as_deref().unwrap_or("default")
            );
            return Err(laravel::abort(403));
        }
        Ok(next.run(request).await)
    }
}
