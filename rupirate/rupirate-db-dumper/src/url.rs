use crate::DbDumperError;

// ---------------------------------------------------------------------------
// Database URLs
// ---------------------------------------------------------------------------

fn hex_val(byte: u8) -> Result<u8, DbDumperError> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        b'A'..=b'F' => Ok(byte - b'A' + 10),
        _ => Err(DbDumperError::InvalidArgument(format!(
            "bad percent escape '%{}' in database URL",
            byte as char
        ))),
    }
}

pub(crate) fn percent_decode(input: &str) -> Result<String, DbDumperError> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return Err(DbDumperError::InvalidArgument(
                    "truncated percent escape in database URL".to_string(),
                ));
            }
            let hi = hex_val(bytes[i + 1])?;
            let lo = hex_val(bytes[i + 2])?;
            out.push((hi << 4) | lo);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| {
        DbDumperError::InvalidArgument(
            "database URL part is not valid UTF-8 after percent-decoding".to_string(),
        )
    })
}

pub(crate) struct ParsedUrl {
    pub(crate) host: Option<String>,
    pub(crate) port: Option<u16>,
    pub(crate) username: Option<String>,
    pub(crate) password: Option<String>,
    pub(crate) database: Option<String>,
}

fn parse_host_port(hostport: &str) -> Result<(Option<String>, Option<u16>), DbDumperError> {
    if hostport.is_empty() {
        return Ok((None, None));
    }
    if let Some(rest) = hostport.strip_prefix('[') {
        let (host, after) = rest.split_once(']').ok_or_else(|| {
            DbDumperError::InvalidArgument(format!("bad IPv6 host {hostport:?} in database URL"))
        })?;
        let port = match after.strip_prefix(':') {
            Some(port) => Some(parse_port(port)?),
            None => {
                if after.is_empty() {
                    None
                } else {
                    return Err(DbDumperError::InvalidArgument(format!(
                        "bad host {hostport:?} in database URL"
                    )));
                }
            }
        };
        return Ok((Some(host.to_string()), port));
    }
    match hostport.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            Ok((Some(host.to_string()), Some(parse_port(port)?)))
        }
        Some((_, port)) if !port.is_empty() => Err(DbDumperError::InvalidArgument(format!(
            "bad port {port:?} in database URL"
        ))),
        Some((host, "")) => Err(DbDumperError::InvalidArgument(format!(
            "bad host {host:?} in database URL: trailing ':' with no port"
        ))),
        _ => Ok((Some(hostport.to_string()), None)),
    }
}

fn parse_port(port: &str) -> Result<u16, DbDumperError> {
    port.parse::<u16>()
        .map_err(|_| DbDumperError::InvalidArgument(format!("bad port {port:?} in database URL")))
}

/// Parse `scheme://[user[:password]@]host[:port]/database`. A query
/// string is refused: options like `sslmode=require` would otherwise
/// be silently dropped, downgrading the connection the caller asked
/// for.
pub(crate) fn parse_database_url(url: &str, schemes: &[&str]) -> Result<ParsedUrl, DbDumperError> {
    let (scheme, rest) = url.split_once("://").ok_or_else(|| {
        DbDumperError::InvalidArgument(format!(
            "database URL has no '://'; expected one of {}",
            schemes.join(", ")
        ))
    })?;
    if !schemes.contains(&scheme) {
        return Err(DbDumperError::InvalidArgument(format!(
            "unsupported database URL scheme {scheme:?}; expected one of {}",
            schemes.join(", ")
        )));
    }
    let (authority, path) = match rest.split_once('/') {
        Some((authority, path)) => (authority, Some(path)),
        None => (rest, None),
    };
    // `scheme://host?sslmode=require` (no slash) would otherwise
    // parse the query as part of the host/port and silently drop
    // or misread it; fragments likewise. Refuse both in the
    // authority, and fragments in the path.
    if authority.contains('?') || authority.contains('#') {
        return Err(DbDumperError::InvalidArgument(
            "database URL query strings and fragments are not supported; connection options in the query would be silently ignored".to_string(),
        ));
    }
    let (userinfo, hostport) = match authority.rfind('@') {
        Some(index) => (&authority[..index], &authority[index + 1..]),
        None => ("", authority),
    };
    let (username, password) = match userinfo.split_once(':') {
        Some((user, pass)) => (Some(percent_decode(user)?), Some(percent_decode(pass)?)),
        None if userinfo.is_empty() => (None, None),
        None => (Some(percent_decode(userinfo)?), None),
    };
    let (host, port) = parse_host_port(hostport)?;
    let database = match path {
        Some(path) => {
            if path.contains('?') || path.contains('#') {
                return Err(DbDumperError::InvalidArgument(
                    "database URL query strings are not supported; connection options in the query would be silently ignored".to_string(),
                ));
            }
            let name = path;
            if name.is_empty() {
                None
            } else {
                Some(percent_decode(name)?)
            }
        }
        None => None,
    };
    Ok(ParsedUrl {
        host,
        port,
        username,
        password,
        database,
    })
}
