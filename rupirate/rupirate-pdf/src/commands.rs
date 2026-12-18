use laravel::console::Console;
use laravel::container::Inject;
use serde_json::json;

use crate::pdf::{Engine, PdfRenderer};

/// Render a PDF from a URL, raw HTML, a file, or a view and write
/// it to a file.
#[laravel::console::command("pdf:make")]
pub async fn make_pdf(
    /// URL to render, raw HTML when --html is passed, a file path
    /// when --file is passed, or a view name when --view is passed.
    source: String,
    /// Treat `source` as raw HTML instead of a URL.
    #[arg(long)]
    html: bool,
    /// Treat `source` as a view name instead of a URL.
    #[arg(long)]
    view: bool,
    /// Treat `source` as an HTML file path instead of a URL.
    #[arg(long)]
    file: bool,
    /// JSON data for the view, e.g. `--data '{"invoice": 42}'`.
    #[arg(long)]
    data: Option<String>,
    /// Output path. Defaults to `output.pdf` in the current
    /// directory.
    #[arg(long)]
    output: Option<String>,
    /// Engine: `chrome` or `printpdf`. Defaults to the configured
    /// `PDF_ENGINE`, or Chrome when compiled.
    #[arg(long)]
    engine: Option<String>,
    /// Paper size (A0, A1, A2, A3, A4, A5, A6, B4, B5, Executive,
    /// Folio, Legal, Ledger, Letter, Tabloid).
    #[arg(long)]
    paper_size: Option<String>,
    /// Landscape orientation.
    #[arg(long)]
    landscape: bool,
    /// Storage disk to write to instead of the plain filesystem.
    #[arg(long)]
    disk: Option<String>,
    /// Allow private-network URLs (loopback, RFC1918, metadata
    /// hosts). Chrome engine only.
    #[arg(long)]
    allow_private_network: bool,
    console: &mut Console,
    renderer: Inject<PdfRenderer>,
) -> laravel::Result<()> {
    let kinds = [html, view, file].iter().filter(|kind| **kind).count();
    if kinds > 1 {
        return Err(laravel::Error::msg(
            "--html, --view, and --file cannot be combined",
        ));
    }
    if data.is_some() && !view {
        return Err(laravel::Error::msg("--data only applies with --view"));
    }
    let mut pdf = if view {
        let data = match data {
            Some(data) => serde_json::from_str(&data)
                .map_err(|error| laravel::Error::msg(format!("invalid --data JSON: {error}")))?,
            None => json!({}),
        };
        renderer.view(source, data)
    } else if html {
        renderer.html(source)
    } else if file {
        renderer.file(source)
    } else {
        renderer.url(source)
    };
    if let Some(engine) = engine {
        let engine = Engine::from_name(&engine).ok_or_else(|| {
            if Engine::is_known_name(&engine) {
                laravel::Error::msg(format!(
                    "engine {engine:?} is not compiled in; enable its feature on rupirate-pdf"
                ))
            } else {
                laravel::Error::msg(format!(
                    "unknown engine {engine:?}; use \"chrome\" or \"printpdf\""
                ))
            }
        })?;
        pdf = pdf.engine(engine);
    }
    if let Some(size) = paper_size {
        pdf = pdf.paper_size(size);
    }
    if landscape {
        pdf = pdf.landscape(true);
    }
    if let Some(disk) = disk {
        pdf = pdf.disk(disk);
    }
    if allow_private_network {
        pdf = pdf.allow_private_network(true);
    }

    let path = output.unwrap_or_else(|| "output.pdf".to_string());
    match pdf.save(&path).await {
        Ok(written) => {
            console.success(format!("PDF written to {}", written.display()));
            Ok(())
        }
        Err(e) => Err(laravel::Error::msg(e.to_string())),
    }
}
