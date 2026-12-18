use laravel::container::Inject;
use laravel::http::Response;
use laravel::routing::Router;
use laravel::testing::MakesHttpRequests;
use laravel::Application;
use rupirate_markdown::{Markdown, MarkdownOptions, MarkdownServiceProvider, Sanitizer};

fn render(input: &str) -> String {
    Markdown::default().render(input)
}

#[test]
fn commonmark_basics_render() {
    let html = render(
        "# Title\n\nHello **bold** and *italic* and `code`.\n\n- one\n- two\n\n> quoted\n\n---\n",
    );
    assert!(html.contains("<h1 id=\"title\">Title</h1>"), "{html}");
    assert!(html.contains("<strong>bold</strong>"), "{html}");
    assert!(html.contains("<em>italic</em>"), "{html}");
    assert!(html.contains("<code>code</code>"), "{html}");
    assert!(html.contains("<li>one</li>"), "{html}");
    assert!(html.contains("<blockquote>"), "{html}");
    assert!(html.contains("<hr"), "{html}");
}

#[test]
fn gfm_extensions_render_by_default() {
    let html = render(
        "| Name | Score |\n|:-----|------:|\n| Ada | 10 |\n\n~~gone~~\n\n- [x] done\n- [ ] todo\n\n> [!NOTE]\n> Heads up.\n",
    );
    assert!(html.contains("<table>"), "{html}");
    assert!(
        html.contains("<th style=\"text-align:left\">Name</th>"),
        "{html}"
    );
    assert!(
        html.contains("<td style=\"text-align:right\">10</td>"),
        "{html}"
    );
    assert!(html.contains("<del>gone</del>"), "{html}");
    assert!(html.contains("type=\"checkbox\" checked"), "{html}");
    assert!(html.contains("markdown-alert-note"), "{html}");
}

#[test]
fn heading_anchors_slug_and_dedupe() {
    let document = Markdown::default()
        .render_document("# Getting Started!\n\n## Getting Started\n\n## Café & Bar\n")
        .unwrap();
    let ids: Vec<&str> = document.headings().iter().map(|h| h.id.as_str()).collect();
    assert_eq!(ids, ["getting-started", "getting-started-1", "café-bar"]);
    assert!(document.html().contains("id=\"getting-started-1\""));
    assert_eq!(document.headings()[0].level, 1);
    assert_eq!(document.headings()[0].text, "Getting Started!");
}

#[test]
fn heading_permalinks_append_a_link() {
    let markdown = Markdown::new(MarkdownOptions::default().heading_permalinks(true));
    let html = markdown.render("## Install\n");
    assert!(html.contains("class=\"heading-permalink\""), "{html}");
    assert!(html.contains("href=\"#install\""), "{html}");
}

#[test]
fn front_matter_is_parsed_and_stripped() {
    let document = Markdown::default()
        .render_document("---\ntitle: Hello\ndraft: false\ntags: [rust, laravel]\n---\n# Body\n")
        .unwrap();
    assert_eq!(document.front_matter().title(), Some("Hello"));
    assert_eq!(document.front_matter().get_bool("draft"), Some(false));
    assert!(document.html().contains("<h1 id=\"body\">Body</h1>"));
    assert!(!document.html().contains("title: Hello"));
}

#[test]
fn autolinks_linkify_bare_urls_and_emails() {
    let html = render("See https://example.com/docs, www.example.org, or mail ada@example.com.\n");
    assert!(html.contains("href=\"https://example.com/docs\""), "{html}");
    assert!(html.contains("href=\"https://www.example.org\""), "{html}");
    assert!(html.contains("href=\"mailto:ada@example.com\""), "{html}");
    // Not inside code or an existing link.
    let html = render("`https://example.com` and [https://example.com](https://example.org)\n");
    assert_eq!(html.matches("<a ").count(), 1, "{html}");
}

#[test]
fn external_links_get_rel_and_optional_new_tab() {
    let html = render("[out](https://example.com) [in](/about) [mail](mailto:a@example.com)\n");
    assert!(html.contains("rel=\"noopener noreferrer\""), "{html}");
    assert!(!html.contains("target="), "{html}");
    let markdown = Markdown::new(MarkdownOptions::default().external_links_new_tab(true));
    let html = markdown.render("[out](https://example.com)\n");
    assert!(html.contains("target=\"_blank\""), "{html}");
}

