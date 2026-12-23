use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};

use crate::config::SiteSearchConfig;
use crate::crawl::{CrawlConfig, CrawlError, CrawlOutcome, SearchProfile};
use crate::html::escape_html;

/// A searchable document: a page, a post, a product — anything with a
/// title, body text, and a URL.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Document {
    /// Stable id, e.g. `post-42` or the page URL.
    pub id: String,
    /// Title — matches here score higher.
    pub title: String,
    /// Body text.
    pub content: String,
    /// URL to link to.
    pub url: String,
    /// Free-form kind, e.g. `post`, `page`, `product`.
    pub kind: String,
    /// Short description, e.g. a page's meta description. Indexed at
    /// content weight. Empty unless set.
    #[serde(default)]
    pub description: String,
    /// Headings and the text under them, for section links and
    /// heading-weighted matches. Empty unless set.
    #[serde(default)]
    pub entries: Vec<SectionEntry>,
    /// Custom properties, e.g. `author` or `section`. Stored as-is and
    /// returned with the document; never indexed.
    #[serde(default)]
    pub extra: HashMap<String, serde_json::Value>,
    /// Last-modified stamp, e.g. from a page's `Last-Modified` header.
    /// Empty unless set.
    #[serde(default)]
    pub date_modified: Option<String>,
}

impl Document {
    /// A document with an empty `kind`, no description, no entries, no
    /// extra properties, and no modified date.
    pub fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        content: impl Into<String>,
        url: impl Into<String>,
    ) -> Self {
        Self {
            id: id.into(),
            title: title.into(),
            content: content.into(),
            url: url.into(),
            kind: String::new(),
            description: String::new(),
            entries: Vec::new(),
            extra: HashMap::new(),
            date_modified: None,
        }
    }

    /// Set the document kind.
    pub fn kind(mut self, kind: impl Into<String>) -> Self {
        self.kind = kind.into();
        self
    }

    /// Set the description.
    pub fn description(mut self, description: impl Into<String>) -> Self {
        self.description = description.into();
        self
    }

    /// Add one heading entry.
    pub fn entry(mut self, entry: SectionEntry) -> Self {
        self.entries.push(entry);
        self
    }

    /// Set a custom property. The value is stored as JSON, so any
    /// serializable value works.
    pub fn extra(mut self, key: impl Into<String>, value: impl Serialize) -> Self {
        if let Ok(value) = serde_json::to_value(value) {
            self.extra.insert(key.into(), value);
        }
        self
    }

    /// Set the last-modified stamp.
    pub fn date_modified(mut self, date_modified: impl Into<String>) -> Self {
        self.date_modified = Some(date_modified.into());
        self
    }
}

/// One heading and the text under it, until the next heading. The
/// `anchor` is the heading's `id`, or a slug of its text, and powers
/// section deep links (`url#anchor`).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SectionEntry {
    pub anchor: String,
    /// Heading level: 1 for `<h1>`, 2 for `<h2>`, and so on.
    pub level: u8,
    pub heading: String,
    /// Text under the heading, until the next heading.
    #[serde(default)]
    pub text: String,
}

impl SectionEntry {
    pub fn new(anchor: impl Into<String>, level: u8, heading: impl Into<String>) -> Self {
        Self {
            anchor: anchor.into(),
            level,
            heading: heading.into(),
            text: String::new(),
        }
    }

    /// Set the text under the heading.
    pub fn text(mut self, text: impl Into<String>) -> Self {
        self.text = text.into();
        self
    }
}

/// Anything that can be turned into an indexable [`Document`]: a
/// crawled page, a static file, a record that is not a framework
/// model. For searching your own models, prefer the framework's
/// built-in model search (`laravel::search`), which syncs with model
/// writes and has database/Meilisearch/Typesense engines; this crate
/// is for crawled pages and other non-model content.
///
/// Renamed from `Searchable`, which collided with the framework's
/// `laravel::search::Searchable` trait.
pub trait Indexable {
    /// The document this record should be searchable as.
    fn search_document(&self) -> Document;
}

/// Deprecated name for [`Indexable`]; it collided with the framework's
/// `laravel::search::Searchable`.
#[deprecated(
    since = "0.3.0",
    note = "renamed to Indexable; Searchable is the framework's model-search trait"
)]
pub use self::Indexable as Searchable;

/// One search hit, with its relevance score and snippets.
#[derive(Clone, Debug, Serialize)]
pub struct SearchResult {
    pub document: Document,
    pub score: u32,
    /// Plain-text excerpt around the first match (up to 40 words).
    pub snippet: String,
    /// The same excerpt as safe HTML: text is escaped, matches are
    /// wrapped in `<em>`. Render it unescaped; never escape it again.
    pub highlighted_snippet: String,
    /// Anchor of the first section that contains a query term, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
}

impl SearchResult {
    /// The document URL, with a `#anchor` fragment when a matching
    /// section was found.
    pub fn url_with_anchor(&self) -> String {
        match &self.anchor {
            Some(anchor) => format!("{}#{anchor}", self.document.url),
            None => self.document.url.clone(),
        }
    }
}

