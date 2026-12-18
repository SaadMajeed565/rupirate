//! A collection of [`Period`]s with set-style operations.
//!
//! Mirrors Spatie's `PeriodCollection`: overlap a whole collection,
//! subtract periods from it, find its gaps, merge it into one, and take
//! its outer boundaries. Invalid periods (built with
//! [`Period::new_unchecked`] with the end before the start) and periods
//! that cover no instant are ignored by every operation.

use chrono::{DateTime, Duration, Utc};
use std::ops::Index;

use crate::period::from_effective;
use crate::{Boundaries, Period, Precision};

/// An ordered collection of periods.
///
/// Operations never mutate the collection: they return a new one.
/// Iteration order is insertion order; set operations (`gaps`,
/// `union`, `boundaries`) sort by effective start internally.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PeriodCollection {
    periods: Vec<Period>,
}

impl PeriodCollection {
    /// An empty collection.
    pub fn new() -> Self {
        Self {
            periods: Vec::new(),
        }
    }

    /// A collection holding `periods`, in the given order.
    pub fn from_periods(periods: Vec<Period>) -> Self {
        Self { periods }
    }

    /// Build a collection from effective `[start, end)` intervals,
    /// each rendered with the given precision and boundaries.
    /// Empty intervals are skipped.
    pub(crate) fn from_effective_pieces(
        pieces: Vec<(DateTime<Utc>, DateTime<Utc>)>,
        precision: Precision,
        boundaries: Boundaries,
    ) -> Self {
        Self {
            periods: pieces
                .into_iter()
                .filter_map(|(s, e)| from_effective(s, e, precision, boundaries))
                .collect(),
        }
    }

    /// Consume the collection and return its periods.
    pub(crate) fn into_inner(self) -> Vec<Period> {
        self.periods
    }

    /// Consume the collection and return its periods, in insertion
    /// order.
    pub fn into_periods(self) -> Vec<Period> {
        self.periods
    }

    /// The period at `index`, or `None` when out of bounds.
    pub fn get(&self, index: usize) -> Option<&Period> {
        self.periods.get(index)
    }

    /// Total time covered by the collection: the union of the
    /// members' effective intervals, so overlapping members are not
    /// double-counted. Invalid and empty members cover nothing.
    pub fn covered_duration(&self) -> Duration {
        let spans = self.sorted_spans();
        let mut total = Duration::zero();
        let mut run: Option<(DateTime<Utc>, DateTime<Utc>)> = None;
        for (_, s, e) in spans {
            match run {
                None => run = Some((s, e)),
                Some((rs, re)) => {
                    if s <= re {
                        run = Some((rs, re.max(e)));
                    } else {
                        total += re - rs;
                        run = Some((s, e));
                    }
                }
            }
        }
        if let Some((rs, re)) = run {
            total += re - rs;
        }
        total
    }

    /// Add a period to the collection.
    pub fn add(&mut self, period: Period) {
        self.periods.push(period);
    }

    /// Number of periods in the collection.
    pub fn len(&self) -> usize {
        self.periods.len()
    }

    /// `true` when the collection holds no periods.
    pub fn is_empty(&self) -> bool {
        self.periods.is_empty()
    }

