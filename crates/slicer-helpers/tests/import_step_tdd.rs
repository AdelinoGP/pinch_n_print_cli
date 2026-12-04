//! TDD tests for STEP import (TASK-058).
//!
//! These tests verify the `import_step` function against fixture files
//! generated from truck-modeling primitives.

use slicer_helpers::{
    import_step, merge_step_meshes, NamedMesh, StepImportError, StepImportResult, StepLengthUnit,
    StepWarning,
};
use std::path::{Path, PathBuf};

mod step_fixtures;
use step_fixtures::ensure_fixtures;

/// Directory containing generated STEP test fixtures.
fn resources_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/resources")
}

// ---------------------------------------------------------------------------
// Test 1: import_step_single_solid
// ---------------------------------------------------------------------------
#[test]
fn import_step_single_solid() {
    ensure_fixtures();
    let path = resources_dir().join("cube.step");
    let result = import_step(&path).expect("import_step should succeed for cube.step");

    // Single solid → exactly 1 mesh.
    assert_eq!(result.meshes.len(), 1, "expected 1 mesh for single solid");

    // Source unit is millimetres.
    assert_eq!(result.source_unit, StepLengthUnit::Millimetre);

    // Vertices should be in internal units (10 mm cube → span 100_000 units per axis).
    let mesh = &result.meshes[0].mesh;
    assert!(
        !mesh.objects.is_empty(),
        "mesh should have at least one object"
    );
    let obj = &mesh.objects[0];
    assert!(!obj.mesh.vertices.is_empty(), "object should have vertices");
    assert!(
        !obj.mesh.indices.is_empty(),
        "object should have triangle indices"
    );

    // Verify vertex extent is roughly 10 mm = 100_000 internal units.
    let xs: Vec<f32> = obj.mesh.vertices.iter().map(|v| v.x).collect();
    let span_x = xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
        - xs.iter().cloned().fold(f32::INFINITY, f32::min);
    // Point3 uses f32 mm, so span should be ~10.0 mm
    assert!(
        (span_x - 10.0).abs() < 1.0,
        "expected ~10 mm span, got {span_x}"
    );
}

// ---------------------------------------------------------------------------
// Test 2: import_step_unit_metre
// ---------------------------------------------------------------------------
#[test]
fn import_step_unit_metre() {
    ensure_fixtures();
    let path_mm = resources_dir().join("cube.step");
    let path_m = resources_dir().join("cube_metres.step");

    let result_mm = import_step(&path_mm).expect("mm cube");
    let result_m = import_step(&path_m).expect("metre cube");

    assert_eq!(result_m.source_unit, StepLengthUnit::Metre);

    // Both represent a 10 mm cube. Metre file stores 0.01 m.
    // After unit conversion both should have the same vertex extent in mm.
    let obj_mm = &result_mm.meshes[0].mesh.objects[0];
    let obj_m = &result_m.meshes[0].mesh.objects[0];

    let span_mm = vertex_span_x(obj_mm);
    let span_m = vertex_span_x(obj_m);

    // After proper unit conversion, both spans should be ~10 mm.
    assert!(
        (span_mm - span_m).abs() < 1.0,
        "mm span {span_mm} vs m span {span_m} should be close"
    );
}

// ---------------------------------------------------------------------------
// Test 3: import_step_multi_solid
// ---------------------------------------------------------------------------
#[test]
fn import_step_multi_solid() {
    ensure_fixtures();
    let path = resources_dir().join("assembly.step");
    let result = import_step(&path).expect("assembly import");

    assert!(
        result.meshes.len() >= 2,
        "expected >= 2 meshes for assembly, got {}",
        result.meshes.len()
    );
}

// ---------------------------------------------------------------------------
// Test 4: import_step_merge_components
// ---------------------------------------------------------------------------
#[test]
fn import_step_merge_components() {
    ensure_fixtures();
    let path = resources_dir().join("assembly.step");
    let result = import_step(&path).expect("assembly import");
    let multi_count = result.meshes.len();
    assert!(multi_count >= 2, "need at least 2 meshes to test merge");

    let merged = merge_step_meshes(result);
    assert_eq!(merged.meshes.len(), 1, "merged should be 1 mesh");

    // Merged mesh should have combined vertex count.
    let merged_verts = merged.meshes[0].mesh.objects[0].mesh.vertices.len();
    assert!(merged_verts > 0, "merged mesh should have vertices");
}

