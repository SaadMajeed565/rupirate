use laravel::console::Console;
use laravel::container::Inject;

use super::config::OgImageConfig;
use super::OgImage;
use crate::{Format, TextAlign};

/// Generate an Open Graph image and write it to a file.
#[laravel::console::command("og-image:generate")]
pub async fn generate(
    /// The title text drawn on the image.
    title: String,
    /// Optional subtitle drawn under the title.
    #[arg(long)]
    subtitle: Option<String>,
    /// Output path. Defaults to `og-image.png` in the current directory.
    /// With `--cached`, ignored: the image goes to the cache directory.
    #[arg(long)]
    output: Option<String>,
    /// Background color as #rrggbb.
    #[arg(long)]
    background: Option<String>,
    /// Background image path, cover-fitted and darkened.
    #[arg(long)]
    background_image: Option<String>,
    /// Render SVG instead of PNG.
    #[arg(long)]
    svg: bool,
    /// Output format: `png`, `jpg`, `webp`, or `svg`.
    #[arg(long)]
    format: Option<String>,
    /// JPEG quality, 1-100.
    #[arg(long)]
    quality: Option<u8>,
    /// Image width in pixels.
    #[arg(long)]
    width: Option<u32>,
    /// Image height in pixels.
    #[arg(long)]
    height: Option<u32>,
    /// Text alignment: `left`, `center`, or `right`.
    #[arg(long)]
    align: Option<String>,
    /// Write into the cache directory under the content-hash filename
    /// (the same file `GET /og-image/{file}` serves) instead of `--output`.
    #[arg(long)]
    cached: bool,
    console: &mut Console,
    og: Inject<OgImage>,
    config: Inject<OgImageConfig>,
) -> laravel::Result<()> {
    let mut image = (*og).clone().title(title);
    if let Some(subtitle) = subtitle {
        image = image.subtitle(subtitle);
    }
    if let Some(background) = background {
        image = image
            .background(&background)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
    }
    if let Some(background_image) = background_image {
        image = image.background_image(background_image);
    }
    if let Some(format) = format {
        // The preset's allowlist, not `Format::from_name`:
        // `--format gif` is an error, as it was before the merge.
        let parsed = match format.to_ascii_lowercase().as_str() {
            "png" => Format::Png,
            "jpg" | "jpeg" => Format::Jpeg { quality: 90 },
            "webp" => Format::WebP,
            "svg" => Format::Svg,
            other => {
                return Err(laravel::Error::msg(format!(
                    "unsupported image format: {other}"
                )))
            }
        };
        image = image.format(parsed);
    } else if svg {
        image = image.format(Format::Svg);
    }
    if let Some(quality) = quality {
        // Quality lives in `Format::Jpeg { quality }` now: it
        // folds into a JPEG format and is dropped otherwise.
        let format = image.get_format().with_quality(quality.clamp(1, 100));
        image = image.format(format);
    }
    if let Some(width) = width {
        image = image.width(width);
    }
    if let Some(height) = height {
        image = image.height(height);
    }
    if let Some(align) = align {
        let parsed = TextAlign::from_name(&align)
            .ok_or_else(|| laravel::Error::msg(format!("invalid text alignment: {align}")))?;
        image = image.align(parsed);
    }

    if cached {
        let path = image
            .generate_cached(&config.cache_path)
            .map_err(|e| laravel::Error::msg(e.to_string()))?;
        console.success(format!(
            "OG image cached at {} (served at /og-image/{})",
            path.display(),
            path.file_name().unwrap_or_default().to_string_lossy()
        ));
        return Ok(());
    }

    let extension = image.get_format().extension();
    let path = output.unwrap_or_else(|| format!("og-image.{extension}"));

    match image.save(&path) {
        Ok(written) => {
            console.success(format!("OG image written to {}", written.display()));
            Ok(())
        }
        Err(e) => Err(laravel::Error::msg(e.to_string())),
    }
}

/// Clear cached OG images from the cache directory.
///
/// Only the package's own cache files are removed — `<sha256>.<ext>`
/// images and `<sha256>.json` specs. Anything else in the directory is
/// left alone.
#[laravel::console::command("og-image:clear")]
pub async fn clear(console: &mut Console, config: Inject<OgImageConfig>) -> laravel::Result<()> {
    let dir = std::path::Path::new(&config.cache_path);
    let mut removed = 0usize;
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if is_cache_file_name(&name) && std::fs::remove_file(entry.path()).is_ok() {
                removed += 1;
            }
        }
    }
    console.success(format!("Removed {removed} cached OG image(s)."));
    Ok(())
}

/// True for `<64 lowercase hex>.<ext>` and `<64 lowercase hex>.json`.
fn is_cache_file_name(name: &str) -> bool {
    let Some((hash, ext)) = name.rsplit_once('.') else {
        return false;
    };
    if hash.len() != 64
        || !hash
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c))
    {
        return false;
    }
    matches!(ext, "png" | "jpg" | "jpeg" | "webp" | "svg" | "json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_cache_files_are_clearable() {
        let hash = "c".repeat(64);
        assert!(is_cache_file_name(&format!("{hash}.png")));
        assert!(is_cache_file_name(&format!("{hash}.jpg")));
        assert!(is_cache_file_name(&format!("{hash}.webp")));
        assert!(is_cache_file_name(&format!("{hash}.svg")));
        assert!(is_cache_file_name(&format!("{hash}.json")));
        assert!(!is_cache_file_name(&format!("{hash}.gif")));
        assert!(!is_cache_file_name(&format!("{hash}.txt")));
        assert!(!is_cache_file_name("keep-me.png"));
        assert!(!is_cache_file_name(&format!("{}.png", "C".repeat(64))));
        assert!(!is_cache_file_name("../og.png"));
        assert!(!is_cache_file_name("og.png"));
    }

    #[test]
    fn align_from_name_parses() {
        assert_eq!(TextAlign::from_name("left"), Some(TextAlign::Left));
        assert_eq!(TextAlign::from_name("RIGHT"), Some(TextAlign::Right));
        assert_eq!(TextAlign::from_name("centre"), Some(TextAlign::Center));
        assert_eq!(TextAlign::from_name("middle"), None);
    }
}
