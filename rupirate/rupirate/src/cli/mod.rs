//! The `cargo rupirate` dependency manager.
//!
//! Install it once:
//!
//! ```text
//! cargo install rupirate --features cli
//! ```
//!
//! That installs a `cargo-rupirate` binary, which Cargo runs as a
//! subcommand, so every command reads `cargo rupirate ...` in any
//! project. The binary also works directly as `cargo-rupirate ...`.
//!
//! Commands: `list`, `add`/`install`, `remove`/`uninstall`,
//! `update`, `outdated`, `info`, `search`, `doctor`, `init`.
//! Versions default to the latest lines; `add --version <v>` and
//! `update <package> [--to <v>]` set a chosen version manually.
//! Mutating commands accept `--dry-run`; read-only commands accept
//! `--json`. Exit codes: `0` success, `1` a user-fixable problem,
//! `2` usage errors.
//!
//! The code is split by concept: [`commands`] (one module per
//! command group), [`manifest`] (safe `Cargo.toml` editing),
//! [`project`] (manifest discovery), [`crates_io`] (latest-version
//! lookup with offline fallback), [`version`] (requirement
//! arithmetic), and [`suggest`] (typo suggestions). The package
//! table every command reads is [`crate::registry::PACKAGES`].

pub mod commands;
pub mod crates_io;
pub mod error;
pub mod manifest;
pub mod project;
pub mod suggest;
pub mod version;

use std::io::Write;
use std::path::PathBuf;

use clap::{Parser, Subcommand};

use commands::Ctx;
use error::Result;

/// Manage rupirate packages in a Rust project: install, remove,
/// update, and inspect the facade and its packages.
#[derive(Parser, Debug)]
#[command(name = "cargo rupirate", version, about, long_about = None)]
pub struct Cli {
    /// Path to the project Cargo.toml (or its directory).
    /// Defaults to searching upward from the current directory.
    #[arg(long, global = true, value_name = "PATH")]
    pub manifest_path: Option<PathBuf>,

    /// Never touch the network; use the built-in registry versions.
    #[arg(long, global = true)]
    pub offline: bool,

    /// Show what a mutating command would write, write nothing.
    #[arg(long, global = true)]
    pub dry_run: bool,

    /// Machine-readable output for read-only commands.
    #[arg(long, global = true)]
    pub json: bool,

    #[command(subcommand)]
    pub command: Command,
}

#[derive(Subcommand, Debug)]
pub enum Command {
    /// List every rupirate package and whether it is installed here.
    List {
        /// Only show packages installed in this project.
        #[arg(long)]
        installed: bool,
    },
    /// Install packages by enabling facade features
    /// (or, with --direct, as standalone crates).
    #[command(alias = "install")]
    Add {
        /// Package names, e.g. `permission query-builder`.
        #[arg(required = true, value_name = "PACKAGE")]
        packages: Vec<String>,
        /// Add the standalone `rupirate-<name>` crates instead of
        /// enabling facade features.
        #[arg(long)]
        direct: bool,
        /// Install at this exact version line instead of the
        /// latest, e.g. `--version 0.3.1`. One package at a time.
        /// Through the facade this sets the facade requirement,
        /// because feature packages version with the facade.
        #[arg(long, value_name = "VERSION")]
        version: Option<String>,
    },
    /// Remove packages: disable facade features
    /// (or, with --direct, remove standalone crates).
    #[command(alias = "uninstall")]
    Remove {
        /// Package names, e.g. `permission query-builder`.
        #[arg(required = true, value_name = "PACKAGE")]
        packages: Vec<String>,
        /// Remove the standalone crates instead of facade features.
        #[arg(long)]
        direct: bool,
    },
    /// Bump facade and direct rupirate requirements to the latest
    /// compatible release lines. With a package name, update only
    /// that package; with `--to`, set it to a chosen version line
    /// instead (pinning and downgrades included).
    Update {
        /// Only update this package, e.g. `permission`. Omit to
        /// update everything.
        #[arg(value_name = "PACKAGE")]
        package: Option<String>,
        /// Set the named package to this exact version line
        /// instead of the latest, e.g. `--to 0.3.1`.
        #[arg(long, value_name = "VERSION", requires = "package")]
        to: Option<String>,
    },
    /// Show installed rupirate dependencies that are behind the
    /// latest version.
    Outdated,
    /// Show everything about one package, including both install forms.
    Info {
        /// Package name, e.g. `permission`.
        #[arg(value_name = "PACKAGE")]
        package: String,
    },
    /// Search packages by name or description.
    Search {
        /// Search term, e.g. `auth` or `pdf`.
        #[arg(value_name = "TERM")]
        term: String,
    },
    /// Check the project for rupirate drift: unknown features,
    /// duplicate installs, stale requirements.
    Doctor,
    /// Add the rupirate facade to this project (creating a minimal
    /// Cargo.toml first when there is none), enabling any named
    /// packages.
    Init {
        /// Packages to enable right away.
        #[arg(value_name = "PACKAGE")]
        packages: Vec<String>,
    },
}

