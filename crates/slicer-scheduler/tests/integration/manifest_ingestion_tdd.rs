#![allow(missing_docs)]

use std::fs;
use std::path::{Path, PathBuf};

use slicer_ir::SemVer;
use slicer_scheduler::{
    load_module_from_paths, load_modules_from_roots, DiagnosticLevel, LoadErrorKind, LoadedModule,
};
use tempfile::TempDir;

#[test]
fn valid_manifest_is_normalized_into_loaded_module_runtime_fields() {
    let fixture = ModuleFixture::new("valid-manifest");
    let manifest_path = fixture.write_module(
        "tpms",
        valid_manifest_toml("com.community.tpms-infill", "Layer::Infill", true),
        true,
    );
    let wasm_path = manifest_path.with_extension("wasm");

    let module = load_module_from_paths(&manifest_path, &wasm_path)
        .expect("valid manifest + paired wasm should load into a runtime record");

    assert_loaded_module_basics(&module, &wasm_path);
    assert_eq!(
        module.ir_reads(),
        &[
            String::from("SliceIR.regions.infill_areas"),
            String::from("RegionMapIR"),
        ]
    );
    assert_eq!(
        module.ir_writes(),
        &[String::from("InfillIR.regions.sparse_infill")]
    );
    assert_eq!(module.claims(), &[String::from("infill-generator")]);
    assert_eq!(module.requires_claims(), &[String::from("region-map")]);
    assert_eq!(
        module.incompatible_with(),
        &[String::from("com.community.lines-*")]
    );
    assert_eq!(
        module.requires_modules(),
        &[String::from("com.community.support-prep")]
    );
    assert_eq!(module.min_host_version(), semver(0, 5, 0));
    assert_eq!(module.min_ir_schema(), semver(1, 2, 0));
    assert_eq!(module.max_ir_schema(), Some(semver(2, 0, 0)));
    assert!(module.layer_parallel_safe());
}

#[test]
fn per_field_denied_scopes_round_trip_through_ingestion() {
    let fixture = ModuleFixture::new("denied-scopes");
    let manifest_path = fixture.write_module(
        "scopes",
        valid_manifest_toml("com.community.scopes", "Layer::Infill", true).replace(
            "\n[hints]\n",
            "\n[config.schema.density]\ntype = \"float\"\ndenied_scopes = [\"region\", \"layer\"]\n\n[hints]\n",
        ),
        true,
    );

    let module = load_module_from_paths(&manifest_path, &manifest_path.with_extension("wasm"))
        .expect("per-field denied_scopes manifest should load");

    let density = module
        .config_schema()
        .entries
        .get("density")
        .expect("config.schema.density entry should be parsed");
    assert_eq!(
        density.denied_scopes,
        vec![String::from("region"), String::from("layer"),],
        "denied_scopes is the sole scope-eligibility authority and must round-trip"
    );
}

#[test]
fn unknown_stage_is_a_fatal_structured_error_with_path_and_field_context() {
    let fixture = ModuleFixture::new("unknown-stage");
    let manifest_path = fixture.write_module(
        "bad-stage",
        valid_manifest_toml("com.community.bad-stage", "Layer::TypoStage", true),
        true,
    );

    let error = load_module_from_paths(&manifest_path, &manifest_path.with_extension("wasm"))
        .expect_err("unknown stage should be rejected during ingestion");

    assert_eq!(error.path, manifest_path);
    assert_eq!(error.field.as_deref(), Some("stage.id"));
    assert_ne!(error.kind, LoadErrorKind::NotImplemented);
    assert!(
        error.message.contains("Layer::TypoStage"),
        "error should name the unknown stage: {error:?}"
    );
}

