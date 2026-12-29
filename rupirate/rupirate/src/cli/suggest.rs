//! "Did you mean" suggestions for mistyped package names.

use crate::registry::{self, PACKAGES};

/// Close matches for an unknown package name, best first. Compares
/// against the short name, module form, and crate name, and also
/// catches prefix/substring slips (`permiss`, `query`).
pub fn suggestions(query: &str) -> Vec<&'static str> {
    let q = query.trim().to_ascii_lowercase();
    // Package names are short; a huge query is not a typo. Without
    // this cap the edit-distance scan is quadratic in attacker-
    // controlled input length.
    if q.is_empty() || q.chars().count() > 64 {
        return Vec::new();
    }
    let mut scored: Vec<(usize, &'static str)> = Vec::new();
    for p in PACKAGES {
        let mut best = usize::MAX;
        // Allow roughly one typo per three characters, at least two.
        let budget = (q.len() / 3).max(2);
        for cand in [p.name, p.module, p.crate_name] {
            if cand.starts_with(&q) || q.starts_with(cand) || cand.contains(&q) {
                best = best.min(1);
            } else if q.len().abs_diff(cand.len()) <= budget {
                best = best.min(levenshtein(&q, cand));
            }
        }
        if best <= budget {
            scored.push((best, p.name));
        }
    }
    scored.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    scored.dedup_by(|a, b| a.1 == b.1);
    scored.into_iter().take(5).map(|(_, n)| n).collect()
}

/// Error message for an unknown package, with suggestions when any
/// name is close enough to be a plausible typo.
pub fn unknown_package(query: &str) -> String {
    // A removed crate is not a typo: name its survivor and how to
    // get the same capability now.
    if let Some(r) = registry::find_removed(query) {
        return format!(
            "`{}` was {} `{}` in rupirate {} and is removed; {}",
            r.name, r.fate, r.survivor, r.removed_in, r.hint
        );
    }
    let close = suggestions(query);
    if close.is_empty() {
        format!(
            "unknown package `{query}`\n  run `cargo rupirate list` to see every package, \
             or `cargo rupirate search <term>` to search"
        )
    } else {
        let list = close
            .iter()
            .map(|n| format!("`{n}`"))
            .collect::<Vec<_>>()
            .join(", ");
        format!("unknown package `{query}`\n  did you mean {list}?")
    }
}

fn levenshtein(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removed_package_points_at_its_survivor() {
        let msg = unknown_package("dompdf");
        assert!(msg.contains("merged into `pdf`"), "{msg}");
        assert!(msg.contains("pdf_printpdf"), "{msg}");
        let msg = unknown_package("rupirate-webhook-client");
        assert!(msg.contains("merged into `webhook`"), "{msg}");
        let msg = unknown_package("socialite_providers");
        assert!(msg.contains("merged into `socialite`"), "{msg}");
        // Sanctum was not merged into a package: the framework took
        // it over, and the message must say so, with the migration.
        let msg = unknown_package("sanctum");
        assert!(msg.contains("superseded by `laravel-rust`"), "{msg}");
        assert!(msg.contains("in rupirate 0.7.0"), "{msg}");
        assert!(msg.contains("framework personal access tokens"), "{msg}");
        assert!(msg.contains("must be reissued"), "{msg}");
    }

    #[test]
    fn typo_suggests_the_real_package() {
        assert_eq!(suggestions("permisson").first(), Some(&"permission"));
        assert!(suggestions("query").contains(&"query-builder"));
        assert!(suggestions("zzzzqqqq").is_empty());
    }
}
