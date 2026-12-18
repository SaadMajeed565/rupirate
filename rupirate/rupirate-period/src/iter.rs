use chrono::{DateTime, Utc};

use crate::{Period, Precision};

/// Iterator over the instants of a period at its precision.
///
/// See [`Period::iter`].
#[derive(Debug, Clone)]
pub struct PeriodIter {
    pub(crate) current: DateTime<Utc>,
    pub(crate) end: DateTime<Utc>,
    pub(crate) precision: Precision,
}

impl Iterator for PeriodIter {
    type Item = DateTime<Utc>;

    fn next(&mut self) -> Option<DateTime<Utc>> {
        if self.current >= self.end {
            return None;
        }
        let cur = self.current;
        match self.precision.add_one(cur) {
            Some(next) => self.current = next,
            // Overflow: yield this last instant, then stop.
            None => self.current = self.end,
        }
        Some(cur)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        let remaining = self.precision.units_between(self.current, self.end);
        if remaining < 0 {
            (0, Some(0))
        } else if remaining as u64 > usize::MAX as u64 {
            (usize::MAX, None)
        } else {
            (remaining as usize, Some(remaining as usize))
        }
    }
}

impl IntoIterator for &Period {
    type Item = DateTime<Utc>;
    type IntoIter = PeriodIter;

    fn into_iter(self) -> PeriodIter {
        self.iter()
    }
}

impl std::iter::FusedIterator for PeriodIter {}
