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
// Test 13: unlabelled entities give no name
// ---------------------------------------------------------------------------
#[test]
fn import_step_unlabelled_solids_have_no_name() {
    ensure_fixtures();
    // truck writes empty product names and empty solid labels.
    for (fixture, solids) in [("cube.step", 1), ("assembly.step", 2)] {
        let result = import_step(&resources_dir().join(fixture)).expect(fixture);
        assert_eq!(mesh_names(&result), vec![None; solids], "{fixture}");
    }
}

// ---------------------------------------------------------------------------
// Test 14: meshes come out in ascending STEP entity id order
// ---------------------------------------------------------------------------
#[test]
fn import_step_mesh_order_follows_entity_ids() {
    ensure_fixtures();
    // assembly.step declares the 10 mm cube before the 5 mm cube at x = 20.
    // Repeated because a hash-ordered importer is right about half the time.
    for attempt in 0..32 {
        let result = import_step(&resources_dir().join("assembly.step")).expect("assembly");
        let min_x: Vec<f32> = result
            .meshes
            .iter()
            .map(|n| {
                n.mesh.objects[0]
                    .mesh
                    .vertices
                    .iter()
                    .map(|v| v.x)
                    .fold(f32::INFINITY, f32::min)
            })
            .collect();
        assert_eq!(min_x.len(), 2);
        assert!(
            (min_x[0] - -5.0).abs() < 1e-4 && (min_x[1] - 17.5).abs() < 1e-4,
            "attempt {attempt}: expected the first-declared solid first, got min x {min_x:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// Test 15: the product name labels a single solid
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_comes_from_product() {
    let result = import_edited(
        "cube.step",
        "product_name",
        &[
            (TRUCK_PRODUCT, "PRODUCT('p-1','Bracket','', (#8));"),
            // The product name wins over the solid's own label.
            ("MANIFOLD_SOLID_BREP(''", "MANIFOLD_SOLID_BREP('inner'"),
        ],
    );
    assert_eq!(mesh_names(&result), vec![Some("Bracket".to_string())]);
}

// ---------------------------------------------------------------------------
// Test 16: solids sharing a product are numbered
// ---------------------------------------------------------------------------
#[test]
fn import_step_shared_product_name_numbers_solids() {
    let result = import_edited(
        "assembly.step",
        "shared_product",
        &[(TRUCK_PRODUCT, "PRODUCT('p-1','Bracket','', (#8));")],
    );
    assert_eq!(
        mesh_names(&result),
        vec![
            Some("Bracket-SOLID-1".to_string()),
            Some("Bracket-SOLID-2".to_string()),
        ]
    );
}

// ---------------------------------------------------------------------------
// Test 17: solid labels apply when the product is unnamed
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_falls_back_to_solid_label() {
    let result = import_edited(
        "assembly.step",
        "solid_label",
        &[
            (
                "#16 = MANIFOLD_SOLID_BREP(''",
                "#16 = MANIFOLD_SOLID_BREP('left'",
            ),
            (
                "#166 = MANIFOLD_SOLID_BREP(''",
                "#166 = MANIFOLD_SOLID_BREP('right'",
            ),
        ],
    );
    assert_eq!(
        mesh_names(&result),
        vec![Some("left".to_string()), Some("right".to_string())]
    );
}

// ---------------------------------------------------------------------------
// Test 18: ISO 10303-21 string escapes are decoded in names
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_decodes_step_escapes() {
    let result = import_edited(
        "cube.step",
        "escapes",
        &[(
            TRUCK_PRODUCT,
            r"PRODUCT('p-1','Geh\X2\00E4\X0\use \X\D8 \S\D a\\b \X4\0001F600\X0\','', (#8));",
        )],
    );
    // U+00E4; Latin-1 0xD8; 'D' (0x44) + 0x80 = U+00C4; one backslash; U+1F600.
    assert_eq!(
        mesh_names(&result),
        vec![Some(
            "Geh\u{e4}use \u{d8} \u{c4} a\\b \u{1f600}".to_string()
        )]
    );
}

// ---------------------------------------------------------------------------
// Test 18b: a product that reaches its geometry through a related
// representation still names the solid
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_follows_representation_relationship() {
    let result = import_edited(
        "cube.step",
        "related_representation",
        &[
            (TRUCK_PRODUCT, "PRODUCT('p-1','Bracket','', (#8));"),
            (
                "SHAPE_DEFINITION_REPRESENTATION(#4, #10);",
                "SHAPE_DEFINITION_REPRESENTATION(#4, #900001);\n\
                 #900001 = SHAPE_REPRESENTATION('', (#11), #11);\n\
                 #900002 = SHAPE_REPRESENTATION_RELATIONSHIP('', '', #900001, #10);",
            ),
        ],
    );
    assert_eq!(mesh_names(&result), vec![Some("Bracket".to_string())]);
}

// ---------------------------------------------------------------------------
// Test 18c: a void solid reaching its shell through ORIENTED_CLOSED_SHELL
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_follows_oriented_shell() {
    let result = import_edited(
        "cube.step",
        "oriented_shell",
        &[(
            "#16 = MANIFOLD_SOLID_BREP('', #17);",
            "#16 = BREP_WITH_VOIDS('hollow', #900001, (#900001));\n\
             #900001 = ORIENTED_CLOSED_SHELL('', *, #17, .T.);",
        )],
    );
    assert_eq!(mesh_names(&result), vec![Some("hollow".to_string())]);
}

// ---------------------------------------------------------------------------
// Test 18d: surface-model and shell labels
// ---------------------------------------------------------------------------
#[test]
fn import_step_name_from_surface_model_then_shell_label() {
    let surface_model = import_edited(
        "step_open_face.step",
        "surface_model",
        &[(
            "SHELL_BASED_SURFACE_MODEL(''",
            "SHELL_BASED_SURFACE_MODEL('sheet'",
        )],
    );
    assert_eq!(mesh_names(&surface_model), vec![Some("sheet".to_string())]);

    let shell = import_edited(
        "cube.step",
        "shell_label",
        &[("CLOSED_SHELL(''", "CLOSED_SHELL('skin'")],
    );
    assert_eq!(mesh_names(&shell), vec![Some("skin".to_string())]);
}

// ---------------------------------------------------------------------------
// Test 18e: a doubled apostrophe is one apostrophe, not the end of the string
// ---------------------------------------------------------------------------
#[test]
fn import_step_accepts_doubled_apostrophes() {
    let result = import_edited(
        "cube.step",
        "apostrophe",
        &[
            // An apostrophe in a comment must not open a string.
            ("DATA;", "DATA;\n/* the part's data */"),
            (
                TRUCK_PRODUCT,
                "PRODUCT('p-1','O''Brien''s ''lid''','', (#8));",
            ),
        ],
    );
    assert_eq!(
        mesh_names(&result),
        vec![Some("O'Brien's 'lid'".to_string())]
    );
}

// ---------------------------------------------------------------------------
// Test 19: an AP242 schema warns and the geometry is still imported
// ---------------------------------------------------------------------------
#[test]
fn import_step_ap242_schema_warns_and_imports() {
    for (label, schema) in [
        (
            "ap242_name",
            "AP242_MANAGED_MODEL_BASED_3D_ENGINEERING_MIM_LF { 1 0 10303 442 1 1 4 }",
        ),
        // Recognised by the object identifier alone.
        ("ap242_oid", "MANAGED_MODEL { 1 0 10303 442 3 1 4 }"),
    ] {
        let result = import_edited(
            "cube.step",
            label,
            &[(TRUCK_SCHEMA, &format!("FILE_SCHEMA(('{schema}'));"))],
        );
        assert_eq!(unsupported_schemas(&result), vec![schema.to_string()]);
        assert_eq!(result.meshes.len(), 1);
        assert!(!result.meshes[0].mesh.objects[0].mesh.indices.is_empty());
    }
}

// ---------------------------------------------------------------------------
// Test 20: AP203 / AP214 schemas do not warn
// ---------------------------------------------------------------------------
#[test]
fn import_step_supported_schemas_do_not_warn() {
    for (label, schema) in [
        ("truck", "ISO-10303-042"),
        ("ap203", "CONFIG_CONTROL_DESIGN"),
        ("ap214", "AUTOMOTIVE_DESIGN { 1 0 10303 214 1 1 1 1 }"),
    ] {
        let result = import_edited(
            "cube.step",
            label,
            &[(TRUCK_SCHEMA, &format!("FILE_SCHEMA(('{schema}'));"))],
        );
        assert_eq!(
            unsupported_schemas(&result),
            Vec::<String>::new(),
            "{schema}"
        );
        assert_eq!(result.meshes.len(), 1, "{schema}");
    }
}

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

const TRUCK_PRODUCT: &str = "PRODUCT('','','', (#8));";
const TRUCK_SCHEMA: &str = "FILE_SCHEMA(('ISO-10303-042'));";

fn mesh_names(result: &StepImportResult) -> Vec<Option<String>> {
    result
        .meshes
        .iter()
        .map(|named: &NamedMesh| named.name.clone())
        .collect()
}

fn unsupported_schemas(result: &StepImportResult) -> Vec<String> {
    result
        .warnings
        .iter()
        .filter_map(|w| match w {
            StepWarning::UnsupportedSchema { schema } => Some(schema.clone()),
            _ => None,
        })
        .collect()
}

/// Import a copy of `fixture` with each `(from, to)` replaced exactly once.
/// The copy lives in cargo's per-target temp directory.
fn import_edited(fixture: &str, label: &str, edits: &[(&str, &str)]) -> StepImportResult {
    ensure_fixtures();
    let mut text = std::fs::read_to_string(resources_dir().join(fixture)).expect(fixture);
    for (from, to) in edits {
        assert_eq!(
            text.matches(from).count(),
            1,
            "{fixture} must contain exactly one `{from}`"
        );
        text = text.replace(from, to);
    }
    let path = Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("step_{label}_{}.step", std::process::id()));
    std::fs::write(&path, text).expect("write edited fixture");
    let result = import_step(&path);
    std::fs::remove_file(&path).expect("remove edited fixture");
    result.expect("import edited fixture")
}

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

/// Import `cube.step` with its millimetre length-unit entity replaced.
fn import_cube_with_length_unit(label: &str, replacement: &str) -> StepImportResult {
    let millimetre = "( LENGTH_UNIT() NAMED_UNIT(*) SI_UNIT(.MILLI.,.METRE.) );";
    import_edited("cube.step", label, &[(millimetre, replacement)])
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
