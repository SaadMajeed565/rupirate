//! Mutating commands: `init`, `add`/`install`, `remove`/`uninstall`,
//! `update`. Every one honors `--dry-run`: the exact manifest change
//! is computed and reported, and nothing is written.

use crate::registry::{self, Package};

use super::super::crates_io::{self, Source};
use super::super::error::{Error, Result};
use super::super::manifest::Manifest;
use super::super::version;
use super::{installed_state, resolve_wired, Ctx, Installed};

/// `init [packages...]`: put the facade into the project (creating a
/// minimal `Cargo.toml` first when the directory has none), enabling
/// any named packages.
pub fn init(ctx: &mut Ctx, names: &[String]) -> Result<()> {
    let packages = resolve_all(names)?;
    let existing = ctx.manifest_optional()?;
    match existing {
        Some(mut manifest) => {
            let changed = ensure_facade(ctx, &mut manifest, &packages, None);
            finish(ctx, &manifest, changed, "initialized rupirate")
        }
        None => {
            let path = ctx.cwd.join("Cargo.toml");
            let dir_name = ctx
                .cwd
                .file_name()
                .map(|n| n.to_string_lossy().replace('-', "_"))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "app".to_owned());
            let features: Vec<String> = packages.iter().map(|p| p.feature.to_owned()).collect();
            let feature_list = features
                .iter()
                .map(|f| format!("\"{f}\""))
                .collect::<Vec<_>>()
                .join(", ");
            let text = format!(
                "[package]\nname = \"{dir_name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n\
                 [dependencies]\nrupirate = {{ version = \"{}\", features = [{feature_list}] }}\n",
                registry::FACADE_VERSION_REQ
            );
            if ctx.dry_run {
                ctx.line(&format!("dry run: would create {}", path.display()));
                ctx.line(&text);
                return Ok(());
            }
            std::fs::write(&path, &text)
                .map_err(|e| Error::user(format!("cannot create `{}`: {e}", path.display())))?;
            ctx.line(&format!("created {}", path.display()));
            report_enabled(ctx, &packages);
            Ok(())
        }
    }
}

/// `add <packages...> [--direct] [--version <v>]`: enable facade
/// features (default) or add standalone crates (`--direct`), at the
/// latest version lines unless `--version` names a chosen one.
/// `--version` sets one package's version, so it takes exactly one
/// package; through the facade it sets the facade requirement,
/// because feature packages version with the facade.
pub fn add(ctx: &mut Ctx, names: &[String], direct: bool, version: Option<&str>) -> Result<()> {
    let packages = resolve_all(names)?;
    let desired = match version {
        Some(text) => {
            if packages.len() != 1 {
                return Err(Error::user(
                    "--version sets one package's version; name exactly one package",
                ));
            }
            Some(parse_desired(text, "--version")?)
        }
        None => None,
    };
    if let (Some(desired), Some(package)) = (&desired, packages.first()) {
        let target = if direct {
            package.crate_name
        } else {
            "rupirate"
        };
        verify_version_exists(ctx, target, desired)?;
    }
    let mut manifest = ctx.manifest()?;
    let mut changed = false;
    if direct {
        for package in &packages {
            match manifest.find_dep(package.crate_name) {
                Some(dep) => match &desired {
                    Some(desired) => {
                        changed |= set_requirement(
                            ctx,
                            &mut manifest,
                            package.crate_name,
                            dep.version_req.as_deref(),
                            &dep.features,
                            desired,
                        )?;
                    }
                    None => ctx.line(&format!(
                        "{} is already a direct dependency",
                        package.crate_name
                    )),
                },
                None => {
                    if facade_has_feature(&manifest, package) {
                        ctx.warn(&format!(
                            "`{}` is already enabled through the facade; adding it directly too is redundant",
                            package.name
                        ));
                    }
                    let req = desired
                        .as_ref()
                        .map(|d| d.req.as_str())
                        .unwrap_or(package.version_req);
                    manifest.set_dep(package.crate_name, req, &[]);
                    changed = true;
                    ctx.line(&format!("added {} = \"{req}\"", package.crate_name));
                }
            }
        }
    } else {
        for package in &packages {
            if manifest.find_dep(package.crate_name).is_some() {
                ctx.warn(&format!(
                    "`{}` is already a direct dependency ({}); enabling the facade feature too is redundant",
                    package.name, package.crate_name
                ));
            }
        }
        if let (Some(desired), Some(package)) = (&desired, packages.first()) {
            ctx.line(&format!(
                "`{}` versions with the facade; setting the `rupirate` requirement to \"{}\"",
                package.name, desired.req
            ));
        }
        changed = ensure_facade(
            ctx,
            &mut manifest,
            &packages,
            desired.as_ref().map(|d| d.req.as_str()),
        );
    }
    finish(ctx, &manifest, changed, "updated")
}

