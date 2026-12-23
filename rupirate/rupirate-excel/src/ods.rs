//! The ODS codec: read and write OpenDocument Spreadsheet files.
//!
//! Internalised from the former `rupirate-spreadsheet-ods` crate in
//! 0.5.0 and adapted to the unified typed model ([`Spreadsheet`],
//! [`Sheet`], [`Cell`]). Files are ZIP archives whose `content.xml`
//! holds the tables; this module reads that XML with quick-xml and
//! writes a minimal valid ODS document with the `zip` crate.
//!
//! Cell mapping: `Text` is always a string cell (never inferred as a
//! number), `Number` a float cell, `Bool` a boolean cell, `Empty` an
//! empty cell, `DateTime(serial)` an ISO date/datetime cell (via
//! [`excel_serial_to_date_parts`] and [`date_parts_to_excel_serial`]),
//! and `Formula` is written verbatim as `table:formula` with no
//! cached value and read back as formula text. No formula-syntax
//! translation happens between Excel `=SUM(A1:A3)` and ODF
//! `of:=SUM([.A1:.A2])`: the text is stored exactly as given, so
//! write ODF syntax for ODS files. Time-only and duration cells read
//! back as `Text` (there is no duration variant in the unified
//! model), and a formula's cached value is dropped on read, matching
//! how XLSX formula cells read through calamine.
//!
//! Hostile-archive limits are format ceilings, enforced regardless
//! of the caller's [`ReadLimits`]: the decompressed `content.xml`,
//! the row, column, per-sheet cell, sheet-count, and workbook-cell
//! counts and the total expanded cell-text bytes are all capped, so
//! a zip bomb or a repeated-cell blowup is rejected instead of
//! exhausting memory. A caller's tighter
//! `ReadLimits` lower the ceilings further; they cannot raise them.
//! The archive is never extracted to disk, so there is no zip-slip
//! path.

use std::io::{Cursor, Read, Write};

use crate::error::ExcelError;
use crate::spreadsheet::{
    date_parts_to_excel_serial, excel_serial_to_date_parts, Cell, ReadLimits, Sheet, Spreadsheet,
};

/// Maximum decompressed size of `content.xml` accepted when reading
/// (32 MiB). A larger entry is rejected without being fully read: a
/// small archive can expand to gigabytes (zip bomb), and parsing that
/// much XML would exhaust memory.
pub(crate) const MAX_CONTENT_XML_BYTES: usize = 32 * 1024 * 1024;

/// Maximum number of rows accepted in a sheet (1,048,576, the standard
/// Excel/ODS row ceiling). A sheet with more rows is rejected.
pub(crate) const MAX_ROWS: usize = 1_048_576;

/// Maximum number of columns accepted in a row (16,384, the standard
/// Excel column ceiling). A row with more columns, including columns
/// produced by `table:number-columns-repeated`, is rejected.
pub(crate) const MAX_COLUMNS: usize = 16_384;

/// Maximum total cells accepted in a sheet (4,194,304). Repeated cells
/// count toward this total, so a single repeated cell cannot inflate a
/// sheet past the cap.
pub(crate) const MAX_CELLS: usize = 4_194_304;

/// Maximum number of sheets accepted in a workbook (1,024). Without a
/// sheet cap, many small tables each under the per-sheet caps could
/// still expand without bound in total.
pub(crate) const MAX_SHEETS: usize = 1_024;

/// Maximum total cells accepted across every sheet in a workbook
/// (8,388,608). The per-sheet cap alone does not bound a many-sheet
/// repeated-row blowup.
pub(crate) const MAX_WORKBOOK_CELLS: usize = 8_388_608;

/// Maximum total rows across every sheet (1,048,576), empty rows
/// included. The per-sheet row cap alone lets 1,024 sheets each
/// repeat ~1M empty rows into ~1B row allocations.
pub(crate) const MAX_WORKBOOK_ROWS: usize = 1_048_576;

/// Maximum total expanded cell-text bytes accepted across a workbook
/// (64 MiB). The cell-count caps alone do not bound memory: one
/// 8 KiB text cell repeated across 16,384 columns is only 16,384
/// cells but ~128 MiB of cloned strings, and `<text:s>` runs expand
/// a few XML bytes into megabytes of spaces per cell. Every clone a
/// repeat produces is charged against this budget before it is made.
pub(crate) const MAX_EXPANDED_TEXT_BYTES: usize = 64 * 1024 * 1024;

/// The text bytes a cell carries (the part a repeat clones).
fn cell_text_len(cell: &Cell) -> usize {
    match cell {
        Cell::Text(text) | Cell::Formula(text) => text.len(),
        _ => 0,
    }
}

/// Charge `bytes` against the expanded-text budget.
fn charge_text(text_bytes: &mut usize, bytes: usize) -> Result<(), ExcelError> {
    *text_bytes = text_bytes.checked_add(bytes).ok_or_else(|| {
        ExcelError::InvalidFormat("expanded cell text past the text budget".to_string())
    })?;
    if *text_bytes > MAX_EXPANDED_TEXT_BYTES {
        return Err(ExcelError::InvalidFormat(format!(
            "expanded cell text exceeds the {MAX_EXPANDED_TEXT_BYTES} byte budget"
        )));
    }
    Ok(())
}

/// The effective ODS caps: the caller's [`ReadLimits`] tightened
/// against the format ceilings above. `max_cells` in `ReadLimits` is
/// a workbook total, so it caps `max_workbook_cells` here; the
/// per-sheet cell ceiling always applies on top.
#[derive(Debug, Clone, Copy)]
struct OdsLimits {
    max_content_xml_bytes: usize,
    max_rows: usize,
    max_columns: usize,
    max_cells: usize,
    max_sheets: usize,
    max_workbook_cells: usize,
}

impl OdsLimits {
    fn from_read_limits(limits: ReadLimits) -> Self {
        // 0 means "no caller limit": the ceiling stands. A caller
        // limit above the ceiling does not raise it.
        fn cap(caller: usize, ceiling: usize) -> usize {
            if caller == 0 {
                ceiling
            } else {
                caller.min(ceiling)
            }
        }
        Self {
            max_content_xml_bytes: MAX_CONTENT_XML_BYTES,
            max_rows: cap(limits.max_rows, MAX_ROWS),
            max_columns: cap(limits.max_columns, MAX_COLUMNS),
            max_cells: MAX_CELLS,
            max_sheets: cap(limits.max_sheets, MAX_SHEETS),
            max_workbook_cells: cap(limits.max_cells, MAX_WORKBOOK_CELLS),
        }
    }
}

/// Read ODS bytes into a spreadsheet. `has_headers` marks row 0 of
/// each sheet as headings; the rows themselves are kept whole.
pub(crate) fn read_ods(
    bytes: &[u8],
    has_headers: bool,
    limits: ReadLimits,
) -> Result<Spreadsheet, ExcelError> {
    let limits = OdsLimits::from_read_limits(limits);
    let xml = read_content_xml(bytes, limits)?;
    let mut parsed = parse_content_xml(&xml, limits, false)?;
    for sheet in &mut parsed.sheets {
        sheet.has_headers = has_headers;
    }
    Ok(Spreadsheet {
        sheets: parsed.sheets,
        properties: None,
    })
}

