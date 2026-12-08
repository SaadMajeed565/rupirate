use laravel::console::Console;
use laravel::container::Inject;

use crate::crawler::SitemapGenerator;
use crate::sitemap::Sitemap;

/// Generate the sitemap XML file.
#[laravel::console::command("sitemap:generate")]
pub async fn generate(
    /// Output path. Defaults to the configured path.
    #[arg(long)]
    output: Option<String>,
    /// Crawl the site first, then generate from the pages found.
    #[arg(long)]
    crawl: bool,
    /// Maximum pages the crawler visits (overrides the configured
    /// maximum).
    #[arg(long)]
    max_pages: Option<usize>,
    /// Sort the URLs alphabetically before writing.
    #[arg(long)]
    sort: bool,
    console: &mut Console,
    sitemap: Inject<Sitemap>,
) -> laravel::Result<()> {
    if crawl {
        let mut generator = SitemapGenerator::from_sitemap((*sitemap).clone());
        if let Some(max_pages) = max_pages {
            generator = generator.set_maximum_crawl_count(max_pages);
        }
        let report = generator.crawl().await;
        console.line(format!(
            "Crawled {} page(s), found {} URL(s), {} failed, {} skipped by robots.txt.",
            report.visited, report.found, report.failed, report.skipped_robots
        ));
    }
    if sort {
        sitemap.sort_mut();
    }
    let path = sitemap
        .save(output.as_deref())
        .map_err(|e| laravel::Error::msg(e.to_string()))?;
    console.success(format!(
        "Sitemap written to {} ({} URL(s))",
        path.display(),
        sitemap.len()
    ));
    Ok(())
}
