//! The built-in endpoint: `POST /mailbox/inbound` by default.
//!
//! The handler hands the framework request to the mailbox,
//! which builds a [`crate::WebhookRequest`] from it (headers
//! plus exact raw body; form-encoded bodies are also parsed
//! into fields), and answers with the error's status and a
//! generic message. Details are logged, never returned, so a
//! forger learns nothing.
//!
//! Mailgun and SendGrid post `multipart/form-data`, which the
//! framework reads into input fields and uploaded files rather
//! than raw bytes, so this endpoint cannot see their fields.
//! For those providers, receive deliveries in your own handler
//! and call `Mailbox::receive` with a [`crate::WebhookRequest::form`],
//! as the documentation shows, or set `MAILBOX_ROUTE_ENABLED`
//! off. A multipart delivery to this endpoint is refused with
//! a 415 rather than parsed half-way.

use std::sync::Arc;

use laravel::container::Inject;
use laravel::http::{Request, Response};

use crate::drivers::MailboxDriver;
use crate::error::MailboxError;
use crate::mailbox::Mailbox;

/// The configured driver, registered by the provider. A wrapper
/// type so the container holds it beside the mailbox.
pub struct ConfiguredDriver(pub Option<Arc<dyn MailboxDriver>>);

/// Receive one inbound delivery.
pub async fn receive(
    mailbox: Inject<Mailbox>,
    driver: Inject<ConfiguredDriver>,
    mut request: Request,
) -> laravel::Result<Response> {
    let Some(driver) = &driver.0 else {
        log::warn!("mailbox delivery refused: no provider configured");
        return Err(laravel::abort_with(500, "Mailbox error"));
    };
    let content_type = request
        .header("content-type")
        .unwrap_or_default()
        .to_ascii_lowercase();
    if content_type.starts_with("multipart/form-data") {
        log::warn!("mailbox delivery refused: multipart deliveries need an application handler");
        return Err(laravel::abort_with(415, "Refused"));
    }
    match mailbox.receive_request(driver.as_ref(), &mut request).await {
        Ok(receipt) => {
            log::info!(
                "mailbox received provider={} id={} duplicate={} handled={}",
                receipt.provider,
                receipt.id.as_deref().unwrap_or("-"),
                receipt.duplicate,
                receipt.handled
            );
            Ok(Response::new("Received"))
        }
        Err(MailboxError::Ignored(_)) => Ok(Response::new("Ignored")),
        Err(error) => {
            log::warn!("mailbox delivery refused: {error}");
            Err(laravel::abort_with(
                error.http_status(),
                error.public_message(),
            ))
        }
    }
}
