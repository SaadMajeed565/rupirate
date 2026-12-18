use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use rupirate_ffmpeg::Ffmpeg;

static COUNTER: AtomicU64 = AtomicU64::new(0);

pub fn temp_dir(label: &str) -> PathBuf {
    let unique = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "rupirate-ffmpeg-test-{}-{label}-{unique}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// True when the real binaries exist. Tests that need them print a
/// skip line and return, so the suite still passes on a machine
/// without FFmpeg, and the skip is visible in the output.
pub fn binaries_available() -> bool {
    let ffmpeg = Ffmpeg::new();
    let available = ffmpeg.version().is_ok() && ffmpeg.probe_version().is_ok();
    if !available {
        eprintln!("skipping: ffmpeg/ffprobe binaries are not available");
    }
    available
}

/// Generate a small real video with FFmpeg itself: 320x240 test
/// pattern plus a sine tone, `seconds` long.
pub fn generate_video(dir: &Path, seconds: u32) -> PathBuf {
    let path = dir.join("input.mp4");
    let status = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            &format!("testsrc=duration={seconds}:size=320x240:rate=15"),
            "-f",
            "lavfi",
            "-i",
            &format!("sine=frequency=440:duration={seconds}"),
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success(), "generating the test video failed");
    path
}
