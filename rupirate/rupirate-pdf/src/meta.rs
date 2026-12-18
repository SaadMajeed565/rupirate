//! PDF document metadata: one type for both engines.
//!
//! The printpdf engine writes it into the info dictionary directly.
//! Chrome's CLI has no metadata flags, so for that engine this module
//! patches the finished
//! PDF with an incremental update: it appends a new Info dictionary, a new
//! xref subsection, and a new trailer that points at the previous xref with
//! `/Prev`. The original bytes are preserved untouched. Only classic xref
//! tables are supported (what Chrome's Skia writer produces); a PDF with an
//! xref stream or encryption is rejected instead of being mangled.

#[cfg(any(feature = "chrome", test))]
use crate::pdf::PdfError;

/// Document metadata, shown by PDF viewers (the title appears in the
/// browser tab when a PDF is viewed inline). Every field is optional.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PdfMetadata {
    /// Document title.
    pub title: Option<String>,
    /// Document author.
    pub author: Option<String>,
    /// Document subject.
    pub subject: Option<String>,
    /// Keywords. The printpdf engine writes them as a list; the
    /// Chrome patcher joins them with `", "`.
    pub keywords: Vec<String>,
    /// The application that created the document.
    pub creator: Option<String>,
    /// Raw PDF date string, e.g. `D:20261208090000Z`. Format application
    /// dates before building metadata; the patcher only checks the shape.
    pub creation_date: Option<String>,
}

