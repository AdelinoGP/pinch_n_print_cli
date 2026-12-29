//! Packet `orca-feature-gaps_05_wipe-tower-bed-exclude-area` runtime
//! integration arms: AC-2 (fatal abort path), AC-3 (clear object unaffected),
//! AC-N2 (no key = inert).

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh, Point3,
    Transform3d,
};
use slicer_runtime::progress_events::SliceEventCollector;
use slicer_runtime::run::{run_slice_with_collector, SliceRunOptions};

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

fn identity_transform() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

/// Axis-aligned box `[origin_x, origin_x+size_x] x [origin_y, origin_y+size_y]
/// x [0, height]` in millimetres.
fn box_mesh(
    id: &str,
    origin_x: f32,
    origin_y: f32,
    size_x: f32,
    size_y: f32,
    height: f32,
) -> ObjectMesh {
    let x0 = origin_x;
    let x1 = origin_x + size_x;
    let y0 = origin_y;
    let y1 = origin_y + size_y;
    let z0 = 0.0_f32;
    let z1 = height;
    let p = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet {
            vertices: vec![
                p(x0, y0, z0),
                p(x1, y0, z0),
                p(x1, y1, z0),
                p(x0, y1, z0),
                p(x0, y0, z1),
                p(x1, y0, z1),
                p(x1, y1, z1),
                p(x0, y1, z1),
            ],
            indices: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2,
                7, 6, 3, 0, 4, 3, 4, 7,
            ],
        },
        transform: identity_transform(),
        config: ObjectConfig::default(),
        world_z_extent: Some((z0, z1)),
        ..Default::default()
    }
}

fn mesh_with(objects: Vec<ObjectMesh>) -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects,
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 250.0,
                y: 250.0,
                z: 250.0,
            },
        },
        ..Default::default()
    })
}

fn base_source() -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "wall_generator".to_string(),
            ConfigValue::String("classic".to_string()),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
    ])
}

fn exclusion_polygon() -> ConfigValue {
    ConfigValue::List(
        [0.0_f64, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0]
            .into_iter()
            .map(ConfigValue::Float)
            .collect(),
    )
}

fn slice(
    mesh: Arc<MeshIR>,
    overrides: HashMap<String, ConfigValue>,
) -> Result<slicer_runtime::SliceOutcome, slicer_runtime::SliceRunError> {
    let collector = Arc::new(Mutex::new(SliceEventCollector::new()));
    run_slice_with_collector(
        SliceRunOptions {
            mesh,
            model_label: "bed-exclusion-fixture".to_string(),
            module_dirs: vec![core_modules_dir()],
            no_default_module_paths: true,
            config_overrides: overrides,
            ..SliceRunOptions::default()
        },
        Some(collector),
    )
}

// ---------------------------------------------------------------------------
// AC-2: fatal abort path through the real pipeline
// ---------------------------------------------------------------------------

#[test]
fn object_inside_bed_exclude_area_aborts_the_slice_as_fatal_prepass_module_error() {
    // The object's min corner is (10, 10), inside the configured exclusion
    // polygon; the probe grid anchors at the bounds intersection min corner,
    // so the first colliding sample point is (10, 10).
    let mesh = mesh_with(vec![box_mesh(
        "cube-in-exclusion",
        10.0,
        10.0,
        4.0,
        4.0,
        2.0,
    )]);
    let mut source = base_source();
    source.insert("bed_exclude_area".to_string(), exclusion_polygon());

    let error = slice(mesh, source).expect_err("occupying bed_exclude_area must abort the slice");
    let message = error.to_string();
    assert!(
        message.contains("prepass failed")
            && message.contains("fatal prepass module failure in PrePass::MeshAnalysis")
            && message.contains("com.core.print-validator"),
        "the abort must be a PipelineError::Prepass carrying FatalModule at PrePass::MeshAnalysis for com.core.print-validator; got: {message}"
    );
    assert!(
        message.contains("cube-in-exclusion")
            && message.contains("bed_exclude_area")
            && message.contains("(10.000, 10.000)"),
        "the fatal message must name the object id, bed_exclude_area and the colliding point; got: {message}"
    );
}

// ---------------------------------------------------------------------------
// AC-3: clear object unaffected; non-default polygon leaves G-code identical
// ---------------------------------------------------------------------------

#[test]
fn object_clear_of_non_default_bed_exclude_area_succeeds_with_byte_identical_gcode() {
    // Object sits at [50,60]x[50,60], entirely clear of [0,20]^2.
    let with_exclusion = slice(
        mesh_with(vec![box_mesh("clear-cube", 50.0, 50.0, 10.0, 10.0, 2.0)]),
        {
            let mut source = base_source();
            source.insert("bed_exclude_area".to_string(), exclusion_polygon());
            source
        },
    )
    .expect("an object clear of bed_exclude_area must slice successfully");
    let without_exclusion = slice(
        mesh_with(vec![box_mesh("clear-cube", 50.0, 50.0, 10.0, 10.0, 2.0)]),
        base_source(),
    )
    .expect("baseline slice without bed_exclude_area must succeed");

    assert!(
        !with_exclusion.gcode_text.is_empty(),
        "the clear-object slice must emit G-code"
    );
    assert_eq!(
        with_exclusion.gcode_text, without_exclusion.gcode_text,
        "a non-default bed_exclude_area that rejects nothing must leave G-code byte-identical to the absent-key run"
    );
    assert!(
        !with_exclusion.gcode_text.contains("bed_exclude_area"),
        "bed_exclude_area must not leak into the emitted CONFIG_BLOCK"
    );
}

// ---------------------------------------------------------------------------
// AC-N2: with no bed_exclude_area the validator is inert
// ---------------------------------------------------------------------------

#[test]
fn absent_bed_exclude_area_is_inert_and_matches_degenerate_empty_value() {
    let absent = slice(
        mesh_with(vec![box_mesh("inert-cube", 5.0, 5.0, 10.0, 10.0, 2.0)]),
        base_source(),
    )
    .expect("a slice with no bed_exclude_area must succeed even with an object at (10, 10)");
    let empty = slice(
        mesh_with(vec![box_mesh("inert-cube", 5.0, 5.0, 10.0, 10.0, 2.0)]),
        {
            let mut source = base_source();
            source.insert(
                "bed_exclude_area".to_string(),
                ConfigValue::List(Vec::new()),
            );
            source
        },
    )
    .expect("an empty bed_exclude_area is degenerate and must exclude nothing");

    assert!(
        !absent.gcode_text.is_empty(),
        "the inert validator run must emit G-code"
    );
    assert_eq!(
        absent.gcode_text, empty.gcode_text,
        "absent and empty bed_exclude_area must both be inert and byte-identical"
    );
    assert!(
        !absent.gcode_text.contains("bed_exclude_area"),
        "an absent bed_exclude_area must not add a CONFIG_BLOCK line"
    );
}
