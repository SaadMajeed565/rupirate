//! Actions: what runs when a login reaches medium or high risk.
//!
//! `Notify` queues the warning mail (skipped when no address is
//! known, or when notifications are disabled in config). `Block`
//! marks the attempt blocked, fires `SuspiciousLoginBlocked`, and
//! stops later actions. Custom actions implement `LoginAction`, or
//! wrap a closure with `Action::from_fn`.
//!
//! Only the actions for the matching level run. Put `Block` last,
//! and put `Notify` before it when the user should get the warning
//! before the login is cut off.

use std::pin::Pin;
use std::sync::Arc;

use std::future::Future;

use crate::attempt::LoginAttempt;
use crate::events::SuspiciousLoginBlocked;
use crate::mail::SuspiciousLoginMail;
use crate::policy::Assessment;
use crate::store::AttemptStore;

/// What an action sees: the attempt, its assessment, the store, and
/// whether notifications are enabled.
pub struct ActionContext<'a> {
    /// The attempt the action runs for.
    pub attempt: &'a LoginAttempt,
    /// The assessment that triggered the action.
    pub assessment: &'a Assessment,
    /// The attempt store (so `Block` can persist the block).
    pub store: &'a dyn AttemptStore,
    /// Whether notifications are enabled (`notify_on_suspicious`).
    pub notify_enabled: bool,
}

/// A custom action. Implement it for anything the built-ins do not
/// cover: ask for a second factor, alert a security team, …
/// The attempt and assessment are passed by value, so the returned
/// future can outlive the call.
pub trait LoginAction: Send + Sync {
    /// Run the action. Errors propagate to the caller; earlier actions
    /// are not rolled back.
    fn execute<'a>(
        &'a self,
        attempt: LoginAttempt,
        assessment: Assessment,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>;
}

/// A custom action built from a closure. The closure returns a boxed
/// future, so it may await.
type AsyncActionFn = dyn for<'a> Fn(
        &'a LoginAttempt,
        &'a Assessment,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>
    + Send
    + Sync;

pub struct FnAction {
    action: Box<AsyncActionFn>,
}

impl FnAction {
    pub fn new(
        action: impl for<'a> Fn(
                &'a LoginAttempt,
                &'a Assessment,
            )
                -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Self {
            action: Box::new(action),
        }
    }
}

impl LoginAction for FnAction {
    fn execute<'a>(
        &'a self,
        attempt: LoginAttempt,
        assessment: Assessment,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>> {
        Box::pin(async move {
            let future = (self.action)(&attempt, &assessment);
            future.await
        })
    }
}

/// A custom action built from a synchronous closure.
type SyncActionFn = dyn Fn(&LoginAttempt, &Assessment) -> laravel::Result<()> + Send + Sync;

pub struct SyncFnAction {
    action: Box<SyncActionFn>,
}

impl SyncFnAction {
    pub fn new(
        action: impl Fn(&LoginAttempt, &Assessment) -> laravel::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Self {
            action: Box::new(action),
        }
    }
}

impl LoginAction for SyncFnAction {
    fn execute<'a>(
        &'a self,
        attempt: LoginAttempt,
        assessment: Assessment,
    ) -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>> {
        let result = (self.action)(&attempt, &assessment);
        Box::pin(async move { result })
    }
}

/// One action a policy runs at a risk level.
#[derive(Clone)]
pub enum Action {
    /// Queue the warning mail to the user's address.
    Notify,
    /// Mark the attempt blocked and fire `SuspiciousLoginBlocked`.
    /// Stops later actions.
    Block,
    /// An application action.
    Custom(Arc<dyn LoginAction>),
}

impl Action {
    /// Build a custom action from a closure that returns a boxed
    /// future:
    ///
    /// ```ignore
    /// Action::from_fn(|attempt, _| {
    ///     Box::pin(async move {
    ///         tracing::warn!(user = %attempt.user_id.clone().unwrap_or_default(), "suspicious login");
    ///         Ok(())
    ///     })
    /// })
    /// ```
    pub fn from_fn(
        action: impl for<'a> Fn(
                &'a LoginAttempt,
                &'a Assessment,
            )
                -> Pin<Box<dyn Future<Output = laravel::Result<()>> + Send + 'a>>
            + Send
            + Sync
            + 'static,
    ) -> Self {
        Action::Custom(Arc::new(FnAction::new(action)))
    }

    /// Build a custom action from a synchronous closure.
    pub fn from_sync_fn(
        action: impl Fn(&LoginAttempt, &Assessment) -> laravel::Result<()> + Send + Sync + 'static,
    ) -> Self {
        Action::Custom(Arc::new(SyncFnAction::new(action)))
    }

    /// Run the action. Returns `true` when later actions must stop
    /// (`Block`); `false` otherwise.
    pub async fn execute(&self, ctx: &ActionContext<'_>) -> laravel::Result<bool> {
        match self {
            Action::Notify => {
                if !ctx.notify_enabled {
                    return Ok(false);
                }
                let Some(email) = ctx.attempt.email.clone() else {
                    // Users without an address are skipped, as upstream.
                    return Ok(false);
                };
                laravel::mail::to(email)
                    .queue(SuspiciousLoginMail::new(
                        ctx.attempt.clone(),
                        ctx.assessment.clone(),
                    ))
                    .await?;
                Ok(false)
            }
            Action::Block => {
                if ctx.attempt.id > 0 {
                    ctx.store.mark_blocked(ctx.attempt.id).await?;
                }
                let user_id = ctx
                    .attempt
                    .user_id
                    .clone()
                    .unwrap_or_else(|| ctx.attempt.identifier.clone());
                laravel::event::dispatch(SuspiciousLoginBlocked {
                    user_id,
                    ip: ctx.attempt.ip.clone(),
                    device: ctx.attempt.device.clone(),
                    reason: ctx
                        .assessment
                        .reasons
                        .iter()
                        .map(|reason| reason.detail.clone())
                        .collect::<Vec<_>>()
                        .join("; "),
                    score: ctx.assessment.score,
                    attempt_id: Some(ctx.attempt.id),
                })
                .await?;
                Ok(true)
            }
            Action::Custom(action) => {
                action
                    .execute(ctx.attempt.clone(), ctx.assessment.clone())
                    .await?;
                Ok(false)
            }
        }
    }
}

impl std::fmt::Debug for Action {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Action::Notify => f.write_str("Notify"),
            Action::Block => f.write_str("Block"),
            Action::Custom(_) => f.write_str("Custom(..)"),
        }
    }
}
