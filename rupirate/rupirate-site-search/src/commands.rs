use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::crawl::{CrawlConfig, CrawlError, CrawlOutcome, SearchProfile};
use crate::search::SiteSearch;

/// Show how many documents the index holds.
#[laravel::console::command("site-search:stats")]
pub async fn stats(console: &mut Console, search: Inject<SiteSearch>) -> laravel::Result<()> {
    console.line(format!("{} document(s) indexed.", search.len()));
    Ok(())
}

/// Clear the whole index.
#[laravel::console::command("site-search:clear")]
pub async fn clear(console: &mut Console, search: Inject<SiteSearch>) -> laravel::Result<()> {
    search.clear();
    console.success("Site search index cleared.");
    Ok(())
}

/// Save the index to the configured file.
#[laravel::console::command("site-search:save")]
pub async fn save(console: &mut Console, search: Inject<SiteSearch>) -> laravel::Result<()> {
    let path = search.index_path().to_string();
    search
        .save_to_file(&path)
        .map_err(|e| laravel::Error::msg(e.to_string()))?;
    console.success(format!("Index saved to {path}"));
    Ok(())
}

/// Load the index from the configured file.
#[laravel::console::command("site-search:load")]
pub async fn load(console: &mut Console, search: Inject<SiteSearch>) -> laravel::Result<()> {
    let path = search.index_path().to_string();
    search
        .load_from_file(&path)
        .map_err(|e| laravel::Error::msg(e.to_string()))?;
    console.success(format!(
        "Index loaded from {path} ({} documents)",
        search.len()
    ));
    Ok(())
}

/// List saved crawl profiles.
#[laravel::console::command("site-search:profiles")]
pub async fn profiles(console: &mut Console, search: Inject<SiteSearch>) -> laravel::Result<()> {
    let profiles = search.profiles();
    if profiles.is_empty() {
        console.line("No site-search profiles. Create one with site-search:create-profile.");
        return Ok(());
    }
    for profile in profiles {
        console.line(format!(
            "{}: {} ({} page(s) indexed)",
            profile.name,
            profile.url,
            profile.indexed_urls.len()
        ));
    }
    Ok(())
}

/// Save a crawl profile (name + start URL) for later crawls.
///
/// ```console
/// $ laravel site-search:create-profile blog https://example.com/blog
/// Profile `blog` created.
/// ```
#[derive(clap::Parser)]
#[command(name = "site-search:create-profile", about = "Save a crawl profile")]
pub struct CreateProfile {
    /// Profile name: lowercase letters, digits, `-`, `_`, at most 64
    /// characters.
    pub name: String,
    /// Start URL of the site to crawl.
    pub url: String,
}

#[laravel::console::command]
impl CreateProfile {
    async fn handle(
        self,
        console: &mut Console,
        search: Inject<SiteSearch>,
    ) -> laravel::Result<()> {
        let mut profile = SearchProfile::new(&self.name, &self.url)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        profile.crawl.max_pages = search.max_crawl_pages();
        profile.crawl.user_agent = search.crawl_user_agent().to_string();
        search
            .register_profile(profile)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        console.success(format!("Profile `{}` created.", self.name));
        Ok(())
    }
}

/// Crawl a site and index its pages.
///
/// Give a profile name to crawl a saved profile, `--url` to crawl a
/// URL without saving a profile, or neither to crawl every saved
/// profile. When both a profile and `--url` are given, `--url` wins.
/// Crawling is blocking work, so it runs on a blocking thread.
#[derive(clap::Parser)]
#[command(name = "site-search:crawl", about = "Crawl a site and index its pages")]
pub struct CrawlSite {
    /// Profile name to crawl. Without one, every saved profile is crawled.
    pub profile: Option<String>,
    /// Crawl this URL instead of a saved profile.
    #[arg(long)]
    pub url: Option<String>,
    /// Crawl a private/local host (loopback or RFC-1918). Only for a
    /// site you own.
    #[arg(long)]
    pub allow_private_hosts: bool,
}

#[laravel::console::command]
impl CrawlSite {
    async fn handle(
        self,
        console: &mut Console,
        search: Inject<SiteSearch>,
    ) -> laravel::Result<()> {
        let service: SiteSearch = (*search).clone();
        let CrawlSite {
            profile,
            url,
            allow_private_hosts,
        } = self;
        let outcome = tokio::task::spawn_blocking(move || {
            crawl_all(&service, profile, url, allow_private_hosts)
        })
        .await
        .map_err(|e| laravel::Error::msg(format!("crawl task failed: {e}")))?;
        for (label, outcome) in outcome {
            match outcome {
                Ok(outcome) => console.line(format!(
                    "{label}: crawled {} page(s), indexed {}, skipped {}, failed {} ({})",
                    outcome.pages_crawled,
                    outcome.pages_indexed,
                    outcome.pages_skipped,
                    outcome.pages_failed,
                    outcome.finish_reason,
                )),
                Err(error) => {
                    return Err(laravel::Error::msg(format!("{label}: {error}")));
                }
            }
        }
        console.success("Crawl finished.");
        Ok(())
    }
}

fn crawl_all(
    search: &SiteSearch,
    profile: Option<String>,
    url: Option<String>,
    allow_private_hosts: bool,
) -> Vec<(String, Result<CrawlOutcome, CrawlError>)> {
    if let Some(url) = &url {
        let outcome = (|| {
            let mut config = CrawlConfig::new(url)?;
            config.max_pages = search.max_crawl_pages();
            config.user_agent = search.crawl_user_agent().to_string();
            config.allow_private_hosts = allow_private_hosts;
            search.crawl(&config)
        })();
        return vec![(url.clone(), outcome)];
    }
    if let Some(name) = &profile {
        let outcome = search.crawl_profile(name);
        return vec![(name.clone(), outcome)];
    }
    let profiles = search.profiles();
    if profiles.is_empty() {
        return vec![(
            "site-search:crawl".to_string(),
            Err(CrawlError::InvalidUrl(
                "no saved profiles: pass a profile name, --url, or create a profile first"
                    .to_string(),
            )),
        )];
    }
    profiles
        .iter()
        .map(|profile| {
            let outcome = search.crawl_profile(&profile.name);
            (profile.name.clone(), outcome)
        })
        .collect()
}