    /// Iterate over the periods in insertion order.
    pub fn iter(&self) -> std::slice::Iter<'_, Period> {
        self.periods.iter()
    }

    /// The periods as a slice, in insertion order.
    pub fn as_slice(&self) -> &[Period] {
        &self.periods
    }

    /// Valid, non-empty members as `(period, effective_start,
    /// effective_end)`, sorted by effective start.
    fn sorted_spans(&self) -> Vec<(&Period, DateTime<Utc>, DateTime<Utc>)> {
        let mut spans: Vec<(&Period, DateTime<Utc>, DateTime<Utc>)> = self
            .periods
            .iter()
            .filter(|p| p.is_valid())
            .map(|p| (p, p.effective_start(), p.effective_end()))
            .filter(|(_, s, e)| s < e)
            .collect();
        spans.sort_by_key(|(_, s, e)| (*s, *e));
        spans
    }

    /// Does any period in the collection contain the instant `at`?
    pub fn contains(&self, at: DateTime<Utc>) -> bool {
        self.periods.iter().any(|p| p.contains(at))
    }

    /// Does any period in the collection fully contain `other`?
    pub fn contains_period(&self, other: &Period) -> bool {
        self.periods.iter().any(|p| p.contains_period(other))
    }

    /// Does any period in the collection overlap `other`?
    pub fn overlaps_with(&self, other: &Period) -> bool {
        self.periods.iter().any(|p| p.overlaps(other))
    }

    /// The instant common to every period in the collection, as a
    /// collection holding one period, or an empty collection when the
    /// periods share no instant. An empty collection overlaps to an
    /// empty collection.
    pub fn overlap_all(&self) -> PeriodCollection {
        let mut spans = self.sorted_spans();
        if spans.is_empty() {
            return PeriodCollection::new();
        }
        let (style, _, _) = spans[0];
        let (_, mut start, mut end) = spans.remove(0);
        for (_, s, e) in spans {
            start = start.max(s);
            end = end.min(e);
            if start >= end {
                return PeriodCollection::new();
            }
        }
        match from_effective(start, end, style.precision(), style.boundaries()) {
            Some(p) => PeriodCollection::from_periods(vec![p]),
            None => PeriodCollection::new(),
        }
    }

    /// The collection with every period in `others` removed from every
    /// member. Invalid and empty periods in `others` are ignored.
    pub fn subtract(&self, others: &[Period]) -> PeriodCollection {
        let mut out: Vec<Period> = Vec::new();
        for p in &self.periods {
            out.extend(p.subtract(others).into_inner());
        }
        PeriodCollection::from_periods(out)
    }

    /// The collection with every period in `other` removed from every
    /// member.
    pub fn subtract_collection(&self, other: &PeriodCollection) -> PeriodCollection {
        self.subtract(&other.periods)
    }

    /// The smallest period covering every member, or `None` for an
    /// empty collection (or one whose members cover no instant).
    ///
    /// The result keeps the precision and boundaries of the earliest
    /// starting member when they can represent the span.
    pub fn boundaries(&self) -> Option<Period> {
        let spans = self.sorted_spans();
        if spans.is_empty() {
            return None;
        }
        let start = spans.iter().map(|(_, s, _)| *s).min().unwrap();
        let end = spans.iter().map(|(_, _, e)| *e).max().unwrap();
        let (style, _, _) = spans[0];
        from_effective(start, end, style.precision(), style.boundaries())
    }

    /// The gaps between the members, in ascending order.
    ///
    /// Members are sorted first, overlapping or touching members are
    /// merged into runs, and a gap is reported between consecutive
    /// runs. Gaps keep the precision and boundaries of the first
    /// member when they can represent the gap.
    pub fn gaps(&self) -> PeriodCollection {
        let spans = self.sorted_spans();
        if spans.is_empty() {
            return PeriodCollection::new();
        }
        let (style, _, _) = spans[0];
        let mut gaps: Vec<Period> = Vec::new();
        let mut run_end = spans[0].2;
        for (_, s, e) in spans.into_iter().skip(1) {
            if s <= run_end {
                run_end = run_end.max(e);
            } else {
                if let Some(gap) = from_effective(run_end, s, style.precision(), style.boundaries())
                {
                    gaps.push(gap);
                }
                run_end = e;
            }
        }
        PeriodCollection::from_periods(gaps)
    }

    /// Intersect `period` with every member, keeping only the members
    /// that overlap it.
    pub fn intersect(&self, period: &Period) -> PeriodCollection {
        PeriodCollection::from_periods(
            self.periods
                .iter()
                .filter_map(|p| p.intersect(period))
                .collect(),
        )
    }

    /// Merge all members into the smallest set of periods that covers
    /// the same instants: overlapping or touching members are joined.
    /// The result is in ascending order.
    pub fn union(&self) -> PeriodCollection {
        let spans = self.sorted_spans();
        if spans.is_empty() {
            return PeriodCollection::new();
        }
        let (style, _, _) = spans[0];
        let mut merged: Vec<Period> = Vec::new();
        let mut run_start = spans[0].1;
        let mut run_end = spans[0].2;
        for (_, s, e) in spans.into_iter().skip(1) {
            if s <= run_end {
                run_end = run_end.max(e);
            } else {
                if let Some(p) =
                    from_effective(run_start, run_end, style.precision(), style.boundaries())
                {
                    merged.push(p);
                }
                run_start = s;
                run_end = e;
            }
        }
        if let Some(p) = from_effective(run_start, run_end, style.precision(), style.boundaries()) {
            merged.push(p);
        }
        PeriodCollection::from_periods(merged)
    }

    /// Apply `f` to every period and collect the results.
    pub fn map<F>(&self, mut f: F) -> PeriodCollection
    where
        F: FnMut(&Period) -> Period,
    {
        PeriodCollection::from_periods(self.periods.iter().map(&mut f).collect())
    }

    /// Keep only the periods for which `f` returns `true`.
    pub fn filter<F>(&self, mut f: F) -> PeriodCollection
    where
        F: FnMut(&Period) -> bool,
    {
        PeriodCollection::from_periods(self.periods.iter().filter(|p| f(p)).cloned().collect())
    }

    /// Fold the periods into one value, starting from `init`.
    pub fn reduce<B, F>(&self, init: B, mut f: F) -> B
    where
        F: FnMut(B, &Period) -> B,
    {
        self.periods.iter().fold(init, &mut f)
    }

    /// Render the collection as text bars, one per period, labeled by
    /// position (`0`, `1`, …). See [`crate::visualize`].
    pub fn visualize(&self, width: usize) -> String {
        let labeled: Vec<(String, &Period)> = self
            .periods
            .iter()
            .enumerate()
            .map(|(i, p)| (i.to_string(), p))
            .collect();
        let refs: Vec<(&str, &Period)> = labeled
            .iter()
            .map(|(label, p)| (label.as_str(), *p))
            .collect();
        crate::visualize(&refs, width)
    }
}

