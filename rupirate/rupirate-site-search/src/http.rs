use laravel::container::Inject;
use laravel::http::{Json, Request};

use crate::search::{SearchResult, SiteSearch};

/// Search the index: `GET /search?q=rust`.
///
/// Optional parameters: `limit` (1-100, default is the configured
/// results limit), `page` (1-based, default 1), and `kind` (only
/// documents of that kind). The response is a JSON array of hits,
/// best first. The query is capped at 1000 characters.
pub async fn search(search: Inject<SiteSearch>, request: Request) -> Json<Vec<SearchResult>> {
    let params = QueryParams::from(request.uri().query().unwrap_or(""));
    let limit = params
        .get("limit")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or_else(|| search.results_limit())
        .clamp(1, 100);
    let page = params
        .get("page")
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(1)
        .max(1);
    let query: String = params
        .get("q")
        .unwrap_or_default()
        .chars()
        .take(1000)
        .collect();
    let hits = match params.get("kind") {
        Some(kind) => {
            search
                .search_paged_kind(&query, Some(kind), page, limit)
                .hits
        }
        None => search.search_paged(&query, page, limit).hits,
    };
    Json(hits)
}

/// Query string parameters, percent-decoded, first value wins.
struct QueryParams(Vec<(String, String)>);

impl QueryParams {
    fn from(query: &str) -> Self {
        let mut params = Vec::new();
        // Bound pairs scanned/decoded: an unbounded query string with
        // first-value-wins dedupe is quadratic.
        for pair in query.split('&').take(100) {
            let Some((key, value)) = pair.split_once('=') else {
                continue;
            };
            let key = percent_decode(key);
            if params.iter().any(|(k, _)| *k == key) {
                continue;
            }
            params.push((key, percent_decode(value)));
        }
        Self(params)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    }
}

fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'%' if i + 2 < bytes.len() => {
                let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
                if let Ok(byte) = u8::from_str_radix(hex, 16) {
                    out.push(byte);
                    i += 3;
                    continue;
                }
                out.push(bytes[i]);
                i += 1;
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            b => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_params_decode_and_dedupe() {
        let params = QueryParams::from("q=rust+lang&q=other&limit=5&page=2&kind=post");
        assert_eq!(params.get("q"), Some("rust lang"));
        assert_eq!(params.get("limit"), Some("5"));
        assert_eq!(params.get("page"), Some("2"));
        assert_eq!(params.get("kind"), Some("post"));
        assert_eq!(params.get("missing"), None);
    }

    #[test]
    fn percent_decode_handles_bad_sequences() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("100%"), "100%");
        assert_eq!(percent_decode("%zz"), "%zz");
        assert_eq!(percent_decode("%4"), "%4");
        assert_eq!(percent_decode("a+b"), "a b");
    }
}
