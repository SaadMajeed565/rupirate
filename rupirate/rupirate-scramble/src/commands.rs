use std::path::PathBuf;

use laravel::console::{clap, Console};
use laravel::container::Inject;
use laravel::Application;

use crate::Scramble;

/// Export the application's OpenAPI document.
///
/// Writes the JSON to `--output` (default: the configured
/// `SCRAMBLE_OUTPUT`, `openapi.json`), and with `--ui` also writes a
/// `docs.html` next to it that renders the document with Scalar.
#[derive(clap::Parser)]
#[command(name = "scramble:export")]
pub struct Export {
    /// Where to write the OpenAPI document.
    #[arg(long)]
    output: Option<String>,

    /// Also write a `docs.html` next to the JSON that renders it with Scalar.
    #[arg(long)]
    ui: bool,
}

#[laravel::console::command]
impl Export {
    async fn handle(
        self,
        app: &Application,
        console: &mut Console,
        scramble: Inject<Scramble>,
    ) -> laravel::Result<()> {
        let output = self
            .output
            .unwrap_or_else(|| scramble.config().output_path.clone());
        let document = scramble.document(app);
        let json = document.to_json().map_err(|error| {
            laravel::Error::msg(format!("failed to serialize OpenAPI document: {error}"))
        })?;

        let path = PathBuf::from(&output);
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        write_atomically(&path, &format!("{json}\n"))?;
        console.info(format!(
            "Exported {} route{} to `{}`.",
            document.paths.len(),
            if document.paths.len() == 1 { "" } else { "s" },
            path.display()
        ));

        if self.ui {
            let ui_path = path.with_file_name("docs.html");
            let file_name = path
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "openapi.json".to_owned());
            write_atomically(
                &ui_path,
                &crate::ui::docs_page(&file_name, &scramble.config().ui_title),
            )?;
            console.info(format!("Wrote the docs page to `{}`.", ui_path.display()));
        }

        Ok(())
    }
}

/// Write via a sibling temp file and rename, so a reader (or a crash
/// mid-export) never sees a half-written document.
fn write_atomically(path: &std::path::Path, contents: &str) -> laravel::Result<()> {
    use std::io::Write;
    // Unpredictable name + create_new: a pre-planted symlink at a
    // guessable temp path must not redirect the export.
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos())
        .unwrap_or(0);
    let temp = path.with_extension(format!("tmp-{}-{nonce}", std::process::id()));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    let written = file
        .write_all(contents.as_bytes())
        .and_then(|()| file.sync_all());
    drop(file);
    if let Err(error) = written {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    std::fs::rename(&temp, path)?;
    Ok(())
}