impl Index<usize> for PeriodCollection {
    type Output = Period;

    fn index(&self, index: usize) -> &Period {
        &self.periods[index]
    }
}

impl<'a> IntoIterator for &'a PeriodCollection {
    type Item = &'a Period;
    type IntoIter = std::slice::Iter<'a, Period>;

    fn into_iter(self) -> std::slice::Iter<'a, Period> {
        self.periods.iter()
    }
}

impl From<Vec<Period>> for PeriodCollection {
    fn from(periods: Vec<Period>) -> Self {
        Self::from_periods(periods)
    }
}

impl FromIterator<Period> for PeriodCollection {
    fn from_iter<I: IntoIterator<Item = Period>>(iter: I) -> Self {
        Self::from_periods(iter.into_iter().collect())
    }
}

impl Extend<Period> for PeriodCollection {
    fn extend<I: IntoIterator<Item = Period>>(&mut self, iter: I) {
        self.periods.extend(iter);
    }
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

    fn march() -> Period {
        Period::new(dt(2026, 3, 1), dt(2026, 4, 1)).unwrap()
    }

    #[test]
    fn collection_basics() {
        let mut c = PeriodCollection::new();
        assert!(c.is_empty());
        c.add(jan());
        c.add(feb());
        assert_eq!(c.len(), 2);
        assert!(c.contains(dt(2026, 1, 15)));
        assert!(!c.contains(dt(2026, 3, 15)));
        assert!(c.contains_period(&Period::new(dt(2026, 1, 10), dt(2026, 1, 20)).unwrap()));
        assert!(c.overlaps_with(&feb()));
        assert_eq!(c[0], jan());
    }

    #[test]
    fn boundaries_span_all_members() {
        let c = PeriodCollection::from_periods(vec![march(), jan(), feb()]);
        let b = c.boundaries().unwrap();
        assert_eq!(b.start(), dt(2026, 1, 1));
        assert_eq!(b.end(), dt(2026, 4, 1));
        assert!(PeriodCollection::new().boundaries().is_none());
    }

