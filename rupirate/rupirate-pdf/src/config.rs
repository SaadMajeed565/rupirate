use laravel::config::Section;

/// Configuration for the pdf package.
#[derive(Clone, Section)]
pub struct PdfConfig {
    /// Path to the headless Chrome/Chromium binary. Empty means
    /// auto-resolve: `BROWSERSHOT_CHROME_BINARY`, then `PATH`, then
    /// well-known install paths (see `rupirate-browsershot`).
    #[env("PDF_CHROME_PATH", default = "")]
    pub chrome_path: String,
    /// Default paper size (`A4`, `Letter`, `Legal`, `A3`, `A5`, ...).
    #[env("PDF_PAPER_SIZE", default = "A4")]
    pub paper_size: String,
    /// Default orientation.
    #[env("PDF_LANDSCAPE", default = false)]
    pub landscape: bool,
    /// Seconds before a render is killed.
    #[env("PDF_TIMEOUT_SECS", default = 30)]
    pub timeout_secs: u64,
    /// Milliseconds of virtual time Chrome waits for JS/network to settle.
    #[env("PDF_VIRTUAL_TIME_BUDGET_MS", default = 5000)]
    pub virtual_time_budget_ms: u64,
    /// Pass `--no-sandbox` to Chrome. Keep this on when the app runs in a
    /// container as root, where Chrome's sandbox cannot start; turn it off
    /// when the sandbox is available. Rendering untrusted HTML with the
    /// sandbox off gives a compromised renderer the app's privileges.
    #[env("PDF_NO_SANDBOX", default = true)]
    pub no_sandbox: bool,
}
