use serde_json::{Map, Value};

use crate::error::MarkdownError;

/// The YAML front matter of a document: the `---` block at the top
/// of a Markdown file, parsed into values.
///
/// ```text
/// ---
/// title: Hello world
/// draft: false
/// tags: [rust, laravel]
/// ---
/// ```
///
/// The parser covers the subset front matter actually uses: string,
/// number, boolean, and null scalars, inline and block lists, one
/// level of nested mapping, and `|` / `>` block scalars. Anchors,
/// tags, and deeper nesting are rejected with a clear error rather
/// than guessed at. Values are [`serde_json::Value`], so they drop
/// straight into view data.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct FrontMatter {
    values: Map<String, Value>,
    raw: String,
}

impl FrontMatter {
    /// An empty front matter, for a document that has none.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The value for `key`, if present.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.values.get(key)
    }

    /// The string value for `key`, if present and a string.
    #[must_use]
    pub fn get_str(&self, key: &str) -> Option<&str> {
        self.values.get(key).and_then(Value::as_str)
    }

    /// The boolean value for `key`, if present and a boolean.
    #[must_use]
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.values.get(key).and_then(Value::as_bool)
    }

    /// The document title, the `title` key, when it is a string.
    #[must_use]
    pub fn title(&self) -> Option<&str> {
        self.get_str("title")
    }

    /// Whether the document had no front matter values.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// Every key, in file order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.values.keys().map(String::as_str)
    }

    /// All values as a JSON object, ready for view data.
    #[must_use]
    pub const fn values(&self) -> &Map<String, Value> {
        &self.values
    }

    /// The raw block text between the `---` fences, as written.
    #[must_use]
    pub fn raw(&self) -> &str {
        &self.raw
    }
}

/// Split a leading front matter block off `input`.
///
/// Returns `None` when the document does not start with a closed
/// `---` block, so a document that merely starts with a thematic
/// break renders normally. A closed block that does not parse is an
/// error: the author meant it as front matter.
pub(crate) fn split(input: &str) -> Option<Result<(FrontMatter, &str), MarkdownError>> {
    let after_open = input
        .strip_prefix("---\n")
        .or_else(|| input.strip_prefix("---\r\n"))?;
    let mut offset = 0;
    for line in after_open.split_inclusive('\n') {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed == "---" || trimmed == "..." {
            let raw = &after_open[..offset];
            let rest = &after_open[offset + line.len()..];
            return Some(parse(raw).map(|values| {
                (
                    FrontMatter {
                        values,
                        raw: raw.to_owned(),
                    },
                    rest,
                )
            }));
        }
        offset += line.len();
    }
    None
}

fn parse(raw: &str) -> Result<Map<String, Value>, MarkdownError> {
    let lines: Vec<&str> = raw.lines().collect();
    let mut values = Map::new();
    let mut index = 0;
    while index < lines.len() {
        let line = lines[index];
        index += 1;
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            continue;
        }
        if line.starts_with([' ', '\t']) {
            return Err(error(index, "unexpected indentation"));
        }
        let (key, rest) = split_key(line).ok_or_else(|| error(index, "expected `key: value`"))?;
        if values.contains_key(&key) {
            return Err(error(index, &format!("duplicate key `{key}`")));
        }
        let rest = rest.trim();
        let value = if rest.is_empty() {
            // A block list, a nested mapping, or null.
            let (value, consumed) = parse_block(&lines[index..], index)?;
            index += consumed;
            value
        } else if rest == "|" || rest == ">" || rest == "|-" || rest == ">-" {
            let (text, consumed) = parse_block_scalar(&lines[index..], rest.starts_with('>'));
            index += consumed;
            Value::String(text)
        } else {
            parse_scalar(rest).map_err(|message| error(index, &message))?
        };
        values.insert(key, value);
    }
    Ok(values)
}

fn error(line: usize, message: &str) -> MarkdownError {
    MarkdownError::FrontMatter(format!("line {line}: {message}"))
}

fn split_key(line: &str) -> Option<(String, &str)> {
    let (key, rest) = line.split_once(':')?;
    let key = key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
    {
        return None;
    }
    // `key:value` without a space is a plain scalar in YAML, not a
    // mapping; require the space or end of line.
    if !rest.is_empty() && !rest.starts_with([' ', '\t']) {
        return None;
    }
    Some((key.to_owned(), rest))
}

