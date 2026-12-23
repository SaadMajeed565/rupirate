//! Input and output validation. Every path that reaches an FFmpeg
//! argument vector passes through here first.
//!
//! The rules exist because media paths usually come from uploads:
//!
//! - Inputs are canonicalized, so the argument is always an absolute
//!   path to a regular file. A name starting with `-` can never be
//!   read as a flag, and `..` segments are already resolved.
//! - Outputs are rebuilt as `canonical parent + file name`, so a
//!   crafted name cannot traverse out of the directory the caller
//!   chose. An existing symlink at the output is refused: FFmpeg
//!   would write through it onto its target.
//! - Remote inputs are refused unless the settings opt in, and then
//!   only for `https` URLs with no credentials and no private,
//!   loopback, or link-local host.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use crate::error::{FfmpegError, Result};

/// Where a job reads its media from.
///
/// A plain path or string converts into a file input. A URL is only
/// ever a remote input when you say so with
/// [`MediaInput::remote`], and even then the settings must allow
/// remote inputs; a URL passed as a file path is treated as a (most
/// likely missing) file, never fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MediaInput {
    /// A local file.
    File(PathBuf),
    /// An `https://` URL, fetched by FFmpeg when the settings allow
    /// remote inputs.
    Remote(String),
}

impl MediaInput {
    /// A local file input.
    pub fn file(path: impl Into<PathBuf>) -> Self {
        Self::File(path.into())
    }

    /// A remote `https://` input. Refused at run time unless
    /// [`FfmpegSettings::allow_remote_inputs`](crate::FfmpegSettings::allow_remote_inputs)
    /// is on.
    pub fn remote(url: impl Into<String>) -> Self {
        Self::Remote(url.into())
    }
}

impl From<&str> for MediaInput {
    fn from(path: &str) -> Self {
        Self::File(PathBuf::from(path))
    }
}

impl From<String> for MediaInput {
    fn from(path: String) -> Self {
        Self::File(PathBuf::from(path))
    }
}

impl From<&Path> for MediaInput {
    fn from(path: &Path) -> Self {
        Self::File(path.to_path_buf())
    }
}

impl From<&PathBuf> for MediaInput {
    fn from(path: &PathBuf) -> Self {
        Self::File(path.clone())
    }
}

impl From<PathBuf> for MediaInput {
    fn from(path: PathBuf) -> Self {
        Self::File(path)
    }
}

/// A validated input, ready to become an argument.
#[derive(Debug, Clone)]
pub(crate) enum ValidatedInput {
    File(PathBuf),
    Remote(String),
}

impl ValidatedInput {
    pub(crate) fn argument(&self) -> String {
        match self {
            Self::File(path) => path.to_string_lossy().into_owned(),
            Self::Remote(url) => url.clone(),
        }
    }

    /// The protocol whitelist for this input. Local jobs get `file`
    /// only, so a crafted container (a playlist, a concat list)
    /// cannot turn the job into a network or extra-file reader.
    pub(crate) fn protocol_whitelist(&self) -> &'static str {
        match self {
            Self::File(_) => "file",
            Self::Remote(_) => "https,tls,tcp,crypto",
        }
    }

    /// Strings that must not appear in error text: the remote URL,
    /// which may carry a signed query.
    pub(crate) fn secrets(&self) -> Vec<String> {
        match self {
            Self::File(_) => Vec::new(),
            Self::Remote(url) => vec![url.clone()],
        }
    }
}

pub(crate) fn validate_input(input: &MediaInput, allow_remote: bool) -> Result<ValidatedInput> {
    match input {
        MediaInput::File(path) => {
            let canonical = path.canonicalize().map_err(|_| {
                FfmpegError::input(format!("input file `{}` does not exist", path.display()))
            })?;
            let metadata = std::fs::metadata(&canonical).map_err(|e| {
                FfmpegError::input(format!(
                    "input file `{}` cannot be read: {e}",
                    path.display()
                ))
            })?;
            if !metadata.is_file() {
                return Err(FfmpegError::input(format!(
                    "input `{}` is not a regular file",
                    path.display()
                )));
            }
            Ok(ValidatedInput::File(canonical))
        }
        MediaInput::Remote(url) => {
            if !allow_remote {
                return Err(FfmpegError::input(
                    "remote inputs are disabled; enable allow_remote_inputs in the settings to fetch https media",
                ));
            }
            validate_remote_url(url)?;
            Ok(ValidatedInput::Remote(url.clone()))
        }
    }
}

