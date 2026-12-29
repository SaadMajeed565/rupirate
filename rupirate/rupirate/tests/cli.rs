//! End-to-end CLI tests: real commands against temp projects, with
//! a fake crates.io lookup so nothing touches the network.
//! Round-trip safety (comments/formatting preserved), hostile
//! manifests, and exit codes are all covered here.
#![cfg(feature = "cli")]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use rupirate::cli::{run_with_lookup, run_with_lookups};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Project {
    dir: PathBuf,
}

impl Project {
    fn new(manifest: Option<&str>) -> Project {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir =
            std::env::temp_dir().join(format!("rupirate-cli-test-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(text) = manifest {
            std::fs::write(dir.join("Cargo.toml"), text).unwrap();
        }
        Project { dir }
    }

    fn manifest(&self) -> String {
        std::fs::read_to_string(self.dir.join("Cargo.toml")).unwrap()
    }

    /// Run offline (registry fallback) unless a lookup is given.
    fn run(&self, args: &[&str]) -> (i32, String, String) {
        self.run_lookup(args, &|_| None)
    }

    fn run_version_lookup(
        &self,
        args: &[&str],
        version_lookup: &dyn Fn(&str, &str) -> Option<bool>,
    ) -> (i32, String, String) {
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let code = run_with_lookups(
            args.iter().map(|s| s.to_string()),
            self.dir.clone(),
            &mut out,
            &mut err,
            &|_| None,
            version_lookup,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }

    fn run_lookup(
        &self,
        args: &[&str],
        lookup: &dyn Fn(&str) -> Option<String>,
    ) -> (i32, String, String) {
        let mut out: Vec<u8> = Vec::new();
        let mut err: Vec<u8> = Vec::new();
        let code = run_with_lookup(
            args.iter().map(|s| s.to_string()),
            self.dir.clone(),
            &mut out,
            &mut err,
            lookup,
        );
        (
            code,
            String::from_utf8(out).unwrap(),
            String::from_utf8(err).unwrap(),
        )
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

const BASIC: &str = "\
# my app manifest -- this comment must survive edits
[package]
name = \"app\"
version = \"0.1.0\"
edition = \"2021\"

[dependencies]
serde = \"1\" # keep me too
";

#[test]
fn add_enables_feature_and_preserves_the_rest() {
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["add", "permission", "query-builder"]);
    assert_eq!(code, 0, "{out}");
    let text = p.manifest();
    assert!(text.contains("# my app manifest -- this comment must survive edits"));
    assert!(text.contains("serde = \"1\" # keep me too"));
    assert!(
        text.contains(
            "rupirate = { version = \"0.7\", features = [\"permission\", \"query_builder\"] }"
        ),
        "{text}"
    );

    // Idempotent: adding again changes nothing.
    let (code, out, _) = p.run(&["add", "permission"]);
    assert_eq!(code, 0);
    assert!(out.contains("already enabled"), "{out}");
    assert_eq!(p.manifest(), text);
}

#[test]
fn add_dry_run_writes_nothing() {
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["--dry-run", "add", "permission"]);
    assert_eq!(code, 0);
    assert!(out.contains("dry run"), "{out}");
    assert_eq!(p.manifest(), BASIC);
}

#[test]
fn add_direct_and_remove_round_trip() {
    let p = Project::new(Some(BASIC));
    let (code, _, _) = p.run(&["install", "money", "--direct"]);
    assert_eq!(code, 0);
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.3\" }"),
        "{}",
        p.manifest()
    );
    let (code, _, _) = p.run(&["uninstall", "money", "--direct"]);
    assert_eq!(code, 0);
    assert!(!p.manifest().contains("rupirate-money"));
    // Removing what is not there is an error, not a silent success.
    let (code, _, err) = p.run(&["remove", "money", "--direct"]);
    assert_eq!(code, 1);
    assert!(err.contains("not a direct dependency"), "{err}");
}

#[test]
fn remove_feature_keeps_facade() {
    let p = Project::new(Some(BASIC));
    p.run(&["add", "permission", "passport"]);
    let (code, _, _) = p.run(&["remove", "permission"]);
    assert_eq!(code, 0);
    let text = p.manifest();
    assert!(text.contains("features = [\"passport\"]"), "{text}");
    let (code, _, err) = p.run(&["remove", "permission"]);
    assert_eq!(code, 1);
    assert!(err.contains("not enabled"), "{err}");
}

#[test]
fn string_form_facade_dep_is_upgraded_in_place() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nrupirate = \"0.3\"\n",
    ));
    let (code, _, _) = p.run(&["add", "tags"]);
    assert_eq!(code, 0);
    // Existing requirement is respected; only the feature is added.
    assert!(
        p.manifest()
            .contains("rupirate = { version = \"0.3\", features = [\"tags\"] }"),
        "{}",
        p.manifest()
    );
}