/// The sheet names of ODS bytes, in workbook order, without keeping
/// the rows. The same caps apply as for a full read.
pub(crate) fn ods_sheet_names(bytes: &[u8], limits: ReadLimits) -> Result<Vec<String>, ExcelError> {
    let limits = OdsLimits::from_read_limits(limits);
    let xml = read_content_xml(bytes, limits)?;
    parse_content_xml(&xml, limits, true).map(|parsed| parsed.names)
}

/// Write a spreadsheet as ODS bytes, one table per sheet.
pub(crate) fn write_ods(spreadsheet: &Spreadsheet) -> Result<Vec<u8>, ExcelError> {
    let xml = build_content_xml(&spreadsheet.sheets)?;
    write_zip(&xml)
}

/// Extract `content.xml` from ODS bytes, capped so a zip bomb cannot
/// expand unboundedly into memory.
fn read_content_xml(bytes: &[u8], limits: OdsLimits) -> Result<String, ExcelError> {
    let cursor = Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(cursor)
        .map_err(|e| ExcelError::InvalidFormat(format!("not a ZIP archive: {e}")))?;
    let content = archive
        .by_name("content.xml")
        .map_err(|_| ExcelError::InvalidFormat("missing content.xml".to_string()))?;
    // Read through a capped reader so a zip bomb cannot expand
    // unboundedly into memory: stop one byte past the cap and reject
    // when the entry is larger.
    let mut xml = String::new();
    content
        .take((limits.max_content_xml_bytes as u64).saturating_add(1))
        .read_to_string(&mut xml)?;
    if xml.len() > limits.max_content_xml_bytes {
        return Err(ExcelError::InvalidFormat(format!(
            "content.xml exceeds the {} byte limit",
            limits.max_content_xml_bytes
        )));
    }
    Ok(xml)
}

/// Wrap a `content.xml` document in the ODS zip envelope: the mimetype
/// entry first and stored (uncompressed), per the ODF spec.
fn write_zip(content_xml: &str) -> Result<Vec<u8>, ExcelError> {
    let mut buffer = Cursor::new(Vec::new());
    {
        let mut zip = zip::ZipWriter::new(&mut buffer);
        // The mimetype entry must be first and stored (uncompressed)
        // per the ODF spec.
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        zip.start_file("mimetype", stored)?;
        zip.write_all(b"application/vnd.oasis.opendocument.spreadsheet")?;
        let deflated = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("content.xml", deflated)?;
        zip.write_all(content_xml.as_bytes())?;
        zip.start_file("META-INF/manifest.xml", deflated)?;
        zip.write_all(MANIFEST_XML.as_bytes())?;
        zip.finish()?;
    }
    Ok(buffer.into_inner())
}

const MANIFEST_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<manifest:manifest xmlns:manifest="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0" manifest:version="1.2">
 <manifest:file-entry manifest:full-path="/" manifest:version="1.2" manifest:media-type="application/vnd.oasis.opendocument.spreadsheet"/>
 <manifest:file-entry manifest:full-path="content.xml" manifest:media-type="text/xml"/>
</manifest:manifest>"#;

fn xml_escape(s: &str) -> String {
    // CR becomes a character reference: a raw CR is normalized to LF
    // by XML parsers and would not survive the round trip.
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\r', "&#13;")
}

/// Encode cell text for a `text:p` element. ODF collapses runs of
/// spaces and drops tabs/newlines written raw, so significant
/// whitespace uses the `text:s`, `text:tab`, and `text:line-break`
/// elements LibreOffice itself writes.
fn text_p_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    let mut first = true;
    while let Some(c) = chars.next() {
        match c {
            ' ' => {
                let mut count = 1usize;
                while chars.peek() == Some(&' ') {
                    chars.next();
                    count += 1;
                }
                // A single space between words stays literal; leading,
                // trailing, and repeated spaces need text:s.
                if count == 1 && !first && chars.peek().is_some() {
                    out.push(' ');
                } else if count == 1 {
                    out.push_str("<text:s/>");
                } else {
                    out.push_str(&format!("<text:s text:c=\"{count}\"/>"));
                }
            }
            '\t' => out.push_str("<text:tab/>"),
            '\n' => out.push_str("<text:line-break/>"),
            _ => out.push_str(&xml_escape(&c.to_string())),
        }
        first = false;
    }
    out
}

/// Characters that are not valid in XML 1.0 text. Control characters
/// other than tab, newline, and carriage return would make the written
/// document unparseable, so they are replaced, not dropped, and the
/// replacement is documented in DOCUMENTATION.md.
fn is_valid_xml_char(c: char) -> bool {
    matches!(c, '\t' | '\n' | '\r')
        || ('\u{20}'..='\u{D7FF}').contains(&c)
        || ('\u{E000}'..='\u{FFFD}').contains(&c)
        || ('\u{10000}'..='\u{10FFFF}').contains(&c)
}

/// Replace characters that cannot appear in XML 1.0 with U+FFFD.
fn sanitize_xml_text(s: &str) -> String {
    if s.chars().all(is_valid_xml_char) {
        return s.to_string();
    }
    s.chars()
        .map(|c| if is_valid_xml_char(c) { c } else { '\u{FFFD}' })
        .collect()
}

/// A sheet name as it may appear in the `table:name` attribute:
/// sanitized, and rejected when empty. An empty name produces an ODS
/// file LibreOffice refuses to open.
fn checked_sheet_name(name: &str) -> Result<String, ExcelError> {
    let clean = sanitize_xml_text(name);
    if clean.is_empty() {
        return Err(ExcelError::InvalidSheetName(name.to_string()));
    }
    Ok(clean)
}

/// A text cell is always a string cell, even when the text looks
/// like a number: `Cell::Text("42")` must read back as text, never
/// as a float. (The former string API inferred floats here; the
/// unified model keeps the type the caller chose.)
fn text_cell_xml(text: &str) -> String {
    let clean = sanitize_xml_text(text);
    format!(
        "<table:table-cell office:value-type=\"string\"><text:p>{}</text:p></table:table-cell>",
        text_p_xml(&clean)
    )
}