#[test]
fn manifest_is_not_loadable_without_same_stem_wasm_beside_it() {
    let fixture = ModuleFixture::new("missing-wasm");
    let manifest_path = fixture.write_module(
        "missing-wasm",
        valid_manifest_toml("com.community.missing-wasm", "Layer::Infill", true),
        false,
    );

    let error = load_module_from_paths(&manifest_path, &manifest_path.with_extension("wasm"))
        .expect_err("manifest without same-stem wasm should be rejected");

    assert_eq!(error.path, manifest_path);
    assert_eq!(error.field.as_deref(), Some("wasm_path"));
    assert!(
        error.message.contains("same-stem") || error.message.contains(".wasm"),
        "error should explain the missing paired wasm requirement: {error:?}"
    );
}

#[test]
fn higher_precedence_root_wins_duplicate_module_ids_and_emits_warning() {
    let fixture = ModuleFixture::new("duplicate-roots");
    let high = fixture.root().join("01-cli-root");
    let low = fixture.root().join("02-config-root");
    fs::create_dir_all(&high).expect("create high precedence root");
    fs::create_dir_all(&low).expect("create low precedence root");

    write_module_in(
        &high,
        "shared-module",
        &valid_manifest_toml("com.community.duplicate", "Layer::Infill", true),
        true,
    );
    write_module_in(
        &low,
        "shared-module",
        &valid_manifest_toml("com.community.duplicate", "Layer::Support", true),
        true,
    );

    let report = load_modules_from_roots(&[high.clone(), low.clone()])
        .expect("duplicate ids across roots should warn, not abort the full scan");

    assert_eq!(
        report.modules.len(),
        1,
        "earlier root should win duplicate resolution"
    );
    assert_eq!(report.modules[0].id(), "com.community.duplicate");
    assert_eq!(report.modules[0].stage(), "Layer::Infill");

    let warning = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.level == DiagnosticLevel::Warning)
        .expect("later duplicate should emit a warning diagnostic");
    assert_eq!(warning.field.as_deref(), Some("module.id"));
    assert_eq!(warning.path, low.join("shared-module.toml"));
    assert!(
        warning.message.contains("com.community.duplicate"),
        "warning should name the duplicate module id: {warning:?}"
    );
}

#[test]
fn bad_root_is_skipped_with_diagnostic_and_other_roots_still_load() {
    let fixture = ModuleFixture::new("bad-root-skip");
    let good = fixture.root().join("01-good-root");
    let bad = fixture.root().join("02-does-not-exist");
    fs::create_dir_all(&good).expect("create good root");

    write_module_in(
        &good,
        "shared-module",
        &valid_manifest_toml("com.community.good", "Layer::Infill", true),
        true,
    );

    let report = load_modules_from_roots(&[good.clone(), bad.clone()])
        .expect("a bad root must not abort the whole scan");

    assert_eq!(
        report.modules.len(),
        1,
        "the good root's module should still load"
    );
    assert_eq!(report.modules[0].id(), "com.community.good");

    let error = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .expect("the unreadable root should emit an error-level diagnostic");
    assert_eq!(error.path, bad);
}

#[test]
fn all_roots_bad_returns_ok_with_empty_modules_and_error_diagnostics() {
    let fixture = ModuleFixture::new("all-roots-bad");
    let bad = fixture.root().join("does-not-exist");

    let report = load_modules_from_roots(&[bad.clone()])
        .expect("an unreadable root must not turn into a hard Err");

    assert!(report.modules.is_empty());
    let error = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .expect("the unreadable root should emit an error-level diagnostic");
    assert_eq!(error.path, bad);
}

// Legacy manifest key tolerance

#[test]
fn wit_world_key_is_ignored() {
    let fixture = ModuleFixture::new("wit-world-ignored");
    let omitted_path = fixture.write_module(
        "omitted",
        valid_manifest_toml("com.community.wit-world-omitted", "Layer::Infill", true),
        true,
    );
    let retained_manifest =
        valid_manifest_toml("com.community.wit-world-retained", "Layer::Infill", true).replace(
            "\n[stage]\n",
            "\nwit-world = \"slicer:legacy-world@99.0.0\"\n\n[stage]\n",
        );
    let retained_path = fixture.write_module("retained", retained_manifest, true);

    let omitted = load_module_from_paths(&omitted_path, &omitted_path.with_extension("wasm"))
        .expect("manifest without the legacy key should load");
    let retained = load_module_from_paths(&retained_path, &retained_path.with_extension("wasm"))
        .expect("manifest with the legacy key should load");

    assert_eq!(omitted.stage(), "Layer::Infill");
    assert_eq!(retained.stage(), "Layer::Infill");
}