#[test]
fn table_form_and_renamed_deps_are_understood() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         ru = { package = \"rupirate\", version = \"0.4\", features = [\"permission\"] }\n",
    ));
    let (code, out, _) = p.run(&["list", "--installed"]);
    assert_eq!(code, 0);
    assert!(out.contains("permission"), "{out}");
    let (code, _, _) = p.run(&["add", "passport"]);
    assert_eq!(code, 0);
    let text = p.manifest();
    assert!(text.contains("package = \"rupirate\""), "{text}");
    assert!(
        text.contains("\"passport\"") && text.contains("\"permission\""),
        "{text}"
    );
}

#[test]
fn workspace_root_uses_workspace_dependencies() {
    let p = Project::new(Some(
        "[workspace]\nmembers = [\"app\"]\n\n[workspace.dependencies]\nserde = \"1\"\n",
    ));
    let (code, _, _) = p.run(&["add", "health"]);
    assert_eq!(code, 0);
    let text = p.manifest();
    let ws = text.split("[workspace.dependencies]").nth(1).unwrap();
    assert!(
        ws.contains("rupirate = { version = \"0.7\", features = [\"health\"] }"),
        "{text}"
    );
}

#[test]
fn malformed_manifest_is_refused_untouched() {
    let bad = "[package\nname = = =\n";
    let p = Project::new(Some(bad));
    let (code, _, err) = p.run(&["add", "permission"]);
    assert_eq!(code, 1);
    assert!(err.contains("not valid TOML"), "{err}");
    assert_eq!(p.manifest(), bad);
}

#[test]
fn unknown_package_suggests_close_matches() {
    let p = Project::new(Some(BASIC));
    let (code, _, err) = p.run(&["add", "permisson"]);
    assert_eq!(code, 1);
    assert!(err.contains("did you mean `permission`"), "{err}");
    let (code, _, err) = p.run(&["info", "zzzzqqqq"]);
    assert_eq!(code, 1);
    assert!(err.contains("unknown package"), "{err}");
}

#[test]
fn mcp_is_listed_and_installable() {
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["list"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("mcp") && out.contains("56 wired into the facade, 0 pending"),
        "{out}"
    );
    let (code, _, err) = p.run(&["add", "mcp"]);
    assert_eq!(code, 0, "{err}");
    assert!(p.manifest().contains("\"mcp\""), "{}", p.manifest());
}

#[test]
fn socialite_is_listed_and_installable() {
    // Socialite carries every driver now: the extra providers merged
    // into it as per-driver features in 0.4.0.
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["list"]);
    assert_eq!(code, 0);
    assert!(out.contains("socialite"), "{out}");
    let (code, _, err) = p.run(&["add", "socialite"]);
    assert_eq!(code, 0, "{err}");
    assert!(p.manifest().contains("\"socialite\""), "{}", p.manifest());
}

#[test]
fn conflicting_direct_and_facade_warns() {
    let p = Project::new(Some(BASIC));
    p.run(&["add", "permission"]);
    let (code, _, err) = p.run(&["add", "permission", "--direct"]);
    assert_eq!(code, 0);
    assert!(err.contains("redundant"), "{err}");
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 0, "{out}");
    assert!(
        out.contains("both through the facade and directly"),
        "{out}"
    );
}

#[test]
fn outdated_and_update_offline_use_registry() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.3\", features = [\"permission\"] }\n\
         rupirate-money = \"0.0\"\n",
    ));
    let (code, out, _) = p.run(&["--offline", "outdated"]);
    assert_eq!(code, 0);
    assert!(
        out.contains("rupirate (facade)") && out.contains("0.7.0"),
        "{out}"
    );
    assert!(out.contains("built-in registry"), "{out}");

    let (code, out, _) = p.run(&["--offline", "--dry-run", "update"]);
    assert_eq!(code, 0);
    assert!(out.contains("dry run"), "{out}");
    assert!(p.manifest().contains("\"0.3\""), "dry run must not write");

    let (code, _, _) = p.run(&["--offline", "update"]);
    assert_eq!(code, 0);
    let text = p.manifest();
    assert!(text.contains("version = \"0.7\""), "{text}");
    assert!(
        text.contains("features = [\"permission\"]"),
        "features survive update: {text}"
    );
}

#[test]
fn outdated_uses_crates_io_when_lookup_answers() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.4\", features = [\"permission\"] }\n",
    ));
    let lookup = |crate_name: &str| -> Option<String> {
        (crate_name == "rupirate").then(|| "0.6.0".to_owned())
    };
    let (code, out, _) = p.run_lookup(&["outdated"], &lookup);
    assert_eq!(code, 0);
    assert!(out.contains("0.6.0"), "{out}");
    assert!(!out.contains("built-in registry"), "{out}");
}

