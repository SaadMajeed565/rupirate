//! Stripe webhooks: signature verification and the events they dispatch.
//!
//! Stripe signs every webhook with HMAC-SHA256 over `"{timestamp}.{payload}"`
//! using the endpoint secret, sent in the `Stripe-Signature` header as
//! `t=<timestamp>,v1=<hex>`. Verification rejects a missing or stale
//! timestamp (older than the configured tolerance) and any signature that
//! doesn't match, so a forged webhook can't reach the app.
//!
//! A verified webhook is parsed into a [`WebhookEvent`] and dispatched as a
//! [`WebhookReceived`] framework event, so an app listens with:
//!
//! ```no_run
//! use laravel::event::{listener, Event};
//! use rupirate_cashier::{WebhookEvent, WebhookReceived};
//!
//! #[listener]
//! pub async fn handle_subscription(event: Event<WebhookReceived>) -> laravel::Result<()> {
//!     if let WebhookEvent::SubscriptionDeleted(subscription) = &event.event {
//!         // Revoke access for subscription.customer ...
//!     }
//!     Ok(())
//! }
//! ```

use hmac::{Hmac, KeyInit, Mac};
use serde_json::Value as Json;
use sha2::Sha256;
use subtle::ConstantTimeEq;

use crate::models::{CheckoutSession, Customer, Invoice, Subscription};

/// The header Stripe sends the webhook signature in.
pub const STRIPE_SIGNATURE_HEADER: &str = "Stripe-Signature";

/// The framework event a verified webhook dispatches.
#[derive(Debug, Clone)]
pub struct WebhookReceived {
    /// The verified, parsed webhook.
    pub event: WebhookEvent,
    /// The Stripe event id (`evt_...`), when the envelope had one, so
    /// listeners can log it, correlate on it, or dedup on it
    /// themselves. Always set for events the built-in route dispatches.
    pub id: Option<String>,
}

/// A Stripe webhook, parsed into the object it carries. Anything Cashier
/// doesn't model arrives as [`WebhookEvent::Unknown`], so no webhook is
/// ever dropped silently.
#[derive(Debug, Clone)]
pub enum WebhookEvent {
    /// `customer.created`
    CustomerCreated(Customer),
    /// `customer.updated`
    CustomerUpdated(Customer),
    /// `customer.deleted`
    CustomerDeleted(Customer),
    /// `customer.subscription.created`
    SubscriptionCreated(Subscription),
    /// `customer.subscription.updated`
    SubscriptionUpdated(Subscription),
    /// `customer.subscription.deleted`
    SubscriptionDeleted(Subscription),
    /// `invoice.paid`
    InvoicePaid(Invoice),
    /// `invoice.payment_failed`
    InvoicePaymentFailed(Invoice),
    /// `checkout.session.completed`
    CheckoutSessionCompleted(CheckoutSession),
    /// Any other event type, with its type name and raw object.
    Unknown {
        /// The event's type, such as `payment_intent.succeeded`.
        kind: String,
        /// The event's `data.object`, unparsed.
        object: Json,
    },
}

impl WebhookEvent {
    /// The event's type, such as `customer.subscription.created`.
    pub fn kind(&self) -> &str {
        match self {
            Self::CustomerCreated(_) => "customer.created",
            Self::CustomerUpdated(_) => "customer.updated",
            Self::CustomerDeleted(_) => "customer.deleted",
            Self::SubscriptionCreated(_) => "customer.subscription.created",
            Self::SubscriptionUpdated(_) => "customer.subscription.updated",
            Self::SubscriptionDeleted(_) => "customer.subscription.deleted",
            Self::InvoicePaid(_) => "invoice.paid",
            Self::InvoicePaymentFailed(_) => "invoice.payment_failed",
            Self::CheckoutSessionCompleted(_) => "checkout.session.completed",
            Self::Unknown { kind, .. } => kind,
        }
    }

