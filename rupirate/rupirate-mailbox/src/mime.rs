//! A bounded MIME parser for raw messages (Amazon SES delivers
//! the raw email; the other providers pre-parse).
//!
//! This is deliberately small: headers with folding, multipart
//! bodies with a depth and part cap, base64 and quoted-printable
//! transfer encodings, and RFC 2047 encoded-word subjects. It
//! extracts text, HTML, and attachments; it does not try to be a
//! full mail library, and anything it cannot shape becomes an
//! attachment or is dropped, never executed or rendered.

use base64::Engine;

use crate::email::{sanitize_headers, Attachment, MailAddress};
use crate::error::MailboxError;
use crate::request::Limits;

const MAX_DEPTH: usize = 3;
const MAX_PARTS: usize = 50;

pub(crate) struct ParsedMime {
    pub from: Option<MailAddress>,
    pub to: Vec<MailAddress>,
    pub cc: Vec<MailAddress>,
    pub reply_to: Option<MailAddress>,
    pub subject: String,
    pub text_body: Option<String>,
    pub html_body: Option<String>,
    pub headers: Vec<(String, String)>,
    pub attachments: Vec<Attachment>,
}

struct Part {
    headers: Vec<(String, String)>,
    body: Vec<u8>,
}

impl Part {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(header, _)| header.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    fn content_type(&self) -> (String, Vec<(String, String)>) {
        let raw = self.header("content-type").unwrap_or("text/plain");
        let mut pieces = raw.split(';');
        let kind = pieces
            .next()
            .unwrap_or("text/plain")
            .trim()
            .to_ascii_lowercase();
        let params = pieces
            .filter_map(|piece| {
                let (name, value) = piece.split_once('=')?;
                Some((
                    name.trim().to_ascii_lowercase(),
                    value.trim().trim_matches('"').to_string(),
                ))
            })
            .collect();
        (kind, params)
    }

    fn param<'a>(&self, params: &'a [(String, String)], name: &str) -> Option<&'a str> {
        params
            .iter()
            .find(|(param, _)| param == name)
            .map(|(_, value)| value.as_str())
    }

    fn decoded_body(&self) -> Vec<u8> {
        let encoding = self
            .header("content-transfer-encoding")
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        match encoding.as_str() {
            "base64" => {
                let compact: Vec<u8> = self
                    .body
                    .iter()
                    .copied()
                    .filter(|byte| !byte.is_ascii_whitespace())
                    .collect();
                base64::engine::general_purpose::STANDARD
                    .decode(&compact)
                    .unwrap_or_default()
            }
            "quoted-printable" => decode_quoted_printable(&self.body),
            _ => self.body.clone(),
        }
    }
}