/// `remove <packages...> [--direct]`: disable facade features
/// (default) or remove standalone crates (`--direct`). The facade
/// dependency itself stays, even with no features left, so removing
/// the last package never silently drops the front door; `doctor`
/// points out an empty feature list.
pub fn remove(ctx: &mut Ctx, names: &[String], direct: bool) -> Result<()> {
    let packages = resolve_all(names)?;
    let mut manifest = ctx.manifest()?;
    let mut changed = false;
    if direct {
        for package in &packages {
            if manifest.remove_dep(package.crate_name) {
                changed = true;
                ctx.line(&format!("removed {}", package.crate_name));
            } else {
                return Err(Error::user(format!(
                    "`{}` is not a direct dependency of this project",
                    package.name
                )));
            }
        }
    } else {
        let Some(dep) = manifest.find_dep("rupirate") else {
            return Err(Error::user(
                "the rupirate facade is not a dependency of this project",
            ));
        };
        let mut features = dep.features.clone();
        for package in &packages {
            if let Some(pos) = features.iter().position(|f| f == package.feature) {
                features.remove(pos);
                changed = true;
                ctx.line(&format!("disabled feature `{}`", package.feature));
            } else {
                return Err(Error::user(format!(
                    "`{}` is not enabled through the facade in this project",
                    package.name
                )));
            }
        }
        let req = dep
            .version_req
            .clone()
            .unwrap_or_else(|| registry::FACADE_VERSION_REQ.to_owned());
        manifest.set_dep("rupirate", &req, &features);
        if features.is_empty() {
            ctx.line(
                "note: the facade now enables no packages; remove the `rupirate` \
                 dependency by hand if you no longer want it",
            );
        }
    }
    finish(ctx, &manifest, changed, "updated")
}

/// `update [package] [--to <v>]`: with no package, bump everything
/// to the latest lines (the default behavior, unchanged). With a
/// package, update only that one; `--to` sets a chosen version line
/// instead of the latest, pinning and downgrades included.
pub fn update(ctx: &mut Ctx, package: Option<&str>, to: Option<&str>) -> Result<()> {
    match package {
        None => update_all(ctx),
        Some(name) => update_one(ctx, name, to),
    }
}

/// One dependency an update can move: the facade (for a feature
/// package) or a direct crate.
struct Target {
    crate_name: &'static str,
    registry_version: &'static str,
    features: Vec<String>,
    current_req: Option<String>,
    via_facade: bool,
}

