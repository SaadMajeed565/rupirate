use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::barcode::Symbology;
use crate::error::{CodesError, Result};
use crate::qr::ErrorCorrection;

/// What a signed image URL asks for: the code, its content, and
/// how to render it. The signature covers every field, so changing
/// any of them in the URL invalidates it.
#[derive(Clone, PartialEq, Eq)]
pub struct CodeRequest {
    /// `qr` or a symbology name such as `ean13`.
    pub kind: String,
    /// The code content.
    pub data: String,
    /// `svg` or `png`.
    pub format: String,
    /// The requested size in pixels (width for a barcode).
    pub size: u32,
}

impl std::fmt::Debug for CodeRequest {
    /// The data can be a Wi-Fi password or a signed URL, so Debug
    /// shows its length, never the content.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeRequest")
            .field("kind", &self.kind)
            .field("data", &format_args!("<{} bytes>", self.data.len()))
            .field("format", &self.format)
            .field("size", &self.size)
            .finish()
    }
}

impl CodeRequest {
    /// A QR code request.
    pub fn qr(data: impl Into<String>, format: &str, size: u32) -> Self {
        Self {
            kind: "qr".to_owned(),
            data: data.into(),
            format: format.to_owned(),
            size,
        }
    }

    /// A barcode request.
    pub fn barcode(symbology: Symbology, data: impl Into<String>, format: &str, size: u32) -> Self {
        Self {
            kind: symbology.name().to_owned(),
            data: data.into(),
            format: format.to_owned(),
            size,
        }
    }

    /// The canonical string the signature covers. Fields are
    /// length-prefixed so no field value can impersonate the next
    /// field, whatever bytes the content carries.
    fn canonical(&self) -> String {
        format!(
            "rupirate-codes-v1\n{}:{}\n{}:{}\n{}:{}\n{}",
            self.kind.len(),
            self.kind,
            self.data.len(),
            self.data,
            self.format.len(),
            self.format,
            self.size
        )
    }
}

/// Signs and verifies code image URLs with an HMAC-SHA256 key.
///
/// The signer is the boundary between your application and the
/// image route: your code signs a [`CodeRequest`], the route
/// verifies it before generating anything. Without a valid
/// signature the route answers `403` and generates nothing, so the
/// endpoint cannot be used as an open QR generator for arbitrary
/// content, sizes, or formats.
#[derive(Clone)]
pub struct CodeSigner {
    key: Vec<u8>,
}

impl CodeSigner {
    /// A signer with the given key, the same value as
    /// `CODES_SIGNING_KEY`.
    ///
    /// # Errors
    ///
    /// Fails when the key is shorter than 16 bytes.
    pub fn new(key: &str) -> Result<Self> {
        if key.len() < 16 {
            return Err(CodesError::config(
                "CODES_SIGNING_KEY must be at least 16 bytes",
            ));
        }
        Ok(Self {
            key: key.as_bytes().to_vec(),
        })
    }

    /// The hex signature for a request.
    pub fn sign(&self, request: &CodeRequest) -> String {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC accepts a key of any length");
        mac.update(request.canonical().as_bytes());
        hex(&mac.finalize().into_bytes())
    }

    /// Whether a signature matches a request, compared in constant
    /// time. A malformed signature is simply wrong.
    pub fn verify(&self, request: &CodeRequest, signature: &str) -> bool {
        // A request the builders would refuse anyway (content over
        // the QR cap) is not worth an HMAC over attacker-sized data.
        if request.data.len() > crate::qr::MAX_QR_BYTES || signature.len() != 64 {
            return false;
        }
        let expected = self.sign(request);
        let (expected, given) = (expected.as_bytes(), signature.as_bytes());
        if expected.len() != given.len() {
            return false;
        }
        let mut difference = 0u8;
        for (a, b) in expected.iter().zip(given) {
            difference |= a ^ b;
        }
        difference == 0
    }

    /// The signed URL for a request on the given route path, ready
    /// to put in a page or an email.
    pub fn url(&self, path: &str, request: &CodeRequest) -> String {
        format!(
            "{}?kind={}&data={}&format={}&size={}&signature={}",
            path,
            percent_encode(&request.kind),
            percent_encode(&request.data),
            percent_encode(&request.format),
            request.size,
            self.sign(request)
        )
    }
}

/// The error correction a signed QR request renders at. The route
/// does not take it from the URL: one less field to sign, and
/// Medium is the right default for a served image.
pub(crate) const ROUTE_ERROR_CORRECTION: ErrorCorrection = ErrorCorrection::Medium;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn percent_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn signer() -> CodeSigner {
        CodeSigner::new("a-long-enough-signing-key").unwrap()
    }

    #[test]
    fn sign_and_verify_round_trip() {
        let request = CodeRequest::qr("https://example.com", "svg", 256);
        let signature = signer().sign(&request);
        assert!(signer().verify(&request, &signature));
        let url = signer().url("/codes/image", &request);
        assert!(url.starts_with("/codes/image?kind=qr&data=https%3A%2F%2Fexample.com"));
        assert!(url.contains(&format!("signature={signature}")));
    }

    #[test]
    fn tampering_any_field_breaks_the_signature() {
        let request = CodeRequest::qr("https://example.com", "svg", 256);
        let signature = signer().sign(&request);
        for tampered in [
            CodeRequest::qr("https://evil.example", "svg", 256),
            CodeRequest::qr("https://example.com", "png", 256),
            CodeRequest::qr("https://example.com", "svg", 4096),
            CodeRequest::barcode(Symbology::Code128, "https://example.com", "svg", 256),
            // Field-boundary smuggling: content crafted to look
            // like the next canonical field.
            CodeRequest::qr("https://example.com\n3:svg", "svg", 256),
        ] {
            assert!(!signer().verify(&tampered, &signature), "{tampered:?}");
        }
        assert!(!signer().verify(&request, ""));
        assert!(!signer().verify(&request, "zzzz"));
        assert!(CodeSigner::new("short").is_err());
    }
}
