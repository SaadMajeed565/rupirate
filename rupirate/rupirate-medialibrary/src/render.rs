//! First-frame rendering for PDFs and videos, so they can have image
//! conversions like any other media (upstream renders PDF pages and
//! video frames as thumbnails).
//!
//! Rendering needs external binaries: `pdftoppm` (poppler) for PDFs
//! and `ffmpeg` for videos. Both are invoked directly by path — no
//! shell, no user-controlled arguments — with a 30 second timeout.
//! When a binary is missing or the render fails, the media simply
//! gets no conversions; the attach still succeeds. The rendered frame
//! is a temporary PNG inside the media directory, decoded and then
//! deleted.

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// How long a render may run before it is killed.
const RENDER_TIMEOUT: Duration = Duration::from_secs(30);

/// Wait for `child` up to the render timeout, killing it when it runs
/// over. Returns the exit status, or `None` when the binary could not
/// be spawned (handled by the caller), the wait failed, or the child
/// had to be killed.
///
/// Both renderers run with stdin/stdout/stderr discarded, so no pipe
/// can fill up while polling.
fn run_with_timeout(child: &mut Child) -> Option<std::process::ExitStatus> {
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Some(status),
            Ok(None) => {
                if start.elapsed() > RENDER_TIMEOUT {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            Err(_) => return None,
        }
    }
}

/// Render the first page of a PDF file to PNG bytes, or `None` when
/// `pdftoppm` is missing or the render fails.
fn render_pdf_first_page(pdf_path: &Path, scratch_prefix: &Path) -> Option<Vec<u8>> {
    let mut child = Command::new("pdftoppm")
        .arg("-png")
        .arg("-f")
        .arg("1")
        .arg("-singlefile")
        .arg("-r")
        .arg("150")
        .arg(pdf_path)
        .arg(scratch_prefix)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let status = run_with_timeout(&mut child)?;
    if !status.success() {
        return None;
    }
    let png_path = scratch_prefix.with_extension("png");
    let bytes = std::fs::read(&png_path).ok()?;
    let _ = std::fs::remove_file(&png_path);
    Some(bytes)
}

/// Render one frame of a video file to PNG bytes (one second in, or
/// the first frame when the video is shorter), or `None` when
/// `ffmpeg` is missing or the render fails.
fn render_video_frame(video_path: &Path, png_path: &Path) -> Option<Vec<u8>> {
    for seek in ["1", "0"] {
        let mut child = Command::new("ffmpeg")
            .arg("-y")
            .arg("-v")
            .arg("error")
            .arg("-ss")
            .arg(seek)
            .arg("-i")
            .arg(video_path)
            .arg("-frames:v")
            .arg("1")
            .arg(png_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let status = run_with_timeout(&mut child)?;
        if status.success() {
            if let Ok(bytes) = std::fs::read(png_path) {
                let _ = std::fs::remove_file(png_path);
                if !bytes.is_empty() {
                    return Some(bytes);
                }
            }
        }
    }
    let _ = std::fs::remove_file(png_path);
    None
}

/// Render a preview image for a stored PDF or video file: the first
/// PDF page or a video frame, as PNG bytes. `scratch_prefix` is a
/// path inside the media directory used for the renderer's temporary
/// output (deleted after the read). Returns `None` when the MIME type
/// is not renderable, the renderer binary is missing, or the render
/// fails.
pub fn render_preview(source_path: &Path, mime: &str, scratch_prefix: &Path) -> Option<Vec<u8>> {
    let lower = mime.to_ascii_lowercase();
    if lower == "application/pdf" {
        render_pdf_first_page(source_path, scratch_prefix)
    } else if lower.starts_with("video/") {
        let png_path = scratch_prefix.with_extension("png");
        render_video_frame(source_path, &png_path)
    } else {
        None
    }
}

/// The scratch prefix for a render inside `media_dir`: a dot-prefixed
/// name, so it never collides with a stored file.
pub fn scratch_prefix_for(media_dir: &Path, media_id: i64) -> PathBuf {
    media_dir.join(format!(".render-{media_id}"))
}