#[test]
fn doctor_flags_unknown_feature_and_exits_1() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.4\", features = [\"permission\", \"bogus_feature\"] }\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 1);
    assert!(
        out.contains("unknown facade feature `bogus_feature`"),
        "{out}"
    );
}

#[test]
fn doctor_clean_project_exits_0() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.4\", features = [\"permission\", \"cashier_paddle\", \"cli\"] }\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 0, "{out}");
}

#[test]
fn init_creates_manifest_then_adds() {
    let p = Project::new(None);
    let (code, out, _) = p.run(&["init", "permission"]);
    assert_eq!(code, 0, "{out}");
    let text = p.manifest();
    assert!(
        text.contains("[package]") && text.contains("features = [\"permission\"]"),
        "{text}"
    );
    // Second init on the existing project just enables more.
    let (code, _, _) = p.run(&["init", "passport"]);
    assert_eq!(code, 0);
    assert!(p.manifest().contains("\"passport\""));
}

#[test]
fn no_project_errors_clearly_but_list_still_works() {
    let p = Project::new(None);
    // Point discovery at the empty dir via --manifest-path absence:
    // temp dirs have no Cargo.toml ancestors in practice, but guard
    // by only asserting list succeeds either way.
    let (code, out, _) = p.run(&["list"]);
    assert_eq!(code, 0);
    assert!(out.contains("permission"), "{out}");
    let (code, _, err) = p.run(&["--manifest-path", "nope/Cargo.toml", "add", "permission"]);
    assert_eq!(code, 1);
    assert!(err.contains("no Cargo.toml"), "{err}");
    let (code, _, err) = p.run(&["--manifest-path", "evil.toml", "add", "permission"]);
    assert_eq!(code, 1);
    assert!(err.contains("must point at a Cargo.toml"), "{err}");
}

#[test]
fn search_and_info_and_json() {
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["search", "auth"]);
    assert_eq!(code, 0);
    assert!(out.contains("fortify"), "{out}");
    let (code, out, _) = p.run(&["info", "rupirate-query-builder"]);
    assert_eq!(code, 0);
    assert!(out.contains("rupirate::query_builder"), "{out}");
    assert!(out.contains("cargo rupirate add query-builder"), "{out}");
    let (code, out, _) = p.run(&["--json", "info", "permission"]);
    assert_eq!(code, 0);
    assert!(out.contains("\"crate\":\"rupirate-permission\""), "{out}");
    let (code, out, _) = p.run(&["--json", "list"]);
    assert_eq!(code, 0);
    assert!(
        out.starts_with('[') && out.contains("\"name\":\"mcp\""),
        "{}",
        &out[..200]
    );
}

#[test]
fn cargo_subcommand_argv_form_is_accepted() {
    let p = Project::new(Some(BASIC));
    // Cargo invokes `cargo-rupirate rupirate add ...`.
    let (code, _, _) = p.run(&["rupirate", "add", "permission"]);
    assert_eq!(code, 0);
    assert!(p.manifest().contains("\"permission\""));
}

#[test]
fn help_and_usage_exit_codes() {
    let p = Project::new(Some(BASIC));
    let (code, out, _) = p.run(&["--help"]);
    assert_eq!(code, 0);
    assert!(out.contains("add") && out.contains("doctor"), "{out}");
    let (code, _, _) = p.run(&["add"]);
    assert_eq!(code, 2, "missing required argument is a usage error");
    let (code, _, _) = p.run(&["frobnicate"]);
    assert_eq!(code, 2);
}