/// `update <package> [--to <v>]`: move only this package. Through
/// the facade that means bumping the facade requirement, because
/// feature packages version with the facade; the output says so.
fn update_one(ctx: &mut Ctx, name: &str, to: Option<&str>) -> Result<()> {
    let package = resolve_wired(name)?;
    let desired = to.map(|text| parse_desired(text, "--to")).transpose()?;
    let mut manifest = ctx.manifest()?;
    let state = installed_state(&manifest, package);
    if state == Installed::NotInstalled {
        return Err(Error::user(format!(
            "`{}` is not installed in this project; add it with \
             `cargo rupirate add {}` (or `cargo rupirate add {} --direct`)",
            package.name, package.name, package.name
        )));
    }
    if state == Installed::Both && desired.is_some() {
        return Err(Error::user(format!(
            "`{}` is installed both through the facade and directly ({}), \
             and the two version separately, so one `--to` cannot set both; \
             remove one install first (`cargo rupirate doctor` shows the duplicate)",
            package.name, package.crate_name
        )));
    }

    let mut targets: Vec<Target> = Vec::new();
    if matches!(state, Installed::Facade | Installed::Both) {
        let dep = manifest.find_dep("rupirate").expect("facade dep checked");
        targets.push(Target {
            crate_name: "rupirate",
            registry_version: registry::FACADE_VERSION,
            features: dep.features,
            current_req: dep.version_req,
            via_facade: true,
        });
    }
    if matches!(state, Installed::Direct | Installed::Both) {
        let dep = manifest
            .find_dep(package.crate_name)
            .expect("direct dep checked");
        targets.push(Target {
            crate_name: package.crate_name,
            registry_version: package.version,
            features: dep.features,
            current_req: dep.version_req,
            via_facade: false,
        });
    }

    if let Some(desired) = &desired {
        verify_version_exists(ctx, targets[0].crate_name, desired)?;
    }

    let mut changed = false;
    let mut fallback = false;
    for target in &targets {
        let Some(req) = target.current_req.as_deref() else {
            return Err(Error::user(format!(
                "{} has no version requirement (path or git dependency), \
                 so there is no version to set",
                target.crate_name
            )));
        };
        if version::req_base(req).is_none() {
            return Err(Error::user(format!(
                "{} requirement `{req}` is not a simple caret requirement, \
                 so this command will not rewrite it",
                target.crate_name
            )));
        }
        match &desired {
            Some(desired) => {
                if target.via_facade {
                    ctx.line(&format!(
                        "`{}` versions with the facade; setting the `rupirate` \
                         requirement to \"{}\"",
                        package.name, desired.req
                    ));
                }
                changed |= set_requirement(
                    ctx,
                    &mut manifest,
                    target.crate_name,
                    Some(req),
                    &target.features,
                    desired,
                )?;
            }
            None => {
                let (latest, source) = crates_io::latest(
                    target.crate_name,
                    target.registry_version,
                    ctx.offline,
                    ctx.lookup,
                );
                if source == Source::Registry {
                    fallback = true;
                }
                let latest_v = version::parse(&latest).expect("registry versions parse");
                if version::is_outdated(req, latest_v) {
                    let new_req = version::req_for(latest_v);
                    if target.via_facade {
                        ctx.line(&format!(
                            "`{}` versions with the facade; updating `rupirate`: \
                             \"{req}\" -> \"{new_req}\" (latest {latest})",
                            package.name
                        ));
                    } else {
                        ctx.line(&format!(
                            "{}: \"{req}\" -> \"{new_req}\" (latest {latest})",
                            target.crate_name
                        ));
                    }
                    manifest.set_dep(target.crate_name, &new_req, &target.features);
                    changed = true;
                } else if target.via_facade {
                    ctx.line(&format!(
                        "`{}` already allows the latest facade version ({latest})",
                        package.name
                    ));
                } else {
                    ctx.line(&format!(
                        "{} already allows the latest version ({latest})",
                        target.crate_name
                    ));
                }
            }
        }
    }
    if fallback {
        ctx.line(
            "note: latest versions came from the built-in registry \
             (crates.io unreachable or --offline)",
        );
    }
    finish(ctx, &manifest, changed, "updated")
}