/// Refuse anything but a plain public `https` URL: no other scheme,
/// no credentials, no fragment, no control characters, and no
/// private, loopback, link-local, or unspecified host, whether the
/// host is an IP literal or an obviously local name.
pub(crate) fn validate_remote_url(url: &str) -> Result<()> {
    let refuse = |why: &str| FfmpegError::input(format!("remote input refused: {why}"));
    if url.chars().any(|c| c.is_control() || c == ' ') {
        return Err(refuse("the URL contains spaces or control characters"));
    }
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(refuse("only https:// URLs are accepted"));
    };
    if rest.contains('#') {
        return Err(refuse("the URL must not carry a fragment"));
    }
    let authority = rest.split(['/', '?']).next().unwrap_or("");
    if authority.is_empty() {
        return Err(refuse("the URL has no host"));
    }
    if authority.contains('@') {
        return Err(refuse("the URL must not carry credentials"));
    }
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    if host.is_empty() {
        return Err(refuse("the URL has no host"));
    }
    // Non-standard IPv4 spellings (127.1, 0177.0.0.1, 0x7f.0.0.1, a
    // single integer) are resolved by inet_aton-style parsers in the
    // HTTP stack, so judge them as the address they mean.
    let ip = host
        .parse::<IpAddr>()
        .ok()
        .or_else(|| parse_ipv4_whatwg(host).map(IpAddr::V4));
    if let Some(ip) = ip {
        if ip_is_blocked(ip) {
            return Err(refuse("the host is a private or local address"));
        }
        return Ok(());
    }
    let lower = host.to_ascii_lowercase();
    let lower = lower.strip_suffix('.').unwrap_or(&lower).to_string();
    let local_name = lower == "localhost"
        || lower.ends_with(".localhost")
        || lower.ends_with(".local")
        || lower.ends_with(".internal")
        || lower.ends_with(".home.arpa")
        || !lower.contains('.');
    if local_name {
        return Err(refuse("the host is a local name"));
    }
    if !lower
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return Err(refuse("the host contains invalid characters"));
    }
    Ok(())
}

fn ip_is_blocked(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let o = v4.octets();
            o[0] == 0
                || v4.is_private()
                || v4.is_loopback()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || o[0] >= 240
                || (o[0] == 100 && (o[1] & 0b1100_0000) == 0b0100_0000)
                || (o[0] == 198 && (o[1] & 0b1111_1110) == 18)
        }
        IpAddr::V6(v6) => {
            if v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_unique_local()
                || v6.is_unicast_link_local()
                || v6.is_multicast()
            {
                return true;
            }
            if let Some(v4) = v6.to_ipv4() {
                return ip_is_blocked(IpAddr::V4(v4));
            }
            let seg = v6.segments();
            if seg[0] == 0x0064 && seg[1] == 0xff9b {
                return ip_is_blocked(IpAddr::V4(std::net::Ipv4Addr::new(
                    (seg[6] >> 8) as u8,
                    seg[6] as u8,
                    (seg[7] >> 8) as u8,
                    seg[7] as u8,
                )));
            }
            if seg[0] == 0x2002 {
                return ip_is_blocked(IpAddr::V4(std::net::Ipv4Addr::new(
                    (seg[1] >> 8) as u8,
                    seg[1] as u8,
                    (seg[2] >> 8) as u8,
                    seg[2] as u8,
                )));
            }
            seg[0] == 0x2001 && (seg[1] == 0 || seg[1] == 0x0db8 || seg[1] == 2)
        }
    }
}

