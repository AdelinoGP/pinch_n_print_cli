use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::build_guests::{self, GuestSpec, GuestTree};
use crate::editions;
use crate::guest_namespaces::{
    ACCELERATED_DIST_NAMESPACE, ACCELERATED_GUEST_NAMESPACE, ACCELERATED_HOST_TARGET_NAMESPACE,
    TEST_SUPPORT_FEATURE,
};

const ORDINARY_DIST_NAMESPACE: &str = "dist";
const ACCELERATED_METADATA_FILE: &str = "build-metadata.toml";

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DistArgs {
    pub edition: Option<String>,
    pub debug: bool,
    pub plan_only: bool,
    /// `--force-guests`: rebuild every guest instead of only the stale ones.
    pub force_guests: bool,
    pub accelerated: bool,
    /// `--scad` / `--no-scad`: toggle the optional `scad` feature on `pnp-cli`.
    pub scad: bool,
    /// Repeatable `--extra-feature <NAME>`: non-`integrated-*` `pnp-cli` features
    /// to pass to `cargo build -p pnp-cli --features ...`.
    pub extra_features: Vec<String>,
}

impl DistArgs {
    pub(crate) fn resolved_extra_features(&self) -> Vec<String> {
        let mut features: BTreeSet<String> = self.extra_features.iter().cloned().collect();
        if self.scad {
            features.insert("scad".to_string());
        }
        features.into_iter().collect()
    }
}

pub(crate) fn parse_dist_args(args: &[String]) -> Result<DistArgs, String> {
    let mut parsed = DistArgs {
        edition: None,
        debug: false,
        plan_only: false,
        force_guests: false,
        accelerated: false,
        scad: false,
        extra_features: Vec::new(),
    };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--edition" => {
                let value = args
                    .get(i + 1)
                    .ok_or_else(|| "--edition requires a following <NAME> value".to_string())?;
                parsed.edition = Some(value.clone());
                i += 2;
            }
            "--debug" => {
                parsed.debug = true;
                i += 1;
            }
            "--plan" => {
                parsed.plan_only = true;
                i += 1;
            }
            "--force-guests" => {
                parsed.force_guests = true;
                i += 1;
            }
            "--accelerated" => {
                parsed.accelerated = true;
                i += 1;
            }
            "--scad" => {
                parsed.scad = true;
                i += 1;
            }
            "--no-scad" => {
                parsed.scad = false;
                parsed.extra_features.retain(|f| f != "scad");
                i += 1;
            }
            "--extra-feature" => {
                let value = args.get(i + 1).ok_or_else(|| {
                    "--extra-feature requires a following <NAME> value".to_string()
                })?;
                parsed.extra_features.push(value.clone());
                i += 2;
            }
            other => return Err(format!("unknown flag '{other}' for dist")),
        }
    }
    Ok(parsed)
}

#[derive(Debug)]
pub(crate) struct DistPlan {
    pub edition: String,
    pub out_dir: PathBuf,
    pub cargo_features: Vec<String>,
    pub integrated: BTreeSet<String>,
    pub external_stage: Vec<GuestSpec>,
}

impl DistPlan {
    pub(crate) fn external_stems(&self) -> Vec<String> {
        let mut stems: Vec<String> = self.external_stage.iter().filter_map(stem_of).collect();
        stems.sort();
        stems
    }
}

fn stem_of(spec: &GuestSpec) -> Option<String> {
    spec.artifact_path
        .file_stem()
        .and_then(|s| s.to_str())
        .map(str::to_owned)
}

#[cfg(test)]
pub(crate) fn plan_edition(ws_root: &Path, edition: &str) -> Result<DistPlan, String> {
    plan_edition_for_mode_with_features(ws_root, edition, false, &[])
}

#[cfg(test)]
fn plan_edition_for_mode(
    ws_root: &Path,
    edition: &str,
    accelerated: bool,
) -> Result<DistPlan, String> {
    plan_edition_for_mode_with_features(ws_root, edition, accelerated, &[])
}

