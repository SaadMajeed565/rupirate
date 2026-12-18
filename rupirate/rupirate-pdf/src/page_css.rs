//! Print CSS injection for HTML and view sources.
//!
//! The plain Chrome CLI cannot express paper size, margins, landscape, or
//! header/footer HTML, so for sources the crate owns (raw HTML and rendered
//! views, files) those options are applied with CSS instead, before the
//! HTML is handed to Browsershot:
//!
//! - an `@page` rule carries the paper size, orientation, and margins;
//! - header and footer HTML are wrapped in fixed-position divs, which
//!   Chrome's print pipeline repeats on every page.
//!
//! The injected `<style>` goes first in `<head>`, so author CSS in the
//! source wins over the builder options. URL sources cannot be rewritten
//! this way; page options set explicitly on a URL render are
//! `PdfError::UnsupportedForEngine` instead of silent no-ops.

use crate::pdf::Margins;

/// Everything the print CSS needs, borrowed from the builder.
pub(crate) struct PrintInjection<'a> {
    /// Named paper size, e.g. `A4`. Ignored when `custom_paper` is set.
    pub paper_size: &'a str,
    /// Custom paper size in millimetres (width, height), if set.
    pub custom_paper: Option<(f32, f32)>,
    /// Landscape orientation.
    pub landscape: bool,
    /// Page margins in millimetres, if set.
    pub margins: Option<Margins>,
    /// HTML rendered at the top of every page, if set.
    pub header_html: Option<&'a str>,
    /// HTML rendered at the bottom of every page, if set.
    pub footer_html: Option<&'a str>,
}

/// The `@page` rule for these options, without the `<style>` wrapper.
pub(crate) fn page_rule(injection: &PrintInjection<'_>) -> String {
    let mut rule = String::from("@page { size: ");
    match injection.custom_paper {
        Some((width, height)) => {
            let (width, height) = if injection.landscape {
                (height, width)
            } else {
                (width, height)
            };
            rule.push_str(&format!("{width}mm {height}mm;"));
        }
        None => {
            // The paper size lands inside a <style> element: only a
            // known size may pass, so a hostile size cannot break
            // out of the style block. Sizes CSS names directly
            // (A3/A4/A5/B4/B5/Letter/Legal/Ledger) keep their name;
            // the rest are emitted as millimetre dimensions, which
            // Chrome honours for every size.
            let paper = crate::paper::PaperSize::from_name(injection.paper_size.trim())
                .unwrap_or(crate::paper::PaperSize::A4);
            match paper {
                crate::paper::PaperSize::A3
                | crate::paper::PaperSize::A4
                | crate::paper::PaperSize::A5
                | crate::paper::PaperSize::B4
                | crate::paper::PaperSize::B5
                | crate::paper::PaperSize::Letter
                | crate::paper::PaperSize::Legal
                | crate::paper::PaperSize::Ledger => {
                    rule.push_str(paper.name());
                    if injection.landscape {
                        rule.push_str(" landscape");
                    }
                    rule.push(';');
                }
                _ => {
                    let (width, height) = paper.dimensions_mm();
                    let (width, height) = if injection.landscape {
                        (height, width)
                    } else {
                        (width, height)
                    };
                    rule.push_str(&format!("{width}mm {height}mm;"));
                }
            }
        }
    }
    if let Some(margins) = injection.margins {
        rule.push_str(&format!(
            " margin: {}mm {}mm {}mm {}mm;",
            margins.top, margins.right, margins.bottom, margins.left
        ));
    }
    rule.push_str(" }");
    rule
}

/// Inject the print CSS and the header/footer divs into `html`.
///
/// The `<style>` block is inserted right after `<head>` (or after
/// `<html>`, wrapped in a `<head>`, or prepended when the document has
/// neither). Header and footer divs go right after `<body>` (or after
/// `<html>`, or prepended). Matching is case-insensitive, because HTML
/// tags are.
pub(crate) fn inject(html: &str, injection: &PrintInjection<'_>) -> String {
    let style = format!("<style data-rupirate-pdf>{}</style>", page_rule(injection));
    let mut out = insert_after_tag(html, "head", &style).unwrap_or_else(|| {
        insert_after_tag(html, "html", &format!("<head>{style}</head>"))
            .unwrap_or_else(|| format!("{style}{html}"))
    });

    if let Some(header) = injection.header_html {
        let div =
            format!("<div style=\"position: fixed; top: 0; left: 0; right: 0;\">{header}</div>");
        out = insert_after_tag(&out, "body", &div).unwrap_or_else(|| {
            insert_after_tag(&out, "html", &div).unwrap_or_else(|| format!("{div}{out}"))
        });
    }
    if let Some(footer) = injection.footer_html {
        let div =
            format!("<div style=\"position: fixed; bottom: 0; left: 0; right: 0;\">{footer}</div>");
        out = insert_after_tag(&out, "body", &div).unwrap_or_else(|| {
            insert_after_tag(&out, "html", &div).unwrap_or_else(|| format!("{div}{out}"))
        });
    }
    out
}