#[test]
fn lexical_order_within_one_root_deterministically_breaks_duplicate_ids() {
    let fixture = ModuleFixture::new("duplicate-same-root");

    write_module_in(
        fixture.root(),
        "00-first",
        &valid_manifest_toml("com.community.same-root-duplicate", "Layer::Infill", true),
        true,
    );
    let losing_manifest = write_module_in(
        fixture.root(),
        "99-second",
        &valid_manifest_toml("com.community.same-root-duplicate", "Layer::Support", true),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("duplicate ids in one root should resolve deterministically");

    assert_eq!(report.modules.len(), 1);
    assert_eq!(report.modules[0].id(), "com.community.same-root-duplicate");
    assert_eq!(report.modules[0].stage(), "Layer::Infill");

    let warning = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.level == DiagnosticLevel::Warning)
        .expect("later duplicate in lexical order should emit a warning");
    assert_eq!(warning.path, losing_manifest);
    assert_eq!(warning.field.as_deref(), Some("module.id"));
}

#[test]
fn finalization_manifest_true_parallel_hint_warns_and_normalizes_to_serialized_runtime_mode() {
    let fixture = ModuleFixture::new("finalization-hint");
    let manifest_path = fixture.write_module(
        "finalize",
        valid_manifest_toml(
            "com.community.finalizer",
            "PostPass::LayerFinalization",
            true,
        ),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("finalization module should still load with a warning");

    assert_eq!(report.modules.len(), 1);
    assert_eq!(report.modules[0].id(), "com.community.finalizer");
    assert!(!report.modules[0].layer_parallel_safe());

    let warning = report
        .diagnostics
        .iter()
        .find(|diagnostic| diagnostic.path == manifest_path)
        .expect("finalization parallel hint should emit a deterministic warning");
    assert_eq!(warning.level, DiagnosticLevel::Warning);
    assert_eq!(warning.field.as_deref(), Some("hints.layer-parallel-safe"));
    assert!(warning.message.contains("PostPass::LayerFinalization"));
}

#[test]
fn malformed_schema_error_surfaces_manifest_path_and_field_name() {
    let fixture = ModuleFixture::new("schema-error");
    let manifest_path = fixture.write_module(
        "schema-error",
        r#"
[module]
id = "com.community.schema-error"
version = "1.2"
display-name = "Schema Error"
description = "invalid semver for version"
author = "community"
license = "MIT"
homepage = "https://example.invalid/schema-error"
[stage]
id = "Layer::Infill"

[ir-access]
reads = []
writes = []

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.5.0"
min-ir-schema = "1.2.0"
max-ir-schema = "2.0.0"

[config.schema]

[hints]
layer-parallel-safe = true
        "#
        .to_string(),
        true,
    );

    let error = load_module_from_paths(&manifest_path, &manifest_path.with_extension("wasm"))
        .expect_err("schema errors should surface as structured load failures");

    assert_eq!(error.path, manifest_path);
    assert_eq!(error.field.as_deref(), Some("module.version"));
    assert!(
        error.message.contains("version"),
        "schema error should mention the offending field: {error:?}"
    );
}

fn assert_loaded_module_basics(module: &LoadedModule, wasm_path: &Path) {
    assert_eq!(module.id(), "com.community.tpms-infill");
    assert_eq!(module.version(), semver(1, 2, 0));
    assert_eq!(module.stage(), "Layer::Infill");
    assert_eq!(module.wasm_path(), wasm_path);
}

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn write_module_in(root: &Path, stem: &str, manifest: &str, with_wasm: bool) -> PathBuf {
    let manifest_path = root.join(format!("{stem}.toml"));
    fs::write(&manifest_path, manifest).expect("write manifest fixture");

    if with_wasm {
        fs::write(root.join(format!("{stem}.wasm")), b"placeholder wasm")
            .expect("write wasm fixture");
    }

    manifest_path
}

fn valid_manifest_toml(id: &str, stage: &str, layer_parallel_safe: bool) -> String {
    format!(
        r#"
[module]
id = "{id}"
version = "1.2.0"
display-name = "Fixture Module"
description = "fixture manifest"
author = "community"
license = "MIT"
homepage = "https://example.invalid/{id}"
[stage]
id = "{stage}"

[ir-access]
reads = ["SliceIR.regions.infill_areas", "RegionMapIR"]
writes = ["InfillIR.regions.sparse_infill"]

[claims]
holds = ["infill-generator"]
requires = ["region-map"]

[compatibility]
incompatible-with = ["com.community.lines-*"]
requires = ["com.community.support-prep"]
min-host-version = "0.5.0"
min-ir-schema = "1.2.0"
max-ir-schema = "2.0.0"

[config.schema]

[hints]
layer-parallel-safe = {layer_parallel_safe}
"#
    )
}

struct ModuleFixture {
    temp_dir: TempDir,
}

impl ModuleFixture {
    fn new(label: &str) -> Self {
        let temp_dir = tempfile::Builder::new()
            .prefix(&format!("manifest-ingestion-{label}-"))
            .tempdir()
            .expect("create temp fixture dir");
        Self { temp_dir }
    }

    fn root(&self) -> &Path {
        self.temp_dir.path()
    }

    fn write_module(&self, stem: &str, manifest: String, with_wasm: bool) -> PathBuf {
        write_module_in(self.root(), stem, &manifest, with_wasm)
    }
}

// â”€â”€ Subdirectory discovery â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn write_module_in_subdir(
    root: &Path,
    dir_name: &str,
    stem: &str,
    manifest: &str,
    with_wasm: bool,
) -> PathBuf {
    let subdir = root.join(dir_name);
    fs::create_dir_all(&subdir).expect("create module subdirectory");
    write_module_in(&subdir, stem, manifest, with_wasm)
}

