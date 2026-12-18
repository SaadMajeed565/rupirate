use laravel::console::Console;
use laravel::container::Inject;

use crate::response_cache::ResponseCache;

/// Clear the whole response cache.
#[laravel::console::command("response-cache:clear")]
pub async fn clear(console: &mut Console, cache: Inject<ResponseCache>) -> laravel::Result<()> {
    cache.flush().await?;
    console.success("Response cache cleared.");
    Ok(())
}

/// Forget the cached response for one URL (both the GET and HEAD
/// entries: the two methods are cached under different keys).
#[laravel::console::command("response-cache:forget")]
pub async fn forget(
    /// The full URL whose cached response to forget.
    url: String,
    console: &mut Console,
    cache: Inject<ResponseCache>,
) -> laravel::Result<()> {
    let forgotten = cache.forget_url(&url).await?;
    // The URL is operator input: keep terminal escapes out of output.
    let shown: String = url
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(200)
        .collect();
    if forgotten {
        console.success(format!("Forgot cached response for {shown}"));
    } else {
        console.line(format!("No cached response for {shown}"));
    }
    Ok(())
}