fn plan_edition_for_mode_with_features(
    ws_root: &Path,
    edition: &str,
    accelerated: bool,
    extra_features: &[String],
) -> Result<DistPlan, String> {
    // Discovery first, and its own refusal: `editions::load_editions` also
    // discovers guests, so a guard after it could never run (the callee's Err
    // returns first) and would pin the callee's refusal under this gate's name.
    let (guests, skips) = build_guests::discover_guests(ws_root);
    if let Some(message) = build_guests::fatal_skip_error(&skips) {
        return Err(message);
    }
    let editions = editions::load_editions(ws_root)?;
    let spec = editions.get(edition).ok_or_else(|| {
        let available = editions
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "unknown edition '{edition}' in {} (available: {available})",
            editions::EDITIONS_CONFIG_PATH
        )
    })?;

    let mut core: Vec<GuestSpec> = guests
        .into_iter()
        .filter(|g| g.tree == GuestTree::Core)
        .collect();
    core.sort_by_key(|g| stem_of(g).unwrap_or_default());
    let core_stems: Vec<String> = core.iter().filter_map(stem_of).collect();

    let integrated: BTreeSet<String> = if spec.integrate_all {
        core_stems.iter().cloned().collect()
    } else {
        spec.integrated_modules.iter().cloned().collect()
    };

    let external_stage: Vec<GuestSpec> = core
        .into_iter()
        .filter(|g| stem_of(g).is_some_and(|s| !integrated.contains(&s)))
        .collect();

    let mut cargo_features: Vec<String> = integrated
        .iter()
        .map(|name| format!("integrated-{name}"))
        .collect();
    let dedup_extras: BTreeSet<&str> = extra_features.iter().map(String::as_str).collect();
    for feat in dedup_extras {
        if !cargo_features.iter().any(|existing| existing == feat) {
            cargo_features.push(feat.to_owned());
        }
    }

    Ok(DistPlan {
        edition: edition.to_owned(),
        out_dir: dist_output_dir(ws_root, edition, accelerated),
        cargo_features,
        integrated,
        external_stage,
    })
}

fn dist_output_dir(ws_root: &Path, edition: &str, accelerated: bool) -> PathBuf {
    let namespace = if accelerated {
        ACCELERATED_DIST_NAMESPACE
    } else {
        ORDINARY_DIST_NAMESPACE
    };
    ws_root.join("target").join(namespace).join(edition)
}

pub(crate) fn assert_staging_disjoint(
    edition: &str,
    integrated: &BTreeSet<String>,
    staged: &[String],
) -> Result<(), String> {
    for name in staged {
        if integrated.contains(name) {
            return Err(format!(
                "edition '{edition}': module '{name}' is both integrated and externally staged; \
                 the integrated and staged module sets must be disjoint \
                 (see docs/adr/0056-integrated-modules-native-dispatch.md)"
            ));
        }
    }
    Ok(())
}

pub(crate) fn pnp_cli_all_features(ws_root: &Path) -> Result<BTreeSet<String>, String> {
    let manifest_path = ws_root.join("crates").join("pnp-cli").join("Cargo.toml");
    let content = fs::read_to_string(&manifest_path)
        .map_err(|e| format!("crates/pnp-cli/Cargo.toml: unable to read manifest: {e}"))?;
    let table: toml::Table = toml::from_str(&content)
        .map_err(|e| format!("crates/pnp-cli/Cargo.toml: invalid TOML: {e}"))?;
    let features = table
        .get("features")
        .and_then(toml::Value::as_table)
        .ok_or_else(|| "crates/pnp-cli/Cargo.toml: missing [features] table".to_string())?;
    Ok(features.keys().cloned().collect())
}

