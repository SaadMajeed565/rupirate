//! The signed code image handler.

use laravel::container::Inject;
use laravel::http::{Query, Response};

use crate::barcode::{Barcode, Symbology};
use crate::config::CodesConfig;
use crate::error::CodesError;
use crate::qr::QrCode;
use crate::signed::{CodeRequest, CodeSigner, ROUTE_ERROR_CORRECTION};

/// The query a signed code URL carries. Every field is covered by
/// the signature.
#[laravel::query]
pub struct CodeQuery {
    /// `qr` or a symbology name.
    pub kind: Option<String>,
    /// The code content.
    pub data: Option<String>,
    /// `svg` or `png`.
    pub format: Option<String>,
    /// The requested size in pixels.
    pub size: Option<u32>,
    /// The HMAC signature over the other fields.
    pub signature: Option<String>,
    /// Expiry (Unix seconds), inside the signature when present.
    pub exp: Option<i64>,
}

impl std::fmt::Debug for CodeQuery {
    /// The data can be a Wi-Fi password and the signature is a
    /// credential: Debug shows neither.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CodeQuery")
            .field("kind", &self.kind)
            .field(
                "data",
                &self
                    .data
                    .as_ref()
                    .map(|data| format!("<{} bytes>", data.len())),
            )
            .field("format", &self.format)
            .field("size", &self.size)
            .field("signature", &self.signature.as_ref().map(|_| "[redacted]"))
            .field("exp", &self.exp)
            .finish()
    }
}

/// Serves a code image for a signed URL, or refuses.
///
/// The signature is verified before anything is generated, and the
/// size is capped by `CODES_MAX_SIZE` whatever the URL asks for.
/// A bad signature answers `403`, a bad request shape `400`, and
/// neither response echoes the content.
pub async fn show_code(
    Query(query): Query<CodeQuery>,
    config: Inject<CodesConfig>,
) -> laravel::Result<Response> {
    // Bound every field before the signature check hashes them.
    if query.kind.as_deref().is_some_and(|kind| kind.len() > 32)
        || query.data.as_deref().is_some_and(|data| data.len() > 4096)
        || query
            .format
            .as_deref()
            .is_some_and(|format| format.len() > 8)
        || query
            .signature
            .as_deref()
            .is_some_and(|signature| signature.len() > 128)
    {
        return Err(laravel::Error::new(
            400,
            CodesError::new("the code URL fields are too long"),
        ));
    }
    let request = CodeRequest {
        kind: query.kind.unwrap_or_default(),
        data: query.data.unwrap_or_default(),
        format: query.format.unwrap_or_else(|| "svg".to_owned()),
        size: query.size.unwrap_or(256),
    };
    let signer = CodeSigner::new(&config.signing_key)
        .map_err(|error| laravel::Error::new(error.status(), error))?;
    if !signer.verify_with_optional_exp(
        &request,
        query.exp,
        query.signature.as_deref().unwrap_or_default(),
    ) {
        return Err(laravel::Error::new(
            403,
            CodesError::forbidden("the code URL signature does not match"),
        ));
    }
    if request.size > config.max_size {
        return Err(laravel::Error::new(
            400,
            CodesError::new("the requested size exceeds CODES_MAX_SIZE"),
        ));
    }
    let (body, content_type) =
        render(&request).map_err(|error| laravel::Error::new(error.status(), error))?;
    // An expiring URL must not be cached past its expiry.
    let cache_control = match query.exp {
        Some(exp) => {
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs() as i64)
                .unwrap_or(i64::MAX);
            format!("public, max-age={}", (exp - now).clamp(0, 31_536_000))
        }
        None => "public, max-age=31536000, immutable".to_owned(),
    };
    Ok(Response::new(body)
        .with_header("content-type", content_type)
        .with_header("x-content-type-options", "nosniff")
        .with_header("content-disposition", "inline")
        .with_header("cache-control", cache_control))
}

fn render(request: &CodeRequest) -> Result<(Vec<u8>, &'static str), CodesError> {
    match request.format.as_str() {
        "svg" | "png" => {}
        _ => return Err(CodesError::new("format must be svg or png")),
    }
    if request.kind == "qr" {
        let code = QrCode::new(request.data.clone())
            .error_correction(ROUTE_ERROR_CORRECTION)
            .size(request.size);
        return match request.format.as_str() {
            "svg" => Ok((code.to_svg()?.into_bytes(), "image/svg+xml")),
            _ => Ok((code.to_png()?, "image/png")),
        };
    }
    let symbology = Symbology::parse(&request.kind)
        .ok_or_else(|| CodesError::new("kind must be qr or a symbology name such as ean13"))?;
    let barcode = Barcode::new(symbology, request.data.clone()).width(request.size);
    match request.format.as_str() {
        "svg" => Ok((barcode.to_svg()?.into_bytes(), "image/svg+xml")),
        _ => Ok((barcode.to_png()?, "image/png")),
    }
}
