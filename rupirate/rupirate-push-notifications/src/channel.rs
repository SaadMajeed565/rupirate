use laravel::notification;

use crate::error::PushError;
use crate::message::PushMessage;
use crate::push::Push;
use crate::subscriptions::Subscriptions;
use crate::target::PushRoute;

/// The framework notification channel for push.
///
/// Add it to a notification's channels and build the message with
/// a `#[via(PushChannel)]` method; the notifiable returns its
/// [`PushRoute`] from `Receives<PushChannel>`:
///
/// ```ignore
/// #[notification]
/// impl InvoicePaid {
///     #[via(PushChannel)]
///     fn push(&self, user: &User) -> PushMessage {
///         PushMessage::alert("Invoice paid", "Your invoice is paid.")
///             .data("invoice_id", self.invoice_id.to_string())
///     }
/// }
///
/// impl Receives<PushChannel> for User {
///     fn route(&self) -> Option<PushRoute> {
///         PushRoute::new(self.push_targets.clone()).ok()
///     }
/// }
/// ```
///
/// Queued delivery uses the framework's channel job, which retries
/// transient failures and gives up on permanent ones; this
/// package's error statuses are mapped for exactly that rule. When
/// the route names an owner and a [`Subscriptions`] registry is
/// registered, dead targets are pruned after the send.
///
/// A send counts as delivered when at least one target accepts.
/// When every target fails, the error is the first retryable one
/// when there is one, so the queue retries a batch that might
/// still land, and a permanent error otherwise.
#[derive(Clone, Copy)]
pub struct PushChannel;

#[notification::channel(name = "rupirate.push.v1")]
impl PushChannel {
    async fn send(route: PushRoute, message: PushMessage) -> laravel::Result<()> {
        let push = laravel::resolve::<Push>().await.map_err(|_| {
            PushError::config(
                "the push service is not registered; add PushServiceProvider to the application",
            )
            .into_laravel_error()
        })?;
        let outcomes = push
            .send_many(route.targets(), &message)
            .await
            .map_err(|error| error.into_laravel_error())?;
        if let Some(owner) = route.owner_id() {
            if let Ok(subscriptions) = laravel::resolve::<Subscriptions>().await {
                subscriptions.prune(owner, &outcomes);
            }
        }
        if outcomes.iter().any(|outcome| outcome.result.is_ok()) {
            return Ok(());
        }
        let mut first_permanent: Option<PushError> = None;
        for outcome in outcomes {
            if let Err(error) = outcome.result {
                if error.is_retryable() {
                    return Err(error.into_laravel_error());
                }
                if first_permanent.is_none() {
                    first_permanent = Some(error);
                }
            }
        }
        Err(first_permanent
            .unwrap_or_else(|| PushError::invalid("the push route has no targets"))
            .into_laravel_error())
    }

    fn check(message: &PushMessage) -> laravel::Result<()> {
        message
            .validate()
            .map_err(|error| error.into_laravel_error())
    }
}