#[test]
fn discovery_finds_manifests_in_immediate_subdirectories() {
    let fixture = ModuleFixture::new("subdir-discovery");

    // Module A in a subdirectory
    write_module_in_subdir(
        fixture.root(),
        "my-infill",
        "my-infill",
        &valid_manifest_toml("com.core.my-infill", "Layer::Infill", true),
        true,
    );

    // Module B in a different subdirectory
    write_module_in_subdir(
        fixture.root(),
        "my-support",
        "my-support",
        &valid_manifest_toml("com.core.my-support", "Layer::Support", true),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("subdirectory modules should be discoverable");

    assert_eq!(
        report.modules.len(),
        2,
        "should discover both modules in subdirectories"
    );

    let ids: Vec<&str> = report.modules.iter().map(|m| m.id()).collect();
    assert!(ids.contains(&"com.core.my-infill"));
    assert!(ids.contains(&"com.core.my-support"));
}

#[test]
fn discovery_excludes_cargo_toml_in_subdirectories() {
    let fixture = ModuleFixture::new("cargo-exclusion");

    let subdir = fixture.root().join("my-module");
    fs::create_dir_all(&subdir).expect("create module subdir");

    // Write Cargo.toml (should be ignored)
    fs::write(subdir.join("Cargo.toml"), "[package]\nname = \"my-module\"")
        .expect("write Cargo.toml");

    // Write the actual module manifest
    write_module_in(
        &subdir,
        "my-module",
        &valid_manifest_toml("com.core.my-module", "Layer::Infill", true),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("discovery should load module but skip Cargo.toml");

    assert_eq!(report.modules.len(), 1);
    assert_eq!(report.modules[0].id(), "com.core.my-module");
}

#[test]
fn discovery_mixes_flat_and_subdirectory_manifests() {
    let fixture = ModuleFixture::new("mixed-layout");

    // Flat manifest in root
    write_module_in(
        fixture.root(),
        "flat-module",
        &valid_manifest_toml("com.community.flat", "Layer::Infill", true),
        true,
    );

    // Subdirectory manifest
    write_module_in_subdir(
        fixture.root(),
        "subdir-module",
        "subdir-module",
        &valid_manifest_toml("com.core.subdir", "Layer::Perimeters", true),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("should discover both flat and subdirectory modules");

    assert_eq!(report.modules.len(), 2);
    let ids: Vec<&str> = report.modules.iter().map(|m| m.id()).collect();
    assert!(ids.contains(&"com.community.flat"));
    assert!(ids.contains(&"com.core.subdir"));
}

// Core-module tree (real, committed manifests)

/// The committed `modules/core-modules` tree. It is tracked in git, so a
/// missing directory is a broken checkout, not a context this test may skip.
fn core_modules_root() -> PathBuf {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/core-modules");
    assert!(
        root.is_dir(),
        "committed core-module tree is missing at {}; a missing directory is a broken checkout",
        root.display()
    );
    root
}

/// Independent filesystem scan mirroring `discover_manifest_paths` in
/// `crates/slicer-scheduler/src/manifest.rs`: root-level `*.toml` plus every
/// immediate subdirectory's `*.toml`, never a file named `Cargo.toml`. It calls
/// no `slicer_scheduler` function, so a discovery regression cannot hide here.
fn core_module_manifest_paths(root: &Path) -> Vec<PathBuf> {
    let is_module_manifest = |path: &Path| {
        path.extension().and_then(|value| value.to_str()) == Some("toml")
            && path.file_name().and_then(|name| name.to_str()) != Some("Cargo.toml")
    };

    let mut manifests = Vec::new();
    let entries = fs::read_dir(root)
        .unwrap_or_else(|error| panic!("failed to read {}: {error}", root.display()));
    for entry in entries {
        let path = entry
            .unwrap_or_else(|error| panic!("failed to enumerate {}: {error}", root.display()))
            .path();
        if is_module_manifest(&path) {
            manifests.push(path.clone());
        }
        // A non-directory makes `read_dir` fail; production discovery uses the
        // same `if let Ok(..)` shape for its one-level subdirectory walk.
        if let Ok(sub_entries) = fs::read_dir(&path) {
            for sub_entry in sub_entries {
                let sub_path = sub_entry
                    .unwrap_or_else(|error| {
                        panic!("failed to enumerate {}: {error}", path.display())
                    })
                    .path();
                if is_module_manifest(&sub_path) {
                    manifests.push(sub_path);
                }
            }
        }
    }

    manifests.sort();
    manifests
}

#[test]
fn core_modules_directory_is_discoverable_and_all_load() {
    let root = core_modules_root();
    let scanned = core_module_manifest_paths(&root);
    assert!(
        !scanned.is_empty(),
        "independent scan of {} found no core module manifests",
        root.display()
    );

    let report = load_modules_from_roots(&[root])
        .expect("all core module manifests should load without errors");

    let mut loaded: Vec<PathBuf> = report
        .modules
        .iter()
        .map(|module| module.wasm_path().with_extension("toml"))
        .collect();
    loaded.sort();
    assert_eq!(
        loaded, scanned,
        "loaded modules must match the independent filesystem scan"
    );
    // Base 24 + Packet 12 (crosshatch-infill, monotonic-infill) + Packet 61
    // (support-linker, traditional-support-body, traditional-support-body-honeycomb)
    // + Packet 62 (fan-mover) + Packet 16 (traditional-support-interface-grid)
    // + Packet 13 (lateral-lattice-infill, lateral-honeycomb-infill, locked-zag-infill)
    // + Packet 14 (monotonicline-infill, alignedrectilinear-infill, concentric-infill,
    //   hilbert-curve-infill, archimedean-chords-infill, octagram-spiral-infill)
    // + Packet 74 (z-anti-aliasing) + Packet 43 (conical-overhang)
    // + Packet 53 (traditional-support-body-grid) + Packet 49 (slice-compensation)
    // + Packet 36 (pressure-equalizer) + Packet 50 (polyhole) + Packet 63 (infill-gap-fill)
    // + Packet 52 (interlocking-beams) + Packet 05 (print-validator)
    // + Packet orca-feature-gaps_10 (perlin, billow, ridged-multi, voronoi, ripple fuzzy-skin) = 54.
    assert_eq!(
        report.modules.len(),
        54,
        "the core-module tree must report exactly 54 core modules"
    );

    // Verify no errors in diagnostics (warnings are ok)
    let errors: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Error)
        .collect();
    assert!(
        errors.is_empty(),
        "core module discovery should produce no errors: {errors:?}"
    );

    // Verify all modules have valid stages
    for module in &report.modules {
        assert!(
            !module.stage().is_empty(),
            "module {} must have a stage",
            module.id()
        );
    }

    // Verify we have modules covering key stages
    let stages: Vec<&str> = report.modules.iter().map(|m| m.stage()).collect();
    assert!(
        stages.contains(&"Layer::Infill"),
        "should have infill modules"
    );
    assert!(
        stages.contains(&"Layer::Perimeters"),
        "should have perimeter modules"
    );
    assert!(
        stages.contains(&"Layer::Support"),
        "should have support modules"
    );
    assert!(
        stages.contains(&"PrePass::LayerPlanning"),
        "should have layer planner"
    );
    assert!(
        stages.contains(&"PostPass::LayerFinalization"),
        "should have finalization modules"
    );
}

#[test]
fn core_module_ids_are_unique() {
    let root = core_modules_root();
    let scanned = core_module_manifest_paths(&root);
    assert!(
        !scanned.is_empty(),
        "independent scan of {} found no core module manifests",
        root.display()
    );

    // The loader drops duplicate ids with a warning, so a dedup-length check on
    // `report.modules` could never fail. Derive the declared ids independently.
    let mut scanned_ids: Vec<String> = scanned
        .iter()
        .map(|path| {
            let text = fs::read_to_string(path)
                .unwrap_or_else(|error| panic!("failed to read {}: {error}", path.display()));
            let manifest: toml::Value = toml::from_str(&text)
                .unwrap_or_else(|error| panic!("failed to parse {}: {error}", path.display()));
            manifest
                .get("module")
                .and_then(|module| module.get("id"))
                .and_then(toml::Value::as_str)
                .unwrap_or_else(|| panic!("manifest {} has no string [module].id", path.display()))
                .to_string()
        })
        .collect();
    scanned_ids.sort();

    let mut unique_ids = scanned_ids.clone();
    unique_ids.dedup();
    assert_eq!(
        unique_ids.len(),
        scanned_ids.len(),
        "core module manifests declare duplicate ids: {scanned_ids:?}"
    );

    let report = load_modules_from_roots(&[root]).expect("core modules should load");

    let mut loaded_ids: Vec<String> = report
        .modules
        .iter()
        .map(|module| module.id().to_string())
        .collect();
    loaded_ids.sort();
    assert_eq!(
        loaded_ids, scanned_ids,
        "loaded module ids must equal the ids declared by the independent scan"
    );

    // No duplicate warnings should appear (all IDs are unique)
    let dup_warnings: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Warning && d.message.contains("duplicate"))
        .collect();
    assert!(
        dup_warnings.is_empty(),
        "core modules should have unique IDs, but found duplicate warnings: {dup_warnings:?}"
    );
}

#[test]
fn core_finalization_modules_have_parallel_safe_false() {
    let root = core_modules_root();
    let report = load_modules_from_roots(&[root]).expect("core modules should load");

    let finalizers: Vec<&LoadedModule> = report
        .modules
        .iter()
        .filter(|module| module.stage() == "PostPass::LayerFinalization")
        .collect();
    assert!(
        !finalizers.is_empty(),
        "no core module declares PostPass::LayerFinalization, so the parallel-safety check would be vacuous"
    );

    for module in finalizers {
        assert!(
            !module.layer_parallel_safe(),
            "finalization module {} must have layer_parallel_safe=false",
            module.id()
        );
    }
}

// â”€â”€ Placeholder .wasm detection â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// AC-1 (packet `orca-feature-gaps_10`): the six fuzzy-skin noise-module
/// manifests load from the real core-module root with zero `Error` diagnostics,
/// each declares the `Layer::PerimetersPostProcess` stage, and all six hold the
/// shared `claim:fuzzy-skin-generator` claim (the load-time conflict check runs
/// after dedup, so six holders are not a load-time error).
#[test]
fn fuzzy_skin_noise_modules_load_with_shared_claim_and_no_error_diagnostics() {
    let root = core_modules_root();
    let report = load_modules_from_roots(&[root]).expect("core modules must load");

    let expected = [
        "com.core.fuzzy-skin",
        "com.core.perlin-fuzzy-skin",
        "com.core.billow-fuzzy-skin",
        "com.core.ridged-multi-fuzzy-skin",
        "com.core.voronoi-fuzzy-skin",
        "com.core.ripple-fuzzy-skin",
    ];
    for id in expected {
        let module = report
            .modules
            .iter()
            .find(|module| module.id() == id)
            .unwrap_or_else(|| panic!("core module {id} must load from the core-module root"));
        assert_eq!(
            module.stage(),
            "Layer::PerimetersPostProcess",
            "{id} must declare [stage] Layer::PerimetersPostProcess"
        );
        assert!(
            module
                .claims()
                .iter()
                .any(|claim| claim == "claim:fuzzy-skin-generator"),
            "{id} must hold claim:fuzzy-skin-generator; got {:?}",
            module.claims()
        );
    }
    let errors: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|diagnostic| diagnostic.level == DiagnosticLevel::Error)
        .collect();
    assert!(
        errors.is_empty(),
        "six holders of claim:fuzzy-skin-generator must not be a load-time conflict; errors: {errors:?}"
    );
}

