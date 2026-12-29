//! `doctor`: check the project (and the registry itself) for drift.
//!
//! Problems exit 1; warnings are printed but exit 0. Checks: the
//! manifest parses, facade features name real packages, no package
//! is installed both ways, requirements are not behind the registry,
//! a pending package is not enabled, and the registry table itself
//! has no duplicate names/features/crates. Target-specific
//! dependencies are noted, since the CLI does not edit them.

use crate::registry::{self, Status, PACKAGES};

use super::super::error::{Error, Result};
use super::super::version;
use super::{installed_state, json_escape, Ctx, Installed};

pub fn doctor(ctx: &mut Ctx) -> Result<()> {
    let mut problems: Vec<String> = Vec::new();
    let mut warnings: Vec<String> = Vec::new();

    // Registry self-consistency: the table the whole CLI trusts.
    for (i, a) in PACKAGES.iter().enumerate() {
        for b in &PACKAGES[i + 1..] {
            if a.name == b.name || a.feature == b.feature || a.crate_name == b.crate_name {
                problems.push(format!(
                    "registry has duplicate entries for `{}` / `{}`",
                    a.name, b.name
                ));
            }
        }
        if a.feature != a.name.replace('-', "_") || a.module != a.feature {
            problems.push(format!(
                "registry entry `{}` breaks the naming rule (feature `{}`, module `{}`)",
                a.name, a.feature, a.module
            ));
        }
    }

    let manifest = match ctx.manifest() {
        Ok(m) => m,
        Err(e) => {
            problems.push(e.message);
            return report(ctx, problems, warnings);
        }
    };
    // `--json` output must be pure JSON for machine consumers;
    // the human header lines would corrupt it.
    if !ctx.json {
        ctx.line(&format!("manifest: {}", manifest.path.display()));
        ctx.line(&format!(
            "registry: {} packages, facade {}",
            PACKAGES.len(),
            registry::FACADE_VERSION
        ));
    }

    if manifest.has_target_deps() {
        warnings.push(
            "target-specific dependencies exist; `cargo rupirate` does not edit them".to_owned(),
        );
    }

    match manifest.find_dep("rupirate") {
        None => warnings.push(
            "the rupirate facade is not a dependency here; \
             run `cargo rupirate init` to add it"
                .to_owned(),
        ),
        Some(dep) => {
            if dep.key != "rupirate" {
                warnings.push(format!(
                    "the facade is renamed to `{}`; modules are `{}::...`, not `rupirate::...`",
                    dep.key, dep.key
                ));
            }
            if dep.features.is_empty() {
                warnings.push(
                    "the facade enables no packages; add some with `cargo rupirate add <package>`"
                        .to_owned(),
                );
            }
            for feature in &dep.features {
                match PACKAGES.iter().find(|p| p.feature == feature) {
                    None => {
                        // Forwarding features (cashier_paddle and
                        // friends) are legitimate facade features
                        // that are not packages.
                        if !is_forwarding_feature(feature) {
                            match registry::find_removed(feature) {
                                Some(r) => problems.push(format!(
                                    "facade feature `{feature}` was removed in rupirate {}: `{}` {} `{}`; {}",
                                    r.removed_in, r.name, r.fate, r.survivor, r.hint
                                )),
                                None => problems.push(format!(
                                    "unknown facade feature `{feature}`; the build will fail"
                                )),
                            }
                        }
                    }
                    Some(p) if p.status == Status::Pending => problems.push(format!(
                        "feature `{feature}` enables `{}`, which is not wired into the facade yet",
                        p.name
                    )),
                    Some(_) => {}
                }
            }
            check_req(
                "rupirate",
                dep.version_req.as_deref(),
                registry::FACADE_VERSION,
                &mut warnings,
            );
        }
    }

    for package in PACKAGES {
        if installed_state(&manifest, package) == Installed::Both {
            warnings.push(format!(
                "`{}` is installed both through the facade and directly ({}); one is redundant",
                package.name, package.crate_name
            ));
        }
        if let Some(dep) = manifest.find_dep(package.crate_name) {
            check_req(
                package.crate_name,
                dep.version_req.as_deref(),
                package.version,
                &mut warnings,
            );
        }
    }

    for r in registry::REMOVED {
        if manifest.find_dep(r.crate_name).is_some() {
            warnings.push(format!(
                "`{}` was {} `{}` in rupirate {} and is removed after its grace window; {}",
                r.crate_name, r.fate, r.survivor, r.removed_in, r.hint
            ));
        }
    }

    // Supplemental scan: every other table Cargo reads, source
    // overrides, type-confused entries, and [patch] replacements.
    // The checks above cover the edit table; a bogus feature in
    // [dev-dependencies] or a git-sourced crate in [dependencies]
    // must not earn a clean bill of health.
    let edit_label = manifest.edit_table_label();
    let mut facade_tables: Vec<String> = Vec::new();
    for (table, dep) in manifest.all_dependencies() {
        let is_facade = dep.crate_name == "rupirate";
        let is_package = PACKAGES.iter().any(|p| p.crate_name == dep.crate_name);
        let removed = registry::find_removed(&dep.crate_name);
        if !is_facade && !is_package && removed.is_none() {
            continue;
        }
        if is_facade {
            facade_tables.push(table.clone());
        }
        for invalid in &dep.invalid {
            problems.push(format!(
                "[{table}] `{}`: {invalid}; Cargo will reject this manifest",
                dep.key
            ));
        }
        if let Some(git) = &dep.git {
            warnings.push(format!(
                "[{table}] `{}` comes from git `{git}`, not crates.io; version checks do not verify that source",
                dep.crate_name
            ));
        }
        if let Some(path) = &dep.path {
            warnings.push(format!(
                "[{table}] `{}` comes from path `{path}`, not crates.io; version checks do not verify that source",
                dep.crate_name
            ));
        }
        if let Some(registry_name) = &dep.registry {
            warnings.push(format!(
                "[{table}] `{}` comes from alternate registry `{registry_name}`, not crates.io",
                dep.crate_name
            ));
        }
        if table == edit_label {
            continue; // feature/removed/req checks already ran above
        }
        if is_facade {
            for feature in &dep.features {
                if PACKAGES.iter().any(|p| p.feature == feature) || is_forwarding_feature(feature) {
                    continue;
                }
                match registry::find_removed(feature) {
                    Some(r) => problems.push(format!(
                        "[{table}] facade feature `{feature}` was removed in rupirate {}: `{}` {} `{}`; {}",
                        r.removed_in, r.name, r.fate, r.survivor, r.hint
                    )),
                    None => problems.push(format!(
                        "[{table}] unknown facade feature `{feature}`; the build will fail"
                    )),
                }
            }
            check_req(
                "rupirate",
                dep.version_req.as_deref(),
                registry::FACADE_VERSION,
                &mut warnings,
            );
        }
        if let Some(r) = removed {
            warnings.push(format!(
                "[{table}] `{}` was {} `{}` in rupirate {} and is removed after its grace window; {}",
                r.crate_name, r.fate, r.survivor, r.removed_in, r.hint
            ));
        }
        if let Some(package) = PACKAGES.iter().find(|p| p.crate_name == dep.crate_name) {
            check_req(
                package.crate_name,
                dep.version_req.as_deref(),
                package.version,
                &mut warnings,
            );
        }
    }
    if facade_tables.len() > 1 {
        warnings.push(format!(
            "the rupirate facade is declared in multiple tables ({}); features unify across them",
            facade_tables.join(", ")
        ));
    }
    for (table, dep) in manifest.patch_entries() {
        // [replace] keys look like `rupirate:0.5.0`.
        let base = dep.key.split(':').next().unwrap_or(&dep.key);
        let is_rupirate = base == "rupirate"
            || dep.crate_name == "rupirate"
            || PACKAGES
                .iter()
                .any(|p| p.crate_name == base || p.crate_name == dep.crate_name)
            || registry::find_removed(base).is_some();
        if is_rupirate {
            let source = dep
                .path
                .as_deref()
                .map(|p| format!("path `{p}`"))
                .or_else(|| dep.git.as_deref().map(|g| format!("git `{g}`")))
                .unwrap_or_else(|| "another source".to_owned());
            warnings.push(format!(
                "[{table}] replaces `{}` with {source}; the crates.io version does not describe the code that will build",
                dep.crate_name
            ));
        }
        for invalid in &dep.invalid {
            problems.push(format!("[{table}] `{}`: {invalid}", dep.key));
        }
    }

    report(ctx, problems, warnings)
}

