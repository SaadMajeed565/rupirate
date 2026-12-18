use laravel::console::{clap, Console};
use laravel::container::Inject;

use crate::library::MediaLibrary;

/// Re-generate image conversions for every stored media file.
#[laravel::console::command("media:regenerate")]
pub async fn regenerate(
    console: &mut Console,
    library: Inject<MediaLibrary>,
) -> laravel::Result<()> {
    let count = library.conversion_regenerator().all().await?;
    console.line(format!("Regenerated {count} conversions."));
    Ok(())
}

/// Delete every media row and its files.
///
/// Destructive: without `--force` the command refuses to run (H1).
/// Only the directories of rows in the `media` table are removed;
/// unrelated files in the disk root are left alone, and the root
/// directory itself is removed only when it ends up empty.
#[derive(clap::Parser)]
#[command(name = "media:clear", about = "Delete every media row and its files")]
pub struct ClearMedia {
    /// Delete all media without asking. Required: without it the
    /// command refuses to run.
    #[arg(long)]
    pub force: bool,
}

#[laravel::console::command]
impl ClearMedia {
    async fn handle(
        self,
        console: &mut Console,
        library: Inject<MediaLibrary>,
    ) -> laravel::Result<()> {
        if !self.force {
            return Err(laravel::Error::msg(
                "refusing to delete all media without --force: run `media:clear --force` to confirm",
            ));
        }
        let count = library.editor().clear_all().await?;
        console.line(format!("Deleted {count} media files."));
        Ok(())
    }
}
