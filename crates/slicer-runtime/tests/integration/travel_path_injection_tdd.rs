//! Packet `orca-feature-gaps_05_wipe-tower-bed-exclude-area` travel-path
//! integration arms: AC-9 (placeholder substitution resolves the six
//! host-injected travel values) and AC-11 (single-tool absence, multi-tool
//! six-line injection).

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, FacetPaintData, IndexedTriangleSet, MeshIR, ObjectConfig,
    ObjectMesh, PaintLayer, PaintSemantic, PaintValue, Point3, Transform3d,
};
use slicer_runtime::run::{run_slice_with_collector, SliceRunOptions};

const TRAVEL_KEYS: [&str; 6] = [
    "travel_point_1_x",
    "travel_point_1_y",
    "travel_point_2_x",
    "travel_point_2_y",
    "travel_point_3_x",
    "travel_point_3_y",
];

const TEMPLATE: &str = "CHANGE_TRAVEL [travel_point_1_x] [travel_point_1_y] [travel_point_2_x] [travel_point_2_y] [travel_point_3_x] [travel_point_3_y]";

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

fn box_mesh(id: &str, origin_x: f32, origin_y: f32, size_x: f32, size_y: f32) -> ObjectMesh {
    let x0 = origin_x;
    let x1 = origin_x + size_x;
    let y0 = origin_y;
    let y1 = origin_y + size_y;
    let z0 = 0.0_f32;
    let z1 = 2.0_f32;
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

fn paint_all_facets_tool(object: &mut ObjectMesh, tool: u32) {
    let facet_count = object.mesh.indices.len() / 3;
    object.paint_data = Some(FacetPaintData {
        layers: vec![PaintLayer {
            semantic: PaintSemantic::Material,
            facet_values: vec![Some(PaintValue::ToolIndex(tool)); facet_count],
            strokes: vec![],
        }],
    });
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

/// Single-tool fixture: one unpainted object at [50,60]x[50,60].
fn single_tool_mesh() -> Arc<MeshIR> {
    mesh_with(vec![box_mesh("single-tool-cube", 50.0, 50.0, 10.0, 10.0)])
}

/// Multi-tool fixture: tool-0-painted object A at [0,10]x[60,70] and
/// tool-1-painted object B at [50,60]x[10,20], so the paint data references
/// the two distinct tool indices 0 and 1. Both objects are clear of the
/// [0,20]^2 exclusion polygon, and the object X intervals `[-2, 12]` and
/// `[48, 62]` block the direct travel path.
fn multi_tool_mesh() -> Arc<MeshIR> {
    let mut tool_zero = box_mesh("tool-zero-object", 0.0, 60.0, 10.0, 10.0);
    paint_all_facets_tool(&mut tool_zero, 0);
    let mut tool_one = box_mesh("tool-one-object", 50.0, 10.0, 10.0, 10.0);
    paint_all_facets_tool(&mut tool_one, 1);
    mesh_with(vec![tool_zero, tool_one])
}

fn base_source() -> HashMap<String, ConfigValue> {
    HashMap::from([
        (
            "wall_generator".to_string(),
            ConfigValue::String("classic".to_string()),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
        // Keep the fixture focused on the travel path rather than prime-tower
        // geometry; the MMU auto-enable is overridden explicitly.
        ("enable_prime_tower".to_string(), ConfigValue::Bool(false)),
    ])
}

fn slice(
    mesh: Arc<MeshIR>,
    overrides: HashMap<String, ConfigValue>,
) -> Result<slicer_runtime::SliceOutcome, slicer_runtime::SliceRunError> {
    run_slice_with_collector(
        SliceRunOptions {
            mesh,
            model_label: "travel-path-fixture".to_string(),
            module_dirs: vec![core_modules_dir()],
            no_default_module_paths: true,
            config_overrides: overrides,
            ..SliceRunOptions::default()
        },
        None,
    )
}

/// Every CONFIG_BLOCK line for `key`, returning the trimmed value after `=`.
fn travel_point_values(gcode: &str) -> Vec<(String, String)> {
    gcode
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix("; ")?;
            let (key, value) = rest.split_once(" = ")?;
            if TRAVEL_KEYS.contains(&key) {
                Some((key.to_string(), value.trim().to_string()))
            } else {
                None
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// AC-11: single-tool slice carries no travel_point_ / start_end_points lines
// ---------------------------------------------------------------------------

#[test]
fn single_tool_slice_emits_no_travel_point_or_start_end_points_lines() {
    let baseline = slice(single_tool_mesh(), {
        let mut source = base_source();
        source.insert(
            "change_filament_gcode".to_string(),
            ConfigValue::String(TEMPLATE.to_string()),
        );
        source
    })
    .expect("single-tool slice must succeed");
    assert!(
        !baseline.gcode_text.trim().is_empty(),
        "the single-tool slice must emit G-code"
    );
    assert!(
        travel_point_values(&baseline.gcode_text).is_empty()
            && !baseline
                .gcode_text
                .lines()
                .any(|line| line.trim_start().starts_with("; travel_point_")),
        "a single-tool slice must not emit any travel_point_ CONFIG_BLOCK line"
    );
    assert!(
        !baseline
            .gcode_text
            .lines()
            .any(|line| line.contains("start_end_points")),
        "a single-tool slice must not emit a start_end_points line"
    );
    assert!(
        !baseline
            .gcode_text
            .lines()
            .any(|line| line.trim_start().starts_with("CHANGE_TRAVEL ")),
        "no toolchange occurs on a single-tool slice, so the template never emits"
    );

    // Even when the path keys are configured, a single-tool slice gets no
    // travel-point injection and no start_end_points CONFIG_BLOCK line.
    let configured = slice(single_tool_mesh(), {
        let mut source = base_source();
        source.insert(
            "change_filament_gcode".to_string(),
            ConfigValue::String(TEMPLATE.to_string()),
        );
        source.insert(
            "start_end_points".to_string(),
            ConfigValue::List(vec![
                ConfigValue::Float(30.0),
                ConfigValue::Float(-3.0),
                ConfigValue::Float(54.0),
                ConfigValue::Float(245.0),
            ]),
        );
        source.insert(
            "bed_exclude_area".to_string(),
            ConfigValue::List(
                [0.0_f64, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0]
                    .into_iter()
                    .map(ConfigValue::Float)
                    .collect(),
            ),
        );
        source
    })
    .expect("configured single-tool slice must succeed");
    assert!(
        travel_point_values(&configured.gcode_text).is_empty()
            && !configured
                .gcode_text
                .lines()
                .any(|line| line.trim_start().starts_with("; travel_point_")),
        "a single-tool slice must not emit any travel_point_ CONFIG_BLOCK line even when path keys are configured"
    );
    assert!(
        !configured
            .gcode_text
            .lines()
            .any(|line| line.contains("start_end_points")),
        "a single-tool slice must not emit a start_end_points line"
    );
    assert!(
        !configured
            .gcode_text
            .lines()
            .any(|line| line.trim_start().starts_with("CHANGE_TRAVEL ")),
        "a single-tool slice must not substitute the change_filament template"
    );
}

// ---------------------------------------------------------------------------
// AC-11: multi-tool slice emits exactly six travel_point_* lines
// ---------------------------------------------------------------------------

#[test]
fn multi_tool_slice_without_path_keys_emits_six_safe_default_travel_point_lines() {
    let outcome = slice(multi_tool_mesh(), {
        let mut source = base_source();
        source.insert(
            "change_filament_gcode".to_string(),
            ConfigValue::String(TEMPLATE.to_string()),
        );
        source
    })
    .expect("multi-tool slice must succeed");

    let values = travel_point_values(&outcome.gcode_text);
    assert_eq!(
        values.len(),
        6,
        "multi-tool G-code must carry exactly six travel_point_* CONFIG_BLOCK lines, got: {values:?}"
    );
    let keys: Vec<&str> = values.iter().map(|(key, _)| key.as_str()).collect();
    assert_eq!(keys, TRAVEL_KEYS, "the six keys must all be present");
    let rendered: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(
        rendered,
        ["54", "0", "54", "0", "54", "245"],
        "unconfigured path keys must inject the canonical safe-default path"
    );
    assert!(
        outcome
            .gcode_text
            .contains("CHANGE_TRAVEL 54 0 54 0 54 245"),
        "the change_filament_gcode template must resolve all six placeholders to the safe-default values; got:\n{}",
        outcome.gcode_text
    );
    assert!(
        !outcome.gcode_text.lines().any(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with(';') && trimmed.contains("[travel_point_")
        }),
        "no emitted travel_point placeholder may remain unresolved"
    );
    assert!(
        outcome
            .gcode_text
            .lines()
            .any(|line| line.trim() == "CHANGE_TRAVEL 54 0 54 0 54 245"),
        "at least one toolchange must emit the fully resolved template line"
    );
}

// ---------------------------------------------------------------------------
// AC-9: configured keys drive the computed path through placeholder resolution
// ---------------------------------------------------------------------------

#[test]
fn configured_start_end_points_and_bed_exclude_area_resolve_to_computed_path_in_gcode() {
    let outcome = slice(multi_tool_mesh(), {
        let mut source = base_source();
        source.insert(
            "change_filament_gcode".to_string(),
            ConfigValue::String(TEMPLATE.to_string()),
        );
        source.insert(
            "start_end_points".to_string(),
            ConfigValue::List(vec![
                ConfigValue::Float(30.0),
                ConfigValue::Float(-3.0),
                ConfigValue::Float(54.0),
                ConfigValue::Float(245.0),
            ]),
        );
        source.insert(
            "bed_exclude_area".to_string(),
            ConfigValue::List(
                [0.0_f64, 0.0, 20.0, 0.0, 20.0, 20.0, 0.0, 20.0]
                    .into_iter()
                    .map(ConfigValue::Float)
                    .collect(),
            ),
        );
        source
    })
    .expect("multi-tool slice with configured path keys must succeed");

    let values = travel_point_values(&outcome.gcode_text);
    let rendered: Vec<&str> = values.iter().map(|(_, value)| value.as_str()).collect();
    assert_eq!(
        rendered,
        ["48", "0", "48", "0", "48", "245"],
        "the object interval [48,62] must drive the canonical computed path; got: {values:?}"
    );
    assert!(
        outcome
            .gcode_text
            .contains("CHANGE_TRAVEL 48 0 48 0 48 245"),
        "change_filament_gcode must resolve every travel_point placeholder to the computed values; got:\n{}",
        outcome.gcode_text
    );
    assert!(
        !outcome.gcode_text.lines().any(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with(';') && trimmed.contains("[travel_point_")
        }),
        "no emitted travel_point placeholder may remain unresolved"
    );
    assert!(
        outcome
            .gcode_text
            .lines()
            .any(|line| line.trim() == "CHANGE_TRAVEL 48 0 48 0 48 245"),
        "at least one toolchange must emit the fully resolved computed-path line"
    );
}
