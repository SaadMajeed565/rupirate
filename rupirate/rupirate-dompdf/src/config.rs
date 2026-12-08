use laravel::config::Section;

/// Configuration for the dompdf package.
///
/// Read from the environment when the provider's `config` hook runs.
/// Applications override it in `src/config/` like any other section.
#[derive(Clone, Debug, Section)]
pub struct DompdfConfig {
    /// The default paper size: `a4`, `letter`, `legal`, `a5`, or `a3`.
    #[env("DOMPDF_PAPER", default = "a4")]
    pub paper: String,

    /// The default orientation: `portrait` or `landscape`.
    #[env("DOMPDF_ORIENTATION", default = "portrait")]
    pub orientation: String,

    /// The default font family for rendered text. Empty means printpdf's
    /// built-in default (a system font resolved through fontconfig).
    #[env("DOMPDF_DEFAULT_FONT", default = "")]
    pub default_font: String,

    /// Whether to embed fonts in the PDF. Embedded fonts make the PDF
    /// render the same everywhere; disabling them makes smaller files.
    #[env("DOMPDF_FONT_EMBEDDING", default = true)]
    pub font_embedding: bool,

    /// The largest HTML input `render` accepts, in bytes. Larger inputs
    /// are rejected with an error instead of being rendered, so one huge
    /// request cannot exhaust memory. Set to `0` to disable the limit.
    #[env("DOMPDF_MAX_HTML_BYTES", default = 10_000_000)]
    pub max_html_bytes: usize,
}