/// One page of search results.
#[derive(Clone, Debug, Serialize)]
pub struct SearchPage {
    pub hits: Vec<SearchResult>,
    /// Total matches across all pages.
    pub total: usize,
    /// The page number these hits came from (1-based).
    pub page: usize,
    pub per_page: usize,
    /// `true` when another page follows.
    pub has_more: bool,
}

/// Common English stopwords, skipped when indexing and searching.
pub const STOPWORDS: &[&str] = &[
    "a", "an", "the", "and", "or", "but", "of", "to", "in", "on", "for", "with", "at", "by",
    "from", "is", "are", "was", "were", "be", "been", "it", "its", "this", "that", "these",
    "those", "as", "if", "then", "than", "so", "such", "no", "not", "do", "does", "did", "can",
    "could", "will", "would", "should", "i", "you", "he", "she", "we", "they", "my", "your", "his",
    "her", "our", "their",
];

/// Split text into lowercase terms, dropping stopwords and short terms.
pub fn tokenize(text: &str, min_term_length: usize) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(|word| word.to_lowercase())
        .filter(|word| word.chars().count() >= min_term_length)
        .filter(|word| !STOPWORDS.contains(&word.as_str()))
        .collect()
}

/// How many times one term may count in one field of one document.
/// Without a cap, a keyword-stuffed page outranks every honest page.
const MAX_OCCURRENCES_PER_TERM: u32 = 10;

/// How many distinct query terms a search accepts. Extra terms are
/// ignored, so a pasted paragraph cannot blow up the posting lists.
const MAX_QUERY_TERMS: usize = 32;

/// Most documents scored for one query. A term matching the whole
/// index must not make scoring/sorting cost unbounded; results
/// beyond this are not ranked (materialization is separately
/// limited to the requested page/limit).
const MAX_SCORED_DOCS: usize = 10_000;

/// Words in a snippet, centred on the first match.
const SNIPPET_WORDS: usize = 40;

#[derive(Debug, Default, Serialize, Deserialize)]
struct IndexData {
    documents: HashMap<String, Document>,
    /// term -> doc id -> occurrences (title occurrences are stored
    /// separately so they can be boosted at search time).
    title_terms: HashMap<String, HashMap<String, u32>>,
    content_terms: HashMap<String, HashMap<String, u32>>,
    /// doc id -> (title terms, content terms) it contributed, so
    /// removing or re-indexing a document touches only its own terms
    /// instead of scanning every posting list in the index.
    #[serde(default)]
    doc_terms: HashMap<String, (Vec<String>, Vec<String>)>,
}

/// In-memory inverted index over [`Document`]s.
///
/// Cloneable and cheap to share: clones point at the same index.
#[derive(Clone, Debug, Default)]
pub struct SiteSearch {
    index: Arc<RwLock<IndexData>>,
    title_boost: u32,
    results_limit: usize,
    min_term_length: usize,
    index_path: String,
    profiles: Arc<RwLock<HashMap<String, SearchProfile>>>,
    profiles_path: String,
    max_crawl_pages: usize,
    crawl_user_agent: String,
}

impl SiteSearch {
    /// Defaults: title boost 3, 10 results, min term length 2, at most
    /// 10,000 pages per crawl.
    pub fn new() -> Self {
        Self {
            index: Arc::new(RwLock::new(IndexData::default())),
            title_boost: 3,
            results_limit: 10,
            min_term_length: 2,
            index_path: "storage/app/site-search-index.json".to_string(),
            profiles: Arc::new(RwLock::new(HashMap::new())),
            profiles_path: "storage/app/site-search-profiles.json".to_string(),
            max_crawl_pages: 10_000,
            crawl_user_agent: "rupirate-site-search".to_string(),
        }
    }

    /// Build from the package config section. Saved profiles are loaded
    /// from the profiles file when it exists; a missing or unreadable
    /// file just means no saved profiles.
    pub fn from_config(config: &SiteSearchConfig) -> Self {
        let search = Self {
            index: Arc::new(RwLock::new(IndexData::default())),
            title_boost: config.title_boost.clamp(1, 100),
            results_limit: config.results_limit.clamp(1, 1000),
            min_term_length: config.min_term_length.clamp(1, 32),
            index_path: config.index_path.clone(),
            profiles: Arc::new(RwLock::new(HashMap::new())),
            profiles_path: config.profiles_path.clone(),
            max_crawl_pages: config.max_crawl_pages.clamp(1, 100_000),
            crawl_user_agent: config.crawl_user_agent.clone(),
        };
        let _ = search.load_profiles();
        search
    }

    /// How much more a title match is worth than a content match.
    pub fn title_boost(&self) -> u32 {
        self.title_boost
    }

    /// Maximum results a search returns.
    pub fn results_limit(&self) -> usize {
        self.results_limit
    }

    /// Default index file path.
    pub fn index_path(&self) -> &str {
        &self.index_path
    }

    /// Default profiles file path.
    pub fn profiles_path(&self) -> &str {
        &self.profiles_path
    }

    /// Maximum pages one crawl fetches.
    pub fn max_crawl_pages(&self) -> usize {
        self.max_crawl_pages
    }