/// WHATWG/inet_aton IPv4: 1-4 parts, decimal, octal (`0177`) or hex
/// (`0x7f`), last part covering the remaining bytes.
fn parse_ipv4_whatwg(host: &str) -> Option<std::net::Ipv4Addr> {
    let host = host.strip_suffix('.').unwrap_or(host);
    if host.is_empty() {
        return None;
    }
    let parts: Vec<&str> = host.split('.').collect();
    if parts.len() > 4 {
        return None;
    }
    let mut numbers = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        if part.is_empty() {
            return None;
        }
        let n = if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
            if hex.is_empty() {
                return None;
            }
            u64::from_str_radix(hex, 16).ok()?
        } else if part.len() > 1 && part.starts_with('0') {
            u64::from_str_radix(&part[1..], 8).ok()?
        } else {
            if !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            part.parse::<u64>().ok()?
        };
        if i + 1 < parts.len() && n > 255 {
            return None;
        }
        numbers.push(n);
    }
    let last = *numbers.last()?;
    if last >= 256u64.checked_pow((5 - numbers.len()) as u32)? {
        return None;
    }
    let mut value = last;
    for (i, n) in numbers[..numbers.len() - 1].iter().enumerate() {
        value += n * 256u64.pow((3 - i) as u32);
    }
    Some(std::net::Ipv4Addr::from(value as u32))
}

/// Validate an output file path and return the absolute path to hand
/// to FFmpeg. `extensions` are the accepted lowercase extensions for
/// the chosen container or image format.
pub(crate) fn validate_output(
    output: &Path,
    extensions: &[&str],
    overwrite: bool,
    input: &ValidatedInput,
) -> Result<PathBuf> {
    let file_name = output.file_name().ok_or_else(|| {
        FfmpegError::output(format!("output `{}` has no file name", output.display()))
    })?;
    // image2/HLS muxers read `%03d`-style sequences in the output
    // name as a frame pattern: the file written would not be the
    // file validated (or capped, or returned).
    if file_name.to_string_lossy().contains('%') {
        return Err(FfmpegError::output(format!(
            "output `{}` must not contain '%'; muxers treat it as a pattern",
            output.display()
        )));
    }
    let extension = Path::new(file_name)
        .extension()
        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    if !extensions.contains(&extension.as_str()) {
        return Err(FfmpegError::output(format!(
            "output `{}` must end in one of: {}",
            output.display(),
            extensions
                .iter()
                .map(|ext| format!(".{ext}"))
                .collect::<Vec<_>>()
                .join(", ")
        )));
    }
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let parent = parent.canonicalize().map_err(|_| {
        FfmpegError::output(format!(
            "output directory `{}` does not exist",
            parent.display()
        ))
    })?;
    if !parent.is_dir() {
        return Err(FfmpegError::output(format!(
            "output directory `{}` is not a directory",
            parent.display()
        )));
    }
    let resolved = parent.join(file_name);
    if let Ok(metadata) = resolved.symlink_metadata() {
        if metadata.file_type().is_symlink() {
            return Err(FfmpegError::output(format!(
                "output `{}` is a symlink; refusing to write through it",
                output.display()
            )));
        }
        if metadata.is_dir() {
            return Err(FfmpegError::output(format!(
                "output `{}` is a directory",
                output.display()
            )));
        }
        if !overwrite {
            return Err(FfmpegError::output(format!(
                "output `{}` already exists; enable overwrite to replace it",
                output.display()
            )));
        }
    }
    if let ValidatedInput::File(input_path) = input {
        if &resolved == input_path {
            return Err(FfmpegError::output(
                "the output is the same file as the input; refusing to overwrite the source",
            ));
        }
    }
    Ok(resolved)
}

/// Validate an output directory for HLS. The directory is created
/// when missing; its parent must exist. A symlinked directory is
/// refused, and a non-empty directory needs overwrite.
pub(crate) fn validate_output_dir(output: &Path, overwrite: bool) -> Result<PathBuf> {
    if output.to_string_lossy().contains('%') {
        return Err(FfmpegError::output(format!(
            "output directory `{}` must not contain '%'; muxers treat it as a pattern",
            output.display()
        )));
    }
    if let Ok(metadata) = output.symlink_metadata() {
        if metadata.file_type().is_symlink() {
            return Err(FfmpegError::output(format!(
                "output directory `{}` is a symlink; refusing to write through it",
                output.display()
            )));
        }
        if !metadata.is_dir() {
            return Err(FfmpegError::output(format!(
                "output `{}` exists and is not a directory",
                output.display()
            )));
        }
        let canonical = output.canonicalize().map_err(|e| {
            FfmpegError::output(format!(
                "output directory `{}` cannot be resolved: {e}",
                output.display()
            ))
        })?;
        let non_empty = std::fs::read_dir(&canonical)
            .map(|mut entries| entries.next().is_some())
            .unwrap_or(false);
        if non_empty && !overwrite {
            return Err(FfmpegError::output(format!(
                "output directory `{}` is not empty; enable overwrite to replace its contents",
                output.display()
            )));
        }
        return Ok(canonical);
    }
    let parent = match output.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    };
    let name = output.file_name().ok_or_else(|| {
        FfmpegError::output(format!(
            "output directory `{}` has no name",
            output.display()
        ))
    })?;
    let parent = parent.canonicalize().map_err(|_| {
        FfmpegError::output(format!(
            "output directory parent `{}` does not exist",
            parent.display()
        ))
    })?;
    let resolved = parent.join(name);
    std::fs::create_dir(&resolved).map_err(|e| {
        FfmpegError::output(format!(
            "output directory `{}` cannot be created: {e}",
            output.display()
        ))
    })?;
    Ok(resolved)
}