// ---------------------------------------------------------------------------
// Test 5: import_step_repair_applied
// ---------------------------------------------------------------------------
#[test]
fn import_step_repair_applied() {
    ensure_fixtures();
    let path = resources_dir().join("step_open_face.step");
    let result = import_step(&path).expect("open face import");

    let has_repair_warning = result
        .warnings
        .iter()
        .any(|w| matches!(w, StepWarning::RepairApplied { .. }));
    assert!(
        has_repair_warning,
        "expected StepWarning::RepairApplied for open-face STEP"
    );
}

// ---------------------------------------------------------------------------
// Test 6: import_step_unknown_unit_warning
// ---------------------------------------------------------------------------
#[test]
fn import_step_unknown_unit_warning() {
    ensure_fixtures();
    let path = resources_dir().join("no_unit.step");
    let result = import_step(&path).expect("no-unit import");

    // Should default to mm and emit UnknownUnit warning.
    assert_eq!(result.source_unit, StepLengthUnit::Unknown);
    let has_unknown_unit = result
        .warnings
        .iter()
        .any(|w| matches!(w, StepWarning::UnknownUnit));
    assert!(
        has_unknown_unit,
        "expected StepWarning::UnknownUnit for STEP with no unit declaration"
    );
}

// ---------------------------------------------------------------------------
// Test 7: import_step_not_found_error
// ---------------------------------------------------------------------------
#[test]
fn import_step_not_found_error() {
    let result = import_step(Path::new("/tmp/nonexistent_file_12345.step"));
    assert!(
        matches!(result, Err(StepImportError::FileNotFound(_))),
        "expected FileNotFound, got {result:?}"
    );
}

// ---------------------------------------------------------------------------
// Test 8: import_step_invalid_file_error
// ---------------------------------------------------------------------------
#[test]
fn import_step_invalid_file_error() {
    ensure_fixtures();
    let path = resources_dir().join("garbage.bin");
    // Write binary garbage.
    std::fs::write(&path, [0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x01, 0x02, 0x03]).unwrap();

    let result = import_step(&path);
    assert!(
        matches!(result, Err(StepImportError::ParseError(_))),
        "expected ParseError, got {result:?}"
    );
}

// ---------------------------------------------------------------------------
// Test 9: MultipleComponents carries the solid count
// ---------------------------------------------------------------------------
#[test]
fn import_step_multiple_components_warning_counts_solids() {
    ensure_fixtures();
    let result = import_step(&resources_dir().join("assembly.step")).expect("assembly import");

    // `step_fixtures::write_assembly` writes exactly two cube solids.
    assert_eq!(result.meshes.len(), 2);
    assert_eq!(
        multiple_component_counts(&result),
        vec![2],
        "expected exactly one MultipleComponents warning for the two solids, got {:?}",
        result.warnings
    );
}

// ---------------------------------------------------------------------------
// Test 10: a single solid emits no MultipleComponents
// ---------------------------------------------------------------------------
#[test]
fn import_step_single_solid_emits_no_multiple_components() {
    ensure_fixtures();
    let result = import_step(&resources_dir().join("cube.step")).expect("cube import");

    assert_eq!(result.meshes.len(), 1);
    assert_eq!(
        multiple_component_counts(&result),
        Vec::<usize>::new(),
        "a single solid must not warn about multiple components: {:?}",
        result.warnings
    );
}

// ---------------------------------------------------------------------------
// Test 11: inch detection and scaling
// ---------------------------------------------------------------------------
#[test]
fn import_step_unit_inch_scales_by_25_4() {
    // An inch declaration is a CONVERSION_BASED_UNIT defined in terms of a
    // millimetre unit; that nested `.MILLI.` unit must not win over it.
    let result = import_cube_with_length_unit(
        "inch",
        "( CONVERSION_BASED_UNIT('INCH', #900001) LENGTH_UNIT() NAMED_UNIT(#900002) );\n\
         #900001 = LENGTH_MEASURE_WITH_UNIT(LENGTH_MEASURE(25.4), #900003);\n\
         #900002 = DIMENSIONAL_EXPONENTS(1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);\n\
         #900003 = ( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );",
    );

    assert_eq!(result.source_unit, StepLengthUnit::Inch);
    // The cube spans -5..5 native units: 5 in x 25.4 mm/in = 127 mm.
    assert_cube_imported_with_half_extent(&result, 127.0);
}