    /// User-Agent sent by crawls.
    pub fn crawl_user_agent(&self) -> &str {
        &self.crawl_user_agent
    }

    /// Index (or re-index) one document, replacing any previous version.
    pub fn index(&self, document: Document) {
        self.index_items(std::iter::once(document));
    }

    /// Index many documents.
    pub fn index_items(&self, documents: impl IntoIterator<Item = Document>) {
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        for mut document in documents {
            // Bound what one document can hold, so a hostile or broken
            // page cannot bloat the index or every result that clones
            // it. Crawled pages are already far below these caps.
            document.id = truncate_chars(&document.id, 1024);
            document.kind = truncate_chars(&document.kind, 256);
            document.date_modified = document
                .date_modified
                .map(|value| truncate_chars(&value, 128));
            document.title = truncate_chars(&document.title, 1000);
            document.content = truncate_chars(&document.content, 200_000);
            document.description = truncate_chars(&document.description, 2000);
            document.entries.truncate(500);
            for entry in &mut document.entries {
                entry.heading = truncate_chars(&entry.heading, 1000);
                entry.text = truncate_chars(&entry.text, 10_000);
                entry.anchor = sanitize_anchor(&entry.anchor);
            }
            if document.extra.len() > 100 {
                let keys: Vec<String> = document.extra.keys().skip(100).cloned().collect();
                for key in keys {
                    document.extra.remove(&key);
                }
            }
            // Bound extra by serialized size too: 100 keys each holding
            // a megabyte string would be cloned into every result.
            {
                let mut budget = 65_536usize;
                document.extra.retain(|key, value| {
                    let size =
                        key.len() + serde_json::to_string(value).map_or(usize::MAX, |s| s.len());
                    if size > budget {
                        return false;
                    }
                    budget -= size;
                    true
                });
            }
            document.url = sanitize_url(&document.url);
            self.remove_from(&mut index, &document.id);
            let mut title_terms_seen: Vec<String> = Vec::new();
            let mut title_seen_set: HashSet<String> = HashSet::new();
            let mut content_terms_seen: Vec<String> = Vec::new();
            let mut content_seen_set: HashSet<String> = HashSet::new();
            let mut title_text = document.title.clone();
            for entry in &document.entries {
                title_text.push(' ');
                title_text.push_str(&entry.heading);
            }
            for term in tokenize(&title_text, self.min_term_length) {
                if title_seen_set.insert(term.clone()) {
                    title_terms_seen.push(term.clone());
                }
                let count = index
                    .title_terms
                    .entry(term)
                    .or_default()
                    .entry(document.id.clone())
                    .or_default();
                if *count < MAX_OCCURRENCES_PER_TERM {
                    *count += 1;
                }
            }
            let mut content_text = document.content.clone();
            if !document.description.is_empty() {
                content_text.push(' ');
                content_text.push_str(&document.description);
            }
            for entry in &document.entries {
                if !entry.text.is_empty() {
                    content_text.push(' ');
                    content_text.push_str(&entry.text);
                }
            }
            for term in tokenize(&content_text, self.min_term_length) {
                if content_seen_set.insert(term.clone()) {
                    content_terms_seen.push(term.clone());
                }
                let count = index
                    .content_terms
                    .entry(term)
                    .or_default()
                    .entry(document.id.clone())
                    .or_default();
                if *count < MAX_OCCURRENCES_PER_TERM {
                    *count += 1;
                }
            }
            index
                .doc_terms
                .insert(document.id.clone(), (title_terms_seen, content_terms_seen));
            index.documents.insert(document.id.clone(), document);
        }
    }

    /// Index anything implementing [`Indexable`].
    pub fn index_indexable(&self, items: impl IntoIterator<Item = impl Indexable>) {
        self.index_items(items.into_iter().map(|item| item.search_document()));
    }

    #[deprecated(since = "0.3.0", note = "renamed to index_indexable")]
    pub fn index_searchable(&self, items: impl IntoIterator<Item = impl Indexable>) {
        self.index_indexable(items)
    }

    /// Remove a document from the index. Returns `true` when it existed.
    pub fn remove(&self, id: &str) -> bool {
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        self.remove_from(&mut index, id)
    }

    fn remove_from(&self, index: &mut IndexData, id: &str) -> bool {
        let existed = index.documents.remove(id).is_some();
        if let Some((title_terms, content_terms)) = index.doc_terms.remove(id) {
            for term in title_terms {
                if let Some(postings) = index.title_terms.get_mut(&term) {
                    postings.remove(id);
                    if postings.is_empty() {
                        index.title_terms.remove(&term);
                    }
                }
            }
            for term in content_terms {
                if let Some(postings) = index.content_terms.get_mut(&term) {
                    postings.remove(id);
                    if postings.is_empty() {
                        index.content_terms.remove(&term);
                    }
                }
            }
        }
        existed
    }

    /// Remove every document.
    pub fn clear(&self) {
        let mut index = self.index.write().unwrap_or_else(|e| e.into_inner());
        *index = IndexData::default();
    }

    /// Number of indexed documents.
    pub fn len(&self) -> usize {
        self.index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .documents
            .len()
    }

