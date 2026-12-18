#[cfg(feature = "laravel")]
use laravel::config::Section;

/// Configuration for the pdf package.
///
/// With the `laravel` feature this is a Laravel Rust config section,
/// read from the environment when the provider's `config` hook runs.
/// Without the feature it is a plain struct: build it directly, or use
/// [`PdfConfig::default`] for the same defaults the environment would
/// give. A plain install has no framework dependency; the provider
/// needs `features = ["laravel"]`.
///
/// Values for the engine that is not selected (for example
/// `chrome_path` while the printpdf engine renders) are ignored;
/// options set explicitly on the [`Pdf`](crate::Pdf) builder for the
/// wrong engine are an error instead. See
/// [`PdfError::UnsupportedForEngine`](crate::PdfError::UnsupportedForEngine).
#[derive(Clone, Debug)]
#[cfg_attr(feature = "laravel", derive(Section))]
pub struct PdfConfig {
    /// Default engine: `chrome` or `printpdf`. Empty means the
    /// default for the compiled features: Chrome when the `chrome`
    /// feature is on, otherwise printpdf. Naming an engine whose
    /// feature is not compiled in is a render-time error, never a
    /// panic.
    #[cfg_attr(feature = "laravel", env("PDF_ENGINE", default = ""))]
    pub engine: String,
    /// Path to the headless Chrome/Chromium binary (chrome engine).
    /// Empty means auto-resolve: `BROWSERSHOT_CHROME_BINARY`, then
    /// `PATH`, then well-known install paths (see
    /// `rupirate-browsershot`).
    #[cfg_attr(feature = "laravel", env("PDF_CHROME_PATH", default = ""))]
    pub chrome_path: String,
    /// Default paper size (`A4`, `Letter`, `Legal`, `A3`, `A5`, ...).
    #[cfg_attr(feature = "laravel", env("PDF_PAPER_SIZE", default = "A4"))]
    pub paper_size: String,
    /// Default orientation: `true` for landscape.
    #[cfg_attr(feature = "laravel", env("PDF_LANDSCAPE", default = false))]
    pub landscape: bool,
    /// Seconds before a Chrome render is killed (chrome engine).
    #[cfg_attr(feature = "laravel", env("PDF_TIMEOUT_SECS", default = 30))]
    pub timeout_secs: u64,
    /// Milliseconds of virtual time Chrome waits for JS/network to
    /// settle (chrome engine).
    #[cfg_attr(feature = "laravel", env("PDF_VIRTUAL_TIME_BUDGET_MS", default = 5000))]
    pub virtual_time_budget_ms: u64,
    /// Pass `--no-sandbox` to Chrome (chrome engine). Keep this on
    /// when the app runs in a container as root, where Chrome's
    /// sandbox cannot start; turn it off when the sandbox is
    /// available. Rendering untrusted HTML with the sandbox off gives
    /// a compromised renderer the app's privileges.
    #[cfg_attr(feature = "laravel", env("PDF_NO_SANDBOX", default = true))]
    pub no_sandbox: bool,
    /// Largest HTML input a render accepts, in bytes. `0` disables
    /// the limit. Bounds memory on both engines.
    #[cfg_attr(feature = "laravel", env("PDF_MAX_HTML_BYTES", default = 10_000_000))]
    pub max_html_bytes: usize,
    /// Default font family for rendered text (printpdf engine).
    /// Empty means printpdf's built-in default (a system font
    /// resolved through fontconfig).
    #[cfg_attr(feature = "laravel", env("PDF_DEFAULT_FONT", default = ""))]
    pub default_font: String,
}

/// The same defaults the `laravel` feature's `Section` derive reads
/// from the environment, for framework-free use. With the feature on,
/// the derive provides `Default` instead, so this impl is gated off
/// to avoid a conflict.
#[cfg(not(feature = "laravel"))]
impl Default for PdfConfig {
    fn default() -> Self {
        Self {
            engine: String::new(),
            chrome_path: String::new(),
            paper_size: "A4".to_string(),
            landscape: false,
            timeout_secs: 30,
            virtual_time_budget_ms: 5000,
            no_sandbox: true,
            max_html_bytes: 10_000_000,
            default_font: String::new(),
        }
    }
}