pub(crate) fn verify_extra_features(
    edition: &str,
    extra_features: &[String],
    all_features: &BTreeSet<String>,
) -> Result<(), String> {
    for feature in extra_features {
        if feature == TEST_SUPPORT_FEATURE {
            return Err(format!(
                "edition '{edition}': dist output must not enable {TEST_SUPPORT_FEATURE}"
            ));
        }
        if feature.starts_with("integrated-") {
            return Err(format!(
                "edition '{edition}': '{feature}' is an integrated-module feature; configure it \
                 via {} instead of --extra-feature",
                editions::EDITIONS_CONFIG_PATH
            ));
        }
        if !all_features.contains(feature) {
            return Err(format!(
                "edition '{edition}': unknown pnp-cli feature '{feature}' \
                 (not declared in crates/pnp-cli/Cargo.toml)"
            ));
        }
    }
    Ok(())
}

pub(crate) fn verify_integrated_feature_coverage(
    edition: &str,
    integrated: &BTreeSet<String>,
    available: &BTreeSet<String>,
) -> Result<(), String> {
    let missing: Vec<String> = integrated
        .iter()
        .map(|name| format!("integrated-{name}"))
        .filter(|feature| !available.contains(feature))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "edition '{edition}': crates/pnp-cli/Cargo.toml lacks integrated feature(s) {} \
         for integrated module(s); add one `integrated-<name>` passthrough feature per module",
        missing.join(", ")
    ))
}

#[cfg(test)]
fn preflight_edition_for_mode(
    ws_root: &Path,
    edition: &str,
    accelerated: bool,
) -> Result<DistPlan, String> {
    preflight_edition_for_mode_with_features(ws_root, edition, accelerated, &[])
}

fn preflight_edition_for_mode_with_features(
    ws_root: &Path,
    edition: &str,
    accelerated: bool,
    extra_features: &[String],
) -> Result<DistPlan, String> {
    let all_features = pnp_cli_all_features(ws_root)?;
    verify_extra_features(edition, extra_features, &all_features)?;
    let plan = plan_edition_for_mode_with_features(ws_root, edition, accelerated, extra_features)?;
    let available: BTreeSet<String> = all_features
        .into_iter()
        .filter(|key| key.starts_with("integrated-"))
        .collect();
    verify_integrated_feature_coverage(&plan.edition, &plan.integrated, &available)?;
    assert_staging_disjoint(&plan.edition, &plan.integrated, &plan.external_stems())?;
    if plan
        .cargo_features
        .iter()
        .any(|feature| feature == TEST_SUPPORT_FEATURE)
    {
        return Err(format!(
            "edition '{edition}': dist output must not enable {TEST_SUPPORT_FEATURE}"
        ));
    }
    Ok(plan)
}

pub(crate) fn print_plan(plan: &DistPlan) {
    println!("edition\t{}", plan.edition);
    println!("out_dir\t{}", plan.out_dir.display());
    println!("features\t{}", plan.cargo_features.join(","));
    for name in &plan.integrated {
        println!("integrated\t{name}");
    }
    for name in plan.external_stems() {
        println!("external\t{name}");
    }
}

