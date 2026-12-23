//! Module-load fallback contracts for packet 09 (`BUG-11`).
//!
//! A malformed higher-tier user copy of a required module must not abort the
//! slice when a valid lower-tier or integrated copy with the same id loaded;
//! the skip's Error diagnostic stays on the report. A required module with no
//! valid copy anywhere still fails closed with `SkippedRequiredModule`.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use sdk_layer_infill_guest::SdkLayerInfillModule;
use slicer_scheduler::{DiagnosticLevel, IntegratedModuleRegistration, ModuleProvenance};
use slicer_wasm_host::execution_plan_live::{
    load_live_modules_for_plan_manifest_first, LiveModuleLoadError,
};
use tempfile::TempDir;

fn write_module(root: &Path, stem: &str, manifest: &str) {
    fs::write(root.join(format!("{stem}.toml")), manifest).expect("write manifest");
    fs::write(root.join(format!("{stem}.wasm")), minimal_component_bytes()).expect("write wasm");
}

fn minimal_component_bytes() -> Vec<u8> {
    let bytes = wat::parse_str("(component (core module))").expect("wat parse");
    assert!(
        bytes.len() > 8,
        "component binary must exceed placeholder threshold (actual {} bytes)",
        bytes.len()
    );
    bytes
}

fn infill_manifest(id: &str, requires: &[&str]) -> String {
    let requires = requires
        .iter()
        .map(|m| format!("\"{m}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"
[module]
id = "{id}"
version = "1.0.0"
display-name = "Fixture"
description = "fixture"
author = "test"
license = "MIT"
homepage = "https://example.invalid/{id}"
[stage]
id = "Layer::Infill"

[ir-access]
reads = ["SliceIR.regions.infill_areas"]
writes = ["InfillIR.regions.sparse_infill"]

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = [{requires}]
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "2.0.0"

[config.schema]
  [config.schema.density]
  type = "float"
  default = 0.0

[config.overridable-per-region]
keys = []

[config.overridable-per-layer]
keys = []

[hints]
layer-parallel-safe = false
"#
    )
}

fn manifest_missing_stage(id: &str) -> String {
    let full = infill_manifest(id, &[]);
    let broken = full.replace("\n[stage]\nid = \"Layer::Infill\"\n", "\n");
    assert_ne!(
        broken, full,
        "infill manifest template must contain the [stage] section this fixture removes"
    );
    broken
}

fn error_diagnostic_paths(
    manifest_first: &slicer_wasm_host::ManifestFirstLiveLoadOutput,
) -> Vec<PathBuf> {
    manifest_first
        .live
        .diagnostics
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Error)
        .map(|d| d.path.clone())
        .collect()
}

#[test]
fn skipped_required_module_falls_back_to_valid_lower_tier_copy() {
    let high = TempDir::new().unwrap();
    let low = TempDir::new().unwrap();
    write_module(
        high.path(),
        "requirer",
        &infill_manifest("com.test.requirer", &["com.test.required"]),
    );
    write_module(
        high.path(),
        "required",
        &manifest_missing_stage("com.test.required"),
    );
    write_module(
        low.path(),
        "required",
        &infill_manifest("com.test.required", &[]),
    );
    let broken_path = high.path().join("required.toml");

    let roots = [PathBuf::from(high.path()), PathBuf::from(low.path())];
    let out = load_live_modules_for_plan_manifest_first(
        &roots,
        1,
        &HashMap::new(),
        &[],
        false,
        &[],
        &[],
    )
    .expect(
        "a valid lower-tier copy must satisfy the requirement instead of SkippedRequiredModule",
    );

    let ids: Vec<&str> = out.live.bindings.iter().map(|b| b.module.id()).collect();
    assert!(
        ids.contains(&"com.test.requirer"),
        "the requiring module must load: {ids:?}"
    );
    assert!(
        ids.contains(&"com.test.required"),
        "the valid lower-tier copy must load: {ids:?}"
    );
    let required = out
        .live
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.test.required")
        .expect("loaded required binding");
    assert_eq!(
        required.module.provenance(),
        ModuleProvenance::External,
        "the disk fallback copy has external provenance"
    );
    let error_paths = error_diagnostic_paths(&out);
    assert!(
        error_paths.contains(&broken_path),
        "the skipped higher-tier copy must remain an Error diagnostic: {error_paths:?}"
    );
}

#[test]
fn skipped_required_module_falls_back_to_integrated_copy() {
    let high = TempDir::new().unwrap();
    write_module(
        high.path(),
        "requirer",
        &infill_manifest("com.test.requirer", &["com.test.required"]),
    );
    write_module(
        high.path(),
        "required",
        &manifest_missing_stage("com.test.required"),
    );
    let broken_path = high.path().join("required.toml");
    let manifest_toml: &'static str =
        Box::leak(infill_manifest("com.test.required", &[]).into_boxed_str());
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-integrated-fallback",
    };
    let native_entries = [(
        "com.test.required".to_string(),
        SdkLayerInfillModule::__slicer_native_entry(),
    )];

    let roots = [PathBuf::from(high.path())];
    let out = load_live_modules_for_plan_manifest_first(
        &roots,
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &native_entries,
    )
    .expect(
        "a valid integrated copy must satisfy the requirement instead of SkippedRequiredModule",
    );

    let required = out
        .live
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.test.required")
        .expect("loaded integrated required binding");
    assert_eq!(
        required.module.provenance(),
        ModuleProvenance::Integrated,
        "the fallback binding must be the integrated copy"
    );
    assert!(
        required.wasm_component.is_none(),
        "integrated fallback must skip component compilation"
    );
    let error_paths = error_diagnostic_paths(&out);
    assert!(
        error_paths.contains(&broken_path),
        "the skipped higher-tier copy must remain an Error diagnostic: {error_paths:?}"
    );
}

#[test]
fn missing_required_module_without_fallback_still_fails_closed() {
    let high = TempDir::new().unwrap();
    write_module(
        high.path(),
        "requirer",
        &infill_manifest("com.test.requirer", &["com.test.required"]),
    );
    write_module(
        high.path(),
        "required",
        &manifest_missing_stage("com.test.required"),
    );

    let roots = [PathBuf::from(high.path())];
    let error =
        load_live_modules_for_plan_manifest_first(&roots, 1, &HashMap::new(), &[], false, &[], &[])
            .expect_err("a skipped required module with no valid fallback must still fail closed");

    match error.as_ref() {
        LiveModuleLoadError::SkippedRequiredModule {
            module_id,
            required_by,
            ..
        } => {
            assert_eq!(module_id.as_str(), "com.test.required");
            assert_eq!(
                required_by.iter().map(|id| id.as_str()).collect::<Vec<_>>(),
                vec!["com.test.requirer"]
            );
        }
        other => panic!("expected SkippedRequiredModule, got {other:?}"),
    }
}