    /// `true` when the index holds no documents.
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Fetch one indexed document by id.
    pub fn get(&self, id: &str) -> Option<Document> {
        self.index
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .documents
            .get(id)
            .cloned()
    }

    /// Search, best matches first. Terms are ANDed: every term must
    /// appear in a document (in title or content) for it to match.
    pub fn search(&self, query: &str) -> Vec<SearchResult> {
        self.search_limited(query, self.results_limit)
    }

    /// Search, with an explicit result limit.
    pub fn search_limited(&self, query: &str, limit: usize) -> Vec<SearchResult> {
        let (ranked, terms) = self.ranked_ids(query, None);
        // Same bound as the configured results limit: an explicit
        // huge limit must not materialize the whole index.
        let limit = limit.min(1000);
        self.materialize(&ranked[..ranked.len().min(limit)], &terms)
    }

    /// Search, limited to one kind.
    pub fn search_kind(&self, query: &str, kind: &str) -> Vec<SearchResult> {
        let (ranked, terms) = self.ranked_ids(query, Some(kind));
        self.materialize(&ranked[..ranked.len().min(self.results_limit)], &terms)
    }

    /// Search one page of results. `page` is 1-based; `per_page` is
    /// clamped to 1..=100.
    pub fn search_paged(&self, query: &str, page: usize, per_page: usize) -> SearchPage {
        self.search_paged_kind(query, None, page, per_page)
    }

    /// Search one page of results, limited to one kind.
    pub fn search_paged_kind(
        &self,
        query: &str,
        kind: Option<&str>,
        page: usize,
        per_page: usize,
    ) -> SearchPage {
        let page = page.max(1);
        let per_page = per_page.clamp(1, 100);
        let (ranked, terms) = self.ranked_ids(query, kind);
        let total = ranked.len();
        let start = (page - 1).saturating_mul(per_page);
        // Only the requested page is materialized: snippets and
        // document clones for every match would make a popular query
        // cost as much as the whole index.
        let slice = if start >= total {
            &[][..]
        } else {
            &ranked[start..total.min(start + per_page)]
        };
        let hits = self.materialize(slice, &terms);
        let has_more = start.saturating_add(hits.len()) < total;
        SearchPage {
            hits,
            total,
            page,
            per_page,
            has_more,
        }
    }

    /// Ranked results for a query, optionally limited to one kind.
    /// Terms are deduplicated and capped at [`MAX_QUERY_TERMS`]. This
    /// materializes every match; prefer `search`, `search_limited`, or
    /// `search_paged` for user-facing queries.
    pub fn search_ranked(&self, query: &str, kind: Option<&str>) -> Vec<SearchResult> {
        let (ranked, terms) = self.ranked_ids(query, kind);
        self.materialize(&ranked, &terms)
    }

    /// Matching document ids with scores, best first, plus the query
    /// terms snippets need. No documents are cloned here.
    fn ranked_ids(&self, query: &str, kind: Option<&str>) -> (Vec<(String, u32)>, Vec<String>) {
        let mut terms: Vec<String> = Vec::new();
        let mut seen_terms: HashSet<String> = HashSet::new();
        // Cap scanned query bytes: tokenizing a multi-megabyte query
        // to keep 32 terms is a CPU/allocation DoS on a public API.
        let mut query_end = query.len().min(65_536);
        while query_end > 0 && !query.is_char_boundary(query_end) {
            query_end -= 1;
        }
        let query = &query[..query_end];
        for term in tokenize(query, self.min_term_length) {
            if seen_terms.insert(term.clone()) {
                terms.push(term);
            }
            if terms.len() >= MAX_QUERY_TERMS {
                break;
            }
        }
        if terms.is_empty() {
            return (Vec::new(), terms);
        }
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        let mut scores: HashMap<String, u32> = HashMap::new();
        let mut matched_terms: HashMap<String, usize> = HashMap::new();
        for term in &terms {
            let mut seen: HashSet<String> = HashSet::new();
            if let Some(postings) = index.title_terms.get(term) {
                for (id, count) in postings {
                    if scores.len() >= MAX_SCORED_DOCS && !scores.contains_key(id) {
                        continue;
                    }
                    let entry = scores.entry(id.clone()).or_default();
                    *entry = entry.saturating_add(count.saturating_mul(self.title_boost));
                    seen.insert(id.clone());
                }
            }
            if let Some(postings) = index.content_terms.get(term) {
                for (id, count) in postings {
                    if scores.len() >= MAX_SCORED_DOCS && !scores.contains_key(id) {
                        continue;
                    }
                    let entry = scores.entry(id.clone()).or_default();
                    *entry = entry.saturating_add(*count);
                    seen.insert(id.clone());
                }
            }
            for id in seen {
                *matched_terms.entry(id).or_default() += 1;
            }
        }
        let mut ranked: Vec<(String, u32)> = scores
            .into_iter()
            .filter(|(id, _)| matched_terms.get(id).copied().unwrap_or(0) >= terms.len())
            .filter(|(id, _)| {
                kind.map(|kind| {
                    index
                        .documents
                        .get(id)
                        .map(|document| document.kind == kind)
                        .unwrap_or(false)
                })
                .unwrap_or(true)
            })
            .collect();
        // Best score first; ties broken by title for determinism.
        ranked.sort_by(|a, b| {
            b.1.cmp(&a.1).then_with(|| {
                let title = |id: &str| {
                    index
                        .documents
                        .get(id)
                        .map(|document| document.title.as_str())
                        .unwrap_or("")
                };
                title(&a.0).cmp(title(&b.0))
            })
        });
        (ranked, terms)
    }