pub(crate) fn dist_command(ws_root: &Path, args: &DistArgs) -> i32 {
    let edition = args.edition.as_deref().unwrap_or("developer");
    let extra_features = args.resolved_extra_features();
    let plan = match preflight_edition_for_mode_with_features(
        ws_root,
        edition,
        args.accelerated,
        &extra_features,
    ) {
        Ok(plan) => plan,
        Err(e) => {
            eprintln!("xtask dist: {e}");
            return 1;
        }
    };

    if args.plan_only {
        print_plan(&plan);
        return 0;
    }

    let profile = if args.debug { "debug" } else { "release" };

    let accelerated_wrapper = if args.accelerated {
        if let Err(error) = crate::rustc_driver::clear_latch(ws_root) {
            eprintln!("xtask dist --accelerated: failed to clear driver latch: {error}");
            return 1;
        }
        match crate::rustc_driver::create_shim_wrapper(ws_root) {
            Ok(path) => Some(path),
            Err(error) => {
                eprintln!("xtask dist --accelerated: failed to create shim wrapper: {error}");
                return 1;
            }
        }
    } else {
        None
    };

    println!("xtask dist: building guest WASMs...");
    let code = if args.accelerated {
        build_guests::accelerated_build_command(ws_root, args.force_guests)
    } else {
        build_guests::build_command(ws_root, args.force_guests)
    };
    if code != 0 {
        return code;
    }

    println!("xtask dist: building pnp_cli ({profile})...");
    let mut cmd = Command::new("cargo");
    cmd.current_dir(ws_root).args(["build", "-p", "pnp-cli"]);
    if !args.debug {
        cmd.arg("--release");
    }
    if !plan.cargo_features.is_empty() {
        cmd.arg("--features").arg(plan.cargo_features.join(","));
    }
    let host_target_dir = if args.accelerated {
        Some(
            ws_root
                .join("target")
                .join(ACCELERATED_HOST_TARGET_NAMESPACE),
        )
    } else {
        None
    };
    if let Some(wrapper) = accelerated_wrapper.as_deref() {
        cmd.env(
            "CARGO_TARGET_DIR",
            host_target_dir
                .as_deref()
                .expect("accelerated host target directory"),
        )
        .env("RUSTC", wrapper)
        .env(
            crate::rustc_driver::PNP_XTASK_EXE_ENV,
            std::env::current_exe().expect("resolve current xtask executable"),
        )
        .env(crate::rustc_driver::PNP_WORKSPACE_ROOT_ENV, ws_root)
        .env(crate::rustc_driver::ACCELERATED_ENV, "1")
        .env(
            crate::rustc_driver::ACCELERATED_MODE_ENV,
            if args.debug {
                "host-debug"
            } else {
                "host-release"
            },
        );
    }
    let out = match cmd.output() {
        Ok(o) => o,
        Err(e) => {
            eprintln!("xtask dist: failed to spawn cargo: {e}");
            return 1;
        }
    };
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        eprintln!(
            "xtask dist: cargo build -p pnp-cli failed:\n{}",
            build_guests::tail_lines(&stderr, 20)
        );
        return 1;
    }

    let dist_dir = &plan.out_dir;
    match fs::remove_dir_all(dist_dir) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => {
            eprintln!("xtask dist: failed to clean {}: {e}", dist_dir.display());
            return 1;
        }
    }
    if let Err(e) = fs::create_dir_all(dist_dir) {
        eprintln!("xtask dist: failed to create {}: {e}", dist_dir.display());
        return 1;
    }

    let bin_name = if cfg!(target_os = "windows") {
        "pnp_cli.exe"
    } else {
        "pnp_cli"
    };
    let bin_src = match host_target_dir.as_deref() {
        Some(target_dir) => target_dir.join(profile).join(bin_name),
        None => ws_root.join("target").join(profile).join(bin_name),
    };
    let bin_dest = dist_dir.join(bin_name);
    if let Err(e) = fs::copy(&bin_src, &bin_dest) {
        eprintln!(
            "xtask dist: failed to copy {} -> {}: {e}",
            bin_src.display(),
            bin_dest.display()
        );
        return 1;
    }

    let modules_dir = dist_dir.join("modules");
    if let Err(e) = fs::create_dir_all(&modules_dir) {
        eprintln!(
            "xtask dist: failed to create {}: {e}",
            modules_dir.display()
        );
        return 1;
    }

    let mut module_count = 0usize;
    for spec in &plan.external_stage {
        let wasm_src = dist_guest_artifact_path(ws_root, spec, args.accelerated);
        let toml_src = if args.accelerated {
            ws_root.join(&spec.artifact_path).with_extension("toml")
        } else {
            wasm_src.with_extension("toml")
        };
        let stem = match stem_of(spec) {
            Some(s) => s,
            None => {
                eprintln!(
                    "xtask dist: artifact_path missing stem: {}",
                    spec.artifact_path.display()
                );
                return 1;
            }
        };
        let dest_dir = modules_dir.join(&stem);
        if let Err(e) = fs::create_dir_all(&dest_dir) {
            eprintln!("xtask dist: failed to create {}: {e}", dest_dir.display());
            return 1;
        }
        let wasm_dest = dest_dir.join(format!("{stem}.wasm"));
        let toml_dest = dest_dir.join(format!("{stem}.toml"));
        if let Err(e) = fs::copy(&wasm_src, &wasm_dest) {
            eprintln!(
                "xtask dist: failed to copy {} -> {}: {e}",
                wasm_src.display(),
                wasm_dest.display()
            );
            return 1;
        }
        if let Err(e) = fs::copy(&toml_src, &toml_dest) {
            eprintln!(
                "xtask dist: failed to copy {} -> {}: {e}",
                toml_src.display(),
                toml_dest.display()
            );
            return 1;
        }
        module_count += 1;
    }

    let mut staged: Vec<String> = Vec::new();
    let entries = match fs::read_dir(&modules_dir) {
        Ok(entries) => entries,
        Err(e) => {
            eprintln!(
                "xtask dist: failed to re-read {}: {e}",
                modules_dir.display()
            );
            return 1;
        }
    };
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(e) => {
                eprintln!(
                    "xtask dist: failed to read an entry in {}: {e}",
                    modules_dir.display()
                );
                return 1;
            }
        };
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if let Some(name) = entry.file_name().to_str() {
                staged.push(name.to_owned());
            }
        }
    }
    staged.sort();
    if let Err(e) = assert_staging_disjoint(&plan.edition, &plan.integrated, &staged) {
        eprintln!("xtask dist: {e}");
        return 1;
    }

    if args.accelerated {
        if let Err(error) = write_accelerated_metadata(dist_dir, &plan.edition, profile) {
            eprintln!(
                "xtask dist: failed to write accelerated metadata in {}: {error}",
                dist_dir.display()
            );
            return 1;
        }
    }

    println!(
        "xtask dist: edition '{}' staged 1 binary + {module_count} modules into {}",
        plan.edition,
        dist_dir.display()
    );
    0
}