#[test]
fn placeholder_wasm_is_detected_during_ingestion() {
    let fixture = ModuleFixture::new("placeholder-detect");
    let manifest_path = fixture.write_module(
        "placeholder-mod",
        valid_manifest_toml("com.test.placeholder", "Layer::Infill", true),
        true,
    );

    // Overwrite with the 8-byte WASM magic (the real placeholder pattern)
    fs::write(
        manifest_path.with_extension("wasm"),
        b"\x00asm\x01\x00\x00\x00",
    )
    .unwrap();

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()])
        .expect("placeholder wasm should be discoverable");

    assert_eq!(report.modules.len(), 1);
    assert!(
        report.modules[0].placeholder_wasm(),
        "module with 8-byte stub should have placeholder_wasm=true"
    );

    let warning = report
        .diagnostics
        .iter()
        .find(|d| d.level == DiagnosticLevel::Warning && d.message.contains("placeholder"))
        .expect("placeholder wasm should emit a warning diagnostic");
    assert!(
        warning.message.contains("com.test.placeholder"),
        "warning should name the module: {}",
        warning.message
    );
    assert!(
        warning.message.contains("8 bytes"),
        "warning should state the file size: {}",
        warning.message
    );
}

#[test]
fn real_wasm_is_not_flagged_as_placeholder() {
    let fixture = ModuleFixture::new("real-wasm");
    let manifest_path = fixture.write_module(
        "real-mod",
        valid_manifest_toml("com.test.real", "Layer::Infill", true),
        true,
    );

    // Overwrite with something larger than 8 bytes
    fs::write(
        manifest_path.with_extension("wasm"),
        b"\x00asm\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00\x00",
    )
    .unwrap();

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()]).unwrap();
    assert_eq!(report.modules.len(), 1);
    assert!(
        !report.modules[0].placeholder_wasm(),
        "module with >8 byte wasm should not be a placeholder"
    );
}