    /// Turn ranked ids into results with snippets.
    fn materialize(&self, ranked: &[(String, u32)], terms: &[String]) -> Vec<SearchResult> {
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        ranked
            .iter()
            .filter_map(|(id, score)| {
                index.documents.get(id).map(|document| {
                    let snippet = make_snippet(document, terms);
                    let highlighted_snippet = highlight_snippet(&snippet, terms);
                    let anchor = document
                        .entries
                        .iter()
                        .find(|entry| {
                            let haystack = format!("{} {}", entry.heading, entry.text);
                            terms
                                .iter()
                                .any(|term| haystack.to_lowercase().contains(term.as_str()))
                        })
                        .map(|entry| entry.anchor.clone());
                    SearchResult {
                        document: document.clone(),
                        score: *score,
                        snippet,
                        highlighted_snippet,
                        anchor,
                    }
                })
            })
            .collect()
    }

    /// Save the index (documents only) as JSON.
    pub fn save_to_file(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        let index = self.index.read().unwrap_or_else(|e| e.into_inner());
        let docs: Vec<&Document> = index.documents.values().collect();
        let json = serde_json::to_string_pretty(&docs).map_err(std::io::Error::other)?;
        if let Some(parent) = path.as_ref().parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        write_atomically(path.as_ref(), &json)
    }

    /// Load documents from a file written by [`Self::save_to_file`] and
    /// index them (replacing the current index).
    pub fn load_from_file(&self, path: impl AsRef<Path>) -> std::io::Result<()> {
        if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > 64 * 1024 * 1024 {
            return Err(std::io::Error::other(
                "site search index file is larger than 64 MiB",
            ));
        }
        let json = std::fs::read_to_string(path)?;
        let mut docs: Vec<Document> = serde_json::from_str(&json).map_err(std::io::Error::other)?;
        docs.truncate(100_000);
        self.clear();
        self.index_items(docs);
        Ok(())
    }

    /// Crawl a site and index its pages. Pages are staged first: on
    /// any crawl error the old index is left untouched. On success,
    /// pages the site no longer serves are removed.
    pub fn crawl(&self, config: &CrawlConfig) -> Result<CrawlOutcome, CrawlError> {
        crate::crawl::crawl_into(self, config, None)
    }

    /// Crawl a saved profile by name.
    pub fn crawl_profile(&self, name: &str) -> Result<CrawlOutcome, CrawlError> {
        let profile = self
            .profile(name)
            .ok_or_else(|| CrawlError::ProfileNotFound(name.to_string()))?;
        crate::crawl::crawl_into(self, &profile.crawl, Some(&profile.name))
    }

    /// Saved crawl profiles, grouped: `search.profiles_api().register(..)`.
    pub fn profiles_api(&self) -> Profiles<'_> {
        Profiles { search: self }
    }

    /// Save a profile (and persist all profiles to the profiles file).
    /// The name must be a lowercase slug: `[a-z0-9][a-z0-9_-]*`,
    /// at most 64 characters.
    pub fn register_profile(&self, profile: SearchProfile) -> Result<(), CrawlError> {
        crate::crawl::validate_profile_name(&profile.name)?;
        {
            let mut profiles = self.profiles.write().unwrap_or_else(|e| e.into_inner());
            profiles.insert(profile.name.clone(), profile);
        }
        self.save_profiles()?;
        Ok(())
    }

    /// Remove a saved profile. Returns `true` when it existed. The
    /// profile's indexed pages stay in the index; re-crawl or
    /// `site-search:clear` to drop them.
    pub fn remove_profile(&self, name: &str) -> Result<bool, CrawlError> {
        let removed = {
            let mut profiles = self.profiles.write().unwrap_or_else(|e| e.into_inner());
            profiles.remove(name).is_some()
        };
        if removed {
            self.save_profiles()?;
        }
        Ok(removed)
    }

    /// One saved profile by name.
    pub fn profile(&self, name: &str) -> Option<SearchProfile> {
        self.profiles
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(name)
            .cloned()
    }

    /// All saved profiles, ordered by name.
    pub fn profiles(&self) -> Vec<SearchProfile> {
        let mut profiles: Vec<SearchProfile> = self
            .profiles
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .cloned()
            .collect();
        profiles.sort_by(|a, b| a.name.cmp(&b.name));
        profiles
    }

    /// Load saved profiles from the profiles file, replacing the ones
    /// in memory. A missing file loads nothing.
    pub fn load_profiles(&self) -> std::io::Result<()> {
        let path = self.profiles_path.clone();
        if !Path::new(&path).exists() {
            return Ok(());
        }
        let profiles = crate::crawl::load_profiles_file(&path)?;
        let mut stored = self.profiles.write().unwrap_or_else(|e| e.into_inner());
        *stored = profiles;
        Ok(())
    }

    /// Persist all saved profiles to the profiles file.
    pub fn save_profiles(&self) -> std::io::Result<()> {
        let profiles = self.profiles.read().unwrap_or_else(|e| e.into_inner());
        let json = serde_json::to_string_pretty(&*profiles).map_err(std::io::Error::other)?;
        let path = self.profiles_path.clone();
        if let Some(parent) = Path::new(&path).parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        write_atomically(Path::new(&path), &json)
    }

    pub(crate) fn apply_crawl_result(
        &self,
        profile_name: Option<&str>,
        documents: Vec<Document>,
        indexed_urls: Vec<String>,
    ) {
        if let Some(name) = profile_name {
            let stale: Vec<String> = {
                let profiles = self.profiles.read().unwrap_or_else(|e| e.into_inner());
                match profiles.get(name) {
                    Some(profile) => {
                        let fresh: HashSet<&str> =
                            indexed_urls.iter().map(|url| url.as_str()).collect();
                        profile
                            .indexed_urls
                            .iter()
                            .filter(|url| !fresh.contains(url.as_str()))
                            .cloned()
                            .collect()
                    }
                    None => Vec::new(),
                }
            };
            for url in stale {
                self.remove(&url);
            }
            {
                let mut profiles = self.profiles.write().unwrap_or_else(|e| e.into_inner());
                if let Some(profile) = profiles.get_mut(name) {
                    profile.indexed_urls = indexed_urls;
                }
            }
            // A failed persist must not fail the crawl: the in-memory
            // profile already holds the new URL list.
            let _ = self.save_profiles();
        }
        self.index_items(documents);
    }
}

