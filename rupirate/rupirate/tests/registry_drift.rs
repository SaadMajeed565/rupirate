//! Registry drift guard: `src/registry.rs` is the single source of
//! truth, and this test fails when the facade wiring in
//! `Cargo.toml`, the module re-exports in `src/lib.rs`, or the
//! module table in `DOCUMENTATION.md` disagrees with it.
//!
//! Adding a package therefore means: one registry row, then whatever
//! this test says is missing. No hand-maintained duplicate lists.

use rupirate::registry::{Status, FACADE_VERSION, PACKAGES};

const CARGO_TOML: &str = include_str!("../Cargo.toml");
const LIB_RS: &str = include_str!("../src/lib.rs");
const DOCUMENTATION: &str = include_str!("../DOCUMENTATION.md");
const DOCTOR_RS: &str = include_str!("../src/cli/commands/doctor.rs");

/// Forwarding features that legitimately exist in Cargo.toml without
/// being packages (driver selection for one package).
const FORWARDING: &[&str] = &[
    "cashier-paddle",
    "cashier_paddle",
    "settings-redis",
    "settings_redis",
    "tenancy-redis",
    "tenancy_redis",
    "socialite_facebook",
    "socialite_discord",
    "socialite_gitlab",
    "socialite_linkedin",
    "socialite_spotify",
    "socialite_twitch",
    "socialite_bitbucket",
    "pdf_chrome",
    "pdf_printpdf",
    "captcha_honeypot",
    "opening_hours_holidays",
    "localization_translatable",
    "pulse_queues",
    "pulse_schedule",
    "mailcoach_sdk_mailer",
    "image_optimize",
    "image_text",
    "image_og",
];

#[test]
fn facade_version_matches_cargo_toml() {
    let needle = format!("version = \"{FACADE_VERSION}\"");
    assert!(
        CARGO_TOML.contains(&needle),
        "Cargo.toml does not carry registry FACADE_VERSION {FACADE_VERSION}"
    );
}

#[test]
fn every_wired_package_has_dep_feature_and_module() {
    for p in PACKAGES {
        match p.status {
            Status::Wired => {
                // Optional dependency with the registry requirement.
                let dep_line = CARGO_TOML
                    .lines()
                    .find(|l| l.starts_with(&format!("{} = ", p.crate_name)))
                    .unwrap_or_else(|| {
                        panic!("{} missing from Cargo.toml dependencies", p.crate_name)
                    });
                assert!(
                    dep_line.contains(&format!("version = \"{}\"", p.version_req)),
                    "{} dep line `{dep_line}` does not carry registry req {}",
                    p.crate_name,
                    p.version_req
                );
                assert!(
                    dep_line.contains("optional = true"),
                    "{} dep is not optional: `{dep_line}`",
                    p.crate_name
                );
                if p.local {
                    assert!(
                        dep_line.contains(&format!("path = \"../{}\"", p.crate_name)),
                        "{} dep has no sibling path: `{dep_line}`",
                        p.crate_name
                    );
                }
                // Feature enabling that dep. Excel, image, pdf and
                // webhook also turn on upstream opt-in features,
                // because the facade is the Laravel Rust front door:
                // excel/image get `laravel`, pdf gets the Chrome
                // engine it always shipped plus `laravel`, webhook
                // gets both directions plus `laravel`. Every other
                // package feature enables exactly its dep.
                let feature_line = CARGO_TOML
                    .lines()
                    .find(|l| l.starts_with(&format!("{} = [", p.feature)))
                    .unwrap_or_else(|| panic!("feature `{}` missing in Cargo.toml", p.feature));
                let expected = if matches!(p.name, "excel" | "image") {
                    format!(
                        "{} = [\"dep:{}\", \"{}/laravel\"]",
                        p.feature, p.crate_name, p.crate_name
                    )
                } else if p.name == "pdf" {
                    "pdf = [\"dep:rupirate-pdf\", \"rupirate-pdf/chrome\", \"rupirate-pdf/laravel\"]"
                        .to_owned()
                } else if p.name == "webhook" {
                    "webhook = [\"dep:rupirate-webhook\", \"rupirate-webhook/send\", \"rupirate-webhook/receive\", \"rupirate-webhook/laravel\"]"
                        .to_owned()
                } else {
                    format!("{} = [\"dep:{}\"]", p.feature, p.crate_name)
                };
                assert_eq!(feature_line, expected, "feature `{}` wiring", p.feature);
                // Crates whose framework integration / drivers are
                // opt-in must not regain a default through the facade.
                if matches!(p.name, "excel" | "image") {
                    assert!(
                        dep_line.contains("default-features = false"),
                        "{} dep must set default-features = false: `{dep_line}`",
                        p.crate_name
                    );
                }
                // cfg-gated module re-export. The image module is
                // also reachable through its forwarding features, so
                // `image_optimize` alone still gives `rupirate::image`.
                let module_line = if p.name == "image" {
                    "#[cfg(any(\n    feature = \"image\",\n    feature = \"image_optimize\",\n    feature = \"image_text\",\n    feature = \"image_og\"\n))]\npub use rupirate_image as image;"
                        .to_owned()
                } else {
                    format!(
                        "#[cfg(feature = \"{}\")]\npub use {} as {};",
                        p.feature,
                        p.crate_name.replace('-', "_"),
                        p.module
                    )
                };
                assert!(
                    LIB_RS.contains(&module_line),
                    "module re-export for `{}` missing in src/lib.rs (want `{module_line}`)",
                    p.name
                );
            }
            Status::Pending => {
                assert!(
                    !CARGO_TOML.contains(&format!("{} = ", p.crate_name)),
                    "pending package {} must not be wired in Cargo.toml yet",
                    p.name
                );
                assert!(
                    !LIB_RS.contains(&format!("as {};", p.module)),
                    "pending package {} must not be re-exported in src/lib.rs yet",
                    p.name
                );
            }
        }
    }
}

