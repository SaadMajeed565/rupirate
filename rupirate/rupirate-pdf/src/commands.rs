use laravel::console::Console;
use laravel::container::Inject;
use serde_json::json;

use crate::pdf::{Format, PdfRenderer};

/// Render a PDF from a URL, raw HTML, or a view and write it to a file.
#[laravel::console::command("pdf:make")]
pub async fn make_pdf(
    /// URL to render, raw HTML when --html is passed, or a view name when
    /// --view is passed.
    source: String,
    /// Treat `source` as raw HTML instead of a URL.
    #[arg(long)]
    html: bool,
    /// Treat `source` as a view name instead of a URL.
    #[arg(long)]
    view: bool,
    /// JSON data for the view, e.g. `--data '{"invoice": 42}'`.
    #[arg(long)]
    data: Option<String>,
    /// Output path. Defaults to `output.pdf` in the current directory.
    #[arg(long)]
    output: Option<String>,
    /// Paper size (A0, A1, A2, A3, A4, A5, A6, Legal, Ledger, Letter,
    /// Tabloid).
    #[arg(long)]
    paper_size: Option<String>,
    /// Paper format, same names as --paper-size.
    #[arg(long)]
    format: Option<String>,
    /// Landscape orientation.
    #[arg(long)]
    landscape: bool,
    /// Storage disk to write to instead of the plain filesystem.
    #[arg(long)]
    disk: Option<String>,
    /// Allow private-network URLs (loopback, RFC1918, metadata hosts).
    #[arg(long)]
    allow_private_network: bool,
    console: &mut Console,
    renderer: Inject<PdfRenderer>,
) -> laravel::Result<()> {
    let mut pdf = if view {
        let data = match data {
            Some(data) => serde_json::from_str(&data)
                .map_err(|error| laravel::Error::msg(format!("invalid --data JSON: {error}")))?,
            None => json!({}),
        };
        renderer.view(source, data)
    } else if html {
        renderer.html(source)
    } else {
        renderer.url(source)
    };
    if let Some(size) = paper_size {
        pdf = pdf.paper_size(size);
    }
    if let Some(format) = format {
        let format = Format::from_name(&format)
            .ok_or_else(|| laravel::Error::msg(format!("unknown paper format {format:?}")))?;
        pdf = pdf.format(format);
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

    let unsupported = pdf.unsupported_options();
    if !unsupported.is_empty() {
        console.warn(format!(
            "Note: the Chrome CLI cannot apply: {}. Rendering with Chrome defaults for those.",
            unsupported.join(", ")
        ));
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