/// Saved crawl profiles as one concept. Every method delegates to the
/// flat `SiteSearch` method of the same meaning.
#[derive(Debug, Clone, Copy)]
pub struct Profiles<'a> {
    search: &'a SiteSearch,
}

impl Profiles<'_> {
    pub fn register(&self, profile: SearchProfile) -> Result<(), CrawlError> {
        self.search.register_profile(profile)
    }
    pub fn remove(&self, name: &str) -> Result<bool, CrawlError> {
        self.search.remove_profile(name)
    }
    pub fn get(&self, name: &str) -> Option<SearchProfile> {
        self.search.profile(name)
    }
    pub fn all(&self) -> Vec<SearchProfile> {
        self.search.profiles()
    }
    pub fn crawl(&self, name: &str) -> Result<CrawlOutcome, CrawlError> {
        self.search.crawl_profile(name)
    }
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if text.chars().count() <= max_chars {
        text.to_string()
    } else {
        text.chars().take(max_chars).collect()
    }
}

/// A document URL safe to render as a link: http(s) or relative.
/// Anything else (`javascript:`, `data:`, control characters) becomes
/// `#`, so a crawled or hand-indexed URL cannot become script when a
/// template renders `url_with_anchor()` into an `href`.
fn sanitize_url(url: &str) -> String {
    let trimmed = url.trim();
    if trimmed.is_empty()
        || trimmed.len() > 4096
        || trimmed
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | '`' | '\\'))
        // Protocol-relative and backslash spellings leave the site
        // when rendered into an href, whatever the scheme check says.
        || trimmed.starts_with("//")
        || trimmed.starts_with("/\\")
    {
        return "#".to_string();
    }
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("https://")
        || lower.starts_with("http://")
        || trimmed.starts_with('/')
        || trimmed.starts_with('#')
        || !trimmed.contains(':')
    {
        trimmed.to_string()
    } else {
        "#".to_string()
    }
}

/// An anchor safe to append after `#`: fragment characters only.
fn sanitize_anchor(anchor: &str) -> String {
    anchor
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '~'))
        .take(255)
        .collect()
}

/// Write via a sibling temp file and rename, so a crash mid-save
/// never leaves a half-written index or profiles file.
fn write_atomically(path: &Path, contents: &str) -> std::io::Result<()> {
    let temp = path.with_extension("tmp");
    std::fs::write(&temp, contents)?;
    std::fs::rename(&temp, path)
}

/// Build a plain-text excerpt around the first query term in the
/// document content (or description, when the content has none).
/// Word-based, so multi-byte characters can never misalign a slice.
fn make_snippet(document: &Document, terms: &[String]) -> String {
    let source = if document.content.is_empty() {
        document.description.as_str()
    } else {
        document.content.as_str()
    };
    if source.is_empty() {
        return String::new();
    }
    let words: Vec<&str> = source.split_whitespace().collect();
    let first_match = words.iter().position(|word| {
        let lower = word.to_lowercase();
        terms.iter().any(|term| lower.contains(term.as_str()))
    });
    let start = match first_match {
        Some(at) => at.saturating_sub(SNIPPET_WORDS / 2),
        None => 0,
    };
    let snippet = words
        .iter()
        .skip(start)
        .take(SNIPPET_WORDS)
        .copied()
        .collect::<Vec<_>>()
        .join(" ");
    // One enormous "word" must not become an enormous snippet.
    truncate_chars(&snippet, 1000)
}

