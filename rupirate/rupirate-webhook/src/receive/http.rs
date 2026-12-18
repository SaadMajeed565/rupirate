//! The built-in endpoint: `POST /webhooks` by default.
//!
//! The handler hands the framework request to the receiver,
//! which reads the raw body (signature verification needs the
//! exact bytes), and answers with
//! the error's status and a generic message. Details are logged,
//! never returned, so a forger learns nothing.

use laravel::container::Inject;
use laravel::http::{Request, Response};

use super::receiver::WebhookReceiver;

/// Receive one webhook delivery.
pub async fn receive(
    receiver: Inject<WebhookReceiver>,
    mut request: Request,
) -> laravel::Result<Response> {
    match receiver.receive_request(&mut request).await {
        Ok(receipt) => {
            log::info!(
                "webhook received id={} event={} duplicate={} processed={}",
                receipt.id,
                receipt.event.as_deref().unwrap_or("-"),
                receipt.duplicate,
                receipt.processed
            );
            Ok(Response::new("Received"))
        }
        Err(error) => {
            log::warn!("webhook refused: {error}");
            Err(laravel::abort_with(
                error.http_status(),
                error.public_message(),
            ))
        }
    }
}