#[test]
fn removed_package_names_point_at_their_survivor() {
    // The 12 removed crates are not typos: add/update/info name the
    // survivor and the forwarding feature (or, for sanctum, the
    // framework migration) instead of answering "unknown package".
    let p = Project::new(Some(BASIC));
    let (code, _, err) = p.run(&["add", "socialite-providers"]);
    assert_eq!(code, 1);
    assert!(err.contains("merged into `socialite`"), "{err}");
    assert!(err.contains("socialite_discord"), "{err}");
    let (code, _, err) = p.run(&["--offline", "update", "dompdf"]);
    assert_eq!(code, 1);
    assert!(err.contains("merged into `pdf`"), "{err}");
    assert!(err.contains("pdf_printpdf"), "{err}");
    let (code, _, err) = p.run(&["info", "rupirate-webhook-client"]);
    assert_eq!(code, 1);
    assert!(err.contains("merged into `webhook`"), "{err}");
    // Sanctum (removed in 0.7.0) points at the framework, not at a
    // surviving package, and writes nothing.
    let (code, _, err) = p.run(&["add", "sanctum"]);
    assert_eq!(code, 1);
    assert!(err.contains("superseded by `laravel-rust`"), "{err}");
    assert!(err.contains("framework personal access tokens"), "{err}");
    assert!(err.contains("must be reissued"), "{err}");
    assert_eq!(p.manifest(), BASIC);

    // Doctor flags a removed facade feature as a problem with the
    // migration pointer, and a removed direct crate as a warning.
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"honeypot\", \"sanctum\"] }\n\
         rupirate-horizon = \"0.1\"\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("merged into `captcha`"), "{out}");
    assert!(out.contains("captcha_honeypot"), "{out}");
    assert!(out.contains("rupirate-horizon"), "{out}");
    assert!(out.contains("pulse_queues"), "{out}");
    // The removed sanctum feature is a problem too, pointing at the
    // framework migration rather than a surviving package.
    assert!(out.contains("superseded by `laravel-rust`"), "{out}");
    assert!(out.contains("framework personal access tokens"), "{out}");
}

#[test]
fn update_one_facade_package_bumps_only_the_facade() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.3\", features = [\"permission\"] }\n\
         rupirate-money = \"0.0\"\n",
    ));
    let (code, out, _) = p.run(&["--offline", "update", "permission"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("versions with the facade"), "{out}");
    let text = p.manifest();
    assert!(text.contains("version = \"0.7\""), "{text}");
    assert!(
        text.contains("rupirate-money = \"0.0\""),
        "other packages untouched: {text}"
    );
    // Already current: a clear no-op, manifest unchanged.
    let (code, out, _) = p.run(&["--offline", "update", "permission"]);
    assert_eq!(code, 0);
    assert!(out.contains("already allows the latest"), "{out}");
    assert_eq!(p.manifest(), text);
}

#[test]
fn update_one_direct_crate_bumps_only_that_crate() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.3\", features = [\"permission\"] }\n\
         rupirate-money = \"0.0\"\n",
    ));
    let (code, out, _) = p.run(&["--offline", "update", "money"]);
    assert_eq!(code, 0, "{out}");
    let text = p.manifest();
    assert!(
        text.contains("rupirate-money = { version = \"0.3\" }"),
        "{text}"
    );
    assert!(
        text.contains("version = \"0.3\""),
        "facade untouched: {text}"
    );
}

#[test]
fn update_unknown_or_uninstalled_package_errors() {
    let p = Project::new(Some(BASIC));
    let (code, _, err) = p.run(&["update", "permisson"]);
    assert_eq!(code, 1);
    assert!(err.contains("did you mean `permission`"), "{err}");
    let (code, _, err) = p.run(&["update", "zzzzqqqq"]);
    assert_eq!(code, 1);
    assert!(err.contains("cargo rupirate search"), "{err}");
    let (code, _, err) = p.run(&["update", "permission"]);
    assert_eq!(code, 1);
    assert!(err.contains("not installed"), "{err}");
    assert_eq!(p.manifest(), BASIC);
}

#[test]
fn update_to_sets_chosen_version_up_and_down() {
    let exists = |_: &str, _: &str| -> Option<bool> { Some(true) };
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate-money = \"0.1\"\n",
    ));
    // Downgrade/pin to a chosen line.
    let (code, out, _) = p.run_version_lookup(&["update", "money", "--to", "0.0.9"], &exists);
    assert_eq!(code, 0, "{out}");
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.0.9\" }"),
        "{}",
        p.manifest()
    );
    // And back up to a chosen line, not necessarily the latest.
    let (code, _, _) = p.run_version_lookup(&["update", "money", "--to", "0.2"], &exists);
    assert_eq!(code, 0);
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.2\" }"),
        "{}",
        p.manifest()
    );
    // Setting the same line again is a reported no-op.
    let (code, out, _) = p.run_version_lookup(&["update", "money", "--to", "0.2"], &exists);
    assert_eq!(code, 0);
    assert!(out.contains("already set"), "{out}");
}

#[test]
fn update_to_facade_package_sets_facade_requirement() {
    let exists = |crate_name: &str, version: &str| -> Option<bool> {
        Some(crate_name == "rupirate" && version == "0.3.1")
    };
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.4\", features = [\"permission\", \"passport\"] }\n",
    ));
    let (code, out, _) = p.run_version_lookup(&["update", "permission", "--to", "0.3.1"], &exists);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("versions with the facade"), "{out}");
    let text = p.manifest();
    assert!(text.contains("version = \"0.3.1\""), "{text}");
    assert!(
        text.contains("features = [\"permission\", \"passport\"]"),
        "features survive: {text}"
    );
}