/// Highlight query terms in a plain-text snippet: escape the text,
/// then wrap each match in `<em>`. Matching is case-insensitive.
/// Char-based, so lowercasing can never misalign a byte slice
/// (`İ` lowercases to two chars, for example).
fn highlight_snippet(snippet: &str, terms: &[String]) -> String {
    if snippet.is_empty() || terms.is_empty() {
        return escape_html(snippet);
    }
    // Lowercased chars, one per source char position where possible:
    // `to_lowercase` can yield several chars, so keep a parallel map
    // from lower-char index back to source char index.
    let mut lower_chars: Vec<char> = Vec::new();
    let mut lower_to_source: Vec<usize> = Vec::new();
    for (source_idx, c) in snippet.chars().enumerate() {
        for lower in c.to_lowercase() {
            lower_chars.push(lower);
            lower_to_source.push(source_idx);
        }
    }
    let term_chars: Vec<Vec<char>> = terms.iter().map(|t| t.chars().collect()).collect();
    // Match spans as (source char start, source char end), exclusive.
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for term in &term_chars {
        if term.is_empty() {
            continue;
        }
        let mut from = 0;
        while from + term.len() <= lower_chars.len() {
            if lower_chars[from..from + term.len()] == term[..] {
                let start = lower_to_source[from];
                let end_source = lower_to_source[from + term.len() - 1] + 1;
                spans.push((start, end_source));
                from += term.len();
            } else {
                from += 1;
            }
        }
    }
    if spans.is_empty() {
        return escape_html(snippet);
    }
    spans.sort_unstable();
    let source_chars: Vec<char> = snippet.chars().collect();
    let mut out = String::with_capacity(snippet.len() + spans.len() * 9);
    let mut cursor = 0;
    for (start, end) in spans {
        if start < cursor {
            continue;
        }
        for c in &source_chars[cursor..start] {
            push_escaped_char(&mut out, *c);
        }
        out.push_str("<em>");
        for c in &source_chars[start..end] {
            push_escaped_char(&mut out, *c);
        }
        out.push_str("</em>");
        cursor = end;
    }
    for c in &source_chars[cursor..] {
        push_escaped_char(&mut out, *c);
    }
    out
}