/// Run the CLI. `args` excludes the program name; a leading
/// `rupirate` argument (the form Cargo passes to `cargo-rupirate`)
/// is accepted and stripped. Returns the process exit code.
pub fn run(
    args: impl IntoIterator<Item = String>,
    cwd: PathBuf,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    run_with_lookups(
        args,
        cwd,
        out,
        err,
        &crates_io::lookup_latest,
        &crates_io::lookup_version_exists,
    )
}

/// [`run`] with an injectable crates.io latest-version lookup, for
/// tests. Version-existence checks report as unverifiable here;
/// use [`run_with_lookups`] to inject those too.
pub fn run_with_lookup(
    args: impl IntoIterator<Item = String>,
    cwd: PathBuf,
    out: &mut dyn Write,
    err: &mut dyn Write,
    lookup: crates_io::Lookup<'_>,
) -> i32 {
    run_with_lookups(args, cwd, out, err, lookup, &|_, _| None)
}

/// [`run`] with injectable crates.io lookups, for tests.
pub fn run_with_lookups(
    args: impl IntoIterator<Item = String>,
    cwd: PathBuf,
    out: &mut dyn Write,
    err: &mut dyn Write,
    lookup: crates_io::Lookup<'_>,
    version_lookup: crates_io::VersionLookup<'_>,
) -> i32 {
    let mut argv: Vec<String> = args.into_iter().collect();
    if argv.first().map(|a| a == "rupirate").unwrap_or(false) {
        argv.remove(0);
    }
    // clap wants a program name at position 0.
    argv.insert(0, "cargo rupirate".to_owned());

    let cli = match Cli::try_parse_from(&argv) {
        Ok(cli) => cli,
        Err(e) => {
            let code = e.exit_code();
            let text = commands::sanitize_terminal_multiline(&e.render().to_string());
            if code == 0 {
                let _ = write!(out, "{text}");
            } else {
                let _ = write!(err, "{text}");
            }
            return code;
        }
    };

    let offline = cli.offline || std::env::var_os("RUPIRATE_OFFLINE").is_some();
    let mut ctx = Ctx {
        cwd,
        manifest_path: cli.manifest_path,
        offline,
        dry_run: cli.dry_run,
        json: cli.json,
        lookup,
        version_lookup,
        out,
        err,
    };
    let result: Result<()> = match &cli.command {
        Command::List { installed } => commands::query::list(&mut ctx, *installed),
        Command::Add {
            packages,
            direct,
            version,
        } => commands::mutate::add(&mut ctx, packages, *direct, version.as_deref()),
        Command::Remove { packages, direct } => {
            commands::mutate::remove(&mut ctx, packages, *direct)
        }
        Command::Update { package, to } => {
            commands::mutate::update(&mut ctx, package.as_deref(), to.as_deref())
        }
        Command::Outdated => commands::query::outdated(&mut ctx),
        Command::Info { package } => commands::query::info(&mut ctx, package),
        Command::Search { term } => commands::query::search(&mut ctx, term),
        Command::Doctor => commands::doctor::doctor(&mut ctx),
        Command::Init { packages } => commands::mutate::init(&mut ctx, packages),
    };
    match result {
        Ok(()) => 0,
        Err(e) => {
            if !e.message.is_empty() {
                let _ = writeln!(
                    ctx.err,
                    "error: {}",
                    commands::sanitize_terminal(&e.message)
                );
            }
            e.code
        }
    }
}