/// First eight bytes of a WebAssembly *component* binary: the `\0asm` magic and
/// version `0x0d`, layer `0x01`. This expectation comes from the binary format,
/// not from `placeholder_wasm`'s classification rule.
const COMPONENT_MODEL_PREAMBLE: [u8; 8] = [0x00, 0x61, 0x73, 0x6d, 0x0d, 0x00, 0x01, 0x00];

#[test]
fn core_modules_ship_real_component_wasm() {
    let root = core_modules_root();
    let report = load_modules_from_roots(&[root]).unwrap();
    assert!(
        !report.modules.is_empty(),
        "core module discovery returned no modules, so the artifact check would be vacuous"
    );

    for module in &report.modules {
        let artifact = fs::read(module.wasm_path()).unwrap_or_else(|error| {
            panic!(
                "core module {} artifact {} is unreadable: {error}",
                module.id(),
                module.wasm_path().display()
            )
        });
        assert!(
            artifact.len() > 8,
            "core module {} artifact {} is {} bytes, too short to be a real component",
            module.id(),
            module.wasm_path().display(),
            artifact.len()
        );
        assert!(
            artifact.starts_with(&COMPONENT_MODEL_PREAMBLE),
            "core module {} artifact {} does not start with the component-model preamble: first 8 bytes {:02x?}",
            module.id(),
            module.wasm_path().display(),
            &artifact[..8]
        );
        assert!(
            !module.placeholder_wasm(),
            "core module {} ships a real component artifact and must not be flagged as a placeholder",
            module.id()
        );
    }

    let placeholder_warnings: Vec<_> = report
        .diagnostics
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Warning && d.message.contains("placeholder"))
        .collect();
    assert!(
        placeholder_warnings.is_empty(),
        "core modules ship real component artifacts, so no placeholder warning should fire: {placeholder_warnings:?}"
    );
}