fn push_escaped_char(out: &mut String, c: char) {
    match c {
        '&' => out.push_str("&amp;"),
        '<' => out.push_str("&lt;"),
        '>' => out.push_str("&gt;"),
        '"' => out.push_str("&quot;"),
        '\'' => out.push_str("&#39;"),
        _ => out.push(c),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn search() -> SiteSearch {
        let search = SiteSearch::new();
        search.index(Document::new(
            "1",
            "Rust basics",
            "Learn the Rust language from scratch.",
            "/rust",
        ));
        search.index(Document::new(
            "2",
            "Laravel Rust",
            "Laravel, now in Rust, with routing.",
            "/laravel",
        ));
        search.index(Document::new(
            "3",
            "Cooking",
            "Rustic bread recipes and Rust ovens.",
            "/cooking",
        ));
        search
    }

    #[test]
    fn tokenize_drops_stopwords_and_short_terms() {
        assert_eq!(
            tokenize("The quick brown fox", 2),
            vec!["quick", "brown", "fox"]
        );
        assert_eq!(tokenize("a I x", 2), Vec::<String>::new());
    }

    #[test]
    fn title_matches_rank_above_content_matches() {
        let results = search().search("rust");
        // "Rust basics" (title) and "Laravel Rust" (title) beat "Cooking"
        // (content only).
        assert_eq!(results.len(), 3);
        assert!(results[2].document.id == "3");
        assert!(results[0].score > results[2].score);
    }

    #[test]
    fn terms_are_anded() {
        let results = search().search("rust laravel");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].document.id, "2");
    }

    #[test]
    fn remove_and_reindex_work() {
        let search = search();
        assert!(search.remove("2"));
        assert!(!search.remove("2"));
        assert_eq!(search.search("laravel").len(), 0);
        search.index(Document::new(
            "2",
            "Laravel Rust",
            "Back again.",
            "/laravel",
        ));
        assert_eq!(search.search("laravel").len(), 1);
    }

    #[test]
    fn save_and_load_round_trip() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-site-search-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("index.json");
        let search = search();
        search.save_to_file(&path).unwrap();
        let loaded = SiteSearch::new();
        loaded.load_from_file(&path).unwrap();
        assert_eq!(loaded.len(), 3);
        assert_eq!(loaded.search("rust").len(), 3);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn repeated_terms_do_not_inflate_scores_or_match_twice() {
        let search = search();
        let once = search.search("rust");
        let twice = search.search("rust rust rust");
        assert_eq!(once.len(), twice.len());
        assert_eq!(once[0].score, twice[0].score);
    }

    #[test]
    fn too_many_terms_are_capped() {
        let search = SiteSearch::new();
        let all_terms = (0..40)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        search.index(Document::new("all", "All", &all_terms, "/all"));
        // Missing a term inside the 32-term cap: no match.
        let missing_early = (0..40)
            .filter(|i| *i != 5)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        search.index(Document::new("early", "Early", &missing_early, "/early"));
        // Missing only a term past the cap: still matches.
        let missing_late = (0..40)
            .filter(|i| *i != 35)
            .map(|i| format!("word{i}"))
            .collect::<Vec<_>>()
            .join(" ");
        search.index(Document::new("late", "Late", &missing_late, "/late"));
        let results = search.search(&all_terms);
        assert_eq!(results.len(), 2);
        assert!(results.iter().any(|hit| hit.document.id == "all"));
        assert!(results.iter().any(|hit| hit.document.id == "late"));
    }

    #[test]
    fn keyword_stuffing_is_capped() {
        let search = SiteSearch::new();
        search.index(Document::new(
            "stuffed",
            "rust",
            "rust ".repeat(100).as_str(),
            "/stuffed",
        ));
        search.index(Document::new("plain", "rust guide", "rust once", "/plain"));
        let results = search.search("rust");
        let stuffed = results
            .iter()
            .find(|hit| hit.document.id == "stuffed")
            .unwrap();
        // Title (1 x 3) + content capped at 10 = 13, not 103.
        assert_eq!(stuffed.score, 13);
    }

    #[test]
    fn snippets_highlight_and_escape() {
        let search = SiteSearch::new();
        search.index(Document::new(
            "1",
            "Guide",
            "Beware <script>alert(1)</script> and learn rust here.",
            "/guide",
        ));
        let results = search.search("rust");
        assert_eq!(results.len(), 1);
        assert!(results[0].snippet.contains("rust"));
        assert!(results[0].highlighted_snippet.contains("<em>rust</em>"));
        assert!(!results[0].highlighted_snippet.contains("<script>"));
        assert!(results[0].highlighted_snippet.contains("&lt;script&gt;"));
    }

    #[test]
    fn snippets_survive_multibyte_text_before_the_match() {
        let search = SiteSearch::new();
        search.index(Document::new(
            "1",
            "Guide",
            "İstanbul guide ☕ with café words, then rust at the end.",
            "/guide",
        ));
        let results = search.search("rust");
        assert_eq!(results.len(), 1);
        assert!(results[0].snippet.contains("rust"));
        assert!(results[0].highlighted_snippet.contains("<em>rust</em>"));
    }

    #[test]
    fn pagination_counts_and_slices() {
        let search = SiteSearch::new();
        for i in 0..25 {
            search.index(Document::new(
                format!("doc-{i:02}"),
                format!("Rust guide {i:02}"),
                "rust content",
                format!("/doc-{i}"),
            ));
        }
        let page1 = search.search_paged("rust", 1, 10);
        assert_eq!(page1.total, 25);
        assert_eq!(page1.hits.len(), 10);
        assert!(page1.has_more);
        let page3 = search.search_paged("rust", 3, 10);
        assert_eq!(page3.hits.len(), 5);
        assert!(!page3.has_more);
        let page9 = search.search_paged("rust", 9, 10);
        assert_eq!(page9.hits.len(), 0);
        assert_eq!(page9.total, 25);
    }

    #[test]
    fn kind_filter_limits_results() {
        let search = SiteSearch::new();
        search.index(Document::new("1", "Rust post", "rust", "/a").kind("post"));
        search.index(Document::new("2", "Rust page", "rust", "/b").kind("page"));
        assert_eq!(search.search_kind("rust", "post").len(), 1);
        assert_eq!(search.search_kind("rust", "post")[0].document.id, "1");
        assert_eq!(search.search_kind("rust", "missing").len(), 0);
    }

    #[test]
    fn entries_are_heading_weighted_and_anchor_links_work() {
        let search = SiteSearch::new();
        search.index(
            Document::new("1", "Guide", "intro text", "/guide")
                .entry(SectionEntry::new("install", 2, "Installation").text("run the installer")),
        );
        let results = search.search("installer");
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].anchor.as_deref(), Some("install"));
        assert_eq!(results[0].url_with_anchor(), "/guide#install");
        // The heading itself matches at title weight.
        let heading_hits = search.search("installation");
        assert_eq!(heading_hits.len(), 1);
        assert!(heading_hits[0].score > 1);
    }

    #[test]
    fn extra_properties_round_trip_through_save_and_load() {
        let dir =
            std::env::temp_dir().join(format!("rupirate-site-search-extra-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("index.json");
        let search = SiteSearch::new();
        search.index(
            Document::new("1", "Post", "rust content", "/post")
                .kind("post")
                .description("A post about rust.")
                .extra("author", "Ada")
                .extra("words", 42),
        );
        search.save_to_file(&path).unwrap();
        let loaded = SiteSearch::new();
        loaded.load_from_file(&path).unwrap();
        let doc = loaded.get("1").unwrap();
        assert_eq!(doc.extra.get("author").unwrap().as_str(), Some("Ada"));
        assert_eq!(doc.extra.get("words").unwrap().as_u64(), Some(42));
        assert_eq!(doc.description, "A post about rust.");
        assert_eq!(loaded.search("rust").len(), 1);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
