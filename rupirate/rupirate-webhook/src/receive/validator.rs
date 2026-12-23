use crate::error::WebhookError;
use crate::scheme::{parse_signature_header, valid_header_name};
use crate::secret::SigningSecrets;

pub use crate::scheme::{EVENT_HEADER, ID_HEADER, SIGNATURE_HEADER};

/// Everything a validator may check a delivery against.
#[derive(Debug, Clone, Copy)]
pub struct DeliveryContext<'a> {
    /// The raw payload bytes, exactly as received.
    pub payload: &'a [u8],
    /// The signature header value, when the sender sent one.
    pub signature: Option<&'a str>,
    /// The delivery id header, when the sender sent one.
    pub id: Option<&'a str>,
    /// The event header, when the sender sent one.
    pub event: Option<&'a str>,
    /// Now, in unix seconds.
    pub now: i64,
}

/// How a delivery's signature is verified. Implement this for a
/// sender with its own scheme (Stripe and Paddle senders belong to
/// rupirate-cashier, which verifies those provider schemes itself);
/// the default is [`HmacValidator`].
pub trait SignatureValidator: Send + Sync {
    /// The header the signature travels in.
    fn header_name(&self) -> &str {
        SIGNATURE_HEADER
    }

    /// Whether the scheme signs the delivery id and event headers,
    /// so the receiver may trust them for deduplication and
    /// routing. The default is `false`: an unsigned id header can
    /// be swapped on a captured delivery to defeat deduplication,
    /// and an unsigned event header can reroute processing, so
    /// untrusted headers are ignored and the id and event come
    /// from the signed payload instead.
    fn trusts_delivery_headers(&self) -> bool {
        false
    }

    /// Verify the delivery. On success, returns a deduplication
    /// key derived from the signature, used when no trusted
    /// delivery id exists: a replayed delivery carries the same
    /// signature, so it deduplicates against itself.
    fn validate(&self, delivery: &DeliveryContext<'_>) -> Result<String, WebhookError>;
}

/// Verifies the rupirate scheme: HMAC-SHA256 over the
/// domain-separated, length-prefixed timestamp, delivery id,
/// event (empty when the sender sent none), and raw payload,
/// header `t=<unix>,v1=<hex>`,
/// the scheme the send side of this package signs with. Because the id
/// and event are inside the signature, this validator trusts
/// those headers.
///
/// Verification is constant-time, every configured secret is
/// tried so rotation works, and the timestamp must be within the
/// tolerance of now, so a captured delivery cannot be replayed
/// later. Every failure is the same `InvalidSignature`, so a
/// forger cannot tell a stale timestamp from a wrong secret.
#[derive(Clone)]
pub struct HmacValidator {
    secrets: SigningSecrets,
    tolerance_seconds: i64,
    header: String,
}

impl HmacValidator {
    /// A validator accepting `secrets`, with the default tolerance
    /// of 300 seconds.
    pub fn new(secrets: SigningSecrets) -> Self {
        Self {
            secrets,
            tolerance_seconds: 300,
            header: SIGNATURE_HEADER.to_owned(),
        }
    }

    /// How far the delivery timestamp may be from now, in seconds
    /// (0 to 3600). Smaller is safer; allow for sender clock skew.
    pub fn tolerance_seconds(mut self, seconds: i64) -> Self {
        self.tolerance_seconds = seconds.clamp(0, 3600);
        self
    }

    /// Read the signature from a different header. An invalid
    /// header name is ignored and the default stays.
    pub fn header(mut self, header: impl Into<String>) -> Self {
        let header = header.into().to_ascii_lowercase();
        if valid_header_name(&header) {
            self.header = header;
        }
        self
    }

    pub fn has_secrets(&self) -> bool {
        !self.secrets.is_empty()
    }
}

impl SignatureValidator for HmacValidator {
    fn header_name(&self) -> &str {
        &self.header
    }

    fn trusts_delivery_headers(&self) -> bool {
        true
    }

    fn validate(&self, delivery: &DeliveryContext<'_>) -> Result<String, WebhookError> {
        if self.secrets.is_empty() {
            return Err(WebhookError::MissingSecret);
        }
        let signature = delivery.signature.ok_or(WebhookError::InvalidSignature)?;
        if signature.len() > 1024 {
            return Err(WebhookError::InvalidSignature);
        }
        let (timestamp, timestamp_text, candidates) = parse_signature_header(signature)?;
        if (delivery.now as i128 - timestamp as i128).abs() > self.tolerance_seconds as i128 {
            return Err(WebhookError::InvalidSignature);
        }
        // Every secret and candidate is checked, with no early
        // exit, so timing does not reveal which secret matched
        // during rotation. Each comparison itself is constant-time.
        let mut matched: Option<String> = None;
        for secret in self.secrets.iter() {
            for candidate in &candidates {
                if crate::scheme::verify(
                    secret.as_bytes(),
                    &timestamp_text,
                    delivery.id.unwrap_or(""),
                    delivery.event.unwrap_or(""),
                    delivery.payload,
                    candidate,
                ) {
                    matched = Some(format!("sig_{}", &candidate[..32]));
                }
            }
        }
        matched.ok_or(WebhookError::InvalidSignature)
    }
}

/// Verifies a payload-only HMAC: header `signature` carrying the
/// hex HMAC-SHA256 of the raw payload, for senders that sign the
/// payload alone with no timestamp.
///
/// There is no timestamp, so a captured delivery can be replayed
/// forever; deduplication on the signature still drops exact
/// replays while the store remembers them. The id and event
/// headers are not signed by this scheme, so they are ignored:
/// the id and event come from the payload. Prefer
/// [`HmacValidator`] for senders you control.
#[derive(Clone)]
pub struct PayloadOnlyValidator {
    secrets: SigningSecrets,
    header: String,
}

impl PayloadOnlyValidator {
    pub fn new(secrets: SigningSecrets) -> Self {
        Self {
            secrets,
            header: "signature".to_owned(),
        }
    }

    /// Read the signature from a different header. An invalid
    /// header name is ignored and the default stays.
    pub fn header(mut self, header: impl Into<String>) -> Self {
        let header = header.into().to_ascii_lowercase();
        if valid_header_name(&header) {
            self.header = header;
        }
        self
    }
}

impl SignatureValidator for PayloadOnlyValidator {
    fn header_name(&self) -> &str {
        &self.header
    }

    fn validate(&self, delivery: &DeliveryContext<'_>) -> Result<String, WebhookError> {
        if self.secrets.is_empty() {
            return Err(WebhookError::MissingSecret);
        }
        let signature = delivery.signature.ok_or(WebhookError::InvalidSignature)?;
        if signature.len() > 1024 {
            return Err(WebhookError::InvalidSignature);
        }
        let candidate = signature.trim().to_ascii_lowercase();
        if candidate.len() != 64 || !candidate.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(WebhookError::InvalidSignature);
        }
        let mut matched = false;
        for secret in self.secrets.iter() {
            if crate::scheme::verify_payload_only(secret.as_bytes(), delivery.payload, &candidate) {
                matched = true;
            }
        }
        if matched {
            Ok(format!("sig_{}", &candidate[..32]))
        } else {
            Err(WebhookError::InvalidSignature)
        }
    }
}
