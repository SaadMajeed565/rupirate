//! Small version-requirement arithmetic.
//!
//! The CLI only ever writes caret-style requirements (`"0.4"`,
//! `"0.2.2"`), and only needs to answer three questions about the
//! requirements it finds: what version does this point at, does it
//! allow that newer version, and what requirement names the latest
//! release. That does not need a full semver engine; anything more
//! exotic (`>=`, `<`, wildcards with bounds) is reported as-is and
//! left alone by `update`.

/// A parsed `major.minor.patch` version. Missing parts are zero.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u64, pub u64, pub u64);

/// Parse `1`, `1.2`, or `1.2.3` (a leading `v` is tolerated).
/// Pre-release/build suffixes make it unparseable on purpose: the
/// CLI never writes them and treats them as unknown, not as zero.
pub fn parse(text: &str) -> Option<Version> {
    let text = text.trim().trim_start_matches('v');
    if text.is_empty() || text.contains(['-', '+']) {
        return None;
    }
    let mut parts = [0u64; 3];
    for (i, part) in text.split('.').enumerate() {
        if i > 2 {
            return None;
        }
        parts[i] = part.parse().ok()?;
    }
    Some(Version(parts[0], parts[1], parts[2]))
}

/// The base version a requirement points at, for caret/tilde/exact
/// requirements (`^0.4`, `~0.4.1`, `=0.4.1`, `0.4`). Compound or
/// bounded requirements return `None`.
pub fn req_base(req: &str) -> Option<Version> {
    let req = req.trim();
    if req.contains([',', '<', '>', '*']) {
        return None;
    }
    parse(req.trim_start_matches(['^', '~', '=', ' ']))
}

/// Does this requirement already allow `version`? Caret semantics:
/// `0.4` allows `0.4.9` but not `0.5.0`; `1.2` allows `1.9.0` but
/// not `2.0.0`; `0.0.3` allows only `0.0.3`.
pub fn req_allows(req: &str, version: Version) -> bool {
    let Some(base) = req_base(req) else {
        return false;
    };
    if version < base {
        return false;
    }
    let req = req.trim();
    if req.starts_with('=') {
        return version == base;
    }
    if req.starts_with('~') {
        return version.0 == base.0 && version.1 == base.1;
    }
    // Caret (the default): the leftmost non-zero component is fixed.
    if base.0 > 0 {
        version.0 == base.0
    } else if base.1 > 0 {
        version.0 == 0 && version.1 == base.1
    } else {
        version == base
    }
}

/// The requirement the CLI writes for a latest version, matching the
/// facade's own style: `0.4.0` becomes `"0.4"`, `1.2.3` becomes
/// `"1.2"`.
pub fn req_for(version: Version) -> String {
    format!("{}.{}", version.0, version.1)
}

/// True when `req` does not allow `latest` and `latest` is newer
/// than what `req` points at: the package is outdated.
pub fn is_outdated(req: &str, latest: Version) -> bool {
    match req_base(req) {
        Some(base) => latest > base && !req_allows(req, latest),
        None => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_rules_for_zero_versions() {
        assert!(req_allows("0.4", Version(0, 4, 9)));
        assert!(!req_allows("0.4", Version(0, 5, 0)));
        assert!(req_allows("1.2", Version(1, 9, 0)));
        assert!(!req_allows("1.2", Version(2, 0, 0)));
        assert!(is_outdated("0.3", Version(0, 4, 0)));
        assert!(!is_outdated("0.4", Version(0, 4, 1)));
        assert!(!is_outdated(">=0.3, <0.5", Version(0, 4, 0)));
        assert_eq!(req_for(Version(0, 4, 0)), "0.4");
    }
}