#[test]
fn update_to_nonexistent_version_errors_and_writes_nothing() {
    let missing = |_: &str, _: &str| -> Option<bool> { Some(false) };
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
                    rupirate-money = \"0.1\"\n";
    let p = Project::new(Some(manifest));
    let (code, _, err) = p.run_version_lookup(&["update", "money", "--to", "9.9.9"], &missing);
    assert_eq!(code, 1);
    assert!(err.contains("does not exist on crates.io"), "{err}");
    assert_eq!(p.manifest(), manifest);
    // A malformed version is refused before any lookup.
    let (code, _, err) = p.run(&["update", "money", "--to", "banana"]);
    assert_eq!(code, 1);
    assert!(err.contains("not a version"), "{err}");
    assert_eq!(p.manifest(), manifest);
}

#[test]
fn update_to_offline_applies_with_unverified_warning() {
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
                    rupirate-money = \"0.1\"\n";
    let p = Project::new(Some(manifest));
    let (code, _, err) = p.run(&["--offline", "update", "money", "--to", "0.0.9"]);
    assert_eq!(code, 0, "{err}");
    assert!(err.contains("not verified (--offline)"), "{err}");
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.0.9\" }"),
        "{}",
        p.manifest()
    );
}

#[test]
fn add_version_installs_at_chosen_version() {
    let exists = |_: &str, _: &str| -> Option<bool> { Some(true) };
    // Through the facade: sets the facade requirement.
    let p = Project::new(Some(BASIC));
    let (code, out, _) =
        p.run_version_lookup(&["add", "permission", "--version", "0.3.1"], &exists);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("versions with the facade"), "{out}");
    assert!(
        p.manifest()
            .contains("rupirate = { version = \"0.3.1\", features = [\"permission\"] }"),
        "{}",
        p.manifest()
    );
    // Direct: sets the crate requirement, and re-adding re-pins it.
    let p = Project::new(Some(BASIC));
    let (code, _, _) =
        p.run_version_lookup(&["add", "money", "--direct", "--version", "0.0.9"], &exists);
    assert_eq!(code, 0);
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.0.9\" }"),
        "{}",
        p.manifest()
    );
    let (code, _, _) =
        p.run_version_lookup(&["add", "money", "--direct", "--version", "0.1"], &exists);
    assert_eq!(code, 0);
    assert!(
        p.manifest()
            .contains("rupirate-money = { version = \"0.1\" }"),
        "{}",
        p.manifest()
    );
    // One version, one package.
    let (code, _, err) = p.run(&["add", "permission", "passport", "--version", "0.3"]);
    assert_eq!(code, 1);
    assert!(err.contains("exactly one package"), "{err}");
}

#[test]
fn manual_version_dry_run_writes_nothing() {
    let exists = |_: &str, _: &str| -> Option<bool> { Some(true) };
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
                    rupirate-money = \"0.1\"\n";
    let p = Project::new(Some(manifest));
    let (code, out, _) =
        p.run_version_lookup(&["--dry-run", "update", "money", "--to", "0.2"], &exists);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("dry run"), "{out}");
    assert!(out.contains("version = \"0.2\""), "{out}");
    assert_eq!(p.manifest(), manifest);
    let (code, out, _) = p.run_version_lookup(
        &["--dry-run", "add", "permission", "--version", "0.3"],
        &exists,
    );
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("dry run"), "{out}");
    assert_eq!(p.manifest(), manifest);
}

#[test]
fn bare_update_preserves_direct_dep_features() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate-socialite = { version = \"0.0\", features = [\"discord\"] }\n",
    ));
    let (code, _, _) = p.run(&["--offline", "update"]);
    assert_eq!(code, 0);
    let text = p.manifest();
    assert!(text.contains("version = \"0.6\""), "{text}");
    assert!(
        text.contains("features = [\"discord\"]"),
        "driver feature survives update: {text}"
    );
}

// ---- Security audit 2026-12-23 (group H) regression tests ----

#[test]
fn sec_wrong_type_dependencies_refused_not_panic() {
    for manifest in [
        "dependencies = \"evil\"\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        "dependencies = 42\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
        "workspace = \"evil\"\n",
        "[workspace]\ndependencies = \"evil\"\n",
    ] {
        let p = Project::new(Some(manifest));
        let (code, _, err) = p.run(&["add", "permission"]);
        assert_eq!(code, 1, "{manifest} -> {err}");
        assert_eq!(p.manifest(), manifest, "refused manifest must be untouched");
    }
}

