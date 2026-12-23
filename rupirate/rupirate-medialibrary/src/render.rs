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
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

/// Largest rendered preview read back into memory. A crafted PDF
/// page or video frame at huge dimensions must not expand into an
/// unbounded PNG read; the decode step caps at 64 MiB as well.
const MAX_RENDER_BYTES: u64 = 64 * 1024 * 1024;

/// Read a rendered PNG with a size cap, refusing a symlinked scratch
/// file (a pre-planted link must not redirect the read, and the
/// renderer must not have written through it either — see
/// `render_preview`), and delete it afterwards either way.
fn read_rendered(png_path: &Path) -> Option<Vec<u8>> {
    let is_symlink = png_path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false);
    if is_symlink {
        let _ = std::fs::remove_file(png_path);
        return None;
    }
    let too_large = std::fs::metadata(png_path)
        .map(|m| m.len() > MAX_RENDER_BYTES)
        .unwrap_or(true);
    if too_large {
        let _ = std::fs::remove_file(png_path);
        return None;
    }
    // Bounded on the stream too: the file can grow between the
    // metadata check and the read.
    let bytes = std::fs::File::open(png_path).ok().and_then(|file| {
        use std::io::Read;
        let mut bytes = Vec::new();
        file.take(MAX_RENDER_BYTES + 1)
            .read_to_end(&mut bytes)
            .ok()?;
        if bytes.len() as u64 > MAX_RENDER_BYTES {
            None
        } else {
            Some(bytes)
        }
    });
    let _ = std::fs::remove_file(png_path);
    bytes
}

/// Kill a timed-out renderer and everything it spawned (own
/// process group on Unix; child only elsewhere).
fn kill_process_tree(child: &mut Child) {
    #[cfg(unix)]
    {
        extern "C" {
            fn kill(pid: i32, sig: i32) -> i32;
        }
        const SIGKILL: i32 = 9;
        // SAFETY: plain syscall with integer arguments; a group
        // that already exited just returns an error, ignored here.
        let rc = unsafe { kill(-(child.id() as i32), SIGKILL) };
        if rc == 0 {
            return;
        }
    }
    let _ = child.kill();
}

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
                    kill_process_tree(child);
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
    let mut command = Command::new("pdftoppm");
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    let mut child = command
        .arg("-png")
        .arg("-f")
        .arg("1")
        .arg("-singlefile")
        // Cap the rendered size: a PDF page can declare enormous
        // dimensions, and at a fixed DPI that is an enormous PNG.
        .arg("-scale-to")
        .arg("1920")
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
    read_rendered(&png_path)
}

/// Render one frame of a video file to PNG bytes (one second in, or
/// the first frame when the video is shorter), or `None` when
/// `ffmpeg` is missing or the render fails.
fn render_video_frame(video_path: &Path, png_path: &Path) -> Option<Vec<u8>> {
    for seek in ["1", "0"] {
        let mut command = Command::new("ffmpeg");
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let mut child = command
            // The input is one local file: playlists and segment
            // references inside a crafted container must not turn
            // the renderer into a network or file reader.
            .arg("-protocol_whitelist")
            .arg("file")
            .arg("-threads")
            .arg("1")
            .arg("-y")
            .arg("-v")
            .arg("error")
            .arg("-ss")
            .arg(seek)
            .arg("-i")
            .arg(video_path)
            .arg("-frames:v")
            .arg("1")
            // Cap the frame size like the PDF path.
            .arg("-vf")
            .arg("scale='min(1920,iw)':-2")
            .arg(png_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .ok()?;
        let status = run_with_timeout(&mut child)?;
        if status.success() {
            if let Some(bytes) = read_rendered(png_path) {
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
    // Judge the type itself, not its parameters
    // (`application/pdf; name=x.pdf` is still a PDF).
    let base = mime
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    // Absolute paths only: a relative path starting with `-` would
    // be parsed as a renderer flag, and a relative source resolves
    // against whatever the process working directory happens to be.
    let source_path = source_path.canonicalize().ok()?;
    let scratch_prefix = absolute_scratch_prefix(scratch_prefix);
    // Refuse a pre-planted symlink at the scratch output: both
    // renderers write that path, and writing through a link would
    // overwrite the link's target.
    let png_path = scratch_prefix.with_extension("png");
    if png_path
        .symlink_metadata()
        .map(|m| m.file_type().is_symlink())
        .unwrap_or(false)
    {
        return None;
    }
    if base == "application/pdf" {
        render_pdf_first_page(&source_path, &scratch_prefix)
    } else if base.starts_with("video/") {
        render_video_frame(&source_path, &png_path)
    } else {
        None
    }
}

/// Make a scratch prefix absolute by canonicalizing its parent
/// directory (the media directory, which exists by render time).
/// Falls back to the path as given when the parent cannot be
/// canonicalized.
fn absolute_scratch_prefix(scratch_prefix: &Path) -> PathBuf {
    let Some(parent) = scratch_prefix.parent() else {
        return scratch_prefix.to_path_buf();
    };
    let Some(name) = scratch_prefix.file_name() else {
        return scratch_prefix.to_path_buf();
    };
    match parent.canonicalize() {
        Ok(parent) => parent.join(name),
        Err(_) => scratch_prefix.to_path_buf(),
    }
}

/// The scratch prefix for a render inside `media_dir`: a dot-prefixed
/// name, so it never collides with a stored file, unique per call
/// (process id + counter) so concurrent renders of the same media
/// cannot overwrite or delete each other's scratch file.
pub fn scratch_prefix_for(media_dir: &Path, media_id: i64) -> PathBuf {
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    media_dir.join(format!(".render-{media_id}-{}-{n}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scratch_prefixes_are_unique_per_call() {
        let dir = Path::new("/tmp/media/1");
        assert_ne!(scratch_prefix_for(dir, 1), scratch_prefix_for(dir, 1));
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_scratch_output_is_refused() {
        let base =
            std::env::temp_dir().join(format!("rupirate-render-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let source = base.join("report.pdf");
        std::fs::write(&source, b"%PDF-1.4 fake").unwrap();
        let victim = base.join("victim.txt");
        std::fs::write(&victim, b"keep me").unwrap();
        let scratch = base.join(".render-1");
        std::os::unix::fs::symlink(&victim, scratch.with_extension("png")).unwrap();
        assert!(render_preview(&source, "application/pdf", &scratch).is_none());
        assert_eq!(std::fs::read(&victim).unwrap(), b"keep me");
        let _ = std::fs::remove_dir_all(&base);
    }
}
