//! The printpdf engine: HTML in, PDF bytes out, no browser.
//!
//! Rendering uses [printpdf](https://crates.io/crates/printpdf)'s
//! HTML engine (azul-layout + fontconfig) — the former
//! `rupirate-dompdf`, now one engine of `rupirate-pdf`. CSS support
//! is approximate and JavaScript does not run; in exchange it runs
//! anywhere, with real page numbers, registered images and fonts,
//! and PDF/A-3 marking.
//!
//! Remote resources are never fetched: the renderer has no HTTP
//! client, so an `<img src="https://...">` is skipped silently.
//! Images come from the HTML itself (base64 data URIs) or from bytes
//! the application registers with [`Pdf::add_image`]. That matches
//! upstream dompdf 3.x, where remote access is disabled by default.
//!
//! Rendering is CPU-bound synchronous work inside the async output
//! methods; it blocks the executor thread for the duration (the
//! former dompdf blocked the handler the same way). Wrap hot paths
//! in `spawn_blocking` if that matters.

use std::collections::BTreeMap;

use printpdf::{
    Base64OrRaw, GeneratePdfOptions, PdfConformance, PdfDocument as PrintPdfDocument,
    PdfSaveOptions,
};

use crate::meta::PdfMetadata;
use crate::pdf::{extract_html_title, Pdf, PdfError};

impl Pdf {
    pub(crate) fn render_printpdf(&self) -> Result<(Vec<u8>, Vec<String>), PdfError> {
        let html = self.resolve_html()?;
        // Hostile HTML guards: deeply nested markup can overflow
        // the layout engine's stack, and unbounded registered
        // images or fonts exhaust memory before rendering starts.
        if max_tag_nesting(&html) > 512 {
            return Err(PdfError::PrintPdf(
                "HTML is nested too deeply to render safely (over 512 levels)".to_string(),
            ));
        }
        let image_bytes: usize = self.images.values().map(Vec::len).sum();
        let font_bytes: usize = self.fonts.values().map(Vec::len).sum();
        if self.images.len() > 256 || image_bytes > 64 * 1024 * 1024 {
            return Err(PdfError::PrintPdf(
                "registered images exceed the limit of 256 images / 64 MiB total".to_string(),
            ));
        }
        if self.fonts.len() > 64 || font_bytes > 64 * 1024 * 1024 {
            return Err(PdfError::PrintPdf(
                "registered fonts exceed the limit of 64 fonts / 64 MiB total".to_string(),
            ));
        }
        let html = apply_default_font(&self.default_font, &html);
        let (width, height) = self.page_dimensions_mm()?;
        let mut options = GeneratePdfOptions {
            page_width: Some(width),
            page_height: Some(height),
            header_text: self.header_text.clone(),
            footer_text: self.footer_text.clone(),
            show_page_numbers: Some(self.page_numbers),
            skip_first_page: Some(self.skip_first_page_header_footer),
            ..Default::default()
        };
        if let Some(margins) = self.margins {
            options.margin_top = Some(margins.top);
            options.margin_right = Some(margins.right);
            options.margin_bottom = Some(margins.bottom);
            options.margin_left = Some(margins.left);
        }

        let images = image_map(&html, &self.images)?;
        let fonts: BTreeMap<String, Base64OrRaw> = self
            .fonts
            .iter()
            .map(|(name, bytes)| (name.clone(), Base64OrRaw::Raw(bytes.clone())))
            .collect();

        let mut print_warnings = Vec::new();
        let mut document =
            PrintPdfDocument::from_html(&html, &images, &fonts, &options, &mut print_warnings)
                .map_err(PdfError::PrintPdf)?;
        apply_metadata(&mut document, self.metadata.as_ref(), &html);
        if self.pdf_a {
            // The real PDF/A-3 variant, not a Custom profile naming
            // it: printpdf 0.13 only writes the ICC output intent
            // and the pdfaid XMP identification for an actual PDF/A
            // variant.
            document.metadata.info.conformance = PdfConformance::A3_2012_PDF_1_7;
        }

        let mut save_warnings = Vec::new();
        let bytes = document.save(&PdfSaveOptions::default(), &mut save_warnings);
        let warnings = print_warnings
            .iter()
            .chain(save_warnings.iter())
            .map(|warning| format!("{warning:?}"))
            .collect();
        Ok((bytes, warnings))
    }
}

