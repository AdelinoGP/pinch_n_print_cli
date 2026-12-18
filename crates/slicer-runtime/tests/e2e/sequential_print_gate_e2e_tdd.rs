//! Packet 57 (AC-7): the sequential-print clearance gate is live in the real
//! slice path.
//!
//! The validator's arithmetic is unit tested in
//! `crates/slicer-runtime/tests/unit/sequential_print_clearance_tdd.rs`. These
//! tests prove the *wiring*: `run_slice` reads the resolved `print_sequence`,
//! runs `Print::sequential_print_clearance_valid`'s port (`sequential_print.rs`)
//! before slicing, and rejects a colliding arrangement. Packet 58 removed the
//! interim fail-closed emission rejection, so a case that clears the gate now
//! slices; the by-object emission assertions live in
//! `by_object_emission_e2e_tdd.rs`.
//!
//! Fixtures are two copies of `resources/20mm_cube.obj` (20 mm on a side) with
//! the second copy's vertices translated in X, so the raw edge gap is the
//! offset minus 20 mm. At the canonical defaults (`extruder_clearance_radius =
//! 40`) the inflated hulls require `2 * (0.5 * 40 - 0.1) = 39.8` mm of edge gap:
//! 10 mm collides, 80 mm clears.
//!
//! Verification: `cargo test -p slicer-runtime --test e2e -- sequential_print_gate`

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::{BoundingBox3, MeshIR, ObjectMesh, Point3};
use slicer_runtime::{run_slice, SliceRunOptions};

fn workspace_root() -> PathBuf {
    let manifest_dir =
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by cargo test");
    PathBuf::from(manifest_dir)
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must be resolvable")
}

fn cube_model(root: &Path) -> PathBuf {
    root.join("resources").join("20mm_cube.obj")
}

fn single_cube_mesh(root: &Path) -> MeshIR {
    slicer_model_io::load_model(&cube_model(root)).expect("20mm cube must load")
}

/// World-space bounding box over raw mesh vertices, matching what
/// `slicer_model_io::load_model` records (`compute_bounding_box_union` over the
/// untransformed mesh). The fixture's transforms read as identity through the
/// host readers: `Transform3d::default()` is the identity since packet 10
/// step 3, and a legacy all-zero matrix still decodes as identity through
/// `Transform3d::is_all_zero_matrix`.
fn world_bounding_box(objects: &[ObjectMesh]) -> BoundingBox3 {
    let mut min = Point3 {
        x: f32::INFINITY,
        y: f32::INFINITY,
        z: f32::INFINITY,
    };
    let mut max = Point3 {
        x: f32::NEG_INFINITY,
        y: f32::NEG_INFINITY,
        z: f32::NEG_INFINITY,
    };
    for object in objects {
        for vertex in &object.mesh.vertices {
            min.x = min.x.min(vertex.x);
            min.y = min.y.min(vertex.y);
            min.z = min.z.min(vertex.z);
            max.x = max.x.max(vertex.x);
            max.y = max.y.max(vertex.y);
            max.z = max.z.max(vertex.z);
        }
    }
    BoundingBox3 { min, max }
}

/// Two copies of the 20 mm cube, ids `cube#0` and `cube#1`, the second offset
/// by `second_offset_x_mm` in X. Each copy is loaded independently so the
/// fixture owns its geometry, and the second copy's cached `world_z_extent` is
/// re-derived from its translated vertices.
fn two_cube_mesh(root: &Path, second_offset_x_mm: f32) -> MeshIR {
    let model = cube_model(root);
    let mut first = slicer_model_io::load_model(&model).expect("first 20mm cube must load");
    let mut second = slicer_model_io::load_model(&model).expect("second 20mm cube must load");
    assert_eq!(first.objects.len(), 1, "the OBJ must load as one object");
    assert_eq!(second.objects.len(), 1, "the OBJ must load as one object");

    let mut first = first.objects.remove(0);
    let mut second = second.objects.remove(0);
    first.id = "cube#0".to_string();
    second.id = "cube#1".to_string();

    for vertex in &mut second.mesh.vertices {
        vertex.x += second_offset_x_mm;
    }
    second.world_z_extent = slicer_model_io::loader::object_world_z_extent(&second);

    let objects = vec![first, second];
    let build_volume = world_bounding_box(&objects);
    MeshIR {
        schema_version: slicer_ir::CURRENT_MESH_IR_SCHEMA_VERSION,
        objects,
        build_volume,
    }
}

fn slice_options(root: &Path, mesh: MeshIR, config_path: Option<PathBuf>) -> SliceRunOptions {
    SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: String::from("sequential_print_gate_e2e_tdd"),
        module_dirs: vec![root.join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path,
        ..Default::default()
    }
}