fn cell_xml(cell: &Cell) -> String {
    match cell {
        Cell::Empty => "<table:table-cell/>".to_string(),
        Cell::Text(text) => text_cell_xml(text),
        Cell::Number(number) => {
            if number.is_finite() {
                format!(
                    "<table:table-cell office:value-type=\"float\" office:value=\"{number}\"><text:p>{number}</text:p></table:table-cell>"
                )
            } else {
                // A non-finite number has no ODF representation; store
                // its text so the value survives the round trip.
                text_cell_xml(&number.to_string())
            }
        }
        Cell::Bool(value) => format!(
            "<table:table-cell office:value-type=\"boolean\" office:boolean-value=\"{value}\"><text:p>{value}</text:p></table:table-cell>"
        ),
        Cell::DateTime(serial) => match excel_serial_to_date_parts(*serial) {
            Some((year, month, day, hour, minute, second)) => {
                // A whole-day serial writes as a plain date; a serial
                // with a time part writes as a datetime.
                let iso = if (hour, minute, second) == (0, 0, 0) {
                    format!("{year:04}-{month:02}-{day:02}")
                } else {
                    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}")
                };
                format!(
                    "<table:table-cell office:value-type=\"date\" office:date-value=\"{iso}\"><text:p>{iso}</text:p></table:table-cell>"
                )
            }
            // A serial outside the Excel date range has no ISO form;
            // store its text so the value survives the round trip.
            None => text_cell_xml(&serial.to_string()),
        },
        Cell::Formula(formula) => {
            // Written verbatim as table:formula with no cached value;
            // spreadsheet apps recalculate on open. No syntax
            // translation between Excel and ODF formula forms.
            let clean = sanitize_xml_text(formula);
            format!(
                "<table:table-cell table:formula=\"{}\" office:value-type=\"string\"><text:p/></table:table-cell>",
                xml_escape(&clean)
            )
        }
    }
}

/// Validate a workbook before writing: at least one sheet, unique
/// names, and the same row/column/cell ceilings the reader enforces,
/// so the writer never emits a file its own reader would refuse.
fn validate_workbook(sheets: &[Sheet]) -> Result<(), ExcelError> {
    if sheets.is_empty() {
        return Err(ExcelError::InvalidFormat(
            "the spreadsheet has no sheets".to_string(),
        ));
    }
    if sheets.len() > MAX_SHEETS {
        return Err(ExcelError::InvalidFormat(format!(
            "workbook has more than {MAX_SHEETS} sheets"
        )));
    }
    let mut seen = std::collections::HashSet::new();
    let mut total_cells = 0usize;
    for sheet in sheets {
        let clean = checked_sheet_name(&sheet.name)?;
        if clean
            .chars()
            .any(|c| matches!(c, '[' | ']' | ':' | '*' | '?' | '/' | '\\'))
        {
            return Err(ExcelError::InvalidSheetName(sheet.name.clone()));
        }
        if !seen.insert(clean.to_ascii_lowercase()) {
            return Err(ExcelError::InvalidSheetName(sheet.name.clone()));
        }
        let columns = sheet.column_count();
        if sheet.rows.len() > MAX_ROWS || columns > MAX_COLUMNS {
            return Err(ExcelError::InvalidFormat(format!(
                "sheet {:?} is past the {MAX_ROWS} row / {MAX_COLUMNS} column limit",
                sheet.name
            )));
        }
        total_cells = total_cells.saturating_add(sheet.rows.len().saturating_mul(columns));
        if total_cells > MAX_WORKBOOK_CELLS {
            return Err(ExcelError::InvalidFormat(format!(
                "workbook has more than {MAX_WORKBOOK_CELLS} cells"
            )));
        }
    }
    Ok(())
}

fn build_content_xml(sheets: &[Sheet]) -> Result<String, ExcelError> {
    validate_workbook(sheets)?;
    let mut xml = String::from(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2">
<office:body><office:spreadsheet>"#,
    );
    for sheet in sheets {
        xml.push_str("<table:table table:name=\"");
        xml.push_str(&xml_escape(&checked_sheet_name(&sheet.name)?));
        xml.push_str("\">");
        for row in &sheet.rows {
            xml.push_str("<table:table-row>");
            for cell in row {
                xml.push_str(&cell_xml(cell));
            }
            xml.push_str("</table:table-row>");
        }
        xml.push_str("</table:table>");
    }
    xml.push_str("</office:spreadsheet></office:body></office:document-content>");
    Ok(xml)
}

/// Resolve an XML entity reference (the name after `&`, before `;`)
/// to the character it stands for. Unknown entities are kept
/// literally (`&nbsp;` stays `&nbsp;`) instead of being silently
/// dropped, so no text is lost.
fn resolve_entity(name: &str) -> String {
    match name {
        "amp" => "&".to_string(),
        "lt" => "<".to_string(),
        "gt" => ">".to_string(),
        "quot" => "\"".to_string(),
        "apos" => "'".to_string(),
        _ => {
            if let Some(rest) = name.strip_prefix('#') {
                let (digits, radix) =
                    match rest.strip_prefix('x').or_else(|| rest.strip_prefix('X')) {
                        Some(hex) => (hex, 16),
                        None => (rest, 10),
                    };
                if let Some(c) = u32::from_str_radix(digits, radix)
                    .ok()
                    .and_then(char::from_u32)
                {
                    return c.to_string();
                }
            }
            format!("&{name};")
        }
    }
}

/// The result of parsing `content.xml`.
struct Parsed {
    /// Sheet names, in workbook order.
    names: Vec<String>,
    /// The sheets, unless only names were asked for.
    sheets: Vec<Sheet>,
}

/// The attributes of one `table:table-cell` element that the parser
/// needs.
#[derive(Default)]
struct CellAttrs {
    /// The display text of the cell, from `office:value`,
    /// `office:date-value`, `office:boolean-value`, or
    /// `office:time-value`, when the cell carries one.
    value: String,
    /// Whether a value attribute was present.
    has_value: bool,
    /// The ODF formula, from `table:formula`, when present.
    formula: Option<String>,
    /// The value type, from `office:value-type`, when present.
    value_type: Option<String>,
    /// `table:number-columns-repeated`, default 1.
    repeat: usize,
}

fn parse_cell_attrs(e: &quick_xml::events::BytesStart<'_>) -> CellAttrs {
    let mut attrs = CellAttrs {
        repeat: 1,
        ..Default::default()
    };
    for attr in e.attributes().flatten() {
        let key = attr.key.local_name();
        let value = attr
            .normalized_value(quick_xml::XmlVersion::Explicit1_0)
            .map(|v| v.into_owned())
            .unwrap_or_default();
        match key.as_ref() {
            "value" | "date-value" | "boolean-value" | "time-value" => {
                attrs.value = value;
                attrs.has_value = true;
            }
            "formula" => attrs.formula = Some(value),
            "value-type" => attrs.value_type = Some(value),
            "number-columns-repeated" => {
                attrs.repeat = value.parse().unwrap_or(1);
            }
            _ => {}
        }
    }
    attrs
}

