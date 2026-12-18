//! Text visualization of periods, mirroring Spatie's `Visualizer`.
//!
//! Each period becomes one line: a label, then a bar of `=` characters
//! positioned inside brackets, scaled to the overall span of the
//! displayable periods.

use crate::Period;

/// Render labeled periods as text bars of `width` characters.
///
/// ```text
/// A [========]
/// B [==]
/// ```
///
/// `width` is the bar width in characters, clamped to
/// `1..=10_000` so a hostile width cannot force a huge allocation.
/// Labels have control characters (including newlines and terminal
/// escapes) replaced with spaces, so a label cannot break the
/// one-line-per-period shape or inject terminal sequences. Periods
/// that are invalid or cover no instant render as `LABEL []` and do
/// not affect the scale. An empty input renders an empty string.
pub fn visualize(periods: &[(&str, &Period)], width: usize) -> String {
    let width = width.clamp(1, 10_000);
    let sanitize = |label: &str| -> String {
        label
            .chars()
            .map(|c| if c.is_control() { ' ' } else { c })
            .collect()
    };
    let mut lines: Vec<String> = Vec::with_capacity(periods.len());
    let displayable: Vec<(usize, i64, i64)> = periods
        .iter()
        .enumerate()
        .filter(|(_, (_, p))| p.is_valid() && !p.is_effectively_empty())
        .map(|(i, (_, p))| {
            (
                i,
                p.effective_start().timestamp(),
                p.effective_end().timestamp(),
            )
        })
        .collect();
    if displayable.is_empty() {
        return periods
            .iter()
            .map(|(label, _)| format!("{} []", sanitize(label)))
            .collect::<Vec<_>>()
            .join("\n");
    }
    let overall_start = displayable.iter().map(|(_, s, _)| *s).min().unwrap();
    let overall_end = displayable.iter().map(|(_, _, e)| *e).max().unwrap();
    let span = (overall_end - overall_start).max(1) as f64;
    for (label, p) in periods {
        if !p.is_valid() || p.is_effectively_empty() {
            lines.push(format!("{} []", sanitize(label)));
            continue;
        }
        let start = ((p.effective_start().timestamp() - overall_start) as f64 / span * width as f64)
            as usize;
        let mut end =
            ((p.effective_end().timestamp() - overall_start) as f64 / span * width as f64) as usize;
        end = end.clamp(start + 1, width);
        let start = start.min(width - 1);
        let bar = format!(
            "{}{}{}",
            " ".repeat(start),
            "=".repeat(end - start),
            " ".repeat(width - end)
        );
        lines.push(format!("{} [{bar}]", sanitize(label)));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::period::tests::dt;

    fn jan() -> Period {
        Period::new(dt(2026, 1, 1), dt(2026, 2, 1)).unwrap()
    }

    fn feb() -> Period {
        Period::new(dt(2026, 2, 1), dt(2026, 3, 1)).unwrap()
    }

    #[test]
    fn bars_scale_to_the_overall_span() {
        let out = visualize(&[("A", &jan()), ("B", &feb())], 27);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines.len(), 2);
        // January is 31 of 59 days, February 28 of 59.
        assert_eq!(lines[0], "A [==============             ]");
        assert_eq!(lines[1], "B [              =============]");
    }

    #[test]
    fn empty_and_invalid_periods_render_empty_bars() {
        let empty = Period::new(dt(2026, 1, 15), dt(2026, 1, 15)).unwrap();
        let bad = Period::new_unchecked(dt(2026, 5, 1), dt(2026, 1, 1));
        let out = visualize(&[("A", &jan()), ("E", &empty), ("X", &bad)], 10);
        let lines: Vec<&str> = out.lines().collect();
        assert_eq!(lines[0], "A [==========]");
        assert_eq!(lines[1], "E []");
        assert_eq!(lines[2], "X []");
        assert_eq!(visualize(&[], 10), "");
        assert_eq!(visualize(&[("A", &empty)], 10), "A []");
    }

    #[test]
    fn width_zero_clamps_to_one() {
        let out = visualize(&[("A", &jan())], 0);
        assert_eq!(out, "A [=]");
    }
}