impl PdfMetadata {
    /// Start building metadata.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set the document title.
    pub fn title(mut self, title: impl Into<String>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Set the document author.
    pub fn author(mut self, author: impl Into<String>) -> Self {
        self.author = Some(author.into());
        self
    }

    /// Set the document subject.
    pub fn subject(mut self, subject: impl Into<String>) -> Self {
        self.subject = Some(subject.into());
        self
    }

    /// Set the document keywords.
    pub fn keywords(mut self, keywords: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.keywords = keywords.into_iter().map(Into::into).collect();
        self
    }

    /// Set the creating application.
    pub fn creator(mut self, creator: impl Into<String>) -> Self {
        self.creator = Some(creator.into());
        self
    }

    /// Set the creation date, as a PDF date string (`D:...`).
    pub fn creation_date(mut self, date: impl Into<String>) -> Self {
        self.creation_date = Some(date.into());
        self
    }

    /// Whether any field is set.
    pub fn is_empty(&self) -> bool {
        self.title.is_none()
            && self.author.is_none()
            && self.subject.is_none()
            && self.keywords.is_empty()
            && self.creator.is_none()
            && self.creation_date.is_none()
    }
}

/// Append an incremental update carrying the metadata to `pdf`.
///
/// Returns the patched bytes, or [`PdfError::Metadata`] when the input is
/// not a PDF with a classic xref table, is encrypted, or the metadata is
/// malformed.
#[cfg(any(feature = "chrome", test))]
pub(crate) fn apply_metadata(pdf: &[u8], meta: &PdfMetadata) -> Result<Vec<u8>, PdfError> {
    if meta.is_empty() {
        return Ok(pdf.to_vec());
    }
    if let Some(date) = &meta.creation_date {
        if !is_valid_pdf_date(date) {
            return Err(PdfError::Metadata(format!(
                "creation_date must be a PDF date string starting with \"D:\", got {date:?}"
            )));
        }
    }
    if !pdf.starts_with(b"%PDF-") {
        return Err(PdfError::Metadata("input is not a PDF".to_string()));
    }
    let xref_offset = last_startxref(pdf).ok_or_else(|| {
        PdfError::Metadata("PDF has no startxref; xref streams are not supported".to_string())
    })?;
    let xref_bytes = pdf
        .get(xref_offset..)
        .ok_or_else(|| PdfError::Metadata("startxref points outside the file".to_string()))?;
    if !xref_bytes.starts_with(b"xref") {
        return Err(PdfError::Metadata(
            "PDF uses an xref stream, not a classic xref table".to_string(),
        ));
    }
    let trailer = find_trailer(xref_bytes)
        .ok_or_else(|| PdfError::Metadata("PDF has no trailer dictionary".to_string()))?;
    if find_subslice(trailer, b"/Encrypt").is_some() {
        return Err(PdfError::Metadata(
            "encrypted PDFs cannot carry patched metadata".to_string(),
        ));
    }
    let size = parse_int_after(trailer, b"/Size")
        .ok_or_else(|| PdfError::Metadata("trailer has no /Size entry".to_string()))?;
    let (root_num, root_gen) = parse_reference_after(trailer, b"/Root")
        .ok_or_else(|| PdfError::Metadata("trailer has no /Root entry".to_string()))?;

    if size == 0 || size >= 10_000_000 {
        return Err(PdfError::Metadata(format!(
            "trailer /Size {size} is not plausible"
        )));
    }
    // Metadata values are bounded: a title is not a document.
    let keywords = if meta.keywords.is_empty() {
        None
    } else {
        Some(meta.keywords.join(", "))
    };
    for value in [
        &meta.title,
        &meta.author,
        &meta.subject,
        &keywords,
        &meta.creator,
    ] {
        if value.as_ref().is_some_and(|v| v.len() > 8_192) {
            return Err(PdfError::Metadata(
                "metadata field exceeds 8192 bytes".to_string(),
            ));
        }
    }
    let new_obj = size;
    let mut info = String::from("<<");
    push_field(&mut info, "/Title", meta.title.as_deref());
    push_field(&mut info, "/Author", meta.author.as_deref());
    push_field(&mut info, "/Subject", meta.subject.as_deref());
    push_field(&mut info, "/Keywords", keywords.as_deref());
    push_field(&mut info, "/Creator", meta.creator.as_deref());
    push_field(&mut info, "/CreationDate", meta.creation_date.as_deref());
    info.push_str(" >>");

    let id_entry = extract_id_entry(trailer);
    let mut out = Vec::with_capacity(pdf.len() + 512);
    out.extend_from_slice(pdf);
    if !pdf.ends_with(b"\n") {
        out.push(b'\n');
    }
    let info_offset = out.len();
    out.extend_from_slice(format!("{new_obj} 0 obj\n{info}\nendobj\n").as_bytes());
    let new_xref_offset = out.len();
    out.extend_from_slice(
        format!(
            "xref\n{new_obj} 1\n{info_offset:010} 00000 n \ntrailer\n<< /Size {} /Prev {xref_offset} /Root {root_num} {root_gen} R /Info {new_obj} 0 R{id_entry} >>\nstartxref\n{new_xref_offset}\n%%EOF\n",
            size + 1
        )
        .as_bytes(),
    );
    Ok(out)
}

/// A PDF date string: `D:YYYY` at minimum, then optional
/// MMDDHHmmSS digits and a timezone (`Z`, or `+HH'mm'` / `-HH'mm'`).
/// Field ranges are checked, so `D:99999999999999Z` is rejected.
pub(crate) fn is_valid_pdf_date(date: &str) -> bool {
    let Some(rest) = date.strip_prefix("D:") else {
        return false;
    };
    let (digits, tz) = match rest.find(['Z', '+', '-']) {
        Some(at) => (&rest[..at], &rest[at..]),
        None => (rest, ""),
    };
    if digits.len() < 4 || digits.len() > 14 || digits.len() % 2 != 0 {
        return false;
    }
    if !digits.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let field = |at: usize| -> u32 { digits[at..at + 2].parse().unwrap_or(99) };
    let ranges = [(4, 1, 12), (6, 1, 31), (8, 0, 23), (10, 0, 59), (12, 0, 60)];
    for (at, lo, hi) in ranges {
        if digits.len() > at && !(lo..=hi).contains(&field(at)) {
            return false;
        }
    }
    match tz {
        "" | "Z" => true,
        _ => {
            let b = tz.as_bytes();
            b.len() == 7
                && matches!(b[0], b'+' | b'-')
                && b[1..3].iter().all(|c| c.is_ascii_digit())
                && b[3] == b'\''
                && b[4..6].iter().all(|c| c.is_ascii_digit())
                && b[6] == b'\''
        }
    }
}

/// The raw ` /ID [<...><...>]` entry from a trailer, when present and
/// well-formed, so the patched trailer keeps the document identity.
#[cfg(any(feature = "chrome", test))]
fn extract_id_entry(trailer: &[u8]) -> String {
    let Some(at) = find_subslice(trailer, b"/ID") else {
        return String::new();
    };
    let rest = &trailer[at + 3..];
    let Some(open) = rest.iter().position(|b| *b == b'[') else {
        return String::new();
    };
    // Only whitespace may sit between /ID and the array.
    if !rest[..open].iter().all(|b| b.is_ascii_whitespace()) {
        return String::new();
    }
    let Some(close) = rest[open..].iter().position(|b| *b == b']') else {
        return String::new();
    };
    let array = &rest[open..=open + close];
    if array.len() > 256 || !array.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        return String::new();
    }
    format!(" /ID {}", String::from_utf8_lossy(array))
}