/// `update` with no package: bump the facade requirement and every
/// direct rupirate requirement to the latest compatible release
/// line. Latest comes from crates.io when reachable, else the
/// built-in registry; the source is reported. Requirements this
/// CLI cannot parse (compound bounds) are left alone and named.
fn update_all(ctx: &mut Ctx) -> Result<()> {
    let mut manifest = ctx.manifest()?;
    let mut changed = false;
    let mut fallback = false;
    let mut touched = 0usize;

    let mut bump = |ctx: &mut Ctx,
                    manifest: &mut Manifest,
                    crate_name: &str,
                    registry_version: &str|
     -> bool {
        let Some(dep) = manifest.find_dep(crate_name) else {
            return false;
        };
        touched += 1;
        let Some(req) = dep.version_req.clone() else {
            ctx.warn(&format!(
                "{crate_name} has no version requirement (path or git dependency); leaving it alone"
            ));
            return false;
        };
        if version::req_base(&req).is_none() {
            ctx.warn(&format!(
                "{crate_name} requirement `{req}` is not a simple caret requirement; leaving it alone"
            ));
            return false;
        }
        let (latest, source) =
            crates_io::latest(crate_name, registry_version, ctx.offline, ctx.lookup);
        if source == Source::Registry {
            fallback = true;
        }
        let Some(latest_v) = version::parse(&latest) else {
            return false;
        };
        if !version::is_outdated(&req, latest_v) {
            return false;
        }
        let new_req = version::req_for(latest_v);
        manifest.set_dep(crate_name, &new_req, &dep.features);
        ctx.line(&format!(
            "{crate_name}: \"{req}\" -> \"{new_req}\" (latest {latest})"
        ));
        true
    };

    changed |= bump(ctx, &mut manifest, "rupirate", registry::FACADE_VERSION);
    for package in registry::PACKAGES {
        changed |= bump(ctx, &mut manifest, package.crate_name, package.version);
    }

    if touched == 0 {
        ctx.line("no rupirate dependencies in this project; nothing to update");
        return Ok(());
    }
    if !changed {
        ctx.line("all rupirate requirements already allow the latest versions");
    }
    if fallback {
        ctx.line(
            "note: latest versions came from the built-in registry \
             (crates.io unreachable or --offline)",
        );
    }
    finish(ctx, &manifest, changed, "updated")
}

fn resolve_all(names: &[String]) -> Result<Vec<&'static Package>> {
    names.iter().map(|n| resolve_wired(n)).collect()
}

fn facade_has_feature(manifest: &Manifest, package: &Package) -> bool {
    manifest
        .find_dep("rupirate")
        .map(|d| d.features.iter().any(|f| f == package.feature))
        .unwrap_or(false)
}

/// Ensure the facade dependency exists with the packages' features
/// enabled. An existing requirement is respected unless
/// `req_override` names a chosen one (`add --version`). Returns
/// true when the manifest changed.
fn ensure_facade(
    ctx: &mut Ctx,
    manifest: &mut Manifest,
    packages: &[&Package],
    req_override: Option<&str>,
) -> bool {
    let dep = manifest.find_dep("rupirate");
    let mut features: Vec<String> = dep.as_ref().map(|d| d.features.clone()).unwrap_or_default();
    let mut changed = dep.is_none();
    for package in packages {
        if features.iter().any(|f| f == package.feature) {
            ctx.line(&format!("`{}` is already enabled", package.name));
        } else {
            features.push(package.feature.to_owned());
            changed = true;
            ctx.line(&format!(
                "enabled `{}` (rupirate::{})",
                package.name, package.module
            ));
        }
    }
    features.sort();
    features.dedup();
    let current_req = dep.and_then(|d| d.version_req);
    if let Some(want) = req_override {
        if current_req.as_deref() != Some(want) {
            changed = true;
        }
    }
    let req = req_override
        .map(|r| r.to_owned())
        .or(current_req)
        .unwrap_or_else(|| registry::FACADE_VERSION_REQ.to_owned());
    if changed {
        manifest.set_dep("rupirate", &req, &features);
    }
    changed
}

/// A version the user chose manually (`--version` / `--to`): the
/// requirement to write, and the exact version to verify exists.
struct DesiredVersion {
    req: String,
    exact: String,
}