// â”€â”€ Deterministic discovery order â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn discovery_order_is_deterministic_across_repeated_scans() {
    let root = core_modules_root();

    let ids_a: Vec<String> = load_modules_from_roots(&[root.clone()])
        .unwrap()
        .modules
        .iter()
        .map(|m| m.id().to_string())
        .collect();

    let ids_b: Vec<String> = load_modules_from_roots(&[root])
        .unwrap()
        .modules
        .iter()
        .map(|m| m.id().to_string())
        .collect();

    assert_eq!(ids_a, ids_b, "module discovery order must be deterministic");
}

#[test]
fn discovery_order_is_lexicographic_by_manifest_path() {
    let fixture = ModuleFixture::new("lex-order");

    write_module_in_subdir(
        fixture.root(),
        "zzz-module",
        "zzz-module",
        &valid_manifest_toml("com.test.zzz", "Layer::Support", true),
        true,
    );
    write_module_in_subdir(
        fixture.root(),
        "aaa-module",
        "aaa-module",
        &valid_manifest_toml("com.test.aaa", "Layer::Infill", true),
        true,
    );
    write_module_in_subdir(
        fixture.root(),
        "mmm-module",
        "mmm-module",
        &valid_manifest_toml("com.test.mmm", "Layer::Perimeters", true),
        true,
    );

    let report = load_modules_from_roots(&[fixture.root().to_path_buf()]).unwrap();
    let ids: Vec<&str> = report.modules.iter().map(|m| m.id()).collect();

    assert_eq!(ids, vec!["com.test.aaa", "com.test.mmm", "com.test.zzz"]);
}