/// Parse the indented block after a bare `key:`: a list of
/// `- item`, a one-level mapping, or nothing (null).
fn parse_block(lines: &[&str], start_line: usize) -> Result<(Value, usize), MarkdownError> {
    let mut items = Vec::new();
    let mut map = Map::new();
    let mut consumed = 0;
    for line in lines {
        if line.trim().is_empty() || line.trim_start().starts_with('#') {
            consumed += 1;
            continue;
        }
        if !line.starts_with([' ', '\t']) {
            break;
        }
        if line.starts_with('\t') {
            return Err(error(
                start_line + consumed + 1,
                "tabs cannot indent front matter",
            ));
        }
        let trimmed = line.trim_start();
        if let Some(item) = trimmed.strip_prefix("- ") {
            if !map.is_empty() {
                return Err(error(
                    start_line + consumed + 1,
                    "cannot mix a list and a mapping",
                ));
            }
            items.push(
                parse_scalar(item.trim())
                    .map_err(|message| error(start_line + consumed + 1, &message))?,
            );
        } else if trimmed == "-" {
            items.push(Value::Null);
        } else if let Some((key, rest)) = split_key(trimmed) {
            if !items.is_empty() {
                return Err(error(
                    start_line + consumed + 1,
                    "cannot mix a list and a mapping",
                ));
            }
            if map.contains_key(&key) {
                return Err(error(
                    start_line + consumed + 1,
                    &format!("duplicate key `{key}`"),
                ));
            }
            let rest = rest.trim();
            let value = if rest.is_empty() {
                Value::Null
            } else {
                parse_scalar(rest).map_err(|message| error(start_line + consumed + 1, &message))?
            };
            map.insert(key, value);
        } else {
            return Err(error(
                start_line + consumed + 1,
                "expected a `- item` list entry or a nested `key: value`",
            ));
        }
        consumed += 1;
    }
    let value = if !items.is_empty() {
        Value::Array(items)
    } else if !map.is_empty() {
        Value::Object(map)
    } else {
        Value::Null
    };
    Ok((value, consumed))
}

fn parse_block_scalar(lines: &[&str], folded: bool) -> (String, usize) {
    let mut collected: Vec<&str> = Vec::new();
    let mut consumed = 0;
    let mut indent: Option<usize> = None;
    for line in lines {
        if line.trim().is_empty() {
            collected.push("");
            consumed += 1;
            continue;
        }
        let line_indent = line.len() - line.trim_start().len();
        if line_indent == 0 {
            break;
        }
        let base = *indent.get_or_insert(line_indent);
        collected.push(&line[base.min(line.len())..]);
        consumed += 1;
    }
    while collected.last() == Some(&"") {
        collected.pop();
    }
    let text = if folded {
        collected.join(" ")
    } else {
        collected.join("\n")
    };
    (format!("{text}\n"), consumed)
}

fn parse_scalar(text: &str) -> Result<Value, String> {
    parse_scalar_depth(text, 0)
}