/// Parse an ISO date or datetime (`2026-12-08`,
/// `2026-12-08T09:30:00`, fractional seconds allowed) into an Excel
/// serial. `None` for anything else, including time-only and
/// duration values, which read back as text.
fn iso_date_to_serial(value: &str) -> Option<f64> {
    let (date, time) = match value.split_once('T') {
        Some((date, time)) => (date, Some(time)),
        None => (value, None),
    };
    let mut parts = date.split('-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u32 = parts.next()?.parse().ok()?;
    let day: u32 = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let (hour, minute, second) = match time {
        None => (0, 0, 0),
        Some(time) => {
            // Drop a fractional-second part; the serial keeps whole
            // seconds, matching excel_serial_to_date_parts.
            let time = time.split('.').next().unwrap_or(time);
            let mut parts = time.split(':');
            let hour: u32 = parts.next()?.parse().ok()?;
            let minute: u32 = parts.next()?.parse().ok()?;
            let second: u32 = parts.next().map_or(Some(0), |s| s.parse().ok())?;
            if parts.next().is_some() {
                return None;
            }
            (hour, minute, second)
        }
    };
    date_parts_to_excel_serial(year, month, day, hour, minute, second)
}

/// Turn a finished cell's text and attributes into a unified cell.
/// A formula keeps its formula text (the cached value is dropped);
/// an empty cell with no value and no text is `Cell::Empty`.
fn finish_cell(text: String, attrs: &CellAttrs) -> Cell {
    let display = if attrs.has_value {
        attrs.value.clone()
    } else {
        text
    };
    if let Some(formula) = &attrs.formula {
        return Cell::Formula(formula.clone());
    }
    match attrs.value_type.as_deref() {
        Some("float" | "percentage" | "currency") => match attrs.value.parse::<f64>() {
            Ok(number) => Cell::Number(number),
            Err(_) => Cell::Text(display),
        },
        Some("boolean") => match attrs.value.as_str() {
            "true" => Cell::Bool(true),
            "false" => Cell::Bool(false),
            _ => Cell::Text(display),
        },
        Some("date") => match iso_date_to_serial(&display) {
            Some(serial) => Cell::DateTime(serial),
            None => Cell::Text(display),
        },
        // Time-only and duration cells have no variant in the
        // unified model; they keep their ISO text.
        Some("time") => Cell::Text(display),
        _ => {
            if display.is_empty() && !attrs.has_value {
                Cell::Empty
            } else {
                Cell::Text(display)
            }
        }
    }
}

/// Push one finished cell into the current row, expanding
/// `table:number-columns-repeated` up to the column and total-cell
/// limits.
fn push_cells(
    row: &mut Option<Vec<Cell>>,
    cell: Cell,
    repeat: usize,
    limits: OdsLimits,
    total_cells: &mut usize,
    workbook_cells: &mut usize,
    text_bytes: &mut usize,
) -> Result<(), ExcelError> {
    let repeat = repeat.max(1);
    // A cell outside any row (malformed input) is dropped, not
    // counted toward the cell cap.
    let Some(row) = row.as_mut() else {
        return Ok(());
    };
    if total_cells
        .checked_add(repeat)
        .is_none_or(|n| n > limits.max_cells)
    {
        return Err(ExcelError::TooManyCells {
            cells: total_cells.saturating_add(repeat),
            max: limits.max_cells,
        });
    }
    if row
        .len()
        .checked_add(repeat)
        .is_none_or(|n| n > limits.max_columns)
    {
        return Err(ExcelError::TooManyColumns {
            columns: row.len().saturating_add(repeat),
            max: limits.max_columns,
        });
    }
    // Charge every clone's text before making it: the repeat is
    // where a small archive turns into hundreds of MiB of strings.
    let cloned = cell_text_len(&cell).checked_mul(repeat).ok_or_else(|| {
        ExcelError::InvalidFormat("expanded cell text past the text budget".to_string())
    })?;
    charge_text(text_bytes, cloned)?;
    for _ in 0..repeat {
        row.push(cell.clone());
    }
    *total_cells += repeat;
    *workbook_cells = workbook_cells.saturating_add(repeat);
    if *workbook_cells > limits.max_workbook_cells {
        return Err(ExcelError::TooManyCells {
            cells: *workbook_cells,
            max: limits.max_workbook_cells,
        });
    }
    Ok(())
}

/// Move a finished sheet into the parsed result, dropping trailing
/// empty rows (spreadsheets often pad with them).
fn finish_sheet(parsed: &mut Parsed, sheet: &mut Option<Sheet>) {
    if let Some(mut sheet) = sheet.take() {
        while sheet
            .rows
            .last()
            .is_some_and(|r| r.iter().all(Cell::is_empty))
        {
            sheet.rows.pop();
        }
        parsed.sheets.push(sheet);
    }
}

/// Parse `content.xml` into the sheets it holds. With `names_only`,
/// rows and cells are skipped and only the sheet names (and the
/// sheet-count cap) are collected.
fn parse_content_xml(xml: &str, limits: OdsLimits, names_only: bool) -> Result<Parsed, ExcelError> {
    use quick_xml::events::Event;
    use quick_xml::Reader;

    let mut reader = Reader::from_str(xml);
    reader.config_mut().trim_text(false);

    let mut parsed = Parsed {
        names: Vec::new(),
        sheets: Vec::new(),
    };
    let mut sheet: Option<Sheet> = None;
    let mut current_row: Option<Vec<Cell>> = None;
    let mut current_row_repeat: usize = 1;
    // (cell text, the cell's attributes)
    let mut current_cell: Option<(String, CellAttrs)> = None;
    let mut in_table = false;
    let mut table_depth = 0usize;
    let mut workbook_cells: usize = 0;
    let mut workbook_rows: usize = 0;
    // Empty rows are deferred, not materialized: trailing empty
    // repeats are dropped at sheet end, and only a following
    // non-empty row forces the pending empties into the sheet.
    let mut pending_empty_rows: usize = 0;
    let mut pending_empty_segments: Vec<(Vec<Cell>, usize)> = Vec::new();
    let mut text_bytes: usize = 0;
    let mut in_text_p = false;
    let mut text_p_seen = 0usize;
    let mut buf = Vec::new();

    // Push one finished row, expanding `table:number-rows-repeated`,
    // and enforce the row, column, and total-cell limits on every
    // row, not just on empty ones. `total_cells` is a running count
    // for the current sheet so the check stays O(1) per row.
    let mut total_cells: usize = 0;
    macro_rules! push_row {
        ($row:expr, $repeat:expr) => {{
            let repeat = $repeat.max(1);
            let row = $row.take();
            let row_len = row.as_ref().map(|r: &Vec<Cell>| r.len()).unwrap_or(0);
            if row_len > limits.max_columns {
                return Err(ExcelError::TooManyColumns {
                    columns: row_len,
                    max: limits.max_columns,
                });
            }
            if let Some(count) = sheet.as_ref().map(|s| s.rows.len() + pending_empty_rows) {
                workbook_rows = workbook_rows.saturating_add(repeat);
                if workbook_rows > MAX_WORKBOOK_ROWS {
                    return Err(ExcelError::TooManyRows {
                        rows: workbook_rows,
                        max: MAX_WORKBOOK_ROWS,
                    });
                }
                if count
                    .checked_add(repeat)
                    .is_none_or(|n| n > limits.max_rows)
                {
                    return Err(ExcelError::TooManyRows {
                        rows: count.saturating_add(repeat),
                        max: limits.max_rows,
                    });
                }
                // Cells were counted once as they were pushed; a
                // repeated row adds (repeat - 1) extra copies of each.
                let extra = row_len.checked_mul(repeat - 1).ok_or_else(|| {
                    ExcelError::InvalidFormat("repeated row count overflow".to_string())
                })?;
                if total_cells
                    .checked_add(extra)
                    .is_none_or(|n| n > limits.max_cells)
                {
                    return Err(ExcelError::TooManyCells {
                        cells: total_cells.saturating_add(extra),
                        max: limits.max_cells,
                    });
                }
                total_cells += extra;
                workbook_cells = workbook_cells.saturating_add(extra);
                if workbook_cells > limits.max_workbook_cells {
                    return Err(ExcelError::TooManyCells {
                        cells: workbook_cells,
                        max: limits.max_workbook_cells,
                    });
                }
                // The extra row copies clone the row's cell text too.
                if repeat > 1 {
                    let row_text: usize = row
                        .as_ref()
                        .map(|r| r.iter().map(cell_text_len).sum())
                        .unwrap_or(0);
                    let cloned = row_text.checked_mul(repeat - 1).ok_or_else(|| {
                        ExcelError::InvalidFormat(
                            "expanded cell text past the text budget".to_string(),
                        )
                    })?;
                    charge_text(&mut text_bytes, cloned)?;
                }
            }
            let is_empty_row = row.as_ref().is_some_and(|r| r.iter().all(Cell::is_empty));
            if is_empty_row {
                pending_empty_segments.push((row.clone().unwrap_or_default(), repeat));
                pending_empty_rows += repeat;
            } else if let Some(row) = &row {
                if let Some(sheet) = sheet.as_mut() {
                    for (template, count) in pending_empty_segments.drain(..) {
                        for _ in 0..count {
                            sheet.rows.push(template.clone());
                        }
                    }
                    pending_empty_rows = 0;
                    for _ in 0..repeat {
                        sheet.rows.push(row.clone());
                    }
                }
            }
        }};
    }

    // Expand a <text:s> run of spaces into the current cell text.
    macro_rules! push_spaces {
        ($count:expr) => {
            if let Some((cell, attrs)) = current_cell.as_mut() {
                if !attrs.has_value {
                    let count = $count;
                    // text:c is attacker-controlled: cap the expansion
                    // at the expanded-text budget instead of allocating
                    // count spaces. The workbook total is charged when
                    // the finished cell is pushed.
                    if count > MAX_EXPANDED_TEXT_BYTES
                        || cell.len() + count > MAX_EXPANDED_TEXT_BYTES
                    {
                        return Err(ExcelError::InvalidFormat(
                            "cell text expansion past the content limit".to_string(),
                        ));
                    }
                    cell.push_str(&" ".repeat(count));
                }
            }
        };
    }

    fn repeat_attr(e: &quick_xml::events::BytesStart<'_>, name: &str) -> usize {
        for attr in e.attributes().flatten() {
            if attr.key.local_name().as_ref() == name {
                return attr
                    .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(1);
            }
        }
        1
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    "table" => {
                        table_depth += 1;
                        if table_depth == 1 {
                            if parsed.names.len() >= limits.max_sheets {
                                return Err(ExcelError::InvalidFormat(format!(
                                    "workbook has more than {} sheets",
                                    limits.max_sheets
                                )));
                            }
                            in_table = true;
                            let mut name = "Sheet1".to_string();
                            for attr in e.attributes().flatten() {
                                if attr.key.local_name().as_ref() == "name" {
                                    name = attr
                                        .normalized_value(quick_xml::XmlVersion::Explicit1_0)
                                        .map(|v| v.into_owned())
                                        .unwrap_or_else(|_| "Sheet1".to_string());
                                }
                            }
                            parsed.names.push(name.clone());
                            total_cells = 0;
                            pending_empty_rows = 0;
                            pending_empty_segments.clear();
                            if !names_only {
                                sheet = Some(Sheet::new(name));
                            }
                        }
                    }
                    "table-row" if in_table && table_depth == 1 => {
                        current_row_repeat = repeat_attr(&e, "number-rows-repeated");
                        if !names_only {
                            current_row = Some(Vec::new());
                        }
                    }
                    "table-cell" | "covered-table-cell"
                        if in_table && table_depth == 1 && !names_only =>
                    {
                        let attrs = parse_cell_attrs(&e);
                        // A value attribute already holds the cell's
                        // content; text inside <text:p> is only read
                        // when there is no value attribute.
                        let text = if attrs.has_value {
                            attrs.value.clone()
                        } else {
                            String::new()
                        };
                        current_cell = Some((text, attrs));
                        text_p_seen = 0;
                    }
                    "p" if current_cell.is_some() => {
                        // A second paragraph in one cell starts a new
                        // line; the first does not add a leading one.
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                if text_p_seen > 0 {
                                    cell.push('\n');
                                }
                                text_p_seen += 1;
                            }
                        }
                        in_text_p = true;
                    }
                    "s" if current_cell.is_some() => {
                        // <text:s> is a run of spaces; text:c says how
                        // many (default 1). quick-xml delivers the
                        // empty form as Event::Empty instead.
                        let count = repeat_attr(&e, "c");
                        push_spaces!(count);
                    }
                    "line-break" | "tab" if current_cell.is_some() => {
                        if let Some((cell, attrs)) = current_cell.as_mut() {
                            if !attrs.has_value {
                                cell.push(if local.as_ref() == "tab" { '\t' } else { '\n' });
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    // An empty row element is a row with no cells.
                    "table-row" if in_table && table_depth == 1 && !names_only => {
                        let repeat = repeat_attr(&e, "number-rows-repeated");
                        push_row!(Some(Vec::<Cell>::new()), repeat);
                    }
                    // An empty cell element is an empty cell.
                    "table-cell" | "covered-table-cell"
                        if in_table && table_depth == 1 && !names_only =>
                    {
                        let attrs = parse_cell_attrs(&e);
                        let cell = finish_cell(String::new(), &attrs);
                        push_cells(
                            &mut current_row,
                            cell,
                            attrs.repeat,
                            limits,
                            &mut total_cells,
                            &mut workbook_cells,
                            &mut text_bytes,
                        )?;
                    }
                    // Empty <text:s/> and <text:line-break/> carry the
                    // same content as their Start form.
                    "s" | "line-break" | "tab" if current_cell.is_some() => match local.as_ref() {
                        "s" => {
                            let count = repeat_attr(&e, "c");
                            push_spaces!(count);
                        }
                        "tab" => {
                            if let Some((cell, attrs)) = current_cell.as_mut() {
                                if !attrs.has_value {
                                    cell.push('\t');
                                }
                            }
                        }
                        _ => {
                            if let Some((cell, attrs)) = current_cell.as_mut() {
                                if !attrs.has_value {
                                    cell.push('\n');
                                }
                            }
                        }
                    },
                    _ => {}
                }
            }
            Ok(Event::Text(e)) => {
                // Text inside <text:p> is the cell's content, unless
                // the cell already got its value from a value
                // attribute (numeric cells repeat the value as text;
                // don't double it). Text outside a paragraph is only
                // kept when it is not indentation whitespace, so a
                // pretty-printed file does not pad cells with newlines
                // while a cell that holds raw text still reads.
                let text = e.into_inner().into_owned();
                if in_text_p || !text.trim().is_empty() {
                    if let Some((cell, attrs)) = current_cell.as_mut() {
                        if !attrs.has_value {
                            cell.push_str(&text);
                        }
                    }
                }
            }
            Ok(Event::CData(e)) => {
                if let Some((cell, attrs)) = current_cell.as_mut() {
                    if !attrs.has_value {
                        cell.push_str(&e.into_inner());
                    }
                }
            }
            Ok(Event::GeneralRef(e)) => {
                // quick-xml delivers `&amp;` etc. as separate events.
                if let Some((cell, attrs)) = current_cell.as_mut() {
                    if !attrs.has_value {
                        cell.push_str(&resolve_entity(&e.into_inner()));
                    }
                }
            }
            Ok(Event::End(e)) => {
                let local = e.name().local_name();
                match local.as_ref() {
                    "p" => {
                        in_text_p = false;
                    }
                    "table-cell" | "covered-table-cell" => {
                        if let Some((text, attrs)) = current_cell.take() {
                            let repeat = attrs.repeat;
                            let cell = finish_cell(text, &attrs);
                            push_cells(
                                &mut current_row,
                                cell,
                                repeat,
                                limits,
                                &mut total_cells,
                                &mut workbook_cells,
                                &mut text_bytes,
                            )?;
                        }
                    }
                    "table-row" => {
                        let repeat = current_row_repeat;
                        current_row_repeat = 1;
                        if !names_only {
                            push_row!(current_row, repeat);
                        }
                    }
                    "table" => {
                        table_depth = table_depth.saturating_sub(1);
                        if table_depth == 0 {
                            // Finish this sheet and wait for the next one.
                            in_table = false;
                            pending_empty_rows = 0;
                            pending_empty_segments.clear();
                            finish_sheet(&mut parsed, &mut sheet);
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(ExcelError::Xml(e)),
            _ => {}
        }
        buf.clear();
    }

    // A document that ends without closing its table still yields the
    // sheet collected so far.
    finish_sheet(&mut parsed, &mut sheet);
    Ok(parsed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::reader::SpreadsheetReader;

    fn sample_rows() -> Vec<Vec<String>> {
        vec![
            vec!["name".to_string(), "age".to_string()],
            vec!["Ada".to_string(), "36".to_string()],
            vec!["Grace".to_string(), "28".to_string()],
        ]
    }

    fn temp_path(name: &str) -> std::path::PathBuf {
        std::env::temp_dir().join(format!("rupirate-excel-ods-{name}"))
    }

    /// Wrap a `content.xml` body in a minimal ODS zip.
    fn wrap_ods(inner: &str) -> Vec<u8> {
        let xml = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="S">{inner}</table:table></office:spreadsheet></office:body></office:document-content>"#
        );
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("content.xml", options).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        buffer.into_inner()
    }

    fn string_sheet(bytes: &[u8]) -> Sheet {
        Spreadsheet::from_ods_bytes(bytes, false)
            .unwrap()
            .sheets
            .into_iter()
            .next()
            .unwrap()
    }

    #[test]
    fn ods_round_trip() {
        let path = temp_path("test.ods");
        let spreadsheet = Spreadsheet::from_string_rows("People", sample_rows(), true);
        crate::Excel::default()
            .save_ods(&spreadsheet, &path)
            .unwrap();
        let sheet = SpreadsheetReader::create(&path).read().unwrap();
        let sheet = sheet.first_sheet().unwrap();
        assert_eq!(sheet.name, "People");
        assert_eq!(sheet.string_rows(), sample_rows());
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn ods_round_trip_in_memory() {
        let bytes = Spreadsheet::from_string_rows("Data", sample_rows(), true)
            .to_ods_bytes()
            .unwrap();
        // The mimetype entry must be first and stored.
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        assert_eq!(archive.by_index(0).unwrap().name().unwrap(), "mimetype");
        assert_eq!(string_sheet(&bytes).string_rows(), sample_rows());
    }

    #[test]
    fn ods_handles_special_characters_and_numbers() {
        let rows = vec![
            vec!["a & b".to_string(), "<tag>".to_string()],
            vec!["1.5".to_string(), "42".to_string()],
            vec!["".to_string(), "empty-first".to_string()],
        ];
        let bytes = Spreadsheet::from_string_rows("S", rows.clone(), false)
            .to_ods_bytes()
            .unwrap();
        let sheet = string_sheet(&bytes);
        assert_eq!(sheet.string_rows(), rows);
        // String rows stay text: "42" is not inferred as a number.
        assert_eq!(sheet.get(1, 1), Some(&Cell::Text("42".to_string())));
    }

    #[test]
    fn oversized_content_xml_is_rejected_not_decompressed() {
        // SECURITY: a zip bomb, a tiny archive whose content.xml
        // expands past the cap, must be rejected without decompressing
        // the whole thing into memory.
        let cell = "<table:table-cell><text:p>aaaaaaaaaaaaaaaaaaaa</text:p></table:table-cell>";
        let row = format!("<table:table-row>{cell}</table:table-row>");
        let mut xml = String::from(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.2"><office:body><office:spreadsheet><table:table table:name="S">"#,
        );
        while xml.len() < 33 * 1024 * 1024 {
            xml.push_str(&row);
        }
        xml.push_str("</table:table></office:spreadsheet></office:body></office:document-content>");
        assert!(xml.len() > 32 * 1024 * 1024, "fixture must exceed the cap");
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            zip.start_file("content.xml", options).unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        let bomb = buffer.into_inner();
        assert!(bomb.len() < 1024 * 1024, "fixture must compress small");
        let err = Spreadsheet::from_ods_bytes(&bomb, false).unwrap_err();
        assert!(
            matches!(err, ExcelError::InvalidFormat(_)),
            "oversized content.xml must be InvalidFormat, got {err:?}"
        );
    }

    #[test]
    fn repeated_columns_expand() {
        let inner = r#"<table:table-row><table:table-cell office:value-type="string"><text:p>x</text:p></table:table-cell><table:table-cell table:number-columns-repeated="3" office:value-type="string"><text:p></text:p></table:table-cell><table:table-cell office:value-type="string"><text:p>y</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(
            sheet.string_rows(),
            vec![vec![
                "x".to_string(),
                "".to_string(),
                "".to_string(),
                "".to_string(),
                "y".to_string()
            ]]
        );
    }

    #[test]
    fn invalid_bytes_are_an_error() {
        assert!(matches!(
            Spreadsheet::from_ods_bytes(b"not a zip file", false).unwrap_err(),
            ExcelError::InvalidFormat(_)
        ));
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(matches!(
            SpreadsheetReader::create("/tmp/definitely-not-an-ods-xyz.ods")
                .read()
                .unwrap_err(),
            ExcelError::Unreadable { .. }
        ));
    }

    #[test]
    fn row_limit_applies_to_non_empty_rows() {
        let mut inner = String::new();
        for i in 0..5 {
            inner.push_str(&format!(
                "<table:table-row><table:table-cell><text:p>{i}</text:p></table:table-cell></table:table-row>"
            ));
        }
        let err = Spreadsheet::from_ods_bytes_with_limits(
            &wrap_ods(&inner),
            false,
            ReadLimits::new().max_rows(4),
        )
        .unwrap_err();
        assert!(matches!(err, ExcelError::TooManyRows { .. }), "got {err:?}");
    }

    #[test]
    fn column_repeat_is_capped() {
        // A single cell with number-columns-repeated="50000000" must
        // not expand to 50M cells in memory.
        let inner = r#"<table:table-row><table:table-cell table:number-columns-repeated="50000000"><text:p>x</text:p></table:table-cell></table:table-row>"#;
        let err = Spreadsheet::from_ods_bytes(&wrap_ods(inner), false).unwrap_err();
        assert!(
            matches!(
                err,
                ExcelError::TooManyColumns { .. } | ExcelError::TooManyCells { .. }
            ),
            "got {err:?}"
        );
    }

    #[test]
    fn total_cells_are_capped() {
        // Repeats that stay under the per-row column cap can still
        // blow up the workbook: 200 rows of 200 repeated cells is
        // 40,000 cells, over a 1,000-cell workbook cap.
        let mut inner = String::new();
        for _ in 0..200 {
            inner.push_str(
                r#"<table:table-row><table:table-cell table:number-columns-repeated="200"><text:p>x</text:p></table:table-cell></table:table-row>"#,
            );
        }
        let err = Spreadsheet::from_ods_bytes_with_limits(
            &wrap_ods(&inner),
            false,
            ReadLimits::new().max_cells(1_000),
        )
        .unwrap_err();
        assert!(
            matches!(err, ExcelError::TooManyCells { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn repeated_rows_expand() {
        let inner = r#"<table:table-row table:number-rows-repeated="3"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(
            sheet.string_rows(),
            vec![
                vec!["a".to_string()],
                vec!["a".to_string()],
                vec!["a".to_string()],
            ]
        );
    }

    #[test]
    fn repeated_rows_are_capped() {
        let inner = r#"<table:table-row table:number-rows-repeated="100"><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row>"#;
        let err = Spreadsheet::from_ods_bytes_with_limits(
            &wrap_ods(inner),
            false,
            ReadLimits::new().max_rows(4),
        )
        .unwrap_err();
        assert!(matches!(err, ExcelError::TooManyRows { .. }), "got {err:?}");
    }

    #[test]
    fn security_empty_row_repeats_charge_workbook_budget() {
        // Two sheets each repeating 600k empty rows: under the
        // per-sheet cap, over the workbook row budget.
        let table = |name: &str| {
            format!(
                r#"<table:table table:name="{name}"><table:table-row table:number-rows-repeated="600000"><table:table-cell/></table:table-row></table:table>"#
            )
        };
        let xml = format!(
            r#"<?xml version="1.0"?><office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:spreadsheet>{}{}</office:spreadsheet></office:body></office:document-content>"#,
            table("A"),
            table("B")
        );
        let mut buffer = Cursor::new(Vec::new());
        {
            let mut zip = zip::ZipWriter::new(&mut buffer);
            zip.start_file("content.xml", zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(xml.as_bytes()).unwrap();
            zip.finish().unwrap();
        }
        let err = Spreadsheet::from_ods_bytes(&buffer.into_inner(), false).unwrap_err();
        assert!(matches!(err, ExcelError::TooManyRows { .. }), "got {err:?}");
    }

    #[test]
    fn security_trailing_empty_repeats_not_materialized_middle_kept() {
        let inner = r#"<table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row><table:table-row table:number-rows-repeated="1000000"><table:table-cell/></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(sheet.string_rows(), vec![vec!["a".to_string()]]);
        let inner = r#"<table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row><table:table-row table:number-rows-repeated="2"><table:table-cell/></table:table-row><table:table-row><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(sheet.rows.len(), 4);
        assert_eq!(sheet.string_rows()[3], vec!["b".to_string()]);
    }

    #[test]
    fn spaces_line_breaks_and_paragraphs_survive() {
        let inner = r#"<table:table-row><table:table-cell><text:p>a<text:s text:c="3"/>b<text:line-break/>c</text:p><text:p>second</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(sheet.string_rows()[0][0], "a   b\nc\nsecond");
    }

    #[test]
    fn unknown_entities_are_kept_literally() {
        let inner = r#"<table:table-row><table:table-cell><text:p>a&nbsp;b&copy;c</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(sheet.string_rows()[0][0], "a&nbsp;b&copy;c");
    }

    #[test]
    fn numeric_literals_keep_their_spelling() {
        // String rows are text cells, so "1e2" reads back as "1e2",
        // not normalized to "100", and "007" keeps its zeros.
        let rows = vec![vec!["1e2".to_string(), "007".to_string(), ".5".to_string()]];
        let bytes = Spreadsheet::from_string_rows("S", rows.clone(), false)
            .to_ods_bytes()
            .unwrap();
        assert_eq!(string_sheet(&bytes).string_rows(), rows);
    }

    #[test]
    fn non_finite_numbers_are_written_as_strings() {
        // NaN, inf, and 1e999 are not valid ODF doubles; as text
        // cells they stay strings and round-trip unchanged.
        let rows = vec![vec![
            "NaN".to_string(),
            "inf".to_string(),
            "-inf".to_string(),
            "1e999".to_string(),
        ]];
        let bytes = Spreadsheet::from_string_rows("S", rows.clone(), false)
            .to_ods_bytes()
            .unwrap();
        let mut archive = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("content.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        assert!(!xml.contains("office:value=\"NaN\""), "{xml}");
        assert!(!xml.contains("office:value=\"inf\""), "{xml}");
        assert!(!xml.contains("office:value=\"1e999\""), "{xml}");
        assert!(!xml.contains("office:value=\"-inf\""), "{xml}");
        assert_eq!(string_sheet(&bytes).string_rows(), rows);
    }

    #[test]
    fn control_characters_are_sanitized_on_write() {
        // A NUL byte in a cell must not produce unparseable XML; it
        // is replaced with U+FFFD.
        let rows = vec![vec!["a\x00b\x07c".to_string()]];
        let bytes = Spreadsheet::from_string_rows("S", rows, false)
            .to_ods_bytes()
            .unwrap();
        assert_eq!(
            string_sheet(&bytes).string_rows()[0][0],
            "a\u{FFFD}b\u{FFFD}c"
        );
    }

    #[test]
    fn xml_escape_and_sanitize() {
        assert_eq!(
            xml_escape("a & b <tag> \"q\"\r"),
            "a &amp; b &lt;tag&gt; &quot;q&quot;&#13;"
        );
        assert_eq!(sanitize_xml_text("a\x00b\x01c"), "a\u{FFFD}b\u{FFFD}c");
        assert_eq!(sanitize_xml_text("a\tb\nc"), "a\tb\nc");
    }

    #[test]
    fn empty_sheet_name_is_rejected_on_write() {
        let err = Spreadsheet::from_string_rows("", vec![vec!["a".to_string()]], false)
            .to_ods_bytes()
            .unwrap_err();
        assert!(
            matches!(err, ExcelError::InvalidSheetName(_)),
            "got {err:?}"
        );
    }

    #[test]
    fn too_many_rows_are_rejected_on_write() {
        let rows = vec![Vec::<String>::new(); MAX_ROWS + 1];
        let err = Spreadsheet::from_string_rows("S", rows, false)
            .to_ods_bytes()
            .unwrap_err();
        assert!(matches!(err, ExcelError::InvalidFormat(_)), "got {err:?}");
    }

    #[test]
    fn file_size_limit_is_enforced() {
        let bytes = Spreadsheet::from_string_rows("S", sample_rows(), true)
            .to_ods_bytes()
            .unwrap();
        let err = Spreadsheet::from_ods_bytes_with_limits(
            &bytes,
            false,
            ReadLimits::new().max_file_bytes(10),
        )
        .unwrap_err();
        assert!(
            matches!(err, ExcelError::FileTooLarge { .. }),
            "got {err:?}"
        );
    }

    #[test]
    fn workbook_round_trip_and_sheet_selection() {
        let spreadsheet = Spreadsheet::new()
            .add_sheet(Sheet::from_string_rows(
                "One",
                vec![vec!["1".to_string()]],
                false,
            ))
            .add_sheet(Sheet::from_string_rows(
                "Two",
                vec![vec!["2".to_string()]],
                false,
            ));
        let bytes = spreadsheet.to_ods_bytes().unwrap();
        let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
        assert_eq!(back.sheet_names(), vec!["One", "Two"]);
        assert_eq!(
            back.sheet("Two").unwrap().string_rows(),
            vec![vec!["2".to_string()]]
        );
        assert_eq!(
            crate::reader::SpreadsheetReader::from_bytes(bytes.clone(), crate::Format::Ods)
                .sheet_names()
                .unwrap(),
            vec!["One", "Two"]
        );

        let path = temp_path("workbook.ods");
        crate::Excel::default()
            .save_ods(&spreadsheet, &path)
            .unwrap();
        let two = SpreadsheetReader::create(&path)
            .from_sheet_name("Two")
            .no_header_row()
            .read()
            .unwrap();
        assert_eq!(
            two.first_sheet().unwrap().string_rows(),
            vec![vec!["2".to_string()]]
        );
        let by_index = SpreadsheetReader::create(&path)
            .from_sheet(1)
            .no_header_row()
            .read()
            .unwrap();
        assert_eq!(by_index.first_sheet().unwrap().name, "Two");
        assert!(matches!(
            SpreadsheetReader::create(&path)
                .from_sheet_name("Nope")
                .read()
                .unwrap_err(),
            ExcelError::NoSuchSheet(_)
        ));
        assert!(matches!(
            SpreadsheetReader::create(&path)
                .from_sheet(9)
                .read()
                .unwrap_err(),
            ExcelError::NoSuchSheet(_)
        ));
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn typed_cells_round_trip() {
        let serial = date_parts_to_excel_serial(2026, 12, 8, 0, 0, 0).unwrap();
        let rows = vec![vec![
            Cell::Text("name".to_string()),
            Cell::Number(36.5),
            Cell::Bool(true),
            Cell::DateTime(serial),
            Cell::Formula("of:=SUM([.A1:.A2])".to_string()),
            Cell::Text("=2+2".to_string()),
            Cell::Empty,
        ]];
        let spreadsheet = Spreadsheet::new().add_sheet(Sheet::with_rows("T", rows.clone(), false));
        let bytes = spreadsheet.to_ods_bytes().unwrap();
        let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
        assert_eq!(back.first_sheet().unwrap().rows, rows);
        // The string view shows typed values stringified; the formula
        // cell shows its formula text (the cached value is dropped),
        // and the formula-looking text cell stays a literal string.
        assert_eq!(
            back.first_sheet().unwrap().string_rows()[0],
            vec![
                "name",
                "36.5",
                "true",
                &serial.to_string(),
                "of:=SUM([.A1:.A2])",
                "=2+2",
                ""
            ]
        );
    }

    #[test]
    fn typed_reader_keeps_types_from_foreign_files() {
        let inner = r#"<table:table-row><table:table-cell office:value-type="boolean" office:boolean-value="false"><text:p>FALSE()</text:p></table:table-cell><table:table-cell office:value-type="date" office:date-value="2026-01-15"><text:p>2026-01-15</text:p></table:table-cell><table:table-cell table:formula="of:=1+2" office:value-type="float" office:value="3"><text:p>3</text:p></table:table-cell><table:table-cell office:value-type="percentage" office:value="0.5"><text:p>50%</text:p></table:table-cell><table:table-cell office:value-type="time" office:time-value="PT09H30M00S"><text:p>09:30</text:p></table:table-cell></table:table-row>"#;
        let sheet = string_sheet(&wrap_ods(inner));
        assert_eq!(
            sheet.rows[0],
            vec![
                Cell::Bool(false),
                Cell::DateTime(date_parts_to_excel_serial(2026, 1, 15, 0, 0, 0).unwrap()),
                Cell::Formula("of:=1+2".to_string()),
                Cell::Number(0.5),
                // Time-only cells keep their ISO text.
                Cell::Text("PT09H30M00S".to_string()),
            ]
        );
    }

    #[test]
    fn formula_text_round_trips_without_a_cached_value() {
        let rows = vec![vec![Cell::Formula("of:=1+2".to_string())]];
        let spreadsheet = Spreadsheet::new().add_sheet(Sheet::with_rows("S", rows.clone(), false));
        let bytes = spreadsheet.to_ods_bytes().unwrap();
        let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
        assert_eq!(back.first_sheet().unwrap().rows, rows);
    }

    #[test]
    fn non_finite_typed_number_is_stored_as_text() {
        let spreadsheet = Spreadsheet::new().add_sheet(Sheet::with_rows(
            "S",
            vec![vec![Cell::Number(f64::INFINITY)]],
            false,
        ));
        let bytes = spreadsheet.to_ods_bytes().unwrap();
        let back = Spreadsheet::from_ods_bytes(&bytes, false).unwrap();
        assert_eq!(
            back.first_sheet().unwrap().rows[0][0],
            Cell::Text("inf".to_string())
        );
    }
}