fn check_req(
    crate_name: &str,
    req: Option<&str>,
    registry_version: &str,
    warnings: &mut Vec<String>,
) {
    let (Some(req), Some(latest)) = (req, version::parse(registry_version)) else {
        return;
    };
    if version::is_outdated(req, latest) {
        warnings.push(format!(
            "{crate_name} requirement `{req}` is behind the registry version {registry_version}; \
             run `cargo rupirate update`"
        ));
    }
}

/// Facade features that forward a package's own driver feature.
/// Kept in step with `Cargo.toml`; the drift test checks the
/// package features, and this list is the documented exception.
fn is_forwarding_feature(feature: &str) -> bool {
    // `default` is Cargo's own feature name, always known even
    // though the facade enables nothing by default.
    feature == "default"
        || matches!(
            feature,
            "cashier-paddle"
                | "cashier_paddle"
                | "settings-redis"
                | "settings_redis"
                | "tenancy-redis"
                | "tenancy_redis"
                | "cli"
                | "socialite_facebook"
                | "socialite_discord"
                | "socialite_gitlab"
                | "socialite_linkedin"
                | "socialite_spotify"
                | "socialite_twitch"
                | "socialite_bitbucket"
                | "pdf_chrome"
                | "pdf_printpdf"
                | "captcha_honeypot"
                | "opening_hours_holidays"
                | "localization_translatable"
                | "pulse_queues"
                | "pulse_schedule"
                | "mailcoach_sdk_mailer"
                | "image_optimize"
                | "image_text"
                | "image_og"
        )
}

fn report(ctx: &mut Ctx, problems: Vec<String>, warnings: Vec<String>) -> Result<()> {
    if ctx.json {
        let p: Vec<String> = problems
            .iter()
            .map(|s| format!("\"{}\"", json_escape(s)))
            .collect();
        let w: Vec<String> = warnings
            .iter()
            .map(|s| format!("\"{}\"", json_escape(s)))
            .collect();
        ctx.line(&format!(
            "{{\"problems\":[{}],\"warnings\":[{}]}}",
            p.join(","),
            w.join(",")
        ));
    } else {
        for w in &warnings {
            ctx.line(&format!("warning: {w}"));
        }
        for p in &problems {
            ctx.line(&format!("problem: {p}"));
        }
        if problems.is_empty() && warnings.is_empty() {
            ctx.line("doctor: everything checks out");
        } else if problems.is_empty() {
            ctx.line(&format!(
                "doctor: no problems, {} warning(s)",
                warnings.len()
            ));
        } else {
            ctx.line(&format!(
                "doctor: {} problem(s), {} warning(s)",
                problems.len(),
                warnings.len()
            ));
        }
    }
    if problems.is_empty() {
        Ok(())
    } else {
        // Findings already printed above; empty message, exit 1.
        Err(Error::user(""))
    }
}