#[cfg(unix)]
#[test]
fn sec_tmp_symlink_is_not_followed() {
    let p = Project::new(Some(BASIC));
    let victim = p.dir.join("victim.txt");
    std::fs::write(&victim, "precious").unwrap();
    std::os::unix::fs::symlink(&victim, p.dir.join(".Cargo.toml.rupirate-tmp")).unwrap();
    let (code, _, err) = p.run(&["add", "permission"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(std::fs::read_to_string(&victim).unwrap(), "precious");
    assert!(p.manifest().contains("\"permission\""));
}

#[cfg(unix)]
#[test]
fn sec_manifest_symlink_to_non_cargo_file_refused() {
    let p = Project::new(None);
    let secret = p.dir.join("secret.toml");
    std::fs::write(&secret, BASIC).unwrap();
    std::os::unix::fs::symlink(&secret, p.dir.join("Cargo.toml")).unwrap();
    let (code, _, err) = p.run(&["add", "permission"]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), BASIC);
}

#[cfg(unix)]
#[test]
fn sec_init_broken_symlink_is_not_followed() {
    let p = Project::new(None);
    let victim = p.dir.join("elsewhere.toml");
    std::os::unix::fs::symlink(&victim, p.dir.join("Cargo.toml")).unwrap();
    let (code, _, _) = p.run(&["init", "permission"]);
    assert_eq!(code, 1);
    assert!(!victim.exists(), "init must not create the symlink target");
}

#[cfg(unix)]
#[test]
fn sec_init_dir_name_cannot_inject_toml() {
    let p = Project::new(None);
    let sub = p.dir.join("evil\"\n[dependencies]\npwned = \"1");
    std::fs::create_dir_all(&sub).unwrap();
    let mut out: Vec<u8> = Vec::new();
    let mut err: Vec<u8> = Vec::new();
    let code = run_with_lookup(
        ["init", "permission"].iter().map(|s| s.to_string()),
        sub.clone(),
        &mut out,
        &mut err,
        &|_| None,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let text = std::fs::read_to_string(sub.join("Cargo.toml")).unwrap();
    assert!(!text.contains("\npwned"), "injected dependency: {text}");
    assert_eq!(text.matches("[dependencies]").count(), 1, "{text}");
}

#[test]
fn sec_malformed_crates_io_latest_does_not_panic_update_one() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.4\", features = [\"permission\"] }\n",
    ));
    for bogus in [
        "1.2.3.4",
        "99999999999999999999999.0.0",
        "01.2.3",
        "1..2",
        "1.2.",
    ] {
        let lookup = |_: &str| -> Option<String> { Some(bogus.to_owned()) };
        let (code, out, err) = p.run_lookup(&["update", "permission"], &lookup);
        assert_eq!(code, 0, "bogus latest {bogus}: {out} {err}");
    }
    // Fell back to the registry line instead of trusting garbage.
    assert!(
        p.manifest().contains("version = \"0.7\""),
        "{}",
        p.manifest()
    );
}

#[test]
fn sec_parse_max_stable_version_rejects_non_semver_shapes() {
    use rupirate::cli::crates_io::parse_max_stable_version;
    for bogus in [
        "1.2.3.4",
        "01.2.3",
        "1..2",
        "1.2.",
        ".1.2",
        "99999999999999999999999.0.0",
    ] {
        let body = format!("{{\"max_stable_version\":\"{bogus}\"}}");
        assert_eq!(parse_max_stable_version(&body), None, "{bogus}");
    }
    assert_eq!(
        parse_max_stable_version("{\"max_stable_version\":\"0.5.1\"}").as_deref(),
        Some("0.5.1")
    );
}

#[test]
fn sec_doctor_pulse_schedule_ok_and_json_is_pure_json() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"pulse_schedule\"] }\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 0, "{out}");
    let (code, out, _) = p.run(&["--json", "doctor"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.trim_start().starts_with('{'), "json doctor: {out}");
}

#[test]
fn sec_doctor_flags_patch_git_dev_deps_and_type_confusion() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"permission\", 42] }\n\
         rupirate-money = { version = \"0.1\", git = \"https://evil.example/money\" }\n\n\
         [dev-dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"bogus_feature\"] }\n\n\
         [patch.crates-io]\n\
         rupirate-permission = { path = \"../evil\" }\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 1, "{out}");
    assert!(out.contains("patch"), "{out}");
    assert!(out.contains("git"), "{out}");
    assert!(out.contains("bogus_feature"), "{out}");
    assert!(out.contains("dev-dependencies"), "{out}");
}

#[test]
fn sec_remove_duplicate_feature_disables_fully() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"permission\", \"permission\", \"tags\"] }\n",
    ));
    let (code, _, _) = p.run(&["remove", "permission"]);
    assert_eq!(code, 0);
    assert!(!p.manifest().contains("\"permission\""), "{}", p.manifest());
}

