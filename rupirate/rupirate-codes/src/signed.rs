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

    /// The canonical string the signature covers, with an expiry.
    /// Fields are length-prefixed so no field value can
    /// impersonate the next field, whatever bytes the content
    /// carries. Without `exp` this is
    /// exactly the original v1 string, so existing signatures keep
    /// verifying; with one, the expiry is inside the signature and
    /// cannot be extended by editing the URL.
    fn canonical_with_exp(&self, exp: Option<i64>) -> String {
        let mut canonical = format!(
            "rupirate-codes-v1\n{}:{}\n{}:{}\n{}:{}\n{}",
            self.kind.len(),
            self.kind,
            self.data.len(),
            self.data,
            self.format.len(),
            self.format,
            self.size
        );
        if let Some(exp) = exp {
            canonical.push_str(&format!("\nexp:{exp}"));
        }
        canonical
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
        self.sign_with_exp(request, None)
    }

    /// The hex signature for a request expiring at `exp` (Unix
    /// seconds). Prefer this for anything emailed or shared: a
    /// signature without an expiry is valid forever.
    pub fn sign_expiring(&self, request: &CodeRequest, exp: i64) -> String {
        self.sign_with_exp(request, Some(exp))
    }

    fn sign_with_exp(&self, request: &CodeRequest, exp: Option<i64>) -> String {
        let mut mac =
            Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC accepts a key of any length");
        mac.update(request.canonical_with_exp(exp).as_bytes());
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
        self.verify_with_optional_exp(request, None, signature)
    }

    /// Whether a signature matches a request that expires at
    /// `exp` (Unix seconds), and that expiry has not passed.
    pub fn verify_expiring(&self, request: &CodeRequest, exp: i64, signature: &str) -> bool {
        self.verify_with_optional_exp(request, Some(exp), signature)
    }

    /// Verify a request carrying an optional expiry, as the image
    /// route does: no `exp` verifies the original signature, an
    /// `exp` must be inside the signature and in the future.
    pub fn verify_with_optional_exp(
        &self,
        request: &CodeRequest,
        exp: Option<i64>,
        signature: &str,
    ) -> bool {
        if let Some(exp) = exp {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(i64::MAX);
            if exp <= now {
                return false;
            }
        }
        if request.data.len() > crate::qr::MAX_QR_BYTES || signature.len() != 64 {
            return false;
        }
        let expected = self.sign_with_exp(request, exp);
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
    ///
    /// `path` must be a local path (`/codes/image` or
    /// `codes/image`). An absolute or protocol-relative URL, a
    /// scheme, a backslash, or control characters would turn the
    /// signed link into an open redirect to another origin, so
    /// such a path is replaced with `/`.
    pub fn url(&self, path: &str, request: &CodeRequest) -> String {
        self.url_with_exp(path, request, None)
    }

    /// [`Self::url`] with an expiry (Unix seconds) inside the
    /// signature.
    pub fn url_expiring(&self, path: &str, request: &CodeRequest, exp: i64) -> String {
        self.url_with_exp(path, request, Some(exp))
    }

    fn url_with_exp(&self, path: &str, request: &CodeRequest, exp: Option<i64>) -> String {
        let path = if valid_code_path(path) { path } else { "/" };
        let exp_part = exp.map_or_else(String::new, |exp| format!("&exp={exp}"));
        format!(
            "{}?kind={}&data={}&format={}&size={}{}&signature={}",
            path,
            percent_encode(&request.kind),
            percent_encode(&request.data),
            percent_encode(&request.format),
            request.size,
            exp_part,
            self.sign_with_exp(request, exp)
        )
    }
}

/// The error correction a signed QR request renders at. The route
/// does not take it from the URL: one less field to sign, and
/// Medium is the right default for a served image.
pub(crate) const ROUTE_ERROR_CORRECTION: ErrorCorrection = ErrorCorrection::Medium;

/// A local route path, never an absolute or protocol-relative URL.
fn valid_code_path(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with("//")
        && !path.contains("://")
        && !path.contains('\\')
        && !path.chars().any(|c| c.is_control() || c.is_whitespace())
        && !path.contains(['?', '#'])
        && path
            .split('/')
            .next()
            .is_none_or(|first| !first.contains(':'))
}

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

    #[test]
    fn expiring_signatures_expire_and_paths_stay_local() {
        let request = CodeRequest::qr("https://example.com", "svg", 256);
        let future = 4_102_444_800; // 2100-01-01
        let signature = signer().sign_expiring(&request, future);
        assert!(signer().verify_expiring(&request, future, &signature));
        assert!(signer().verify_with_optional_exp(&request, Some(future), &signature));
        // Extending or dropping the expiry breaks the signature,
        // and a past expiry never verifies.
        assert!(!signer().verify_expiring(&request, future + 3600, &signature));
        assert!(!signer().verify(&request, &signature));
        let past = signer().sign_expiring(&request, 1_000_000);
        assert!(!signer().verify_expiring(&request, 1_000_000, &past));
        let url = signer().url_expiring("/codes/image", &request, future);
        assert!(url.contains(&format!("&exp={future}&signature={signature}")));
        for hostile in [
            "https://evil.example/codes",
            "//evil.example/codes",
            "javascript:alert(1)",
            "/\\evil.example",
            "/codes image",
        ] {
            let url = signer().url(hostile, &request);
            assert!(url.starts_with("/?kind=qr"), "{hostile} -> {url}");
        }
        assert!(signer()
            .url("codes/image", &request)
            .starts_with("codes/image?"));
    }
}