/// Copy the document metadata into the rendered PDF's info
/// dictionary, overriding what the renderer set from the HTML. The
/// HTML `<title>` is the title fallback, as on the Chrome engine.
fn apply_metadata(document: &mut PrintPdfDocument, metadata: Option<&PdfMetadata>, html: &str) {
    let info = &mut document.metadata.info;
    let title = metadata
        .and_then(|metadata| metadata.title.clone())
        .or_else(|| extract_html_title(html));
    if let Some(title) = title {
        info.document_title = title;
    }
    let Some(metadata) = metadata else {
        return;
    };
    if let Some(author) = &metadata.author {
        info.author = author.clone();
    }
    if let Some(subject) = &metadata.subject {
        info.subject = subject.clone();
    }
    if !metadata.keywords.is_empty() {
        info.keywords = metadata.keywords.clone();
    }
    if let Some(creator) = &metadata.creator {
        info.creator = creator.clone();
    }
    if let Some(date) = &metadata.creation_date {
        if let Some(parsed) = parse_pdf_date(date) {
            info.creation_date = parsed;
        }
    }
}

/// Parse a validated PDF date string (`D:YYYYMMDDHHmmSSZ` and its
/// shorter/offset forms) into printpdf's date type.
fn parse_pdf_date(date: &str) -> Option<printpdf::DateTime> {
    let rest = date.strip_prefix("D:")?;
    let (digits, tz) = match rest.find(['Z', '+', '-']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    let field = |at: usize, default: u32| -> u32 {
        if digits.len() > at {
            digits[at..at + 2].parse().unwrap_or(default)
        } else {
            default
        }
    };
    let (offset_hours, offset_minutes) = match tz {
        "" | "Z" => (0i8, 0i8),
        _ => {
            let bytes = tz.as_bytes();
            if bytes.len() != 7 {
                return None;
            }
            let sign: i8 = if bytes[0] == b'-' { -1 } else { 1 };
            let hours: i8 = tz[1..3].parse().ok()?;
            let minutes: i8 = tz[4..6].parse().ok()?;
            (sign * hours, sign * minutes)
        }
    };
    Some(printpdf::DateTime {
        date: printpdf::Date {
            year: digits.get(0..4)?.parse().ok()?,
            month: field(4, 1) as u8,
            day: field(6, 1) as u8,
        },
        time: printpdf::Time {
            hour: field(8, 0) as u8,
            minute: field(10, 0) as u8,
            second: field(12, 0) as u8,
            millisecond: 0,
        },
        offset: printpdf::Offset {
            hours: offset_hours,
            minutes: offset_minutes,
            seconds: 0,
            milliseconds: 0,
        },
    })
}

/// Apply the configured default font as a `body` font-family rule.
/// The rule is inserted before any author styles, so an author's own
/// `body` font-family wins; without a configured font the HTML is
/// returned unchanged. The font name is sanitized first: quotes,
/// semicolons, braces, angle brackets, backslashes, and control
/// characters are dropped, so a hostile font name cannot break out
/// of the injected `<style>` element.
fn apply_default_font(default_font: &str, html: &str) -> String {
    let font: String = default_font
        .trim()
        .chars()
        .filter(|c| {
            !matches!(
                c,
                '\'' | '"' | ';' | '{' | '}' | '<' | '>' | '\\' | '\0'..='\u{1f}' | '\u{7f}'
            )
        })
        .collect();
    if font.is_empty() {
        return html.to_owned();
    }
    let style = format!("<style>body {{ font-family: '{font}'; }}</style>");
    match find_tag_end(html, "head") {
        Some(at) => {
            let mut out = String::with_capacity(html.len() + style.len());
            out.push_str(&html[..at]);
            out.push_str(&style);
            out.push_str(&html[at..]);
            out
        }
        None => format!("{style}{html}"),
    }
}

/// Build the image map printpdf renders from: base64 data-URI images
/// found in the HTML, keyed by their exact `src`, plus the images
/// registered with [`Pdf::add_image`], which win on a clash. Remote
/// `http(s)` sources are never added, so they can never be fetched.
fn image_map(
    html: &str,
    registered: &BTreeMap<String, Vec<u8>>,
) -> Result<BTreeMap<String, Base64OrRaw>, PdfError> {
    let sources = extract_data_uri_sources(html);
    // Data-URI images are cloned into the map; cap count and total
    // payload like registered images, especially when the HTML size
    // cap is disabled.
    let total: usize = sources.iter().map(|s| s.len()).sum();
    if sources.len() > 256 || total > 64 * 1024 * 1024 {
        return Err(PdfError::PrintPdf(
            "data-URI images exceed the limit of 256 images / 64 MiB total".to_string(),
        ));
    }
    let mut images: BTreeMap<String, Base64OrRaw> = BTreeMap::new();
    for src in sources {
        // printpdf 0.13's HTML image decoder base64-decodes the
        // value as-is, without stripping a `data:...;base64,`
        // prefix, so hand it the payload only, keyed by the full
        // `src` the HTML uses.
        let payload = src
            .to_ascii_lowercase()
            .find(";base64,")
            .map(|at| src[at + ";base64,".len()..].to_string())
            .unwrap_or_else(|| src.clone());
        images.insert(src, Base64OrRaw::B64(payload));
    }
    for (src, bytes) in registered {
        images.insert(src.clone(), Base64OrRaw::Raw(bytes.clone()));
    }
    Ok(images)
}

/// The byte index just after the first `<tag ...>` opening tag,
/// matched case-insensitively and respecting quoted attributes.
fn find_tag_end(html: &str, tag: &str) -> Option<usize> {
    let lower = html.to_ascii_lowercase();
    let needle = format!("<{tag}");
    let mut from = 0usize;
    loop {
        let start = lower[from..].find(&needle)? + from;
        let after = start + needle.len();
        let next = html.as_bytes().get(after).copied()?;
        if matches!(next, b' ' | b'\t' | b'\n' | b'\r' | b'/' | b'>') {
            let bytes = html.as_bytes();
            let mut quote = 0u8;
            let mut k = after;
            while k < bytes.len() {
                match (quote, bytes[k]) {
                    (0, b'"' | b'\'') => quote = bytes[k],
                    (q, c) if c == q => quote = 0,
                    (0, b'>') => return Some(k + 1),
                    _ => {}
                }
                k += 1;
            }
            return None;
        }
        from = start + 1;
    }
}

/// The deepest tag nesting in the HTML, counting opening tags that
/// are not void elements. A cheap byte scan, used as a
/// stack-overflow guard before the layout engine sees the document.
fn max_tag_nesting(html: &str) -> usize {
    const VOID: &[&str] = &[
        "area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param",
        "source", "track", "wbr",
    ];
    let bytes = html.as_bytes();
    let mut depth = 0usize;
    let mut max_depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] != b'<' {
            i += 1;
            continue;
        }
        // Comments and declarations do not nest.
        if html[i..].starts_with("<!--") {
            match html[i + 4..].find("-->") {
                Some(end) => {
                    i += 4 + end + 3;
                    continue;
                }
                None => break,
            }
        }
        let mut j = i + 1;
        let closing = j < bytes.len() && bytes[j] == b'/';
        if closing {
            j += 1;
        }
        let name_start = j;
        while j < bytes.len() && (bytes[j].is_ascii_alphanumeric() || bytes[j] == b'-') {
            j += 1;
        }
        if j == name_start {
            i += 1;
            continue;
        }
        let name = html[name_start..j].to_ascii_lowercase();
        // Find the tag end, respecting quoted attribute values.
        let mut quote = 0u8;
        let mut k = j;
        while k < bytes.len() {
            match (quote, bytes[k]) {
                (0, b'"' | b'\'') => quote = bytes[k],
                (q, c) if c == q => quote = 0,
                (0, b'>') => break,
                _ => {}
            }
            k += 1;
        }
        let _self_closing = k > j && bytes[k - 1] == b'/';
        if closing {
            depth = depth.saturating_sub(1);
        } else if !VOID.contains(&name.as_str()) {
            // HTML parsers ignore the self-closing flag on non-void
            // elements: <div/> opens a div that stays open, so it
            // counts toward nesting exactly like <div>.
            depth += 1;
            max_depth = max_depth.max(depth);
            if max_depth > 512 {
                return max_depth;
            }
        }
        i = k + 1;
    }
    max_depth
}

