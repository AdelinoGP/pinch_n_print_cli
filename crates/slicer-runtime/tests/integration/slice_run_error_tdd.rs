//! AC-13 (packet 09 step 15): `SliceRunError` carries a machine-readable
//! class without changing any operator-facing message text.
//!
//! Two full-`run_slice` proofs, one per class the criterion names:
//!
//! - `ConfigResolution`: a config the resolver rejects (`filament_map = [0]`
//!   names no extruder — ADR-0075's 1-based map, so resolution refuses it
//!   fatally in `resolve_tool_topology`) surfaces as
//!   `SliceRunErrorKind::ConfigResolution` with the pre-fix
//!   `"config resolution failed:"` wrapper text intact.
//! - `ModuleLoading`: a module root whose live load fails closed surfaces as
//!   `SliceRunErrorKind::ModuleLoading` with the pre-fix
//!   `"failed to load modules from"` wrapper text intact. The root holds an
//!   unrequired malformed manifest (missing `[stage]`) — that skip alone is
//!   AC-N2's reported-not-escalated diagnostic — beside a valid module whose
//!   `compatibility.requires` names a module that is missing from the loaded
//!   set because its own manifest is malformed, which is the fail-closed
//!   `SkippedRequiredModule` path AC-2 introduced. (A required module absent
//!   from disk entirely cannot stand in for the missing one: the DAG edge
//!   computation drops `requires` pointing at an unloaded id — see
//!   `slicer-scheduler`'s `requires_pointing_at_missing_module_is_dropped` —
//!   and `run_slice` treats the startup DAG's `MissingDependencies` pass as
//!   an advisory, so only the skipped-required path reaches the
//!   `"failed to load modules from"` wrapper the criterion asserts.)

#![allow(missing_docs)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh, Point3,
    Transform3d,
};
use slicer_runtime::run::{run_slice, SliceRunOptions};
use slicer_runtime::SliceRunErrorKind;
use tempfile::TempDir;

const OBJECT_ID: &str = "slice-run-error-cube";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

fn cube(origin: f32, extent: f32) -> IndexedTriangleSet {
    let lo = origin;
    let hi = origin + extent;
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: lo,
                y: lo,
                z: lo,
            },
            Point3 {
                x: hi,
                y: lo,
                z: lo,
            },
            Point3 {
                x: hi,
                y: hi,
                z: lo,
            },
            Point3 {
                x: lo,
                y: hi,
                z: lo,
            },
            Point3 {
                x: lo,
                y: lo,
                z: hi,
            },
            Point3 {
                x: hi,
                y: lo,
                z: hi,
            },
            Point3 {
                x: hi,
                y: hi,
                z: hi,
            },
            Point3 {
                x: lo,
                y: hi,
                z: hi,
            },
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn fixture_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        // exhaustive: this fixture intentionally pins every ObjectMesh field.
        objects: vec![ObjectMesh {
            id: OBJECT_ID.to_string(),
            mesh: cube(0.0, 10.0),
            transform: Transform3d {
                matrix: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
            },
            config: ObjectConfig::default(),
            modifier_volumes: vec![],
            paint_data: None,
            world_z_extent: Some((0.0, 10.0)),
            ..Default::default()
        }],
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 200.0,
                y: 200.0,
                z: 200.0,
            },
        },
        ..Default::default()
    })
}

fn write_module(root: &Path, stem: &str, manifest: &str) {
    fs::write(root.join(format!("{stem}.toml")), manifest).expect("write manifest");
    fs::write(root.join(format!("{stem}.wasm")), minimal_component_bytes()).expect("write wasm");
}

fn minimal_component_bytes() -> Vec<u8> {
    // Smallest valid component-model artifact. Must be >8 bytes so
    // manifest ingestion doesn't classify it as a placeholder binary.
    let bytes = wat::parse_str("(component (core module))").expect("wat parse");
    assert!(
        bytes.len() > 8,
        "component binary must exceed placeholder threshold (actual {} bytes)",
        bytes.len()
    );
    bytes
}

fn manifest(id: &str, requires_modules: &[&str]) -> String {
    let requires = requires_modules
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

/// A manifest that is valid everywhere except that it has no `[stage]`
/// section: ingestion raises `LoadErrorKind::Schema` naming `[stage]`
/// (packet 09 step 3 AC-2/AC-N2 fixture shape). `write_module` still pairs
/// it with a real component `.wasm`, so the failure is the missing section,
/// not `MissingWasm`.
fn manifest_missing_stage(id: &str) -> String {
    let full = manifest(id, &[]);
    let broken = full.replace("\n[stage]\nid = \"Layer::Infill\"\n", "\n");
    assert_ne!(
        broken, full,
        "manifest template must contain the [stage] section this fixture removes"
    );
    broken
}

#[test]
fn slice_run_error_carries_a_class() {
    // Case 1 — ConfigResolution: `filament_map` is ADR-0075's 1-based
    // tool→extruder map; `[0]` names no extruder, so `resolve_tool_topology`
    // refuses it and `resolve_runtime_scopes` wraps the rejection in the
    // pre-fix "config resolution failed:" text.
    let mut overrides = HashMap::new();
    overrides.insert(
        "filament_map".to_string(),
        ConfigValue::List(vec![ConfigValue::Int(0)]),
    );
    let config_error = run_slice(SliceRunOptions {
        mesh: fixture_mesh(),
        model_label: "slice-run-error-config-fixture".to_string(),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: overrides,
        ..SliceRunOptions::default()
    })
    .expect_err("filament_map = [0] names no extruder; the resolver must reject it");
    assert_eq!(
        config_error.kind(),
        SliceRunErrorKind::ConfigResolution,
        "a resolver rejection must classify as ConfigResolution, got {:?}",
        config_error.kind()
    );
    assert!(
        config_error.message().contains("config resolution failed:"),
        "the operator-facing wrapper text must not move, got: {}",
        config_error.message()
    );

    // Case 2 — ModuleLoading: the root holds an unrequired malformed
    // manifest (AC-N2's reported-not-escalated skip) beside a valid module
    // whose required module is missing from the loaded set (its own manifest
    // is malformed), so the live load fails closed and `run_slice_shared`
    // wraps it in the pre-fix "failed to load modules from" text.
    let dir = TempDir::new().unwrap();
    write_module(
        dir.path(),
        "unrequired_broken",
        &manifest_missing_stage("com.broken.unrequired"),
    );
    write_module(
        dir.path(),
        "requirer",
        &manifest("com.test.requirer", &["com.broken.required"]),
    );
    write_module(
        dir.path(),
        "required_broken",
        &manifest_missing_stage("com.broken.required"),
    );
    let module_error = run_slice(SliceRunOptions {
        mesh: fixture_mesh(),
        model_label: "slice-run-error-module-fixture".to_string(),
        module_dirs: vec![dir.path().to_path_buf()],
        no_default_module_paths: true,
        ..SliceRunOptions::default()
    })
    .expect_err("a loaded module requires a skipped module; the live load must fail closed");
    assert_eq!(
        module_error.kind(),
        SliceRunErrorKind::ModuleLoading,
        "a live-load failure must classify as ModuleLoading, got {:?}",
        module_error.kind()
    );
    assert!(
        module_error
            .message()
            .contains("failed to load modules from"),
        "the operator-facing wrapper text must not move, got: {}",
        module_error.message()
    );
}