    /// Parse a webhook body into an event. The body must already be
    /// signature-verified; see [`verify_signature`].
    pub fn from_json(value: &Json) -> laravel::Result<Self> {
        let kind = value
            .get("type")
            .and_then(Json::as_str)
            .ok_or_else(|| laravel::abort_with(400, "a Stripe webhook needs a `type`"))?;
        let object = value
            .get("data")
            .and_then(|data| data.get("object"))
            .cloned()
            .ok_or_else(|| laravel::abort_with(400, "a Stripe webhook needs `data.object`"))?;

        // The event type and the object must agree. A typed
        // variant is what listeners grant or revoke access on, so
        // `invoice.paid` carrying an open invoice (or a deleted
        // subscription that is still active) downgrades to
        // Unknown instead of arriving as trusted fact. Essential
        // ids must be present and non-empty too.
        let unknown = |kind: &str, object: Json| WebhookEvent::Unknown {
            kind: kind.to_owned(),
            object,
        };
        let id_ok = |object: &Json| {
            object
                .get("id")
                .and_then(Json::as_str)
                .is_some_and(|id| !id.is_empty() && id.len() <= 255)
        };
        let customer_ok = |object: &Json| match object.get("customer") {
            Some(Json::String(id)) => !id.is_empty(),
            Some(Json::Object(map)) => map
                .get("id")
                .and_then(Json::as_str)
                .is_some_and(|id| !id.is_empty()),
            _ => false,
        };
        let status = object.get("status").and_then(Json::as_str);
        // `invoice.paid` must carry amounts that agree: a present,
        // non-negative `amount_paid` covering `amount_due` (or the
        // `total` when no due is reported), and no negative total.
        // A zero invoice (all amounts 0) is legitimately paid.
        let amount = |field: &str| object.get(field).and_then(Json::as_i64);
        let invoice_paid_ok = match amount("amount_paid") {
            Some(paid) if paid >= 0 => {
                amount("total").is_none_or(|total| total >= 0)
                    && match amount("amount_due") {
                        Some(due) => due >= 0 && paid >= due,
                        None => amount("total").is_none_or(|total| paid >= total),
                    }
            }
            _ => false,
        };
        Ok(match kind {
            "customer.created" if id_ok(&object) => {
                Self::CustomerCreated(serde_json::from_value(object)?)
            }
            "customer.updated" if id_ok(&object) => {
                Self::CustomerUpdated(serde_json::from_value(object)?)
            }
            "customer.deleted"
                if id_ok(&object)
                    && object.get("deleted").and_then(Json::as_bool) == Some(true) =>
            {
                Self::CustomerDeleted(serde_json::from_value(object)?)
            }
            "customer.subscription.created" if id_ok(&object) && customer_ok(&object) => {
                Self::SubscriptionCreated(serde_json::from_value(object)?)
            }
            "customer.subscription.updated" if id_ok(&object) && customer_ok(&object) => {
                Self::SubscriptionUpdated(serde_json::from_value(object)?)
            }
            "customer.subscription.deleted"
                if id_ok(&object) && customer_ok(&object) && status == Some("canceled") =>
            {
                Self::SubscriptionDeleted(serde_json::from_value(object)?)
            }
            "invoice.paid"
                if id_ok(&object)
                    && customer_ok(&object)
                    && status == Some("paid")
                    && invoice_paid_ok =>
            {
                Self::InvoicePaid(serde_json::from_value(object)?)
            }
            "invoice.payment_failed"
                if id_ok(&object)
                    && customer_ok(&object)
                    && matches!(status, Some("open" | "uncollectible")) =>
            {
                Self::InvoicePaymentFailed(serde_json::from_value(object)?)
            }
            "checkout.session.completed"
                if id_ok(&object) && matches!(status, None | Some("complete")) =>
            {
                Self::CheckoutSessionCompleted(serde_json::from_value(object)?)
            }
            other => unknown(other, object),
        })
    }
}

