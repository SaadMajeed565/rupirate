//! The Chrome engine: render through headless Chrome via
//! `rupirate-browsershot`.
//!
//! For sources the crate owns (HTML, file, view), paper size,
//! orientation, margins, and header/footer HTML are applied with
//! injected print CSS (`@page` plus fixed-position divs Chrome
//! repeats on every page), because the plain Chrome CLI cannot
//! express them. URL sources are navigated to as-is; page options
//! set explicitly on them were already rejected by validation.
//! Metadata is patched into the finished PDF (see `meta.rs`), with
//! the HTML `<title>` as the title fallback, matching the printpdf
//! engine.

use rupirate_browsershot::Browsershot;

use crate::meta::{apply_metadata, PdfMetadata};
use crate::page_css::{inject as inject_print_css, PrintInjection};
use crate::pdf::{extract_html_title, Pdf, PdfError, PdfSource};

/// HTML the crate owns, ready to hand to Browsershot, or a URL to
/// render. The HTML is kept alongside for the `<title>` fallback.
enum ResolvedSource {
    Html(String),
    Url(String),
}

impl Pdf {
    pub(crate) async fn render_chrome(&self) -> Result<Vec<u8>, PdfError> {
        let (source, html_title) = match &self.source {
            PdfSource::Url(url) => (ResolvedSource::Url(url.clone()), None),
            _ => {
                let html = self.resolve_html()?;
                let title = extract_html_title(&html);
                (ResolvedSource::Html(self.inject_print_css(&html)?), title)
            }
        };
        let shot = self.build_shot(source);
        // Browsershot runs Chrome synchronously; keep it off the
        // async executor thread.
        let bytes = tokio::task::spawn_blocking(move || shot.pdf_bytes())
            .await
            .map_err(|error| {
                PdfError::Io(std::io::Error::other(format!(
                    "render task failed: {error}"
                )))
            })??;
        self.apply_chrome_metadata(bytes, html_title)
    }

    /// Patch metadata into the rendered PDF. Explicit metadata
    /// errors propagate; a title taken only from the HTML `<title>`
    /// fallback is best-effort, so a PDF shape the patcher cannot
    /// handle (xref stream, encryption) still renders instead of
    /// failing a render the caller did not ask to annotate.
    fn apply_chrome_metadata(
        &self,
        bytes: Vec<u8>,
        html_title: Option<String>,
    ) -> Result<Vec<u8>, PdfError> {
        match &self.metadata {
            Some(metadata) => {
                let mut metadata = metadata.clone();
                if metadata.title.is_none() {
                    metadata.title = html_title;
                }
                if metadata.is_empty() {
                    Ok(bytes)
                } else {
                    apply_metadata(&bytes, &metadata)
                }
            }
            None => match html_title {
                Some(title) => {
                    let metadata = PdfMetadata::new().title(title);
                    Ok(apply_metadata(&bytes, &metadata).unwrap_or(bytes))
                }
                None => Ok(bytes),
            },
        }
    }

    /// Inject the `@page` rule and the header/footer divs into
    /// `html`. Header/footer views are rendered first; explicit
    /// HTML wins over a view when both are set.
    fn inject_print_css(&self, html: &str) -> Result<String, PdfError> {
        let header = self.resolve_header_html()?;
        let footer = self.resolve_footer_html()?;
        Ok(inject_print_css(
            html,
            &PrintInjection {
                paper_size: &self.paper_size,
                custom_paper: self.custom_paper,
                landscape: self.landscape,
                margins: self.margins,
                header_html: header.as_deref(),
                footer_html: footer.as_deref(),
            },
        ))
    }

    fn resolve_header_html(&self) -> Result<Option<String>, PdfError> {
        if let Some(html) = &self.header_html {
            return Ok(Some(html.clone()));
        }
        #[cfg(feature = "laravel")]
        if let Some((name, data)) = &self.header_view {
            return Ok(Some(crate::pdf::render_view_source(name, data)?));
        }
        Ok(None)
    }

    fn resolve_footer_html(&self) -> Result<Option<String>, PdfError> {
        if let Some(html) = &self.footer_html {
            return Ok(Some(html.clone()));
        }
        #[cfg(feature = "laravel")]
        if let Some((name, data)) = &self.footer_view {
            return Ok(Some(crate::pdf::render_view_source(name, data)?));
        }
        Ok(None)
    }

    /// Build the Browsershot capture for a resolved source.
    fn build_shot(&self, source: ResolvedSource) -> Browsershot {
        let mut shot = match source {
            ResolvedSource::Html(html) => Browsershot::html(html),
            ResolvedSource::Url(url) => Browsershot::url(url),
        };
        shot = shot
            .chrome_binary(self.resolved_chrome_path())
            .timeout_ms(self.timeout_secs.max(1).saturating_mul(1000))
            .delay_ms(self.virtual_time_budget_ms)
            .no_pdf_header_footer()
            .disable_dev_shm_usage()
            .allow_private_network(self.allow_private_network)
            .allow_file_urls(self.allow_file_urls);
        if self.no_sandbox {
            shot = shot.no_sandbox();
        }
        if let Some(user_agent) = &self.user_agent {
            shot = shot.user_agent(user_agent);
        }
        if let Some(proxy) = &self.proxy_server {
            shot = shot.proxy_server(proxy);
        }
        if !self.block_domains.is_empty() {
            shot = shot.block_domains(self.block_domains.iter().cloned());
        }
        shot
    }

    /// The Chrome binary to run: the explicit path, or the
    /// auto-resolved one when no path is configured.
    fn resolved_chrome_path(&self) -> String {
        if self.chrome_path.is_empty() {
            rupirate_browsershot::resolve_chrome_binary()
                .to_string_lossy()
                .into_owned()
        } else {
            self.chrome_path.clone()
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::pdf::{Margins, Pdf};

    #[tokio::test]
    async fn html_source_gets_print_css_injected() {
        let pdf = Pdf::from_html("<html><head></head><body><p>Hi</p></body></html>")
            .paper_size("Letter")
            .landscape(true)
            .margins(Margins::all(10.0))
            .header_html("<b>Head</b>");
        let html = pdf.resolve_html().unwrap();
        let injected = pdf.inject_print_css(&html).unwrap();
        assert!(injected.contains("@page { size: Letter landscape; margin: 10mm 10mm 10mm 10mm; }"));
        assert!(injected.contains("position: fixed; top: 0;"));
    }
}