/// Validate a user-chosen version's shape: `0.4`, `0.4.1`, or
/// `v0.4.1`. Pre-release suffixes are refused, like everywhere else
/// in this CLI.
fn parse_desired(text: &str, flag: &str) -> Result<DesiredVersion> {
    let parsed = version::parse(text).ok_or_else(|| {
        Error::user(format!(
            "{flag} `{text}` is not a version this command can set; \
             use a release version like `0.4` or `0.4.1`"
        ))
    })?;
    Ok(DesiredVersion {
        req: text.trim().trim_start_matches('v').to_owned(),
        exact: format!("{}.{}.{}", parsed.0, parsed.1, parsed.2),
    })
}

/// Verify a user-chosen version exists on crates.io before writing
/// it. Offline, or when crates.io cannot be reached, the version is
/// applied with a warning that existence was not verified; a
/// version crates.io says does not exist is a hard error and
/// nothing is written.
fn verify_version_exists(ctx: &mut Ctx, crate_name: &str, desired: &DesiredVersion) -> Result<()> {
    if ctx.offline {
        ctx.warn(&format!(
            "version {} of `{crate_name}` was not verified (--offline); \
             if it does not exist on crates.io, the next build will say so",
            desired.exact
        ));
        return Ok(());
    }
    match (ctx.version_lookup)(crate_name, &desired.exact) {
        Some(true) => Ok(()),
        Some(false) => Err(Error::user(format!(
            "version {} of `{crate_name}` does not exist on crates.io; \
             nothing was changed. Check the version, or run \
             `cargo rupirate outdated` to see the latest line",
            desired.exact
        ))),
        None => {
            ctx.warn(&format!(
                "could not verify version {} of `{crate_name}` on crates.io \
                 (unreachable); applying it unverified",
                desired.exact
            ));
            Ok(())
        }
    }
}

/// Set one dependency's requirement to a chosen version line,
/// preserving its features. Upgrades, pins, and downgrades are all
/// the same move here. Returns true when the manifest changed.
fn set_requirement(
    ctx: &mut Ctx,
    manifest: &mut Manifest,
    crate_name: &str,
    current_req: Option<&str>,
    features: &[String],
    desired: &DesiredVersion,
) -> Result<bool> {
    let Some(current) = current_req else {
        return Err(Error::user(format!(
            "{crate_name} has no version requirement (path or git dependency), \
             so there is no version to set"
        )));
    };
    if version::req_base(current).is_none() {
        return Err(Error::user(format!(
            "{crate_name} requirement `{current}` is not a simple caret \
             requirement, so this command will not rewrite it"
        )));
    }
    if current == desired.req {
        ctx.line(&format!(
            "{crate_name} is already set to \"{}\"",
            desired.req
        ));
        return Ok(false);
    }
    manifest.set_dep(crate_name, &desired.req, features);
    ctx.line(&format!(
        "{crate_name}: \"{current}\" -> \"{}\"",
        desired.req
    ));
    Ok(true)
}

fn report_enabled(ctx: &mut Ctx, packages: &[&Package]) {
    for package in packages {
        ctx.line(&format!(
            "enabled `{}` (rupirate::{})",
            package.name, package.module
        ));
    }
    if packages.is_empty() {
        ctx.line("no packages enabled yet; add some with `cargo rupirate add <package>`");
    }
}

/// Save (or, dry-run, show) the manifest and report the outcome.
fn finish(ctx: &mut Ctx, manifest: &Manifest, changed: bool, verb: &str) -> Result<()> {
    if !changed {
        ctx.line("nothing to change");
        return Ok(());
    }
    if ctx.dry_run {
        ctx.line(&format!(
            "dry run: would write {} as:",
            manifest.path.display()
        ));
        ctx.line(&manifest.render());
        return Ok(());
    }
    manifest.save(false)?;
    ctx.line(&format!("{verb} {}", manifest.path.display()));
    Ok(())
}
