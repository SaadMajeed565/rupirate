//! Position-aware text extraction: the `pdftotext -layout` equivalent.
//!
//! lopdf's `extract_text` returns text in content-stream order, which is
//! usually fine for prose but scrambles tables and multi-column pages.
//! This module walks each page's content stream itself, tracking the text
//! matrix, the current transformation matrix, and the current font, so it
//! can place every shown string at its page position and then re-assemble
//! lines in reading order (top to bottom, left to right).
//!
//! The positions are approximate: glyph widths are estimated as half the
//! font size, because real glyph widths need the font's width table, which
//! lopdf does not expose for text extraction. Column gaps are rendered as
//! spaces, never as exact alignment. Rotated text (a text matrix with a
//! rotation) is placed by its start point only; its lines may come out in
//! stream order. Text inside form XObjects (`/Do`) is not walked, so it
//! does not appear here, the same as in lopdf's `extract_text`.

use std::collections::{BTreeMap, HashSet};

use lopdf::content::Content;
use lopdf::{Document, Encoding, Object};

use crate::{PdfToTextError, Word};

/// One run of shown text, with its page position.
#[derive(Debug, Clone)]
struct Fragment {
    page: u32,
    /// Device-space x of the run start, in PDF points, origin bottom-left.
    x: f32,
    /// Device-space y of the baseline, in PDF points, origin bottom-left.
    y: f32,
    /// Font size in points, used for line grouping and gap thresholds.
    size: f32,
    /// Device-space x where the run ends (advance estimate).
    end_x: f32,
    /// Device-space x advance of one average character.
    char_advance: f32,
    text: String,
}

/// Extract the layout-preserved text of the given pages (1-based), in the
/// order given. Unknown page numbers are skipped.
pub(crate) fn extract_layout(doc: &Document, pages: &[u32]) -> Result<String, PdfToTextError> {
    let known: HashSet<u32> = doc.get_pages().keys().copied().collect();
    let mut out = String::new();
    for &page in pages {
        if !known.contains(&page) {
            continue;
        }
        let page_text = layout_of_page(doc, page)?;
        if !page_text.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(&page_text);
        }
    }
    Ok(out)
}

/// Extract the words of the given pages (1-based), in the order given,
/// with approximate bounding boxes. Unknown page numbers are skipped.
pub(crate) fn extract_words(doc: &Document, pages: &[u32]) -> Result<Vec<Word>, PdfToTextError> {
    let known: HashSet<u32> = doc.get_pages().keys().copied().collect();
    let mut out = Vec::new();
    for &page in pages {
        if !known.contains(&page) {
            continue;
        }
        out.extend(words_of_page(doc, page)?);
    }
    Ok(out)
}

fn layout_of_page(doc: &Document, page: u32) -> Result<String, PdfToTextError> {
    let fragments = collect_fragments(doc, page)?;
    Ok(assemble_lines(&fragments))
}

fn words_of_page(doc: &Document, page: u32) -> Result<Vec<Word>, PdfToTextError> {
    let fragments = collect_fragments(doc, page)?;
    Ok(assemble_words(&fragments))
}