fn parse_scalar_depth(text: &str, depth: usize) -> Result<Value, String> {
    // Nested inline collections recurse; without a depth cap a
    // `[[[[...]]]]` front-matter value overflows the stack and
    // aborts the process (confirmed at 50k depth).
    if depth > 32 {
        return Err("front matter value is nested too deeply".into());
    }
    let text = text.trim();
    if text.starts_with(['&', '*', '!', '|', '>', '%', '@', '`']) {
        return Err("anchors, tags, and block scalars in this position are not supported".into());
    }
    if let Some(inner) = text.strip_prefix('[').and_then(|t| t.strip_suffix(']')) {
        if inner.trim().is_empty() {
            return Ok(Value::Array(Vec::new()));
        }
        let mut items = Vec::new();
        for part in split_inline_list(inner) {
            items.push(parse_scalar_depth(part.trim(), depth + 1)?);
        }
        return Ok(Value::Array(items));
    }
    if let Some(inner) = text.strip_prefix('{').and_then(|t| t.strip_suffix('}')) {
        let mut map = Map::new();
        if !inner.trim().is_empty() {
            for part in split_inline_list(inner) {
                let (key, rest) =
                    split_key(part.trim()).ok_or("expected `key: value` in inline mapping")?;
                if map.contains_key(&key) {
                    return Err(format!("duplicate key `{key}`"));
                }
                map.insert(key, parse_scalar_depth(rest.trim(), depth + 1)?);
            }
        }
        return Ok(Value::Object(map));
    }
    if let Some(inner) = text.strip_prefix('"').and_then(|t| t.strip_suffix('"')) {
        return Ok(Value::String(unescape_double_quoted(inner)));
    }
    if let Some(inner) = text.strip_prefix('\'').and_then(|t| t.strip_suffix('\'')) {
        return Ok(Value::String(inner.replace("''", "'")));
    }
    // A plain scalar: a ` #` starts a comment.
    let plain = match text.find(" #") {
        Some(index) => text[..index].trim_end(),
        None => text,
    };
    Ok(match plain {
        "true" | "True" => Value::Bool(true),
        "false" | "False" => Value::Bool(false),
        "null" | "Null" | "~" | "" => Value::Null,
        _ => {
            if let Ok(integer) = plain.parse::<i64>() {
                Value::Number(integer.into())
            } else if let Ok(float) = plain.parse::<f64>() {
                // Dates and versions such as 2026-12-15 or 1.2.3 do
                // not parse as floats and stay strings. A float
                // must look like one, so `inf` and `nan` stay
                // strings too.
                if plain
                    .chars()
                    .next()
                    .is_some_and(|c| c.is_ascii_digit() || c == '-')
                    && float.is_finite()
                {
                    serde_json::Number::from_f64(float)
                        .map_or_else(|| Value::String(plain.to_owned()), Value::Number)
                } else {
                    Value::String(plain.to_owned())
                }
            } else {
                Value::String(plain.to_owned())
            }
        }
    })
}

/// Split `[a, "b, c", d]` items on commas outside quotes.
fn split_inline_list(inner: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut start = 0;
    let mut quote: Option<char> = None;
    for (index, c) in inner.char_indices() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == ',' => {
                parts.push(&inner[start..index]);
                start = index + 1;
            }
            None => {}
        }
    }
    parts.push(&inner[start..]);
    parts
}

fn unescape_double_quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('r') => out.push('\r'),
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scalars_lists_and_nested_maps_parse() {
        let input = "---\ntitle: Hello world\ndraft: false\ncount: 42\nratio: 1.5\ndate: 2026-12-15\ntags: [rust, \"laravel, rust\"]\nauthors:\n  - Ada\n  - Grace\nseo:\n  description: A post\n  index: true\nempty:\n---\n# Body\n";
        let (front, rest) = split(input).unwrap().unwrap();
        assert_eq!(front.title(), Some("Hello world"));
        assert_eq!(front.get_bool("draft"), Some(false));
        assert_eq!(front.get("count"), Some(&Value::from(42)));
        assert_eq!(front.get_str("date"), Some("2026-12-15"));
        assert_eq!(front.get("tags").unwrap()[1], "laravel, rust");
        assert_eq!(front.get("authors").unwrap()[0], "Ada");
        assert_eq!(front.get("seo").unwrap()["index"], true);
        assert_eq!(front.get("empty"), Some(&Value::Null));
        assert_eq!(rest, "# Body\n");
    }

    #[test]
    fn unclosed_block_is_not_front_matter() {
        assert!(split("---\ntitle: Nope\n\n# Body\n").is_none());
        assert!(split("# Body\n").is_none());
    }

    #[test]
    fn duplicate_keys_and_anchors_are_errors() {
        assert!(split("---\ntitle: A\ntitle: B\n---\nx").unwrap().is_err());
        assert!(split("---\ntitle: &anchor A\n---\nx").unwrap().is_err());
        // Inline maps reject duplicates like block maps.
        assert!(split("---\nseo: {a: 1, a: 2}\n---\nx").unwrap().is_err());
    }

    #[test]
    fn block_scalars_parse() {
        let input =
            "---\ndescription: |\n  Line one\n  Line two\nsummary: >\n  folded\n  text\n---\nx";
        let (front, _) = split(input).unwrap().unwrap();
        assert_eq!(front.get_str("description"), Some("Line one\nLine two\n"));
        assert_eq!(front.get_str("summary"), Some("folded text\n"));
    }
}
