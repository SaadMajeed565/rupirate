//! Group E security-audit PoCs (2026-12-23): each test failed
//! before its fix and stays as the regression test.
#![cfg(all(feature = "optimize", feature = "text", feature = "og"))]

use std::path::{Path, PathBuf};

use rupirate_image::og::OgImage;
use rupirate_image::optimize::{Optimizer, OptimizerChain};
use rupirate_image::{Font, Format};

const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00, 0x00, 0x90, 0x77, 0x53,
    0xDE, 0x00, 0x00, 0x00, 0x0C, 0x49, 0x44, 0x41, 0x54, 0x08, 0xD7, 0x63, 0xF8, 0xFF, 0xFF, 0x3F,
    0x00, 0x05, 0xFE, 0x02, 0xFE, 0xDC, 0xCC, 0x59, 0xE7, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn temp_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "rupirate-image-audit-{name}-{}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[cfg(unix)]
fn write_script(dir: &Path, name: &str, body: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let path = dir.join(name);
    std::fs::write(&path, body).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
#[cfg(unix)]
fn optimizer_output_flood_is_not_retained() {
    // A buggy/malicious optimizer emitting megabytes of stderr must
    // not have it all retained in memory, the report, and the logs.
    let dir = temp_dir("flood");
    let script = write_script(
        &dir,
        "flood.sh",
        "#!/bin/sh\nhead -c 4194304 /dev/zero | tr '\\0' 'x' >&2\nexit 1\n",
    );
    let image = dir.join("a.png");
    std::fs::write(&image, TINY_PNG).unwrap();
    let report = OptimizerChain::empty()
        .add_optimizer(Optimizer::new("flood", script.to_str().unwrap()).for_formats([Format::Png]))
        .optimize(&image)
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(report.failed.len(), 1);
    assert!(
        report.failed[0].error.len() < 200_000,
        "retained {} bytes of optimizer stderr",
        report.failed[0].error.len()
    );
}

#[test]
#[cfg(unix)]
fn optimize_to_hardlink_of_input_does_not_destroy_it() {
    // same_file compared spellings/canonical paths, not inodes: a
    // hardlink destination was fs::copy-ed onto itself, truncating
    // the source before reading it.
    let dir = temp_dir("hardlink");
    let input = dir.join("input.png");
    let output = dir.join("output.png");
    std::fs::write(&input, TINY_PNG).unwrap();
    std::fs::hard_link(&input, &output).unwrap();
    let chain = OptimizerChain::empty()
        .add_optimizer(Optimizer::new("noop", "true").for_formats([Format::Png]));
    chain.optimize_to(&input, &output).unwrap();
    let after = std::fs::read(&input).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        after, TINY_PNG,
        "hardlinked optimize_to destroyed the input"
    );
}

#[test]
#[cfg(unix)]
fn optimizer_path_argument_cannot_look_like_an_option() {
    // A relative filename starting with '-' was passed bare as the
    // final argv entry, where tools parse it as an option.
    let dir = temp_dir("dashpath");
    let argv_log = dir.join("argv.txt");
    let script = write_script(
        &dir,
        "record.sh",
        &format!(
            "#!/bin/sh\nprintf '%s\\n' \"$@\" > {}\n",
            argv_log.display()
        ),
    );
    std::fs::write(dir.join("-evil.png"), TINY_PNG).unwrap();
    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(&dir).unwrap();
    let result = OptimizerChain::empty()
        .add_optimizer(
            Optimizer::new("record", script.to_str().unwrap()).for_formats([Format::Png]),
        )
        .optimize("-evil.png");
    std::env::set_current_dir(previous).unwrap();
    result.unwrap();
    let argv = std::fs::read_to_string(&argv_log).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let last = argv.lines().last().unwrap_or("");
    assert!(
        !last.starts_with('-'),
        "path passed as bare option-like argument: {last:?}"
    );
}