/// Write `{ "print_sequence": "<sequence>" }` to a temp JSON file, the same
/// way `printable_height_gate_tdd.rs` feeds a single host key.
fn config_with_print_sequence(dir: &Path, sequence: &str) -> PathBuf {
    let path = dir.join(format!(
        "print_sequence_{}.json",
        sequence.replace(' ', "_")
    ));
    std::fs::write(&path, format!(r#"{{ "print_sequence": "{sequence}" }}"#))
        .expect("config file must be writable");
    path
}

/// Write `{ "print_sequence": "by object", "extruder_clearance_radius": <radius> }`
/// to a temp JSON file, so the radius travels through the real resolver instead
/// of being set on a hand-built `SequentialPrintConfig`.
fn config_with_clearance_radius(dir: &Path, radius_mm: u32) -> PathBuf {
    let path = dir.join(format!("print_sequence_by_object_radius_{radius_mm}.json"));
    std::fs::write(
        &path,
        format!(r#"{{ "print_sequence": "by object", "extruder_clearance_radius": {radius_mm} }}"#),
    )
    .expect("config file must be writable");
    path
}

/// AC-7, collision half. A 10 mm edge gap is far below the default 39.8 mm
/// requirement, so the gate rejects the run with the canonical
/// `sequential_print_clearance_valid` message naming the later object.
#[test]
fn by_object_close_pair_is_rejected_by_the_clearance_gate() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let err = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect_err("a 10 mm edge gap must fail the sequential clearance gate");

    let msg = err.to_string();
    assert!(
        msg.contains("is too close to others"),
        "error must carry the canonical clearance message, got: {msg}"
    );
    assert!(
        msg.contains("cube#1"),
        "error must name the offending object, got: {msg}"
    );
    assert!(
        msg.contains("required clearance 39.80 mm"),
        "error must carry the default 39.8 mm requirement, got: {msg}"
    );
}

/// AC-7, passing half. An 80 mm edge gap clears the 39.8 mm requirement, so the
/// validator passes and the slice reaches the emitter (packet 58 removed the
/// interim fail-closed rejection; the object-major emission assertions live in
/// `by_object_emission_e2e_tdd.rs`).
#[test]
fn by_object_clear_pair_slices() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let outcome = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 100.0),
        Some(config_path),
    ))
    .expect("a validated by-object arrangement must slice");

    // Post-review (2026-12-01): prove the slice took the object-major path, not
    // merely that it emitted something — packet 58's driver marks each
    // non-empty instance with `;OBJECT:<id>` (`DefaultGCodeEmitter`'s by-object
    // driver, `crates/slicer-gcode/src/emit.rs`), so two markers in emission
    // order are the by-object signature.
    let markers: Vec<usize> = outcome
        .gcode_text
        .lines()
        .enumerate()
        .filter(|(_, line)| line.starts_with(";OBJECT:"))
        .map(|(index, _)| index)
        .collect();
    assert_eq!(
        markers.len(),
        2,
        "a two-object by-object slice must carry one ;OBJECT: marker per instance"
    );
    assert!(
        markers[0] < markers[1],
        "the ;OBJECT: markers must follow MeshIR.objects order"
    );
}

/// AC-7, control. The same colliding arrangement slices when the mode is
/// `by layer`: the gate is mode-gated, not a geometry gate.
#[test]
fn by_layer_close_pair_slices() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by layer");

    let outcome = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect("by layer must not run the sequential clearance gate");

    assert!(
        !outcome.gcode_text.is_empty(),
        "a by-layer slice must emit G-code"
    );
}

/// Single-object case. `sequential_print_clearance_valid` skips a scene with one
/// instance, so the validator passes and the slice runs; a single-object scene
/// takes the same single-pass emission path as by-layer (packet 58 AC-8).
#[test]
fn single_object_by_object_slices() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_print_sequence(dir.path(), "by object");

    let outcome = run_slice(slice_options(
        &root,
        single_cube_mesh(&root),
        Some(config_path),
    ))
    .expect("a single-object by-object run must slice");

    assert!(
        !outcome.gcode_text.is_empty(),
        "a single-object by-object slice must emit G-code"
    );
}

/// AC-11: a non-default clearance float reaches the validator through the real
/// resolver. The same +30 mm scene (10 mm edge gap) that the default radius 40
/// rejects passes at an authored radius 10: `d = 0.5 * 10 - 0.1 = 4.9`, so the
/// requirement is 9.8 mm and the run slices instead of raising the collision
/// message. Only the configured radius can produce that verdict; the canonical
/// default 40 would collide.
#[test]
fn by_object_authored_clearance_radius_reaches_the_validator() {
    let root = workspace_root();
    let dir = tempfile::tempdir().expect("tempdir must be creatable");
    let config_path = config_with_clearance_radius(dir.path(), 10);

    let outcome = run_slice(slice_options(
        &root,
        two_cube_mesh(&root, 30.0),
        Some(config_path),
    ))
    .expect("the authored 10 mm radius must let the pair pass clearance");

    assert!(
        !outcome.gcode_text.is_empty(),
        "the pair that cleared at the authored radius must slice"
    );
}