fn dist_guest_artifact_path(ws_root: &Path, spec: &GuestSpec, accelerated: bool) -> PathBuf {
    if !accelerated {
        return ws_root.join(&spec.artifact_path);
    }

    let relative = spec
        .artifact_path
        .strip_prefix(ws_root)
        .unwrap_or(&spec.artifact_path);
    ws_root
        .join("target")
        .join(ACCELERATED_GUEST_NAMESPACE)
        .join("artifacts")
        .join(relative)
}

fn write_accelerated_metadata(dist_dir: &Path, edition: &str, profile: &str) -> io::Result<()> {
    let metadata = format!(
        "mode = \"accelerated\"\nedition = \"{edition}\"\nprofile = \"{profile}\"\nperimeter_spatial_test_support = false\n"
    );
    fs::write(dist_dir.join(ACCELERATED_METADATA_FILE), metadata)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|s| (*s).to_string()).collect()
    }

    /// Fixture root with cleanup. Never gated on existence: a missing fixture
    /// must fail the test, not skip it.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system clock before unix epoch")
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "pnp-xtask-dist-{tag}-{}-{nonce}",
                std::process::id()
            ));
            fs::create_dir_all(&path).expect("create temporary test directory");
            Self(path)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// AC-4 (dist half): the packaging plan must refuse a fatal discovery skip
    /// at its own gate. The fixture's editions config is deliberately malformed,
    /// so "invalid integrated_modules" surfacing means the guard ran too late
    /// (after `editions::load_editions`) or not at all.
    #[test]
    fn dist_plan_refuses_a_fatal_discovery_skip() {
        let temp = TempDir::new("broken-guest");
        let broken_dir = temp.0.join("crates/slicer-wasm-host/test-guests/broken");
        fs::create_dir_all(&broken_dir).expect("create broken guest dir");
        fs::write(
            broken_dir.join("Cargo.toml"),
            "[package]\nname = \"broken\"\nversion = \"0.1.0\"\n",
        )
        .expect("write broken manifest");
        let config_dir = temp.0.join("dist");
        fs::create_dir_all(&config_dir).expect("create dist dir");
        fs::write(
            config_dir.join("editions.toml"),
            "[edition.developer]\nintegrate_all = false\n",
        )
        .expect("write malformed editions config");

        let expected = build_guests::fatal_skip_error(&build_guests::discover_guests(&temp.0).1)
            .expect("fixture must carry a fatal discovery skip");
        let error = plan_edition(&temp.0, "developer")
            .expect_err("a fatal discovery skip must refuse the edition plan");
        assert_eq!(
            error, expected,
            "the refusal must be discovery's own message, not a config error"
        );
        assert!(
            !error.contains("invalid integrated_modules"),
            "the config error means the guard ran after load_editions: {error}"
        );
    }

    fn core_stems() -> BTreeSet<String> {
        let ws_root = build_guests::workspace_root();
        let (guests, _skips) = build_guests::discover_guests(&ws_root);
        guests
            .iter()
            .filter(|g| g.tree == GuestTree::Core)
            .filter_map(stem_of)
            .collect()
    }

    #[test]
    fn dist_plan_developer_stages_every_core_module() {
        let ws_root = build_guests::workspace_root();
        let plan = plan_edition(&ws_root, "developer").expect("developer edition plans");
        assert!(plan.cargo_features.is_empty());
        assert!(plan.integrated.is_empty());
        let staged: BTreeSet<String> = plan.external_stems().into_iter().collect();
        assert_eq!(staged, core_stems());
        assert!(plan
            .out_dir
            .ends_with(Path::new("target").join("dist").join("developer")));
    }

    #[test]
    fn dist_plan_hybrid_derives_features_and_complement() {
        let ws_root = build_guests::workspace_root();
        let editions = editions::load_editions(&ws_root).expect("editions config loads");
        let hybrid_integrated: BTreeSet<String> = editions["hybrid"]
            .integrated_modules
            .iter()
            .cloned()
            .collect();
        let plan = plan_edition(&ws_root, "hybrid").expect("hybrid edition plans");
        assert_eq!(plan.integrated, hybrid_integrated);
        let expected_features: Vec<String> = hybrid_integrated
            .iter()
            .map(|name| format!("integrated-{name}"))
            .collect();
        assert_eq!(plan.cargo_features, expected_features);
        let core = core_stems();
        let expected_external: BTreeSet<String> =
            core.difference(&hybrid_integrated).cloned().collect();
        let staged: BTreeSet<String> = plan.external_stems().into_iter().collect();
        assert_eq!(staged, expected_external);
        assert_eq!(
            plan.external_stage.len() + plan.integrated.len(),
            core.len()
        );
        assert!(staged.is_disjoint(&plan.integrated));
    }

    #[test]
    fn dist_plan_integrated_stages_nothing_externally() {
        let ws_root = build_guests::workspace_root();
        let plan = plan_edition(&ws_root, "integrated").expect("integrated edition plans");
        let core = core_stems();
        assert_eq!(plan.integrated, core);
        assert!(plan.external_stage.is_empty());
        let expected_features: Vec<String> = core
            .iter()
            .map(|name| format!("integrated-{name}"))
            .collect();
        assert_eq!(plan.cargo_features, expected_features);
    }

    #[test]
    fn dist_arg_parsing_accepts_edition_and_debug_in_any_order() {
        for args in [
            strings(&["--edition", "hybrid", "--debug"]),
            strings(&["--debug", "--edition", "hybrid"]),
        ] {
            let parsed = parse_dist_args(&args).expect("valid flag order parses");
            assert_eq!(parsed.edition.as_deref(), Some("hybrid"));
            assert!(parsed.debug);
            assert!(!parsed.plan_only);
        }
        let plan_only = parse_dist_args(&strings(&["--plan"])).expect("--plan parses");
        assert!(plan_only.plan_only);
        assert_eq!(plan_only.edition, None);
        assert!(!plan_only.debug);
        let defaults = parse_dist_args(&strings(&[])).expect("empty args parse");
        assert_eq!(defaults.edition, None);
        assert!(!defaults.debug);
        assert!(!defaults.plan_only);
        assert!(!defaults.accelerated);
        let err = parse_dist_args(&strings(&["--edition"]))
            .expect_err("--edition without a value must fail");
        assert!(err.contains("--edition"));
        assert!(parse_dist_args(&strings(&["--nope"])).is_err());
    }

    #[test]
    fn accelerated_entry_points_flag_parses() {
        let parsed = parse_dist_args(&strings(&["--accelerated", "--edition", "hybrid"]))
            .expect("accelerated dist flag parses");
        assert!(parsed.accelerated);
        assert_eq!(parsed.edition.as_deref(), Some("hybrid"));
    }

    #[test]
    fn accelerated_entry_points_dist_never_enables_test_support() {
        let ws_root = build_guests::workspace_root();
        let plan = plan_edition_for_mode(&ws_root, "developer", true)
            .expect("accelerated developer edition plans");
        assert!(plan
            .cargo_features
            .iter()
            .all(|feature| feature != TEST_SUPPORT_FEATURE));
        assert!(preflight_edition_for_mode(&ws_root, "developer", true)
            .expect("accelerated preflight succeeds")
            .cargo_features
            .iter()
            .all(|feature| feature != TEST_SUPPORT_FEATURE));
    }

    #[test]
    fn accelerated_entry_points_use_mode_distinct_staging_path() {
        let ws_root = build_guests::workspace_root();
        let ordinary = plan_edition(&ws_root, "developer").expect("ordinary plan succeeds");
        let accelerated =
            plan_edition_for_mode(&ws_root, "developer", true).expect("accelerated plan succeeds");
        assert!(ordinary
            .out_dir
            .ends_with(Path::new("target").join("dist").join("developer")));
        assert!(accelerated.out_dir.ends_with(
            Path::new("target")
                .join("dist-accelerated")
                .join("developer")
        ));
        assert_ne!(ordinary.out_dir, accelerated.out_dir);
    }

    #[test]
    fn accelerated_entry_points_ordinary_mode_unchanged() {
        let defaults = parse_dist_args(&strings(&[])).expect("ordinary dist defaults parse");
        assert!(!defaults.accelerated);
        let ws_root = build_guests::workspace_root();
        let plan = plan_edition(&ws_root, "developer").expect("ordinary plan succeeds");
        assert!(plan
            .out_dir
            .ends_with(Path::new("target").join("dist").join("developer")));
    }

    #[test]
    fn dist_args_parse_force_guests() {
        let forced = parse_dist_args(&strings(&["--force-guests"])).expect("--force-guests parses");
        assert!(forced.force_guests);

        let defaults = parse_dist_args(&strings(&[])).expect("empty args parse");
        assert!(
            !defaults.force_guests,
            "dist must default to the incremental guest build"
        );

        let combined = parse_dist_args(&strings(&["--edition", "hybrid", "--force-guests"]))
            .expect("--force-guests composes with other flags");
        assert_eq!(combined.edition.as_deref(), Some("hybrid"));
        assert!(combined.force_guests);
    }

    #[test]
    fn dist_disjointness_rejects_integrated_module_in_staged_set() {
        let integrated: BTreeSet<String> = ["x".to_string()].into_iter().collect();
        let err = assert_staging_disjoint("hybrid", &integrated, &["x".to_string()])
            .expect_err("overlap must fail");
        assert!(err.contains('x'));
        assert!(err.contains("hybrid"));
        assert!(err.contains("disjoint"));
        assert!(assert_staging_disjoint("hybrid", &integrated, &["y".to_string()]).is_ok());
    }

    #[test]
    fn dist_registry_coverage_rejects_missing_pnp_cli_feature() {
        let integrated: BTreeSet<String> = ["y".to_string()].into_iter().collect();
        let available: BTreeSet<String> = BTreeSet::new();
        let err = verify_integrated_feature_coverage("hybrid", &integrated, &available)
            .expect_err("missing feature must fail");
        assert!(err.contains('y'));
        assert!(err.contains("hybrid"));
        assert!(err.contains("crates/pnp-cli/Cargo.toml"));
    }

    #[test]
    fn dist_args_parse_scad_and_extra_features() {
        let defaults = parse_dist_args(&strings(&[])).expect("defaults parse");
        assert!(!defaults.scad);
        assert!(defaults.resolved_extra_features().is_empty());

        let with_scad =
            parse_dist_args(&strings(&["--edition", "hybrid", "--scad"])).expect("--scad parses");
        assert!(with_scad.scad);
        assert_eq!(with_scad.resolved_extra_features(), vec!["scad"]);

        let toggled_off =
            parse_dist_args(&strings(&["--scad", "--no-scad"])).expect("--no-scad overrides");
        assert!(!toggled_off.scad);
        assert!(toggled_off.resolved_extra_features().is_empty());

        let with_extra = parse_dist_args(&strings(&[
            "--extra-feature",
            "scad",
            "--extra-feature",
            "report",
            "--scad",
        ]))
        .expect("--extra-feature parses and deduplicates");
        assert_eq!(with_extra.resolved_extra_features(), vec!["report", "scad"]);

        let err = parse_dist_args(&strings(&["--extra-feature"]))
            .expect_err("--extra-feature without value must fail");
        assert!(err.contains("--extra-feature"));
    }

    #[test]
    fn dist_plan_with_scad_combines_with_edition_features_and_validates() {
        let ws_root = build_guests::workspace_root();
        let dev_plan = preflight_edition_for_mode_with_features(
            &ws_root,
            "developer",
            false,
            &["scad".to_string()],
        )
        .expect("developer + scad preflight succeeds");
        assert_eq!(dev_plan.cargo_features, vec!["scad"]);

        let hybrid_plan = preflight_edition_for_mode_with_features(
            &ws_root,
            "hybrid",
            false,
            &["scad".to_string()],
        )
        .expect("hybrid + scad preflight succeeds");
        assert!(hybrid_plan.cargo_features.iter().any(|f| f == "scad"));
        assert!(hybrid_plan
            .cargo_features
            .iter()
            .any(|f| f == "integrated-classic-perimeters"));

        let err_unknown = preflight_edition_for_mode_with_features(
            &ws_root,
            "developer",
            false,
            &["not-a-real-feature".to_string()],
        )
        .expect_err("unknown extra feature must fail");
        assert!(err_unknown.contains("not-a-real-feature"));

        let err_integrated = preflight_edition_for_mode_with_features(
            &ws_root,
            "developer",
            false,
            &["integrated-classic-perimeters".to_string()],
        )
        .expect_err("integrated-* via --extra-feature must fail");
        assert!(err_integrated.contains("editions.toml"));

        let err_test_support = preflight_edition_for_mode_with_features(
            &ws_root,
            "developer",
            false,
            &[TEST_SUPPORT_FEATURE.to_string()],
        )
        .expect_err("test-support feature must fail");
        assert!(err_test_support.contains(TEST_SUPPORT_FEATURE));
    }
}