#[test]
fn code_blocks_get_language_classes() {
    let html = render("```rust\nfn main() {}\n```\n");
    assert!(html.contains("<code class=\"language-rust\">"), "{html}");
}

#[test]
fn footnotes_render_with_numbers() {
    let html = render("Text[^1] and more[^2].\n\n[^1]: First note.\n[^2]: Second note.\n");
    assert!(html.contains("footnote-reference"), "{html}");
    assert!(html.contains("footnote-definition"), "{html}");
    assert!(html.contains("First note."), "{html}");
}

#[test]
fn plain_text_extraction() {
    let text = Markdown::default().to_text("---\ntitle: X\n---\n# Title\n\nHello **bold** [link](https://example.com).\n\n- one\n- two\n");
    assert!(text.contains("Title"), "{text}");
    assert!(text.contains("Hello bold link."), "{text}");
    assert!(!text.contains("**"), "{text}");
    assert!(!text.contains("title: X"), "{text}");
}

#[test]
fn options_can_turn_extensions_off() {
    let markdown = Markdown::new(MarkdownOptions::commonmark());
    let html = markdown.render("# Title\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\n~~gone~~\n");
    assert!(html.contains("<h1>Title</h1>"), "{html}");
    assert!(!html.contains("<table>"), "{html}");
    assert!(!html.contains("<del>"), "{html}");
}

#[test]
fn oversized_input_errors_and_render_degrades() {
    let markdown = Markdown::new(MarkdownOptions::default().max_input_bytes(10));
    assert!(markdown.render_document("# A longer heading\n").is_err());
    let html = markdown.render("# A longer heading\n");
    assert!(html.contains("<pre>"), "{html}");
    assert!(!html.contains("<h1"), "{html}");
}

#[test]
fn sanitized_raw_html_keeps_allowlisted_tags() {
    let markdown =
        Markdown::new(MarkdownOptions::default().sanitizer(Sanitizer::AllowSanitizedHtml));
    let html = markdown
        .render("Text <span class=\"note\">kept</span> and <script>alert(1)</script> gone.\n");
    assert!(html.contains("<span class=\"note\">kept</span>"), "{html}");
    assert!(!html.contains("<script"), "{html}");
    assert!(!html.contains("alert(1)"), "{html}");
}

/// Minimal test application: the markdown provider, a `.md` view, a
/// MiniJinja filter view, and a handler injecting the renderer.
fn create() -> Application {
    Application::configure()
        .for_testing(env!("CARGO_MANIFEST_DIR"))
        .with_providers(|providers| {
            providers.add(MarkdownServiceProvider);
        })
        .with_routing(|routing, _| {
            routing.routes(|route: &mut Router| {
                route.get("/about", about);
                route.get("/filter", filter);
                route.get("/inject", inject);
            });
        })
        .create()
}

async fn about() -> laravel::view::View {
    laravel::view("markdown-example", &NoData)
}

#[derive(serde::Serialize)]
struct NoData;

#[derive(serde::Serialize)]
struct FilterData {
    body: String,
}

async fn filter() -> laravel::view::View {
    laravel::view(
        "markdown-filter",
        &FilterData {
            body: "# Hi\n\nSome **bold** text.".into(),
        },
    )
}

async fn inject(markdown: Inject<Markdown>) -> Response {
    Response::new(markdown.render("# Injected\n")).with_header("content-type", "text/html")
}

#[laravel::test(app = create)]
async fn markdown_view_renders(app: Application) {
    app.get("/about")
        .await
        .assert_ok()
        .assert_see_html("<h1 id=\"about-us\">About us</h1>")
        .assert_see_html("<strong>things</strong>")
        .assert_dont_see("title: About us");
}

#[laravel::test(app = create)]
async fn minijinja_filter_renders(app: Application) {
    app.get("/filter")
        .await
        .assert_ok()
        .assert_see_html("<h1 id=\"hi\">Hi</h1>")
        .assert_see_html("<strong>bold</strong>");
}

#[laravel::test(app = create)]
async fn renderer_injects(app: Application) {
    app.get("/inject")
        .await
        .assert_ok()
        .assert_see_html("<h1 id=\"injected\">Injected</h1>");
}
