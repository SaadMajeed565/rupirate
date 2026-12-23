/// One piece of a text node after autolink splitting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Segment<'a> {
    Text(&'a str),
    Link { label: &'a str, url: String },
}

/// Split bare URLs and email addresses out of a text node, as
/// GitHub does: `https://example.com`, `www.example.com`, and
/// `ada@example.com` become links. Trailing punctuation and
/// unbalanced closing brackets stay outside the link.
pub(crate) fn split(text: &str) -> Vec<Segment<'_>> {
    let mut segments = Vec::new();
    let mut rest = text;
    while !rest.is_empty() {
        match find_autolink(rest) {
            Some((start, end, url)) => {
                if start > 0 {
                    segments.push(Segment::Text(&rest[..start]));
                }
                segments.push(Segment::Link {
                    label: &rest[start..end],
                    url,
                });
                rest = &rest[end..];
            }
            None => {
                segments.push(Segment::Text(rest));
                break;
            }
        }
    }
    segments
}

fn find_autolink(text: &str) -> Option<(usize, usize, String)> {
    for (index, _) in text.char_indices() {
        if !is_boundary(text, index) {
            continue;
        }
        let tail = &text[index..];
        for prefix in ["https://", "http://", "www."] {
            if tail.len() > prefix.len()
                && tail
                    .get(..prefix.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
            {
                let end = link_end(tail);
                let label = &tail[..end];
                if prefix == "www." && !valid_www(label) {
                    break;
                }
                if end > prefix.len() {
                    let url = if prefix == "www." {
                        format!("https://{label}")
                    } else {
                        label.to_owned()
                    };
                    return Some((index, index + end, url));
                }
            }
        }
        if let Some(end) = email_end(tail) {
            let label = &tail[..end];
            return Some((index, index + end, format!("mailto:{label}")));
        }
    }
    None
}

fn is_boundary(text: &str, index: usize) -> bool {
    if index == 0 {
        return true;
    }
    let previous = text[..index].chars().next_back().unwrap_or(' ');
    previous.is_whitespace() || matches!(previous, '(' | '[' | '{' | '"' | '\'' | '<')
}

/// The end of a URL starting at `tail`, trimming trailing
/// punctuation and unbalanced closers.
fn link_end(tail: &str) -> usize {
    let mut end = tail
        .find(|c: char| c.is_whitespace() || c == '<')
        .unwrap_or(tail.len());
    // Bracket balances counted once and decremented as closers are
    // trimmed. Recounting per trimmed closer is quadratic: a URL
    // followed by 200k `)` took over a minute.
    let candidate = &tail[..end];
    let mut balance = [0isize; 3];
    for byte in candidate.bytes() {
        match byte {
            b'(' => balance[0] -= 1,
            b')' => balance[0] += 1,
            b'[' => balance[1] -= 1,
            b']' => balance[1] += 1,
            b'{' => balance[2] -= 1,
            b'}' => balance[2] += 1,
            _ => {}
        }
    }
    loop {
        if end == 0 {
            return 0;
        }
        let last = tail[..end].chars().next_back().unwrap();
        let trim = match last {
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '"' => true,
            ')' => balance[0] > 0,
            ']' => balance[1] > 0,
            '}' => balance[2] > 0,
            _ => false,
        };
        if !trim {
            return end;
        }
        match last {
            ')' => balance[0] -= 1,
            ']' => balance[1] -= 1,
            '}' => balance[2] -= 1,
            _ => {}
        }
        end -= last.len_utf8();
    }
}

fn valid_www(label: &str) -> bool {
    // www.example.com, not www. or www.localhost: a dot and a
    // letter TLD in the host part.
    let host = label
        .split(['/', '?', '#'])
        .next()
        .unwrap_or(label)
        .trim_start_matches("www.");
    match host.rsplit_once('.') {
        Some((name, tld)) => {
            !name.is_empty() && tld.len() >= 2 && tld.chars().all(|c| c.is_ascii_alphabetic())
        }
        None => false,
    }
}

fn email_end(tail: &str) -> Option<usize> {
    // Bound the scan: an email address is at most ~320 bytes, and
    // searching the whole tail for '@' at every word boundary is
    // quadratic on text with no '@' at all.
    let mut window_end = tail.len().min(320);
    while window_end > 0 && !tail.is_char_boundary(window_end) {
        window_end -= 1;
    }
    let tail = &tail[..window_end];
    let at = tail.find('@')?;
    if at == 0 {
        return None;
    }
    let local = &tail[..at];
    if !local
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+' | '%'))
        || local.starts_with('.')
        || local.ends_with('.')
    {
        return None;
    }
    let domain = &tail[at + 1..];
    let mut domain_end = domain
        .find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-')))
        .unwrap_or(domain.len());
    while domain_end > 0 && matches!(domain.as_bytes()[domain_end - 1], b'.' | b'-') {
        domain_end -= 1;
    }
    let domain = &domain[..domain_end];
    let (name, tld) = domain.rsplit_once('.')?;
    if name.is_empty()
        || tld.len() < 2
        || !tld.chars().all(|c| c.is_ascii_alphabetic())
        || domain.starts_with(['.', '-'])
        || domain.contains("..")
    {
        return None;
    }
    Some(at + 1 + domain_end)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn links(text: &str) -> Vec<String> {
        split(text)
            .into_iter()
            .filter_map(|segment| match segment {
                Segment::Link { url, .. } => Some(url),
                Segment::Text(_) => None,
            })
            .collect()
    }

    #[test]
    fn bare_urls_and_emails_linkify() {
        assert_eq!(
            links("See https://example.com/path, or www.example.org, or mail ada@example.com."),
            [
                "https://example.com/path",
                "https://www.example.org",
                "mailto:ada@example.com"
            ]
        );
        assert_eq!(
            links("(https://example.com/a_(b))"),
            ["https://example.com/a_(b)"]
        );
        assert!(links("not a link: www. or a@b or example.com").is_empty());
        // Over-long candidate: bounded scan must not linkify it.
        let long = format!("{}@example.com", "a".repeat(400));
        assert!(links(&long).is_empty());
        assert_eq!(links("ada@example.com"), ["mailto:ada@example.com"]);
    }
}
