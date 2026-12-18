//! Crawl queues: the pending URLs, and what has been processed.
//!
//! The crawler ships with [`ArrayCrawlQueue`], an in-memory queue.
//! Bring your own queue to crawl across requests: run one crawl
//! with a per-execution limit, keep the queue, and run the next
//! crawl with the same queue to resume where the last one stopped.

use crate::CrawlUrl;
use std::collections::{HashSet, VecDeque};

/// A queue of URLs waiting to be crawled. Implement this to persist
/// the queue (a database, Redis, a file) and resume crawls.
///
/// The queue owns deduplication: a URL that is already pending or
/// already processed must never be queued again.
pub trait CrawlQueue: Send {
    /// Add `item` to the pending queue, unless it is already pending
    /// or already processed.
    fn push(&mut self, item: CrawlUrl);
    /// Take the next pending URL (FIFO), or `None` when empty.
    fn pop(&mut self) -> Option<CrawlUrl>;
    /// Put a previously popped URL back on the pending queue, at
    /// the front, e.g. when a crawl stops before processing it. The
    /// URL stays in the seen set, so it is not duplicated.
    fn requeue(&mut self, item: CrawlUrl);
    /// How many URLs are pending.
    fn pending_count(&self) -> usize;
    /// Whether the pending queue is empty.
    fn is_empty(&self) -> bool {
        self.pending_count() == 0
    }
    /// Whether `url` is already pending or already processed.
    fn contains(&self, url: &str) -> bool;
    /// Record that `url` has been processed (fetched or failed).
    fn mark_processed(&mut self, url: &str);
    /// How many URLs have been processed.
    fn processed_count(&self) -> usize;
    /// The pending URLs, for persisting the queue between runs.
    fn snapshot(&self) -> Vec<CrawlUrl>;
    /// URLs already processed, for persisting the queue between
    /// runs. Together with [`CrawlQueue::snapshot`] this is everything
    /// a fresh queue needs to resume without re-crawling.
    fn processed_urls(&self) -> Vec<String>;
    /// Replace the pending queue and the processed set, e.g. after
    /// loading them from storage.
    fn restore(&mut self, pending: Vec<CrawlUrl>, processed: Vec<String>);
}

/// Drop the fragment from a URL string, for the seen-set.
pub(crate) fn normalize_url(url: &str) -> &str {
    match url.find('#') {
        Some(idx) => &url[..idx],
        None => url,
    }
}

/// An in-memory crawl queue: a FIFO of pending URLs plus the set of
/// URLs already seen (pending or processed).
#[derive(Debug, Clone, Default)]
pub struct ArrayCrawlQueue {
    pending: VecDeque<CrawlUrl>,
    seen: HashSet<String>,
    processed: HashSet<String>,
}

impl ArrayCrawlQueue {
    /// An empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// A queue pre-filled with `pending` URLs (none processed yet).
    pub fn from_items(items: Vec<CrawlUrl>) -> Self {
        let mut queue = Self::new();
        queue.restore(items, vec![]);
        queue
    }
}

impl CrawlQueue for ArrayCrawlQueue {
    fn push(&mut self, item: CrawlUrl) {
        if self.seen.insert(normalize_url(&item.url).to_string()) {
            self.pending.push_back(item);
        }
    }

    fn pop(&mut self) -> Option<CrawlUrl> {
        self.pending.pop_front()
    }

    fn requeue(&mut self, item: CrawlUrl) {
        self.pending.push_front(item);
    }

    fn pending_count(&self) -> usize {
        self.pending.len()
    }

    fn contains(&self, url: &str) -> bool {
        self.seen.contains(normalize_url(url))
    }

    fn mark_processed(&mut self, url: &str) {
        self.processed.insert(normalize_url(url).to_string());
    }

    fn processed_count(&self) -> usize {
        self.processed.len()
    }

    fn snapshot(&self) -> Vec<CrawlUrl> {
        self.pending.iter().cloned().collect()
    }

    fn processed_urls(&self) -> Vec<String> {
        self.processed.iter().cloned().collect()
    }

    fn restore(&mut self, pending: Vec<CrawlUrl>, processed: Vec<String>) {
        self.pending.clear();
        self.seen.clear();
        self.processed.clear();
        for url in processed {
            let url = normalize_url(&url).to_string();
            self.seen.insert(url.clone());
            self.processed.insert(url);
        }
        for item in pending {
            // Restored state is caller-supplied and may contain
            // duplicates or URLs already processed; the queue's
            // deduplication invariant must hold either way.
            if self.seen.insert(normalize_url(&item.url).to_string()) {
                self.pending.push_back(item);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ResourceType;

    fn item(url: &str) -> CrawlUrl {
        CrawlUrl::new(url, 0)
    }

    #[test]
    fn push_deduplicates_and_pop_is_fifo() {
        let mut queue = ArrayCrawlQueue::new();
        queue.push(item("https://example.com/a"));
        queue.push(item("https://example.com/a"));
        queue.push(item("https://example.com/a#frag"));
        queue.push(item("https://example.com/b"));
        assert_eq!(queue.pending_count(), 2);
        assert!(queue.contains("https://example.com/a"));
        assert!(queue.contains("https://example.com/a#other-frag"));
        assert_eq!(queue.pop().unwrap().url, "https://example.com/a");
        assert_eq!(queue.pop().unwrap().url, "https://example.com/b");
        assert!(queue.pop().is_none());
    }

    #[test]
    fn requeue_puts_the_url_back_at_the_front() {
        let mut queue = ArrayCrawlQueue::new();
        queue.push(item("https://example.com/a"));
        queue.push(item("https://example.com/b"));
        let first = queue.pop().unwrap();
        queue.requeue(first);
        assert_eq!(queue.pending_count(), 2);
        assert_eq!(queue.pop().unwrap().url, "https://example.com/a");
        assert_eq!(queue.pop().unwrap().url, "https://example.com/b");
    }

    #[test]
    fn processed_urls_are_never_requeued() {
        let mut queue = ArrayCrawlQueue::new();
        queue.push(item("https://example.com/a"));
        let first = queue.pop().unwrap();
        queue.mark_processed(&first.url);
        assert_eq!(queue.processed_count(), 1);
        queue.push(item("https://example.com/a"));
        assert_eq!(queue.pending_count(), 0);
    }

    #[test]
    fn snapshot_and_restore_round_trip() {
        let mut queue = ArrayCrawlQueue::new();
        queue.push(item("https://example.com/a"));
        queue.push(item("https://example.com/b"));
        queue.push(item("https://example.com/c"));
        let done = queue.pop().unwrap();
        queue.mark_processed(&done.url);
        let pending = queue.snapshot();
        let processed = queue.processed_urls();
        assert_eq!(pending.len(), 2);
        assert_eq!(processed, vec!["https://example.com/a".to_string()]);

        let mut restored = ArrayCrawlQueue::new();
        restored.restore(pending, processed);
        assert_eq!(restored.pending_count(), 2);
        assert_eq!(restored.processed_count(), 1);
        assert!(restored.contains("https://example.com/a"));
        restored.push(item("https://example.com/a"));
        assert_eq!(restored.pending_count(), 2);
        let _ = ResourceType::Link;
    }
}
