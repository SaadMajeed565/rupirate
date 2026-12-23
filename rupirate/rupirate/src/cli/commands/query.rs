//! Read-only commands: `list`, `info`, `search`, `outdated`.
//! None of these modify the manifest.

use crate::registry::{self, Package, Status, PACKAGES};

use super::super::crates_io::{self, Source};
use super::super::error::Result;
use super::super::version;
use super::{installed_state, json_escape, print_table, resolve, Ctx, Installed};

/// `list`: every package with its module, feature, crate, version,
/// and installed state in the current project.
pub fn list(ctx: &mut Ctx, installed_only: bool) -> Result<()> {
    let manifest = ctx.manifest_optional()?;
    let rows: Vec<(&Package, Installed)> = PACKAGES
        .iter()
        .map(|p| {
            let state = manifest
                .as_ref()
                .map(|m| installed_state(m, p))
                .unwrap_or(Installed::NotInstalled);
            (p, state)
        })
        .filter(|(_, s)| !installed_only || *s != Installed::NotInstalled)
        .collect();

    if ctx.json {
        let items: Vec<String> = rows
            .iter()
            .map(|(p, s)| package_json(p, Some(*s)))
            .collect();
        ctx.line(&format!("[{}]", items.join(",")));
        return Ok(());
    }

    if manifest.is_none() {
        ctx.line("no Cargo.toml found here; installed state unavailable");
    }
    let table: Vec<Vec<String>> = rows
        .iter()
        .map(|(p, s)| {
            vec![
                p.name.to_owned(),
                format!("rupirate::{}", p.module),
                p.feature.to_owned(),
                p.crate_name.to_owned(),
                p.version.to_owned(),
                if p.status == Status::Pending {
                    "pending".to_owned()
                } else {
                    s.label().to_owned()
                },
            ]
        })
        .collect();
    print_table(
        ctx,
        &[
            "PACKAGE",
            "MODULE",
            "FEATURE",
            "CRATE",
            "VERSION",
            "INSTALLED",
        ],
        &table,
    );
    let wired = PACKAGES.iter().filter(|p| p.is_wired()).count();
    ctx.line("");
    ctx.line(&format!(
        "{} packages ({} wired into the facade, {} pending). \
         Install with `cargo rupirate add <package>`.",
        PACKAGES.len(),
        wired,
        PACKAGES.len() - wired
    ));
    Ok(())
}

/// `info <package>`: everything about one package, including both
/// install forms.
pub fn info(ctx: &mut Ctx, name: &str) -> Result<()> {
    let package = resolve(name)?;
    let manifest = ctx.manifest_optional()?;
    let state = manifest
        .as_ref()
        .map(|m| installed_state(m, package))
        .unwrap_or(Installed::NotInstalled);

    if ctx.json {
        ctx.line(&package_json(package, Some(state)));
        return Ok(());
    }

    ctx.line(&format!("{} {}", package.crate_name, package.version));
    ctx.line(package.description);
    ctx.line("");
    ctx.line(&format!("  package:   {}", package.name));
    ctx.line(&format!("  module:    rupirate::{}", package.module));
    ctx.line(&format!("  feature:   {}", package.feature));
    ctx.line(&format!("  crate:     {}", package.crate_name));
    ctx.line(&format!(
        "  status:    {}",
        match package.status {
            Status::Wired => "wired into the facade",
            Status::Pending => "pending (not wired into the facade yet)",
        }
    ));
    ctx.line(&format!("  installed: {}", state.label()));
    ctx.line(&format!("  docs:      {}", package.docs_url()));
    ctx.line(&format!("  crates.io: {}", package.crates_io_url()));
    ctx.line("");
    if package.is_wired() {
        ctx.line("Install through the facade (recommended):");
        ctx.line(&format!("  cargo rupirate add {}", package.name));
        ctx.line(&format!(
            "  rupirate = {{ version = \"{}\", features = [\"{}\"] }}",
            registry::FACADE_VERSION_REQ,
            package.feature
        ));
        ctx.line("Or as its own crate:");
        ctx.line(&format!("  cargo rupirate add {} --direct", package.name));
        ctx.line(&format!(
            "  {} = \"{}\"",
            package.crate_name, package.version_req
        ));
    } else {
        ctx.line(
            "This package is not installable yet: its crate exists in the \
             rupirate tree but is not a workspace member, so the facade \
             cannot depend on it until integration lands it.",
        );
    }
    Ok(())
}