/// Spawn a FIFO writer that emits `bytes` then holds the pipe open,
/// so an unbounded reader blocks (or keeps allocating) while a
/// capped reader returns as soon as the cap is passed.
#[cfg(unix)]
fn fifo_with_writer(dir: &Path, name: &str, bytes: usize) -> PathBuf {
    use std::io::Write;
    let path = dir.join(name);
    let status = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let writer_path = path.clone();
    std::thread::spawn(move || {
        if let Ok(mut file) = std::fs::OpenOptions::new().write(true).open(&writer_path) {
            let chunk = vec![0u8; 64 * 1024];
            let mut written = 0;
            while written < bytes {
                if file.write_all(&chunk).is_err() {
                    return;
                }
                written += chunk.len();
            }
            // Hold the pipe open: an unbounded read never finishes.
            std::thread::sleep(std::time::Duration::from_secs(20));
        }
    });
    path
}

#[test]
#[cfg(unix)]
fn font_load_enforces_cap_while_reading() {
    // Font::load read the whole file before checking the 16 MiB
    // cap: a FIFO (or growing file) past the cap blocked/OOMed
    // instead of failing with FontTooLarge.
    let dir = temp_dir("fontfifo");
    let fifo = fifo_with_writer(&dir, "font.ttf", 20 * 1024 * 1024);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(Font::load(&fifo).map(|_| ()));
    });
    let result = rx.recv_timeout(std::time::Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
    let result = result.expect("Font::load did not return after passing the cap");
    assert!(result.is_err(), "oversized font stream loaded: {result:?}");
}

#[test]
#[cfg(unix)]
fn og_cache_key_does_not_read_background_unbounded() {
    // cache_key fs::read the background image whole, with no cap
    // and no path validation, before render ever validated it.
    let dir = temp_dir("ogfifo");
    let fifo = fifo_with_writer(&dir, "bg.png", 80 * 1024 * 1024);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let key = OgImage::new()
            .title("x")
            .background_image(&fifo)
            .cache_key();
        let _ = tx.send(key);
    });
    let result = rx.recv_timeout(std::time::Duration::from_secs(10));
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        result.is_ok(),
        "cache_key did not return after passing the background cap"
    );
}

#[test]
#[cfg(unix)]
fn og_generate_cached_does_not_follow_planted_symlinks() {
    // A pre-planted symlink at the spec path was followed by
    // fs::write, truncating the symlink target.
    let dir = temp_dir("ogsymlink");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let victim = dir.join("victim.txt");
    std::fs::write(&victim, "keep me").unwrap();
    let og = OgImage::new().title("hello");
    let spec_path = cache.join(format!("{}.json", og.cache_key()));
    std::os::unix::fs::symlink(&victim, &spec_path).unwrap();
    let written = og.generate_cached(&cache).unwrap();
    assert!(written.is_file());
    let after = std::fs::read_to_string(&victim).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(
        after, "keep me",
        "generate_cached followed a planted symlink"
    );
}

#[test]
#[cfg(unix)]
fn optimizer_timeout_kills_grandchildren() {
    // Timeout killed only the direct child: a grandchild survived,
    // holding pipes/files and running past the deadline.
    let dir = temp_dir("grandchild");
    let marker = dir.join("grandchild-ran");
    let script = write_script(
        &dir,
        "spawn.sh",
        &format!(
            "#!/bin/sh\n(sleep 2; touch {}) &\nsleep 30\n",
            marker.display()
        ),
    );
    let image = dir.join("a.png");
    std::fs::write(&image, TINY_PNG).unwrap();
    let report = OptimizerChain::empty()
        .set_timeout(std::time::Duration::from_millis(300))
        .add_optimizer(Optimizer::new("spawn", script.to_str().unwrap()).for_formats([Format::Png]))
        .optimize(&image)
        .unwrap();
    assert_eq!(report.failed.len(), 1, "optimizer should have timed out");
    std::thread::sleep(std::time::Duration::from_millis(2500));
    let survived = marker.exists();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(!survived, "grandchild survived the optimizer timeout");
}