/// The offset of the xref table: the integer after the last `startxref`.
#[cfg(any(feature = "chrome", test))]
fn last_startxref(pdf: &[u8]) -> Option<usize> {
    // The final startxref sits in the trailer at the end of the file;
    // scanning only the tail keeps this O(1) on huge PDFs and ignores
    // the word appearing inside content streams.
    let tail_start = pdf.len().saturating_sub(1024 * 1024);
    let tail = &pdf[tail_start..];
    let mut last = None;
    let mut search_from = 0;
    while let Some(pos) = find_subslice(&tail[search_from..], b"startxref") {
        last = Some(tail_start + search_from + pos);
        search_from += pos + b"startxref".len();
    }
    let pos = last?;
    let rest = &pdf[pos + b"startxref".len()..];
    let digits: String = rest
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .map(|b| *b as char)
        .collect();
    digits.parse().ok()
}

/// The trailer dictionary bytes between `trailer` and `startxref`.
#[cfg(any(feature = "chrome", test))]
fn find_trailer(xref_bytes: &[u8]) -> Option<&[u8]> {
    let start = find_subslice(xref_bytes, b"trailer")? + b"trailer".len();
    let end = find_subslice(&xref_bytes[start..], b"startxref")? + start;
    Some(&xref_bytes[start..end])
}

/// The integer after `/Key` in a dictionary slice.
#[cfg(any(feature = "chrome", test))]
fn parse_int_after(dict: &[u8], key: &[u8]) -> Option<usize> {
    let pos = find_key(dict, key)? + key.len();
    let rest = &dict[pos..];
    let digits: String = rest
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take_while(|b| b.is_ascii_digit())
        .map(|b| *b as char)
        .collect();
    if digits.is_empty() {
        None
    } else {
        digits.parse().ok()
    }
}

/// The `n g R` reference after `/Key` in a dictionary slice.
#[cfg(any(feature = "chrome", test))]
fn parse_reference_after(dict: &[u8], key: &[u8]) -> Option<(usize, usize)> {
    let pos = find_key(dict, key)? + key.len();
    let rest = std::str::from_utf8(&dict[pos..]).ok()?;
    let mut tokens = rest.split_ascii_whitespace();
    let num: usize = tokens.next()?.parse().ok()?;
    let gen: usize = tokens.next()?.parse().ok()?;
    if tokens.next()? != "R" {
        return None;
    }
    Some((num, gen))
}

/// Append `/Key value` to an Info dictionary, encoding the string.
#[cfg(any(feature = "chrome", test))]
fn push_field(info: &mut String, key: &str, value: Option<&str>) {
    if let Some(value) = value {
        info.push(' ');
        info.push_str(key);
        info.push(' ');
        info.push_str(&pdf_string(value));
    }
}

/// Encode a Rust string as a PDF string object: a literal string for
/// printable ASCII, a UTF-16BE hex string (with BOM) otherwise.
#[cfg(any(feature = "chrome", test))]
fn pdf_string(value: &str) -> String {
    if value
        .chars()
        .all(|c| (' '..='~').contains(&c) && !matches!(c, '(' | ')' | '\\'))
    {
        return format!("({value})");
    }
    if value.is_ascii() {
        let mut escaped = String::with_capacity(value.len() + 2);
        escaped.push('(');
        for c in value.chars() {
            match c {
                '(' | ')' | '\\' => {
                    escaped.push('\\');
                    escaped.push(c);
                }
                // Raw control characters (CR especially) are mangled
                // by PDF parsers; octal escapes survive.
                c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                    escaped.push_str(&format!("\\{:03o}", c as u32));
                }
                c => escaped.push(c),
            }
        }
        escaped.push(')');
        return escaped;
    }
    let mut units: Vec<u16> = vec![0xFEFF];
    units.extend(value.encode_utf16());
    let mut hex = String::with_capacity(units.len() * 4 + 2);
    hex.push('<');
    for unit in units {
        hex.push_str(&format!("{unit:04X}"));
    }
    hex.push('>');
    hex
}

/// Find a dictionary key (`/Size`) that is not merely the prefix of a
/// longer key (`/SizeX`).
#[cfg(any(feature = "chrome", test))]
fn find_key(dict: &[u8], key: &[u8]) -> Option<usize> {
    let mut from = 0usize;
    loop {
        let at = find_subslice(&dict[from..], key)? + from;
        let next = dict.get(at + key.len()).copied();
        if next.is_none_or(|b| !b.is_ascii_alphanumeric()) {
            return Some(at);
        }
        from = at + 1;
    }
}