/// Total size of a file or a directory tree, walking at most
/// `max_entries` entries. Used to enforce the output cap while a
/// job runs; an unreadable entry counts as zero rather than failing
/// the check.
pub(crate) fn tree_size(path: &Path, max_entries: usize) -> u64 {
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    let mut seen = 0usize;
    while let Some(current) = stack.pop() {
        seen += 1;
        if seen > max_entries {
            break;
        }
        match current.symlink_metadata() {
            Ok(metadata) if metadata.is_dir() => {
                if let Ok(entries) = std::fs::read_dir(&current) {
                    for entry in entries.flatten() {
                        stack.push(entry.path());
                    }
                }
            }
            Ok(metadata) => total = total.saturating_add(metadata.len()),
            Err(_) => {}
        }
    }
    total
}

/// Remove a partial output after a killed or failed job. Only ever
/// called with a path this package validated.
pub(crate) fn remove_partial(path: &Path) {
    // File outputs only: if the path was swapped for a directory
    // after validation, recursively deleting it would destroy
    // whatever the attacker pointed at. An empty directory is
    // removed; a non-empty one is left alone.
    if let Ok(metadata) = path.symlink_metadata() {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            let _ = std::fs::remove_dir(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// Remove an HLS variant directory this package created, with its
/// segments. Only for directories the package itself made.
pub(crate) fn remove_partial_dir(path: &Path) {
    if let Ok(metadata) = path.symlink_metadata() {
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            let _ = std::fs::remove_dir_all(path);
        } else {
            let _ = std::fs::remove_file(path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_url_policy() {
        assert!(validate_remote_url("https://cdn.example.com/video.mp4?sig=abc").is_ok());
        for refused in [
            "http://cdn.example.com/video.mp4",
            "https://user:pass@cdn.example.com/video.mp4",
            "https://127.0.0.1/video.mp4",
            "https://10.0.0.5/video.mp4",
            "https://192.168.1.1/video.mp4",
            "https://169.254.169.254/latest/meta-data",
            "https://[::1]/video.mp4",
            "https://localhost/video.mp4",
            "https://intranet/video.mp4",
            "https://service.internal/video.mp4",
            "file:///etc/passwd",
            "https://cdn.example.com/video.mp4#frag",
            "https://cdn.example.com/vi deo.mp4",
        ] {
            assert!(validate_remote_url(refused).is_err(), "accepted {refused}");
        }
    }

    #[test]
    fn security_remote_url_nonstandard_private_hosts_are_refused() {
        for refused in [
            "https://127.1/video.mp4",
            "https://0177.0.0.1/video.mp4",
            "https://0x7f.0.0.1/video.mp4",
            "https://2130706433/video.mp4",
            "https://[::ffff:127.0.0.1]/video.mp4",
            "https://[64:ff9b::7f00:1]/video.mp4",
            "https://[2002:7f00:1::]/video.mp4",
            "https://100.64.0.1/video.mp4",
            "https://198.18.0.1/video.mp4",
            "https://localhost./video.mp4",
            "https://metadata.google.internal./video.mp4",
            "https://service.internal./video.mp4",
        ] {
            assert!(validate_remote_url(refused).is_err(), "accepted {refused}");
        }
    }

    #[test]
    fn security_output_percent_pattern_is_refused() {
        let dir = std::env::temp_dir();
        let input = ValidatedInput::Remote("https://cdn.example.com/v.mp4".into());
        assert!(validate_output(&dir.join("frame%03d.png"), &["png"], true, &input).is_err());
    }
}
