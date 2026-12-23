//! The HTML documentation page `scramble:export --ui` writes.
//!
//! A single page that loads Scalar (pinned to the 1.x line) from a CDN
//! and points it
//! at the exported `openapi.json` next to it. Scalar is the API-docs UI
//! Scramble PHP ships; the page is static, so the app serves it like any
//! other file (or opens it straight from disk).

/// Render the docs page for `openapi_url` (usually the file name of the
/// exported JSON, e.g. `openapi.json`) with the given page title.
pub fn docs_page(openapi_url: &str, title: &str) -> String {
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <meta name="referrer" content="no-referrer">
  <meta name="referrer" content="no-referrer">
  <title>{title}</title>
</head>
<body>
  <script
    id="api-reference"
    data-url="{openapi_url}"
    data-configuration='{{"theme":"default"}}'
  ></script>
  <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference@1"></script>
</body>
</html>
"#,
        title = html_escape(title),
        openapi_url = html_escape(openapi_url),
    )
}

/// Render the docs page with the document embedded in it, for the live
/// `GET /docs/api` route. Scalar reads the document straight from the
/// `application/json` script tag, so the page needs no separate JSON file.
///
/// The JSON is escaped (`<`, `>`, `&` become `\u003c` and friends, which
/// JSON decodes back) so a title, summary, or schema containing
/// `</script>` cannot break out of the script tag.
pub fn docs_page_inline(json: &str, title: &str) -> String {
    let safe = json
        .replace('&', "\\u0026")
        .replace('<', "\\u003c")
        .replace('>', "\\u003e");
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>{title}</title>
</head>
<body>
  <script id="api-reference" type="application/json">{safe}</script>
  <script src="https://cdn.jsdelivr.net/npm/@scalar/api-reference@1"></script>
</body>
</html>
"#,
        title = html_escape(title),
        safe = safe,
    )
}
fn html_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for char in text.chars() {
        match char {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(char),
        }
    }
    escaped
}