    #[test]
    fn gaps_between_members_in_ascending_order() {
        let c = PeriodCollection::from_periods(vec![
            march(),
            jan(),
            Period::new(dt(2026, 1, 15), dt(2026, 1, 20)).unwrap(),
        ]);
        let gaps = c.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].start(), dt(2026, 2, 1));
        assert_eq!(gaps[0].end(), dt(2026, 3, 1));
        // Back-to-back members have no gap.
        assert!(PeriodCollection::from_periods(vec![jan(), feb()])
            .gaps()
            .is_empty());
        // Overlapping members merge before gap detection.
        let overlapping = PeriodCollection::from_periods(vec![
            jan(),
            Period::new(dt(2026, 1, 20), dt(2026, 2, 15)).unwrap(),
            march(),
        ]);
        let gaps = overlapping.gaps();
        assert_eq!(gaps.len(), 1);
        assert_eq!(gaps[0].start(), dt(2026, 2, 15));
    }

    #[test]
    fn union_merges_touching_and_overlapping() {
        let c = PeriodCollection::from_periods(vec![march(), feb(), jan()]);
        let merged = c.union();
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].start(), dt(2026, 1, 1));
        assert_eq!(merged[0].end(), dt(2026, 4, 1));
        let disjoint = PeriodCollection::from_periods(vec![march(), jan()]);
        assert_eq!(disjoint.union().len(), 2);
    }

    #[test]
    fn intersect_keeps_only_overlaps() {
        let c = PeriodCollection::from_periods(vec![jan(), feb(), march()]);
        let cut = Period::new(dt(2026, 1, 15), dt(2026, 2, 15)).unwrap();
        let hit = c.intersect(&cut);
        assert_eq!(hit.len(), 2);
        assert_eq!(hit[0].start(), dt(2026, 1, 15));
        assert_eq!(hit[1].end(), dt(2026, 2, 15));
    }

    #[test]
    fn overlap_all_folds_to_common_instant() {
        let c = PeriodCollection::from_periods(vec![
            jan(),
            Period::new(dt(2026, 1, 10), dt(2026, 3, 1)).unwrap(),
            Period::new(dt(2026, 1, 15), dt(2026, 1, 25)).unwrap(),
        ]);
        let all = c.overlap_all();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].start(), dt(2026, 1, 15));
        assert_eq!(all[0].end(), dt(2026, 1, 25));
        assert!(PeriodCollection::from_periods(vec![jan(), feb()])
            .overlap_all()
            .is_empty());
        assert!(PeriodCollection::new().overlap_all().is_empty());
    }

    #[test]
    fn subtract_a_collection() {
        let c = PeriodCollection::from_periods(vec![jan(), feb()]);
        let cut = Period::new(dt(2026, 1, 15), dt(2026, 2, 15)).unwrap();
        let rest = c.subtract(&[cut]);
        assert_eq!(rest.len(), 2);
        assert_eq!(rest[0].end(), dt(2026, 1, 15));
        assert_eq!(rest[1].start(), dt(2026, 2, 15));
        let rest2 = c.subtract_collection(&PeriodCollection::from_periods(vec![cut]));
        assert_eq!(rest2.len(), 2);
    }

    #[test]
    fn invalid_and_empty_members_are_ignored() {
        let bad = Period::new_unchecked(dt(2026, 5, 1), dt(2026, 1, 1));
        let empty = Period::new(dt(2026, 1, 15), dt(2026, 1, 15)).unwrap();
        let c = PeriodCollection::from_periods(vec![bad, empty, jan()]);
        assert_eq!(c.len(), 3);
        assert_eq!(c.union().len(), 1);
        assert_eq!(c.gaps().len(), 0);
        assert!(c.boundaries().is_some());
        assert!(PeriodCollection::from_periods(vec![bad, empty])
            .boundaries()
            .is_none());
        assert!(PeriodCollection::from_periods(vec![bad]).union().is_empty());
    }

    #[test]
    fn map_filter_reduce() {
        let c = PeriodCollection::from_periods(vec![jan(), feb()]);
        let shifted = c.map(|p| p.with_start(p.start() + chrono::Duration::days(1)).unwrap());
        assert_eq!(shifted[0].start(), dt(2026, 1, 2));
        let long = c.filter(|p| p.effective_duration() >= chrono::Duration::days(30));
        assert_eq!(long.len(), 1);
        let total = c.reduce(0, |acc, p| acc + p.effective_duration().num_days());
        assert_eq!(total, 31 + 28);
    }
}
