//! The captcha middleware: verify the token before the handler.

use std::collections::HashMap;

use laravel::http::{middleware, Next, Request, Response};

use crate::captcha::Captcha;
use crate::verification::VerificationRequest;

/// Verify the captcha token on unsafe submissions before the
/// handler runs. Attach it to the routes that accept them:
///
/// ```ignore
/// route.post("/signup", signup::store).middleware(verify_captcha);
/// ```
///
/// The token is read from the configured provider's response
/// field in the request body, and the visitor's IP is forwarded
/// to the provider. Safe methods (`GET`, `HEAD`, `OPTIONS`) are
/// never checked. A missing token, a rejected token, an
/// unreachable provider, and a policy mismatch all answer `422`
/// with one generic message. When no provider is configured the
/// middleware is registered without a service and every checked
/// submission is refused: fail closed, never silently open.
///
/// Use [`CaptchaRule`](crate::CaptchaRule) instead when the
/// failure belongs in the form's validation errors.
#[middleware]
pub async fn verify_captcha(mut request: Request, next: Next) -> laravel::Result<Response> {
    let method = request.method().as_str().to_string();
    if method == "GET" || method == "HEAD" || method == "OPTIONS" {
        return Ok(next.run(request).await);
    }
    let Ok(captcha) = laravel::resolve::<Captcha>().await else {
        return Ok(rejected());
    };
    request.load_input().await?;
    let raw: HashMap<String, serde_json::Value> = request.parse().unwrap_or_default();
    let token = raw
        .get(captcha.response_field())
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default()
        .to_string();
    let verification = VerificationRequest::new(token).remote_ip(request.ip().to_string());
    match captcha.verify(verification).await {
        Ok(_) => Ok(next.run(request).await),
        Err(_) => Ok(rejected()),
    }
}

fn rejected() -> Response {
    Response::new("The captcha verification failed. Please try again.").with_status(422)
}