/// `search <term>`: substring search over name, module, crate, and
/// description.
pub fn search(ctx: &mut Ctx, term: &str) -> Result<()> {
    let needle = term.trim().to_ascii_lowercase();
    let hits: Vec<&Package> = PACKAGES
        .iter()
        .filter(|p| {
            p.name.contains(&needle)
                || p.module.contains(&needle)
                || p.crate_name.contains(&needle)
                || p.description.to_ascii_lowercase().contains(&needle)
        })
        .collect();

    if ctx.json {
        let items: Vec<String> = hits.iter().map(|p| package_json(p, None)).collect();
        ctx.line(&format!("[{}]", items.join(",")));
        return Ok(());
    }
    if hits.is_empty() {
        ctx.line(&format!("no packages match `{term}`"));
        let close = super::super::suggest::suggestions(term);
        if !close.is_empty() {
            ctx.line(&format!("did you mean {}?", close.join(", ")));
        }
        return Ok(());
    }
    let table: Vec<Vec<String>> = hits
        .iter()
        .map(|p| {
            vec![
                p.name.to_owned(),
                p.version.to_owned(),
                p.description.to_owned(),
            ]
        })
        .collect();
    print_table(ctx, &["PACKAGE", "VERSION", "DESCRIPTION"], &table);
    Ok(())
}

/// `outdated`: installed rupirate dependencies whose requirement no
/// longer allows the latest version. Latest comes from crates.io
/// when reachable, else from the built-in registry, and the source
/// is always named.
pub fn outdated(ctx: &mut Ctx) -> Result<()> {
    let manifest = ctx.manifest()?;
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut json_rows: Vec<String> = Vec::new();
    let mut any_registry_fallback = false;
    let mut checked = 0usize;

    // The facade itself.
    if let Some(dep) = manifest.find_dep("rupirate") {
        checked += 1;
        let (latest, source) = crates_io::latest(
            "rupirate",
            registry::FACADE_VERSION,
            ctx.offline,
            ctx.lookup,
        );
        any_registry_fallback |= source == Source::Registry;
        if let Some(req) = &dep.version_req {
            if let Some(latest_v) = version::parse(&latest) {
                if version::is_outdated(req, latest_v) {
                    rows.push(vec![
                        "rupirate (facade)".to_owned(),
                        req.clone(),
                        latest.clone(),
                    ]);
                    json_rows.push(format!(
                        "{{\"crate\":\"rupirate\",\"requirement\":\"{}\",\"latest\":\"{}\"}}",
                        json_escape(req),
                        json_escape(&latest)
                    ));
                }
            }
        }
    }
    // Direct package dependencies.
    for package in PACKAGES {
        if let Some(dep) = manifest.find_dep(package.crate_name) {
            checked += 1;
            let (latest, source) =
                crates_io::latest(package.crate_name, package.version, ctx.offline, ctx.lookup);
            any_registry_fallback |= source == Source::Registry;
            if let Some(req) = &dep.version_req {
                if let Some(latest_v) = version::parse(&latest) {
                    if version::is_outdated(req, latest_v) {
                        rows.push(vec![
                            package.crate_name.to_owned(),
                            req.clone(),
                            latest.clone(),
                        ]);
                        json_rows.push(format!(
                            "{{\"crate\":\"{}\",\"requirement\":\"{}\",\"latest\":\"{}\"}}",
                            package.crate_name,
                            json_escape(req),
                            json_escape(&latest)
                        ));
                    }
                }
            }
        }
    }

    if ctx.json {
        ctx.line(&format!("[{}]", json_rows.join(",")));
        return Ok(());
    }
    if checked == 0 {
        ctx.line("no rupirate dependencies in this project; nothing to check");
        ctx.line("start with `cargo rupirate init` or `cargo rupirate add <package>`");
        return Ok(());
    }
    if rows.is_empty() {
        ctx.line("all rupirate dependencies are up to date");
    } else {
        print_table(ctx, &["CRATE", "REQUIREMENT", "LATEST"], &rows);
        ctx.line("");
        ctx.line("run `cargo rupirate update` to bump these requirements");
    }
    if any_registry_fallback {
        ctx.line(
            "note: latest versions came from the built-in registry \
             (crates.io unreachable or --offline)",
        );
    }
    Ok(())
}

fn package_json(p: &Package, installed: Option<Installed>) -> String {
    let installed = installed
        .map(|s| format!(",\"installed\":\"{}\"", s.label()))
        .unwrap_or_default();
    format!(
        "{{\"name\":\"{}\",\"module\":\"{}\",\"feature\":\"{}\",\"crate\":\"{}\",\
         \"version\":\"{}\",\"version_req\":\"{}\",\"description\":\"{}\",\
         \"status\":\"{}\"{}}}",
        json_escape(p.name),
        json_escape(p.module),
        json_escape(p.feature),
        json_escape(p.crate_name),
        json_escape(p.version),
        json_escape(p.version_req),
        json_escape(p.description),
        match p.status {
            Status::Wired => "wired",
            Status::Pending => "pending",
        },
        installed
    )
}