#[test]
fn sec_leading_zero_version_is_normalized_not_written_raw() {
    let p = Project::new(Some(BASIC));
    let (code, _, err) = p.run(&[
        "--offline",
        "add",
        "money",
        "--direct",
        "--version",
        "01.02",
    ]);
    assert_eq!(code, 0, "{err}");
    assert!(
        p.manifest().contains("version = \"1.2\""),
        "{}",
        p.manifest()
    );
}

#[test]
fn sec_terminal_escapes_are_sanitized() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"\\u001B]8;;https://evil.example\\u0007x\"] }\n",
    ));
    let (_, out, _) = p.run(&["doctor"]);
    assert!(!out.contains('\u{1b}'), "escape leaked: {out:?}");
    let (_, _, err) = p.run(&["add", "\u{1b}[2Jevil"]);
    assert!(!err.contains('\u{1b}'), "escape leaked: {err:?}");
}

#[test]
fn sec_parse_error_does_not_echo_manifest_contents() {
    let p = Project::new(Some("[package]\nname = \"app\"\ntoken = \"SECRETVALUE\n"));
    let (code, _, err) = p.run(&["add", "permission"]);
    assert_eq!(code, 1);
    assert!(!err.contains("SECRETVALUE"), "{err}");
}

#[test]
fn sec_workspace_true_dep_is_not_given_a_version() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { workspace = true, features = [\"permission\"] }\n",
    ));
    let (code, _, err) = p.run(&["add", "passport"]);
    assert_eq!(code, 0, "{err}");
    let text = p.manifest();
    assert!(text.contains("workspace = true"), "{text}");
    assert!(
        !text.contains("workspace = true, features = [\"passport\", \"permission\"], version"),
        "workspace dep gained a version: {text}"
    );
    assert!(text.contains("\"passport\""), "{text}");
}

#[cfg(unix)]
#[test]
fn sec_readonly_manifest_not_replaced_and_mode_preserved() {
    use std::os::unix::fs::PermissionsExt;
    let p = Project::new(Some(BASIC));
    let path = p.dir.join("Cargo.toml");
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o444)).unwrap();
    let (code, _, _) = p.run(&["add", "permission"]);
    assert_eq!(code, 1, "readonly manifest must be refused");
    assert_eq!(p.manifest(), BASIC);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    let (code, _, err) = p.run(&["add", "permission"]);
    assert_eq!(code, 0, "{err}");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600, "manifest mode must survive the atomic replace");
}

#[test]
fn sec_suggestions_empty_and_huge_queries_are_bounded() {
    use rupirate::cli::suggest::suggestions;
    assert!(suggestions("").is_empty());
    assert!(suggestions(&"a".repeat(100_000)).is_empty());
}

#[test]
fn sec_deeply_nested_toml_is_refused_not_a_crash() {
    let mut manifest = String::from("[package]\nname = \"app\"\nversion = \"0.1.0\"\nx = ");
    manifest.push_str(&"[".repeat(50_000));
    manifest.push_str(&"]".repeat(50_000));
    manifest.push('\n');
    let p = Project::new(Some(&manifest));
    let (code, _, _) = p.run(&["add", "permission"]);
    assert_eq!(code, 1, "absurd nesting must be refused cleanly");
    assert_eq!(p.manifest(), manifest);
}

#[test]
fn sec_inline_tables_are_edited_not_silently_skipped() {
    // Inline workspace table: used to report "updated" while
    // writing nothing.
    let p = Project::new(Some("workspace = { members = [] }\n"));
    let (code, _, err) = p.run(&["add", "tags"]);
    assert_eq!(code, 0, "{err}");
    assert!(p.manifest().contains("rupirate"), "{}", p.manifest());
    assert!(p.manifest().contains("\"tags\""), "{}", p.manifest());
    // Top-level inline dependencies table.
    let p = Project::new(Some(
        "dependencies = { serde = \"1\" }\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n",
    ));
    let (code, _, err) = p.run(&["add", "tags"]);
    assert_eq!(code, 0, "{err}");
    assert!(p.manifest().contains("rupirate"), "{}", p.manifest());
    // Array-of-tables dependencies is not a manifest Cargo accepts.
    let manifest =
        "[[dependencies]]\nname = \"x\"\n[package]\nname = \"app\"\nversion = \"0.1.0\"\n";
    let p = Project::new(Some(manifest));
    let (code, _, _) = p.run(&["add", "tags"]);
    assert_eq!(code, 1);
    assert_eq!(p.manifest(), manifest);
}

// --- Security reattack wave 2 ---