#[test]
fn no_unregistered_package_features_or_modules() {
    // Every `dep:rupirate-*` feature in Cargo.toml belongs to a
    // registered wired package.
    for line in CARGO_TOML.lines() {
        if let Some(rest) = line.split("= [\"dep:").nth(1) {
            // The dep may be followed by a forwarded feature
            // (`"rupirate-excel/laravel"`), so read to the quote.
            if let Some(crate_name) = rest.split('"').next() {
                if crate_name.starts_with("rupirate-") {
                    assert!(
                        PACKAGES
                            .iter()
                            .any(|p| p.crate_name == crate_name && p.is_wired()),
                        "Cargo.toml wires unregistered crate `{crate_name}`; add it to src/registry.rs"
                    );
                }
            }
        }
    }
    // Every module re-export in lib.rs is registered.
    for line in LIB_RS.lines() {
        if let Some(rest) = line.strip_prefix("pub use rupirate_") {
            if let Some(module) = rest.split(" as ").nth(1).and_then(|s| s.strip_suffix(';')) {
                assert!(
                    PACKAGES.iter().any(|p| p.module == module && p.is_wired()),
                    "src/lib.rs re-exports unregistered module `{module}`; add it to src/registry.rs"
                );
            }
        }
    }
}

#[test]
fn naming_rule_holds() {
    for p in PACKAGES {
        assert_eq!(
            p.feature,
            p.name.replace('-', "_"),
            "feature for {}",
            p.name
        );
        assert_eq!(p.module, p.feature, "module for {}", p.name);
        assert_eq!(
            p.crate_name,
            format!("rupirate-{}", p.name),
            "crate for {}",
            p.name
        );
    }
    // Locked facade decisions.
    assert!(
        CARGO_TOML.contains("default = []"),
        "default must stay empty"
    );
    assert!(
        !CARGO_TOML.lines().any(|l| l.starts_with("all =")),
        "there must be no `all` feature"
    );
    assert!(
        CARGO_TOML.contains("all-features = true"),
        "docs.rs must build with all features"
    );
    // Doctor must recognize every forwarding feature (plus `cli`)
    // as legitimate; a missing entry makes doctor report a real
    // feature as unknown (pulse_schedule drifted exactly this way).
    for feature in FORWARDING.iter().chain(["cli"].iter()) {
        assert!(
            DOCTOR_RS.contains(&format!("\"{feature}\"")),
            "doctor.rs does not list forwarding feature `{feature}`"
        );
    }
    // Documented forwarding features exist and stay documented here.
    for feature in FORWARDING {
        assert!(
            CARGO_TOML.contains(&format!("\n{feature} = ")),
            "forwarding feature `{feature}` missing from Cargo.toml"
        );
    }
}

#[test]
fn documentation_table_matches_registry() {
    for p in PACKAGES {
        let row_prefix = format!(
            "| `{}` | `{}` | `{}` | {}",
            p.feature, p.module, p.crate_name, p.version
        );
        assert!(
            DOCUMENTATION.contains(&row_prefix),
            "DOCUMENTATION.md module table is missing or stale for `{}` (want row starting `{row_prefix}`)",
            p.name
        );
    }
}