/// Verify a webhook's `Stripe-Signature` header against `payload` with
/// `secret`, rejecting timestamps older than `tolerance_secs`.
///
/// # Errors
///
/// Fails when the secret is empty (a missing secret can verify nothing,
/// so the endpoint fails closed instead of accepting forged webhooks),
/// when the header is missing or malformed, the timestamp is stale,
/// or no `v1` signature matches.
pub fn verify_signature(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<()> {
    if secret.len() < 8 || secret.trim() != secret || secret.chars().any(char::is_control) {
        log::error!(
            "cashier: refusing to verify a webhook: no usable webhook secret is configured (set STRIPE_WEBHOOK_SECRET)"
        );
        return Err(laravel::Error::msg(
            "no Stripe webhook secret is configured: set STRIPE_WEBHOOK_SECRET",
        ));
    }
    let mut timestamp: Option<i64> = None;
    let mut raw_timestamp: Option<&str> = None;
    if header.len() > 1024 {
        return Err(laravel::abort_with(
            400,
            "the Stripe-Signature header is too long",
        ));
    }
    let mut signatures: Vec<&str> = Vec::new();
    for part in header.split(',') {
        let mut pair = part.splitn(2, '=');
        match (pair.next(), pair.next()) {
            (Some("t"), Some(value)) => {
                timestamp = value.parse().ok();
                raw_timestamp = Some(value);
            }
            (Some("v1"), Some(value)) => {
                if signatures.len() >= 4 || value.len() != 64 {
                    return Err(laravel::abort_with(
                        400,
                        "the Stripe-Signature header has too many signatures",
                    ));
                }
                signatures.push(value);
            }
            _ => {}
        }
    }
    let Some(timestamp) = timestamp else {
        return Err(laravel::abort_with(
            400,
            "the Stripe-Signature header has no timestamp",
        ));
    };
    if signatures.is_empty() {
        return Err(laravel::abort_with(
            400,
            "the Stripe-Signature header has no v1 signature",
        ));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    // Tolerance is clamped: a misconfigured huge value must not
    // turn replay protection off.
    if (now - timestamp).unsigned_abs() > tolerance_secs.min(3600) {
        return Err(laravel::abort_with(
            400,
            "the webhook's timestamp is outside the tolerance window",
        ));
    }

    // Sign the raw timestamp string and the raw payload bytes, exactly
    // as Stripe sent them: re-formatting the timestamp or lossy-decoding
    // the payload would sign different bytes than Stripe did.
    let mut signed = Vec::with_capacity(raw_timestamp.map_or(0, str::len) + 1 + payload.len());
    signed.extend_from_slice(raw_timestamp.unwrap_or("").as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(payload);
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes())
        .map_err(|_| laravel::Error::msg("the Stripe webhook secret is not a valid HMAC key"))?;
    mac.update(&signed);
    let expected = mac.finalize().into_bytes();
    for signature in signatures {
        let Ok(bytes) = hex_decode(signature) else {
            continue;
        };
        if constant_time_eq(&expected, &bytes) {
            return Ok(());
        }
    }
    log::warn!("cashier: webhook signature did not match (event rejected)");
    Err(laravel::abort_with(
        400,
        "the webhook's signature doesn't match",
    ))
}

/// Compare two byte strings without leaking, through timing, where they
/// first differ. Delegates to the `subtle` crate: equal-length inputs
/// are compared in constant time, and a length mismatch returns `false`
/// (lengths are not secret here: the expected value is a fixed-length
/// HMAC, so the old hand-rolled copy behaved the same way).
fn constant_time_eq(left: &[u8], right: &[u8]) -> bool {
    left.ct_eq(right).unwrap_u8() == 1
}

/// Verify `payload` against `header` with `secret`, then parse it into an
/// event. One call for the common path: verify, then parse.
pub fn verify_and_parse(
    payload: &[u8],
    header: &str,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<WebhookEvent> {
    verify_signature(payload, header, secret, tolerance_secs)?;
    let value: Json = serde_json::from_slice(payload)?;
    WebhookEvent::from_json(&value)
}

/// Verify and parse a Stripe webhook straight from the framework
/// request: the request-based path for your own endpoint.
///
/// The exact raw body bytes and the `Stripe-Signature` header are
/// read from `request` for you, so the signature is checked over
/// the bytes Stripe sent, never over a re-serialized body. In a
/// handler the framework has already read the body; in
/// middleware this reads it first, under the route's body limit.
/// A multipart body has no raw bytes to verify and is refused.
///
/// For the full path (configured secret, deduplication, event
/// dispatch) use `cashier.webhooks().handle_request(request)`
/// instead; this function only verifies and parses, with the
/// secret and tolerance you pass.
///
/// # Errors
///
/// Fails with a 400 when the request has no raw body or no
/// `Stripe-Signature` header, and otherwise exactly as
/// [`verify_and_parse`] does.
pub async fn verify_and_parse_request(
    request: &mut laravel::http::Request,
    secret: &str,
    tolerance_secs: u64,
) -> laravel::Result<WebhookEvent> {
    crate::http::load_webhook_body(request).await?;
    let payload = request
        .content()
        .ok_or_else(|| laravel::abort_with(400, "the webhook has no body"))?;
    let signature = request
        .header(STRIPE_SIGNATURE_HEADER)
        .ok_or_else(|| laravel::abort_with(400, "the webhook has no Stripe-Signature header"))?;
    verify_and_parse(payload, signature, secret, tolerance_secs)
}

/// Decode lowercase or uppercase hex into bytes.
fn hex_decode(hex: &str) -> Result<Vec<u8>, ()> {
    if !hex.len().is_multiple_of(2) {
        return Err(());
    }
    let nibble = |byte: u8| match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(()),
    };
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.as_chunks::<2>().0 {
        out.push((nibble(pair[0])? << 4) | nibble(pair[1])?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Sign `payload` the way Stripe does, at `timestamp`, with `secret`.
    fn sign(payload: &[u8], timestamp: i64, secret: &str) -> String {
        use hmac::{KeyInit, Mac as _};
        let signed = format!("{timestamp}.{}", String::from_utf8_lossy(payload));
        let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).unwrap();
        mac.update(signed.as_bytes());
        let hex: String = mac
            .finalize()
            .into_bytes()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        format!("t={timestamp},v1={hex}")
    }

    fn now() -> i64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64
    }

    #[test]
    fn an_empty_secret_fails_closed() {
        let payload = br#"{"type":"invoice.paid","data":{"object":{"id":"in_1"}}}"#;
        // A signature computed with the empty key must not verify: an
        // empty secret can verify nothing.
        let header = sign(payload, now(), "");
        assert!(verify_signature(payload, &header, "", 300).is_err());
        // And a real signature does not verify against an empty secret.
        let real = sign(payload, now(), "whsec_test");
        assert!(verify_signature(payload, &real, "", 300).is_err());
    }

    #[test]
    fn a_signature_stripe_would_send_verifies() {
        let payload = br#"{"type":"invoice.paid","data":{"object":{"id":"in_1"}}}"#;
        let header = sign(payload, now(), "whsec_test");
        assert!(verify_signature(payload, &header, "whsec_test", 300).is_ok());
    }

    #[test]
    fn a_wrong_secret_or_stale_timestamp_fails() {
        let payload = br#"{"type":"invoice.paid","data":{"object":{"id":"in_1"}}}"#;
        let header = sign(payload, now(), "whsec_test");
        assert!(verify_signature(payload, &header, "whsec_other", 300).is_err());
        let stale = sign(payload, now() - 1000, "whsec_test");
        assert!(verify_signature(payload, &stale, "whsec_test", 300).is_err());
        assert!(verify_signature(payload, "t=abc,v1=00", "whsec_test", 300).is_err());
    }

    #[test]
    fn events_parse_into_typed_variants() {
        let event = WebhookEvent::from_json(&json!({
            "type": "customer.subscription.deleted",
            "data": { "object": {
                "id": "sub_1", "customer": "cus_1", "status": "canceled",
                "current_period_start": 1, "current_period_end": 2,
                "items": { "data": [] },
            }},
        }))
        .unwrap();
        assert_eq!(event.kind(), "customer.subscription.deleted");
        assert!(matches!(event, WebhookEvent::SubscriptionDeleted(_)));

        let unknown = WebhookEvent::from_json(&json!({
            "type": "payment_intent.succeeded",
            "data": { "object": { "id": "pi_1" } },
        }))
        .unwrap();
        assert_eq!(unknown.kind(), "payment_intent.succeeded");
        assert!(matches!(unknown, WebhookEvent::Unknown { .. }));
    }

    #[test]
    fn inconsistent_typed_events_downgrade_to_unknown() {
        // customer.deleted without deleted=true.
        for object in [
            json!({ "id": "cus_1" }),
            json!({ "id": "cus_1", "deleted": false }),
        ] {
            let event = WebhookEvent::from_json(&json!({
                "type": "customer.deleted",
                "data": { "object": object },
            }))
            .unwrap();
            assert!(matches!(event, WebhookEvent::Unknown { .. }), "{event:?}");
        }
        let event = WebhookEvent::from_json(&json!({
            "type": "customer.deleted",
            "data": { "object": { "id": "cus_1", "deleted": true } },
        }))
        .unwrap();
        assert!(matches!(event, WebhookEvent::CustomerDeleted(_)));

        // invoice.paid whose amounts do not cover the amount due,
        // or are missing/negative, is not a trusted paid invoice.
        for object in [
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid",
                    "amount_due": 2000, "amount_paid": 0, "total": 2000 }),
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid",
                    "amount_due": 2000, "amount_paid": 1999, "total": 2000 }),
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid" }),
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid",
                    "amount_due": -5, "amount_paid": 0, "total": -5 }),
        ] {
            let event = WebhookEvent::from_json(&json!({
                "type": "invoice.paid",
                "data": { "object": object },
            }))
            .unwrap();
            assert!(matches!(event, WebhookEvent::Unknown { .. }), "{event:?}");
        }
        for object in [
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid",
                    "amount_due": 2000, "amount_paid": 2000, "total": 2000 }),
            // A zero invoice is legitimately paid.
            json!({ "id": "in_1", "customer": "cus_1", "status": "paid",
                    "amount_due": 0, "amount_paid": 0, "total": 0 }),
        ] {
            let event = WebhookEvent::from_json(&json!({
                "type": "invoice.paid",
                "data": { "object": object },
            }))
            .unwrap();
            assert!(matches!(event, WebhookEvent::InvoicePaid(_)), "{event:?}");
        }
    }

    #[test]
    fn hex_decode_round_trips() {
        assert_eq!(hex_decode("00ffAB").unwrap(), [0, 255, 171]);
        assert!(hex_decode("0").is_err());
        assert!(hex_decode("zz").is_err());
    }

    #[test]
    fn signature_comparison_is_constant_time_and_full_length() {
        // The `subtle`-backed comparison must behave like the old
        // hand-rolled copy: equal inputs match, any differing byte
        // (first or last) rejects, and a length mismatch rejects.
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(constant_time_eq(b"", b""));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"xbc"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(!constant_time_eq(b"abc", b"abcd"));
        assert!(!constant_time_eq(b"", b"a"));
    }
}