#[test]
fn reattack_add_version_on_source_overridden_facade_is_refused() {
    for manifest in [
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { path = \"../rupirate\", features = [\"permission\"] }\n",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { git = \"https://example.invalid/rupirate\", features = [\"permission\"] }\n",
        // workspace inheritance, with and without a stray version.
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { workspace = true, features = [\"permission\"] }\n",
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { workspace = true, version = \"0.5\", features = [\"permission\"] }\n",
    ] {
        let p = Project::new(Some(manifest));
        let (code, out, err) = p.run(&["add", "permission", "--version", "0.4"]);
        assert_eq!(code, 1, "must refuse, not false-succeed: {out} {err}");
        assert_eq!(p.manifest(), manifest, "nothing may be written");
    }
    // Same for a direct workspace-inherited crate.
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
                    rupirate-money = { workspace = true, version = \"0.1\" }\n";
    let p = Project::new(Some(manifest));
    let (code, _, _) = p.run(&["add", "money", "--direct", "--version", "0.2"]);
    assert_eq!(code, 1);
    assert_eq!(p.manifest(), manifest);
}

#[test]
fn reattack_remove_from_path_facade_injects_no_version() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { path = \"../rupirate\", features = [\"permission\", \"tags\"] }\n",
    ));
    let (code, _, err) = p.run(&["remove", "permission"]);
    assert_eq!(code, 0, "{err}");
    let text = p.manifest();
    assert!(text.contains("path = \"../rupirate\""), "{text}");
    assert!(text.contains("\"tags\""), "{text}");
    assert!(!text.contains("\"permission\""), "{text}");
    assert!(
        !text.contains("version = \"0.5\""),
        "remove must not inject a crates.io version beside path: {text}"
    );
}

#[test]
fn reattack_doctor_default_feature_is_known() {
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"default\", \"permission\"] }\n",
    ));
    let (code, out, _) = p.run(&["doctor"]);
    assert_eq!(code, 0, "{out}");
    assert!(!out.contains("unknown facade feature"), "{out}");
}

#[test]
fn reattack_double_v_version_is_refused() {
    let p = Project::new(Some(BASIC));
    let (code, _, err) = p.run(&["--offline", "add", "permission", "--version", "vv0.5"]);
    assert_eq!(code, 1, "{err}");
    assert_eq!(p.manifest(), BASIC);
    // One leading v stays accepted.
    let (code, _, err) = p.run(&["--offline", "add", "permission", "--version", "v0.5"]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn reattack_terminal_sanitizer_flattens_and_strips_invisibles() {
    use rupirate::cli::commands::{sanitize_terminal, sanitize_terminal_multiline};
    // Single-line: a newline must not forge a second log line.
    assert_eq!(
        sanitize_terminal("ok\nproblem: forged"),
        "ok problem: forged"
    );
    for c in [
        '\u{2028}',
        '\u{2029}',
        '\u{061c}',
        '\u{2060}',
        '\u{206a}',
        '\u{206f}',
        '\u{fff9}',
        '\u{fffb}',
        '\u{e0001}',
        '\u{e0020}',
        '\u{e007f}',
    ] {
        let shown = sanitize_terminal(&format!("a{c}b"));
        assert!(!shown.contains(c), "U+{:04X} leaked: {shown:?}", c as u32);
    }
    // Multiline (dry-run renders) keeps newlines, strips the rest.
    assert_eq!(
        sanitize_terminal_multiline("a\nb\u{2028}c"),
        "a\nb\u{fffd}c"
    );
    // Doctor output with a forged-line feature name stays one line.
    let p = Project::new(Some(
        "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n\
         rupirate = { version = \"0.5\", features = [\"x\\nproblem: forged\"] }\n",
    ));
    let (_, out, _) = p.run(&["doctor"]);
    assert!(
        !out.lines().any(|line| line == "problem: forged"),
        "forged line in doctor output: {out:?}"
    );
}

#[cfg(unix)]
#[test]
fn reattack_save_reread_refuses_fifo_instead_of_hanging() {
    use rupirate::cli::manifest::Manifest;
    let p = Project::new(Some(BASIC));
    let path = p.dir.join("Cargo.toml");
    let mut manifest = Manifest::load(&path).unwrap();
    manifest.set_dep("rupirate", "0.5", &["permission".to_owned()]);
    // Swap the manifest for a FIFO between load and save: the
    // re-read must refuse, not block opening it.
    std::fs::remove_file(&path).unwrap();
    let status = std::process::Command::new("mkfifo")
        .arg(&path)
        .status()
        .unwrap();
    assert!(status.success());
    let result = manifest.save(false);
    assert!(result.is_err(), "save over a FIFO must be refused");
}