fn decode_quoted_printable(body: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(body.len());
    let mut index = 0;
    while index < body.len() {
        match body[index] {
            b'=' if index + 2 < body.len() => {
                let hex = std::str::from_utf8(&body[index + 1..index + 3]).ok();
                match hex.and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                    Some(byte) => {
                        out.push(byte);
                        index += 3;
                    }
                    None => {
                        // A soft line break (`=\n` or `=\r\n`) or
                        // a stray equals sign.
                        if body[index + 1] == b'\n' {
                            index += 2;
                        } else if body[index + 1] == b'\r' {
                            index += 3.min(body.len() - index);
                        } else {
                            out.push(body[index]);
                            index += 1;
                        }
                    }
                }
            }
            b'_' => {
                // Underscore means space only in encoded-words;
                // in a body it is literal. Keep it literal.
                out.push(b'_');
                index += 1;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    out
}

/// Split a raw message or part into headers and body. Header
/// continuation lines are unfolded.
fn split_part(raw: &[u8]) -> Part {
    let text = String::from_utf8_lossy(raw);
    let (head, body) = match text.find("\r\n\r\n") {
        Some(index) => (&text[..index], &text[index + 4..]),
        None => match text.find("\n\n") {
            Some(index) => (&text[..index], &text[index + 2..]),
            None => (text.as_ref(), ""),
        },
    };
    let mut headers: Vec<(String, String)> = Vec::new();
    for line in head.lines().take(500) {
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = headers.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
            continue;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.push((name.trim().to_ascii_lowercase(), value.trim().to_string()));
        }
    }
    Part {
        headers,
        body: body.as_bytes().to_vec(),
    }
}

/// Decode RFC 2047 encoded-words in a subject or display name:
/// `=?UTF-8?B?...?=` and `=?UTF-8?Q?...?=`. Unknown charsets
/// are decoded as UTF-8 lossy; the result is display text, and
/// control characters are stripped by the caller.
pub(crate) fn decode_encoded_words(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(start) = rest.find("=?") {
        out.push_str(&rest[..start]);
        let tail = &rest[start + 2..];
        let Some(end) = tail.find("?=") else {
            out.push_str(&rest[start..]);
            return out;
        };
        let word = &tail[..end];
        let pieces: Vec<&str> = word.splitn(3, '?').collect();
        let decoded = if pieces.len() == 3 {
            match pieces[1].to_ascii_uppercase().as_str() {
                "B" => base64::engine::general_purpose::STANDARD
                    .decode(pieces[2].trim())
                    .ok()
                    .map(|bytes| String::from_utf8_lossy(&bytes).into_owned()),
                "Q" => {
                    let bytes = decode_quoted_printable(pieces[2].replace('_', " ").as_bytes());
                    Some(String::from_utf8_lossy(&bytes).into_owned())
                }
                _ => None,
            }
        } else {
            None
        };
        match decoded {
            Some(text) => out.push_str(&text),
            None => {
                out.push_str("=?");
                out.push_str(word);
                out.push_str("?=");
            }
        }
        rest = &tail[end + 2..];
        // Whitespace between adjacent encoded-words is not
        // significant.
        if rest.starts_with([' ', '\t']) && rest.trim_start().starts_with("=?") {
            rest = rest.trim_start();
        }
    }
    out.push_str(rest);
    out
}

fn collect_part(
    part: &Part,
    depth: usize,
    parts_seen: &mut usize,
    limits: &Limits,
    parsed: &mut ParsedMime,
) -> Result<(), MailboxError> {
    *parts_seen += 1;
    if *parts_seen > MAX_PARTS {
        return Err(MailboxError::TooLarge("mime part count"));
    }
    let (kind, params) = part.content_type();
    let disposition = part
        .header("content-disposition")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let filename = part.param(&params, "name").map(str::to_string).or_else(|| {
        disposition
            .split(';')
            .filter_map(|piece| piece.trim().strip_prefix("filename="))
            .next()
            .map(|name| name.trim().trim_matches('"').to_string())
    });
    if kind.starts_with("multipart/") && depth < MAX_DEPTH {
        let Some(boundary) = part.param(&params, "boundary") else {
            return Ok(());
        };
        if boundary.is_empty() || boundary.len() > 200 {
            return Err(MailboxError::MalformedPayload("mime boundary"));
        }
        let marker = format!("--{boundary}");
        let body = String::from_utf8_lossy(&part.body).into_owned();
        for chunk in body.split(&marker).skip(1) {
            let chunk = chunk.trim_start_matches(['\r', '\n']);
            if chunk.starts_with("--") {
                break;
            }
            let sub = split_part(chunk.as_bytes());
            collect_part(&sub, depth + 1, parts_seen, limits, parsed)?;
        }
        return Ok(());
    }
    let is_attachment = disposition.starts_with("attachment") || filename.is_some();
    if is_attachment {
        let content = part.decoded_body();
        if content.len() > limits.max_attachment_bytes {
            return Err(MailboxError::TooLarge("attachment"));
        }
        parsed.attachments.push(Attachment::new(
            filename.as_deref().unwrap_or("attachment"),
            &kind,
            content,
        ));
        return Ok(());
    }
    match kind.as_str() {
        "text/plain" if parsed.text_body.is_none() => {
            let body = String::from_utf8_lossy(&part.decoded_body()).into_owned();
            limits.check_body(Some(&body))?;
            parsed.text_body = Some(body);
        }
        "text/html" if parsed.html_body.is_none() => {
            let body = String::from_utf8_lossy(&part.decoded_body()).into_owned();
            limits.check_body(Some(&body))?;
            parsed.html_body = Some(body);
        }
        _ => {}
    }
    Ok(())
}

/// Parse a raw RFC 5322 message.
pub(crate) fn parse_raw_email(raw: &[u8], limits: &Limits) -> Result<ParsedMime, MailboxError> {
    limits.check_payload(raw.len())?;
    let part = split_part(raw);
    let header = |name: &str| part.header(name).map(str::to_string);
    let mut parsed = ParsedMime {
        from: header("from")
            .map(|value| decode_encoded_words(&value))
            .and_then(|value| MailAddress::parse(&value)),
        to: header("to")
            .map(|value| MailAddress::parse_list(&decode_encoded_words(&value)))
            .unwrap_or_default(),
        cc: header("cc")
            .map(|value| MailAddress::parse_list(&decode_encoded_words(&value)))
            .unwrap_or_default(),
        reply_to: header("reply-to")
            .and_then(|value| MailAddress::parse(&decode_encoded_words(&value))),
        subject: header("subject")
            .map(|value| decode_encoded_words(&value))
            .unwrap_or_default(),
        text_body: None,
        html_body: None,
        headers: sanitize_headers(part.headers.clone()),
        attachments: Vec::new(),
    };
    let mut parts_seen = 0;
    collect_part(&part, 0, &mut parts_seen, limits, &mut parsed)?;
    Ok(parsed)
}
