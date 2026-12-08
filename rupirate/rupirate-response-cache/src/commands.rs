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
    // The key format is prefix:method:path[:query-hash]; forget by
    // rebuilding the GET and HEAD keys.
    let mut forgotten = false;
    for method in ["GET", "HEAD"] {
        let key = cache.key_for_url(method, &url);
        forgotten |= cache.forget(&key).await?;
    }
    if forgotten {
        console.success(format!("Forgot cached response for {url}"));
    } else {
        console.line(format!("No cached response for {url}"));
    }
    Ok(())
}