/// Find base64 data-URI image sources in the HTML, so they can be
/// handed to the renderer keyed by their exact `src` value. Only
/// `data:image/` URIs with a `;base64,` marker are collected;
/// anything else (remote URLs, plain filenames) is left for the
/// caller to register.
///
/// The scan works on bytes, never slicing the string at a
/// non-boundary, so non-ASCII text anywhere in the HTML cannot
/// panic the render.
fn extract_data_uri_sources(html: &str) -> Vec<String> {
    let bytes = html.as_bytes();
    let mut sources = Vec::new();
    let mut i = 0;
    while i + 3 <= bytes.len() {
        if !bytes[i..i + 3].eq_ignore_ascii_case(b"src") {
            i += 1;
            continue;
        }
        // `src` must start an attribute, not continue one
        // (`data-src`, `srcset`): the previous byte cannot be a name
        // character.
        if i > 0
            && (bytes[i - 1].is_ascii_alphanumeric()
                || bytes[i - 1] == b'-'
                || bytes[i - 1] == b'_')
        {
            i += 1;
            continue;
        }
        let mut j = i + 3;
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || bytes[j] != b'=' {
            i += 1;
            continue;
        }
        j += 1;
        while j < bytes.len() && (bytes[j] as char).is_ascii_whitespace() {
            j += 1;
        }
        if j >= bytes.len() || (bytes[j] != b'"' && bytes[j] != b'\'') {
            i += 1;
            continue;
        }
        let quote = bytes[j];
        let start = j + 1;
        let mut end = start;
        while end < bytes.len() && bytes[end] != quote {
            end += 1;
        }
        if end >= bytes.len() {
            break;
        }
        // `start` and `end` sit on ASCII quote bytes, so they are
        // char boundaries and this slice cannot panic.
        let src = &html[start..end];
        if src.len() > "data:image/".len()
            && src[..11].eq_ignore_ascii_case("data:image/")
            && src.to_ascii_lowercase().contains(";base64,")
        {
            sources.push(src.to_string());
        }
        i = end + 1;
    }
    sources
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_font_is_injected_after_head() {
        let out = apply_default_font(
            "Noto Sans",
            "<html><head><title>t</title></head><body>Hi</body></html>",
        );
        assert!(out.contains("<head><style>body { font-family: 'Noto Sans'; }</style>"));
    }

    #[test]
    fn default_font_is_prepended_without_head() {
        let out = apply_default_font("Noto Sans", "<p>Hi</p>");
        assert!(out.starts_with("<style>body { font-family: 'Noto Sans'; }</style>"));
    }

    #[test]
    fn empty_default_font_leaves_html_alone() {
        assert_eq!(apply_default_font("", "<p>Hi</p>"), "<p>Hi</p>");
    }

    #[test]
    fn hostile_default_font_cannot_break_out_of_style() {
        let out = apply_default_font("x'; }</style><script>alert(1)</script>", "<p>Hi</p>");
        assert_eq!(
            out.matches("</style>").count(),
            1,
            "only the injected style closes"
        );
        assert!(!out.contains("<script>"), "no script tag survives: {out}");
        assert_eq!(
            out.matches('\'').count(),
            2,
            "only the wrapping quotes remain"
        );
    }

    #[test]
    fn data_uri_sources_are_extracted() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img src=\"{png}\"><img src='data:image/jpeg;base64,BBBB'><img src=\"logo.png\"><img src=\"http://example.invalid/x.png\"></p>");
        let sources = extract_data_uri_sources(&html);
        assert_eq!(
            sources,
            vec![png.to_string(), "data:image/jpeg;base64,BBBB".to_string()]
        );
    }

    #[test]
    fn data_uri_extraction_ignores_non_image_data() {
        let html =
            "<p><img src=\"data:text/html;base64,AAAA\"><img src=\"data:image/png,AAAA\"></p>";
        assert!(extract_data_uri_sources(html).is_empty());
    }

    #[test]
    fn data_uri_extraction_survives_non_ascii_html() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p>café ☃ ünïcode</p><img src=\"{png}\">");
        assert_eq!(extract_data_uri_sources(&html), vec![png.to_string()]);
    }

    #[test]
    fn data_uri_extraction_matches_uppercase_src() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img SRC = '{png}'></p>");
        assert_eq!(extract_data_uri_sources(&html), vec![png.to_string()]);
    }

    #[test]
    fn data_uri_extraction_ignores_data_src_and_srcset() {
        let png = "data:image/png;base64,AAAA";
        let html = format!("<p><img data-src=\"{png}\" srcset=\"{png}\"></p>");
        assert!(extract_data_uri_sources(&html).is_empty());
    }

    #[test]
    fn pdf_dates_parse_for_printpdf_metadata() {
        let parsed = parse_pdf_date("D:20261218092311Z").unwrap();
        assert_eq!(parsed.date.year, 2026);
        assert_eq!(parsed.date.month, 12);
        assert_eq!(parsed.date.day, 18);
        assert_eq!(parsed.time.hour, 9);
        assert_eq!(parsed.offset.hours, 0);
        let parsed = parse_pdf_date("D:2026").unwrap();
        assert_eq!((parsed.date.month, parsed.date.day), (1, 1));
        let parsed = parse_pdf_date("D:20261218092311+05'00'").unwrap();
        assert_eq!(parsed.offset.hours, 5);
        assert!(parse_pdf_date("2026-12-18").is_none());
    }

    #[test]
    fn security_self_closing_non_void_tags_still_count_as_nesting() {
        // HTML parsers ignore the self-closing flag on non-void
        // elements: <div/> opens a div that stays open.
        assert!(max_tag_nesting(&"<div/>".repeat(600)) > 512);
        assert!(max_tag_nesting(&"<br/>".repeat(600)) <= 512);
    }

    #[test]
    fn security_data_uri_images_are_capped() {
        let mut html = String::new();
        for i in 0..300 {
            html.push_str(&format!("<img src=\"data:image/png;base64,AAAA{i}\">"));
        }
        assert!(image_map(&html, &BTreeMap::new()).is_err());
    }
}