/// Walk one page's content stream and collect every shown string with its
/// position. Follows PDF 32000-1 section 9.4 text-positioning operators.
fn collect_fragments(doc: &Document, page: u32) -> Result<Vec<Fragment>, PdfToTextError> {
    let pages = doc.get_pages();
    let page_id = *pages
        .get(&page)
        .ok_or(lopdf::Error::PageNumberNotFound(page))
        .map_err(crate::map_error)?;
    let fonts = doc.get_page_fonts(page_id).map_err(crate::map_error)?;
    let encodings: BTreeMap<Vec<u8>, Encoding> = fonts
        .into_iter()
        .map(|(name, font)| font.get_font_encoding(doc).map(|enc| (name, enc)))
        .collect::<Result<_, _>>()
        .map_err(crate::map_error)?;
    let content_data = doc.get_page_content(page_id).map_err(crate::map_error)?;
    let content = Content::decode(&content_data).map_err(crate::map_error)?;

    // Text state (PDF 32000-1 section 9.3.1). Matrices are [a b c d e f]
    // with x' = a*x + c*y + e, y' = b*x + d*y + f.
    let identity: [f32; 6] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    let mut tm = identity;
    let mut tlm = identity;
    let mut ctm = identity;
    let mut ctm_stack: Vec<[f32; 6]> = Vec::new();
    let mut font_size: f32 = 0.0;
    let mut leading: f32 = 0.0;
    let mut h_scale: f32 = 100.0;
    let mut char_space: f32 = 0.0;
    let mut word_space: f32 = 0.0;
    let mut encoding: Option<&Encoding> = None;

    let mut fragments: Vec<Fragment> = Vec::new();

    for operation in &content.operations {
        match operation.operator.as_str() {
            "BT" => {
                tm = identity;
                tlm = identity;
            }
            "ET" => {}
            "q" => {
                // A hostile content stream can push q forever; the
                // PDF spec only requires 28 levels of nesting.
                if ctm_stack.len() < 256 {
                    ctm_stack.push(ctm);
                }
            }
            "Q" => {
                if let Some(saved) = ctm_stack.pop() {
                    ctm = saved;
                }
            }
            "cm" => {
                if let [a, b, c, d, e, f] = operands_f32(&operation.operands)[..] {
                    ctm = concat([a, b, c, d, e, f], ctm);
                }
            }
            "Tf" => {
                if let Some(name) = operation.operands.first().and_then(|o| o.as_name().ok()) {
                    encoding = encodings.get(name);
                } else {
                    encoding = None;
                }
                if let Some(size) = operation.operands.get(1).and_then(as_f32) {
                    // A hostile font size (negative, NaN, enormous)
                    // would poison every position computed from it.
                    font_size = if size.is_finite() {
                        size.abs().min(10_000.0)
                    } else {
                        0.0
                    };
                }
            }
            "Td" | "TD" => {
                if let [tx, ty] = operands_f32(&operation.operands)[..] {
                    if operation.operator.as_str() == "TD" {
                        leading = -ty;
                    }
                    tlm = concat([1.0, 0.0, 0.0, 1.0, tx, ty], tlm);
                    tm = tlm;
                }
            }
            "Tm" => {
                if let [a, b, c, d, e, f] = operands_f32(&operation.operands)[..] {
                    tm = [a, b, c, d, e, f];
                    tlm = tm;
                }
            }
            "T*" => {
                // Move to the next line. PDFs that never set TL leave the
                // leading at zero; fall back to the font size so the text
                // still lands on a new line instead of overwriting itself.
                let step = if leading != 0.0 { leading } else { font_size };
                tlm = concat([1.0, 0.0, 0.0, 1.0, 0.0, -step], tlm);
                tm = tlm;
            }
            "TL" => {
                if let Some(value) = operation.operands.first().and_then(as_f32) {
                    leading = value;
                }
            }
            "Tc" => {
                if let Some(value) = operation.operands.first().and_then(as_f32) {
                    char_space = value;
                }
            }
            "Tw" => {
                if let Some(value) = operation.operands.first().and_then(as_f32) {
                    word_space = value;
                }
            }
            "Tz" => {
                if let Some(value) = operation.operands.first().and_then(as_f32) {
                    h_scale = value;
                }
            }
            "Tj" | "TJ" | "'" | "\"" => {
                let (show_operands, move_to_next_line) = match operation.operator.as_str() {
                    "Tj" | "TJ" => (operation.operands.as_slice(), false),
                    "'" => (operation.operands.as_slice(), true),
                    // `"` is aw ac string Tj with a line move first.
                    _ => {
                        if let (Some(aw), Some(ac)) = (
                            operation.operands.first().and_then(as_f32),
                            operation.operands.get(1).and_then(as_f32),
                        ) {
                            word_space = aw;
                            char_space = ac;
                        }
                        match operation.operands.get(2) {
                            Some(string) => (std::slice::from_ref(string), true),
                            None => (&[][..], true),
                        }
                    }
                };
                if move_to_next_line {
                    let step = if leading != 0.0 { leading } else { font_size };
                    tlm = concat([1.0, 0.0, 0.0, 1.0, 0.0, -step], tlm);
                    tm = tlm;
                }
                if let Some(enc) = encoding {
                    show(
                        &mut tm,
                        &ctm,
                        font_size,
                        h_scale,
                        char_space,
                        word_space,
                        enc,
                        show_operands,
                        page,
                        &mut fragments,
                    )
                    .map_err(crate::map_error)?;
                }
                // No usable encoding: skip the run, like lopdf does.
            }
            _ => {}
        }
    }

    Ok(fragments)
}