/// Insert `insert` right after the first `<tag ...>` opening tag in `html`.
///
/// Returns `None` when no such tag exists.
fn insert_after_tag(html: &str, tag: &str, insert: &str) -> Option<String> {
    // Iterative, not recursive: hostile HTML full of `<headx`
    // near-misses must not overflow the stack.
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let bytes = html.as_bytes();
    let mut from = 0usize;
    loop {
        let start = lower[from..].find(&needle)? + from;
        let after_name = start + needle.len();
        let next = bytes.get(after_name).copied()?;
        if !matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>') {
            from = start + 1;
            continue;
        }
        // The tag ends at the first unquoted `>`: a `>` inside an
        // attribute value does not end it.
        let mut quote = 0u8;
        let mut k = after_name;
        let tag_end = loop {
            if k >= bytes.len() {
                return None;
            }
            match (quote, bytes[k]) {
                (0, b'"' | b'\'') => quote = bytes[k],
                (q, c) if c == q => quote = 0,
                (0, b'>') => break k + 1,
                _ => {}
            }
            k += 1;
        };
        let mut out = String::with_capacity(html.len() + insert.len());
        out.push_str(&html[..tag_end]);
        out.push_str(insert);
        out.push_str(&html[tag_end..]);
        return Some(out);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn injection() -> PrintInjection<'static> {
        PrintInjection {
            paper_size: "A4",
            custom_paper: None,
            landscape: false,
            margins: None,
            header_html: None,
            footer_html: None,
        }
    }

    #[test]
    fn page_rule_named_size_and_margins() {
        let mut inj = injection();
        inj.landscape = true;
        inj.margins = Some(Margins {
            top: 10.0,
            right: 15.0,
            bottom: 10.0,
            left: 15.0,
        });
        assert_eq!(
            page_rule(&inj),
            "@page { size: A4 landscape; margin: 10mm 15mm 10mm 15mm; }"
        );
    }

    #[test]
    fn page_rule_custom_size_swaps_when_landscape() {
        let mut inj = injection();
        inj.custom_paper = Some((57.0, 500.0));
        assert_eq!(page_rule(&inj), "@page { size: 57mm 500mm; }");
        inj.landscape = true;
        assert_eq!(page_rule(&inj), "@page { size: 500mm 57mm; }");
    }

    #[test]
    fn page_rule_non_css_sizes_use_millimetres() {
        let mut inj = injection();
        inj.paper_size = "Executive";
        assert_eq!(page_rule(&inj), "@page { size: 184.15mm 266.7mm; }");
        inj.paper_size = "Tabloid";
        inj.landscape = true;
        assert_eq!(page_rule(&inj), "@page { size: 431.8mm 279.4mm; }");
        inj.paper_size = "B5";
        inj.landscape = false;
        assert_eq!(page_rule(&inj), "@page { size: B5; }");
    }

    #[test]
    fn inject_puts_style_first_in_head() {
        let html =
            "<html><head><style>p { color: red; }</style></head><body><p>Hi</p></body></html>";
        let out = inject(html, &injection());
        assert!(out.starts_with(
            "<html><head><style data-rupirate-pdf>@page { size: A4; }</style><style>"
        ));
    }

    #[test]
    fn inject_wraps_style_in_head_when_only_html() {
        let html = "<html><body><p>Hi</p></body></html>";
        let out = inject(html, &injection());
        assert!(out.contains(
            "<html><head><style data-rupirate-pdf>@page { size: A4; }</style></head><body>"
        ));
    }

    #[test]
    fn inject_prepends_style_for_fragments() {
        let out = inject("<p>Hi</p>", &injection());
        assert!(out.starts_with("<style data-rupirate-pdf>@page { size: A4; }</style><p>Hi</p>"));
    }

    #[test]
    fn header_and_footer_become_fixed_divs_after_body() {
        let mut inj = injection();
        inj.header_html = Some("<b>Head</b>");
        inj.footer_html = Some("<i>Foot</i>");
        let html = "<html><head></head><body><p>Hi</p></body></html>";
        let out = inject(html, &inj);
        // Both divs land right after `<body>`; the footer is inserted
        // second, so it comes first. Order does not matter for fixed divs.
        assert!(out.contains("<body><div style=\"position: fixed; bottom: 0; left: 0; right: 0;\"><i>Foot</i></div><div style=\"position: fixed; top: 0; left: 0; right: 0;\"><b>Head</b></div><p>Hi</p>"));
    }

    #[test]
    fn tag_match_is_case_insensitive_and_does_not_match_prefixes() {
        // `<HEADER>` is not `<head>`; the style must land in the real head.
        let html = "<html><HEADER>x</HEADER><head><title>t</title></head><body>y</body></html>";
        let out = inject(html, &injection());
        assert!(out.contains(
            "<head><style data-rupirate-pdf>@page { size: A4; }</style><title>t</title></head>"
        ));
        assert!(out.starts_with("<html><HEADER>x</HEADER>"));
    }
}
