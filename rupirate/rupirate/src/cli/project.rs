//! Finding the project manifest.
//!
//! Discovery walks up from the working directory looking for
//! `Cargo.toml`, the way Cargo itself does. The walk is bounded by
//! the filesystem root, never follows a manifest path the user did
//! not name, and an explicit `--manifest-path` must point at a file
//! actually named `Cargo.toml` (or a directory containing one), so a
//! stray path can never make the CLI edit some other TOML file.

use std::path::{Path, PathBuf};

use super::error::{Error, Result};

/// Resolve the manifest to operate on.
///
/// With `explicit`, that path wins (a directory means the
/// `Cargo.toml` inside it). Without it, walk up from `cwd`.
pub fn discover(cwd: &Path, explicit: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        let joined = if path.is_absolute() {
            path.to_path_buf()
        } else {
            cwd.join(path)
        };
        let candidate = if joined.is_dir() {
            joined.join("Cargo.toml")
        } else {
            joined
        };
        if candidate
            .file_name()
            .map(|n| n != "Cargo.toml")
            .unwrap_or(true)
        {
            return Err(Error::user(format!(
                "--manifest-path must point at a Cargo.toml, not `{}`",
                candidate.display()
            )));
        }
        if !candidate.is_file() {
            return Err(Error::user(format!(
                "no Cargo.toml at `{}`",
                candidate.display()
            )));
        }
        return canonical(&candidate);
    }

    let mut dir = Some(cwd);
    while let Some(d) = dir {
        let candidate = d.join("Cargo.toml");
        if candidate.is_file() {
            return canonical(&candidate);
        }
        dir = d.parent();
    }
    Err(Error::user(
        "no Cargo.toml found in this directory or any parent\n  \
         run inside a Rust project, pass --manifest-path, or start one with `cargo rupirate init`",
    ))
}

/// Like [`discover`], but `None` instead of an error when there is no
/// project. Read-only commands (`list`, `search`) still work outside
/// a project; they just cannot report what is installed.
pub fn discover_optional(cwd: &Path, explicit: Option<&Path>) -> Result<Option<PathBuf>> {
    if explicit.is_some() {
        return discover(cwd, explicit).map(Some);
    }
    let mut dir = Some(cwd);
    while let Some(d) = dir {
        let candidate = d.join("Cargo.toml");
        if candidate.is_file() {
            return canonical(&candidate).map(Some);
        }
        dir = d.parent();
    }
    Ok(None)
}

fn canonical(path: &Path) -> Result<PathBuf> {
    let resolved = path.canonicalize().map_err(|e| {
        Error::user(format!(
            "cannot resolve manifest path `{}`: {e}",
            path.display()
        ))
    })?;
    // A symlinked `Cargo.toml` must still resolve to a file named
    // `Cargo.toml`. Otherwise an untrusted checkout could point the
    // CLI at any TOML-parseable file on disk (a config, a secrets
    // file) and have `add`/`update` rewrite it.
    if resolved
        .file_name()
        .map(|n| n != "Cargo.toml")
        .unwrap_or(true)
    {
        return Err(Error::user(format!(
            "manifest `{}` resolves to `{}`, which is not a Cargo.toml; refusing to edit it",
            path.display(),
            resolved.display()
        )));
    }
    Ok(resolved)
}