/// Show the strings in `operands` at the current text position, appending
/// one fragment per string run and advancing the text matrix past it.
#[allow(clippy::too_many_arguments)]
fn show(
    tm: &mut [f32; 6],
    ctm: &[f32; 6],
    font_size: f32,
    h_scale: f32,
    char_space: f32,
    word_space: f32,
    encoding: &Encoding,
    operands: &[Object],
    page: u32,
    fragments: &mut Vec<Fragment>,
) -> Result<(), lopdf::Error> {
    for operand in operands {
        match operand {
            Object::String(bytes, _) => {
                let text = encoding.bytes_to_string(bytes)?;
                show_string(
                    tm, ctm, font_size, h_scale, char_space, word_space, &text, page, fragments,
                );
            }
            Object::Array(items) => {
                for item in items {
                    match item {
                        Object::String(bytes, _) => {
                            let text = encoding.bytes_to_string(bytes)?;
                            show_string(
                                tm, ctm, font_size, h_scale, char_space, word_space, &text, page,
                                fragments,
                            );
                        }
                        // TJ kerning numbers are in thousandths of a unit
                        // of text space and are subtracted from x.
                        Object::Integer(n) => {
                            let delta = -(*n as f32) / 1000.0 * font_size * (h_scale / 100.0);
                            *tm = concat([1.0, 0.0, 0.0, 1.0, delta, 0.0], *tm);
                        }
                        Object::Real(n) => {
                            let delta = -*n / 1000.0 * font_size * (h_scale / 100.0);
                            *tm = concat([1.0, 0.0, 0.0, 1.0, delta, 0.0], *tm);
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
    Ok(())
}

/// Append one fragment for `text` at the current text position and advance
/// the text matrix past it.
#[allow(clippy::too_many_arguments)]
fn show_string(
    tm: &mut [f32; 6],
    ctm: &[f32; 6],
    font_size: f32,
    h_scale: f32,
    char_space: f32,
    word_space: f32,
    text: &str,
    page: u32,
    fragments: &mut Vec<Fragment>,
) {
    if text.is_empty() {
        return;
    }
    let combined = concat(*tm, *ctm);
    let (x, y) = apply(combined, 0.0, 0.0);
    let advance = advance_of(text, font_size, h_scale, char_space, word_space);
    let end_x = x + advance * combined[0];
    let char_advance = 0.5 * font_size * (h_scale / 100.0) * combined[0];
    fragments.push(Fragment {
        page,
        x,
        y,
        size: font_size,
        end_x,
        char_advance,
        text: text.to_string(),
    });
    *tm = concat([1.0, 0.0, 0.0, 1.0, advance, 0.0], *tm);
}

fn advance_of(text: &str, font_size: f32, h_scale: f32, char_space: f32, word_space: f32) -> f32 {
    let scale = h_scale / 100.0;
    let mut w = 0.0f32;
    for ch in text.chars() {
        w += 0.5 * font_size * scale + char_space;
        if ch == ' ' {
            w += word_space;
        }
    }
    w
}

/// Group fragments into lines, top to bottom, and join each line left to
/// right, inserting spaces where the gap between runs is wide enough to be
/// a column break.
fn assemble_lines(fragments: &[Fragment]) -> String {
    let mut ordered: Vec<&Fragment> = fragments.iter().collect();
    ordered.sort_by(|a, b| {
        b.y.partial_cmp(&a.y)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal))
    });
    let mut lines: Vec<Vec<&Fragment>> = Vec::new();
    for fragment in ordered {
        let tolerance = (0.35 * fragment.size).max(2.0);
        match lines.last_mut() {
            Some(line) if (line[0].y - fragment.y).abs() <= tolerance => line.push(fragment),
            _ => lines.push(vec![fragment]),
        }
    }
    let mut out = String::new();
    for line in &lines {
        let mut sorted = line.clone();
        sorted.sort_by(|a, b| a.x.partial_cmp(&b.x).unwrap_or(std::cmp::Ordering::Equal));
        let mut line_text = String::new();
        let mut prev_end: Option<f32> = None;
        for fragment in sorted {
            if let Some(end) = prev_end {
                let gap = fragment.x - end;
                if gap > 0.25 * fragment.size {
                    let spaces = ((gap / (0.5 * fragment.size)).round() as usize).clamp(1, 16);
                    line_text.push_str(&" ".repeat(spaces));
                }
            }
            line_text.push_str(&fragment.text);
            prev_end = Some(fragment.end_x);
        }
        let trimmed = line_text.trim_end();
        if !trimmed.is_empty() {
            if !out.is_empty() {
                out.push('\n');
            }
            out.push_str(trimmed);
        }
    }
    out
}

/// Split fragments into words with approximate bounding boxes. The box
/// spans the baseline minus a descender allowance to the baseline plus an
/// ascender allowance; it is derived from the font size, not from glyph
/// outlines.
fn assemble_words(fragments: &[Fragment]) -> Vec<Word> {
    let mut out = Vec::new();
    for fragment in fragments {
        let mut word_start: Option<usize> = None;
        for (idx, ch) in fragment.text.char_indices() {
            if ch.is_whitespace() {
                if let Some(start) = word_start.take() {
                    push_word(&mut out, fragment, start, idx);
                }
            } else if word_start.is_none() {
                word_start = Some(idx);
            }
        }
        if let Some(start) = word_start {
            push_word(&mut out, fragment, start, fragment.text.len());
        }
    }
    out
}

fn push_word(out: &mut Vec<Word>, fragment: &Fragment, start_byte: usize, end_byte: usize) {
    let word = &fragment.text[start_byte..end_byte];
    let start_chars = fragment.text[..start_byte].chars().count() as f32;
    let word_chars = word.chars().count() as f32;
    let x0 = fragment.x + start_chars * fragment.char_advance;
    let x1 = x0 + word_chars * fragment.char_advance;
    // A flipped text matrix makes the advance negative; keep the box
    // ordered so callers can always assume x0 <= x1.
    let (x0, x1) = if x0 <= x1 { (x0, x1) } else { (x1, x0) };
    out.push(Word {
        page: fragment.page,
        text: word.to_string(),
        x0,
        y0: fragment.y - 0.25 * fragment.size,
        x1,
        y1: fragment.y + 0.75 * fragment.size,
    });
}

/// Concatenate two PDF matrices: the result applies `first`, then `second`.
fn concat(first: [f32; 6], second: [f32; 6]) -> [f32; 6] {
    [
        second[0] * first[0] + second[2] * first[1],
        second[1] * first[0] + second[3] * first[1],
        second[0] * first[2] + second[2] * first[3],
        second[1] * first[2] + second[3] * first[3],
        second[0] * first[4] + second[2] * first[5] + second[4],
        second[1] * first[4] + second[3] * first[5] + second[5],
    ]
}

/// Apply a PDF matrix to a point.
fn apply(matrix: [f32; 6], x: f32, y: f32) -> (f32, f32) {
    (
        matrix[0] * x + matrix[2] * y + matrix[4],
        matrix[1] * x + matrix[3] * y + matrix[5],
    )
}

fn as_f32(obj: &Object) -> Option<f32> {
    match obj {
        Object::Integer(i) => Some(*i as f32),
        Object::Real(r) => Some(*r),
        _ => None,
    }
}

/// The operands as f32, or empty when any operand is not numeric:
/// filtering non-numeric operands out would shift the remaining
/// values into the wrong matrix slots.
fn operands_f32(operands: &[Object]) -> Vec<f32> {
    let values: Option<Vec<f32>> = operands.iter().map(as_f32).collect();
    match values {
        Some(values) if values.iter().all(|v| v.is_finite()) => values,
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn concat_applies_first_then_second() {
        // Translate by (10, 20), then scale by 2: (1, 1) -> (22, 42).
        let t = concat(
            [1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
            [2.0, 0.0, 0.0, 2.0, 0.0, 0.0],
        );
        assert_eq!(apply(t, 1.0, 1.0), (22.0, 42.0));
        // Scale by 2, then translate by (10, 20): (1, 1) -> (12, 22).
        let t = concat(
            [2.0, 0.0, 0.0, 2.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 1.0, 10.0, 20.0],
        );
        assert_eq!(apply(t, 1.0, 1.0), (12.0, 22.0));
    }

    #[test]
    fn lines_group_by_baseline_and_order_left_to_right() {
        let fragments = vec![
            Fragment {
                page: 1,
                x: 300.0,
                y: 700.0,
                size: 12.0,
                end_x: 330.0,
                char_advance: 6.0,
                text: "right".into(),
            },
            Fragment {
                page: 1,
                x: 100.0,
                y: 700.0,
                size: 12.0,
                end_x: 130.0,
                char_advance: 6.0,
                text: "left".into(),
            },
            Fragment {
                page: 1,
                x: 100.0,
                y: 680.0,
                size: 12.0,
                end_x: 160.0,
                char_advance: 6.0,
                text: "second line".into(),
            },
        ];
        assert_eq!(
            assemble_lines(&fragments),
            "left                right\nsecond line"
        );
    }
}