#[cfg(any(feature = "chrome", test))]
fn find_subslice(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack
        .windows(needle.len())
        .position(|window| window == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Build a minimal valid one-page PDF with a classic xref table.
    /// Offsets are computed while assembling, so the file is valid.
    pub(crate) fn minimal_pdf() -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = Vec::new();
        let objects: [&[u8]; 4] = [
            b"<< /Type /Catalog /Pages 2 0 R >>",
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << >> >>",
            b"<< /Length 44 >>\nstream\nBT /F1 24 Tf 100 700 Td (Hello) Tj ET\nendstream",
        ];
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(out.len());
            out.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            out.extend_from_slice(obj);
            out.extend_from_slice(b"\nendobj\n");
        }
        let xref_offset = out.len();
        out.extend_from_slice(b"xref\n0 5\n0000000000 65535 f \n");
        for offset in &offsets {
            out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
        }
        out.extend_from_slice(
            format!("trailer\n<< /Size 5 /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n")
                .as_bytes(),
        );
        out
    }

    #[test]
    fn patch_adds_info_and_moves_startxref() {
        let pdf = minimal_pdf();
        let meta = PdfMetadata {
            title: Some("Invoice #42".to_string()),
            author: Some("Acme Corp".to_string()),
            ..Default::default()
        };
        let patched = apply_metadata(&pdf, &meta).unwrap();
        assert!(patched.starts_with(&pdf[..]));
        let text = String::from_utf8_lossy(&patched);
        assert!(text.contains("/Title (Invoice #42)"));
        assert!(text.contains("/Author (Acme Corp)"));
        assert!(text.contains("/Info 5 0 R"));
        assert!(text.contains("/Prev "));
        // The new startxref points at the appended xref table.
        let new_startxref = last_startxref(&patched).unwrap();
        assert!(patched[new_startxref..].starts_with(b"xref\n5 1\n"));
    }

    #[test]
    fn patch_twice_keeps_the_latest_info() {
        let pdf = minimal_pdf();
        let first = apply_metadata(
            &pdf,
            &PdfMetadata {
                title: Some("First".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let second = apply_metadata(
            &first,
            &PdfMetadata {
                title: Some("Second".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8_lossy(&second);
        assert!(text.contains("/Title (Second)"));
        assert!(text.contains("/Info 6 0 R"));
    }

    #[test]
    fn non_ascii_title_becomes_utf16_hex() {
        let pdf = minimal_pdf();
        let patched = apply_metadata(
            &pdf,
            &PdfMetadata {
                title: Some("Facture café".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8_lossy(&patched);
        // FEFF + "Facture café" in UTF-16BE hex.
        assert!(text.contains("/Title <FEFF0046006100630074007500720065002000630061006600E9>"));
    }

    #[test]
    fn literal_strings_escape_parens() {
        let pdf = minimal_pdf();
        let patched = apply_metadata(
            &pdf,
            &PdfMetadata {
                title: Some("A (draft) \\ final".to_string()),
                ..Default::default()
            },
        )
        .unwrap();
        let text = String::from_utf8_lossy(&patched);
        assert!(text.contains(r"/Title (A \(draft\) \\ final)"));
    }

    #[test]
    fn keywords_are_joined_for_the_chrome_patcher() {
        let pdf = minimal_pdf();
        let meta = PdfMetadata::new().keywords(["invoice", "acme"]);
        let patched = apply_metadata(&pdf, &meta).unwrap();
        let text = String::from_utf8_lossy(&patched);
        assert!(text.contains("/Keywords (invoice, acme)"));
        assert!(!PdfMetadata::new().keywords(["x"]).is_empty());
        assert!(PdfMetadata::default().is_empty());
    }

    #[test]
    fn bad_creation_date_is_rejected() {
        let pdf = minimal_pdf();
        let err = apply_metadata(
            &pdf,
            &PdfMetadata {
                creation_date: Some("2026-12-08".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, PdfError::Metadata(_)));
    }

    #[test]
    fn empty_metadata_returns_the_input_unchanged() {
        let pdf = minimal_pdf();
        assert_eq!(apply_metadata(&pdf, &PdfMetadata::default()).unwrap(), pdf);
    }

    #[test]
    fn non_pdf_input_is_rejected() {
        let err = apply_metadata(
            b"not a pdf",
            &PdfMetadata {
                title: Some("x".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, PdfError::Metadata(_)));
    }

    #[test]
    fn xref_stream_is_rejected() {
        let mut pdf = minimal_pdf();
        // Point startxref at an object instead of the xref table.
        let text = String::from_utf8_lossy(&pdf).into_owned();
        let startxref = text.rfind("startxref").unwrap();
        pdf.truncate(startxref);
        pdf.extend_from_slice(b"startxref\n9\n%%EOF\n");
        let err = apply_metadata(
            &pdf,
            &PdfMetadata {
                title: Some("x".to_string()),
                ..Default::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, PdfError::Metadata(_)));
    }
}
