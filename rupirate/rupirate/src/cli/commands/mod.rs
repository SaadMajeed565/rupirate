//! The commands, one concept per module: read-only queries in
//! [`query`], manifest mutations in [`mutate`], and project checks
//! in [`doctor`]. This module holds only what they share: the
//! command context, installed-state reading, and output helpers.

pub mod doctor;
pub mod mutate;
pub mod query;

use std::io::Write;
use std::path::PathBuf;

use crate::registry::{self, Package};

use super::crates_io::{Lookup, VersionLookup};
use super::error::{Error, Result};
use super::manifest::Manifest;
use super::suggest;

/// Everything a command needs from the outside world. Tests build
/// this directly with a temp directory and a fake crates.io lookup,
/// so command behavior is proven without network or a real project.
pub struct Ctx<'a> {
    pub cwd: PathBuf,
    pub manifest_path: Option<PathBuf>,
    pub offline: bool,
    pub dry_run: bool,
    pub json: bool,
    pub lookup: Lookup<'a>,
    pub version_lookup: VersionLookup<'a>,
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
}

/// Strip terminal control sequences from text before it reaches
/// stdout/stderr. Manifest contents and typed arguments are
/// attacker-controlled in an untrusted checkout: a feature named
/// `ESC ] 8 ;; https://evil BEL x` must not become a clickable
/// hyperlink, a screen clear, or a title change in the user's
/// terminal (or a forged line in CI logs).
pub fn sanitize_terminal(text: &str) -> String {
    sanitize_terminal_inner(text, false)
}

/// [`sanitize_terminal`] for text that is legitimately several
/// lines (a dry-run manifest render, clap's help): newlines are
/// kept, everything else is stripped exactly the same way.
/// Single-line fields must use [`sanitize_terminal`], where a
/// newline in attacker-controlled text would forge a log line.
pub fn sanitize_terminal_multiline(text: &str) -> String {
    sanitize_terminal_inner(text, true)
}

fn sanitize_terminal_inner(text: &str, keep_newlines: bool) -> String {
    text.chars()
        .map(|c| match c {
            '\n' if keep_newlines => '\n',
            '\n' | '\t' => ' ',
            c if c.is_control() => '\u{fffd}',
            // Bidi controls, zero-width and word-joiner characters,
            // line/paragraph separators, Arabic letter mark,
            // deprecated format controls, interlinear annotation
            // anchors, and Unicode tag characters: all can hide,
            // reorder, or forge terminal/log text invisibly.
            '\u{061c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}' => '\u{fffd}',
            c => c,
        })
        .collect()
}

impl Ctx<'_> {
    pub fn line(&mut self, text: &str) {
        let _ = writeln!(self.out, "{}", sanitize_terminal(text));
    }

    /// Print legitimately multi-line text (dry-run renders),
    /// sanitized except for its newlines.
    pub fn multiline(&mut self, text: &str) {
        let _ = writeln!(self.out, "{}", sanitize_terminal_multiline(text));
    }

    pub fn warn(&mut self, text: &str) {
        let _ = writeln!(self.err, "warning: {}", sanitize_terminal(text));
    }

    /// Load the project manifest, erroring when there is none.
    pub fn manifest(&self) -> Result<Manifest> {
        let path = super::project::discover(&self.cwd, self.manifest_path.as_deref())?;
        Manifest::load(&path)
    }

    /// Load the project manifest when one exists.
    pub fn manifest_optional(&self) -> Result<Option<Manifest>> {
        match super::project::discover_optional(&self.cwd, self.manifest_path.as_deref())? {
            Some(path) => Ok(Some(Manifest::load(&path)?)),
            None => Ok(None),
        }
    }
}

/// How a package is installed in a project, if it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Installed {
    /// Through the facade: the feature is enabled on `rupirate`.
    Facade,
    /// As its own direct dependency.
    Direct,
    /// Both at once: works, but one of them is redundant.
    Both,
    NotInstalled,
}

impl Installed {
    pub fn label(&self) -> &'static str {
        match self {
            Installed::Facade => "facade",
            Installed::Direct => "direct",
            Installed::Both => "both",
            Installed::NotInstalled => "-",
        }
    }
}

/// Installed state of one package in one manifest.
pub fn installed_state(manifest: &Manifest, package: &Package) -> Installed {
    let facade = manifest
        .find_dep("rupirate")
        .map(|d| d.features.iter().any(|f| f == package.feature))
        .unwrap_or(false);
    let direct = manifest.find_dep(package.crate_name).is_some();
    match (facade, direct) {
        (true, true) => Installed::Both,
        (true, false) => Installed::Facade,
        (false, true) => Installed::Direct,
        (false, false) => Installed::NotInstalled,
    }
}

/// Resolve a user-typed package name, with suggestions on a miss.
pub fn resolve(name: &str) -> Result<&'static Package> {
    registry::find(name).ok_or_else(|| Error::user(suggest::unknown_package(name)))
}

/// Resolve a package that must be installable through the facade.
pub fn resolve_wired(name: &str) -> Result<&'static Package> {
    let package = resolve(name)?;
    if !package.is_wired() {
        return Err(Error::user(format!(
            "`{}` is known to the registry but not wired into the facade yet \
             (its crate is not a workspace member), so it cannot be installed;\n  \
             run `cargo rupirate info {}` for its status",
            package.name, package.name
        )));
    }
    Ok(package)
}

/// Minimal JSON string escaping for `--json` output.
pub fn json_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

/// Print rows as a padded plain-text table.
pub fn print_table(ctx: &mut Ctx, header: &[&str], rows: &[Vec<String>]) {
    let mut widths: Vec<usize> = header.iter().map(|h| h.len()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            widths[i] = widths[i].max(cell.len());
        }
    }
    let render = |cells: &[String]| {
        cells
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<width$}", width = widths[i]))
            .collect::<Vec<_>>()
            .join("  ")
            .trim_end()
            .to_owned()
    };
    ctx.line(&render(
        &header.iter().map(|h| h.to_string()).collect::<Vec<_>>(),
    ));
    for row in rows {
        ctx.line(&render(row));
    }
}