// ---------------------------------------------------------------------------
// Test 12: micrometre detection and scaling
// ---------------------------------------------------------------------------
#[test]
fn import_step_unit_micrometre_scales_by_0_001() {
    let result = import_cube_with_length_unit(
        "micrometre",
        "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MICRO.,.METRE.) );",
    );

    assert_eq!(result.source_unit, StepLengthUnit::Micrometre);
    // The cube spans -5..5 native units: 5 um = 0.005 mm.
    assert_cube_imported_with_half_extent(&result, 0.005);
}

// ---------------------------------------------------------------------------
// Test 13: mesh names are not populated (current behaviour, docs/13)
// ---------------------------------------------------------------------------
#[test]
fn import_step_mesh_names_are_none() {
    ensure_fixtures();
    for (fixture, solids) in [("cube.step", 1), ("assembly.step", 2)] {
        let result = import_step(&resources_dir().join(fixture)).expect(fixture);
        assert_eq!(result.meshes.len(), solids, "{fixture}");
        for (index, named) in result.meshes.iter().enumerate() {
            let named: &NamedMesh = named;
            assert_eq!(named.name, None, "{fixture}: mesh {index}");
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn multiple_component_counts(result: &StepImportResult) -> Vec<usize> {
    result
        .warnings
        .iter()
        .filter_map(|w| match w {
            StepWarning::MultipleComponents { count } => Some(*count),
            _ => None,
        })
        .collect()
}

/// Import a copy of `cube.step` whose millimetre length-unit entity is replaced
/// by `replacement`. The copy lives in cargo's per-target temp directory.
fn import_cube_with_length_unit(label: &str, replacement: &str) -> StepImportResult {
    ensure_fixtures();
    let original =
        std::fs::read_to_string(resources_dir().join("cube.step")).expect("read cube.step");
    let millimetre = "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );";
    assert_eq!(
        original.matches(millimetre).count(),
        1,
        "cube.step must declare exactly one millimetre length unit"
    );
    let edited = original.replace(millimetre, replacement);
    assert_ne!(edited, original, "the length unit was not replaced");

    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("cube_{label}_{}.step", std::process::id()));
    std::fs::write(&path, edited).expect("write edited cube");
    let result = import_step(&path);
    std::fs::remove_file(&path).expect("remove edited cube");
    result.expect("import edited cube")
}

/// Assert the import is the whole cube, spanning `-half_mm..half_mm` on every
/// axis, with the same triangle count as the millimetre original.
fn assert_cube_imported_with_half_extent(result: &StepImportResult, half_mm: f32) {
    assert!(
        !result
            .warnings
            .iter()
            .any(|w| matches!(w, StepWarning::UnknownUnit)),
        "a declared unit must not warn UnknownUnit: {:?}",
        result.warnings
    );
    assert_eq!(result.meshes.len(), 1);
    let mesh = &result.meshes[0].mesh.objects[0].mesh;
    let millimetre = import_step(&resources_dir().join("cube.step")).expect("mm cube");
    let millimetre_indices = millimetre.meshes[0].mesh.objects[0].mesh.indices.len();
    assert!(millimetre_indices > 0);
    assert_eq!(
        mesh.indices.len(),
        millimetre_indices,
        "unit scaling must not change the triangle count"
    );

    let tolerance = half_mm * 1e-5;
    for (axis, coords) in [
        ("x", mesh.vertices.iter().map(|v| v.x).collect::<Vec<f32>>()),
        ("y", mesh.vertices.iter().map(|v| v.y).collect()),
        ("z", mesh.vertices.iter().map(|v| v.z).collect()),
    ] {
        let min = coords.iter().copied().fold(f32::INFINITY, f32::min);
        let max = coords.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (min + half_mm).abs() <= tolerance && (max - half_mm).abs() <= tolerance,
            "{axis}: expected -{half_mm}..{half_mm} mm, got {min}..{max}"
        );
    }
}

fn vertex_span_x(obj: &slicer_ir::ObjectMesh) -> f32 {
    let xs: Vec<f32> = obj.mesh.vertices.iter().map(|v| v.x).collect();
    xs.iter().cloned().fold(f32::NEG_INFINITY, f32::max)
        - xs.iter().cloned().fold(f32::INFINITY, f32::min)
}
