//! Packet `orca-feature-gaps_53` AC-3 / AC-N1 / AC-N3: the configured
//! `support_base_fill_holder` selects `traditional-support-body-grid` and the
//! committed support-body geometry changes in exactly the way the canonical
//! `smpRectilinearGrid` angle schedule predicts, while `SupportPlanIR` stays
//! byte-identical.

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde_json::{json, Value};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, SupportPlanIR,
    SupportRole, Transform3d,
};
use slicer_runtime::layer_executor::{
    execute_captured_stages_with_support_tools, CaptureRequest, CapturedIr, SupportToolSelection,
};
use slicer_runtime::run::prepare_prepass_context;
use slicer_runtime::{run_slice, SliceRunOptions};
use tempfile::TempDir;

const GRID_HOLDER: &str = "traditional-support-body-grid";
const DEFAULT_HOLDER: &str = "traditional-support-body";

fn identity_matrix() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn box_mesh_object(id: &str, min: (f32, f32, f32), max: (f32, f32, f32)) -> ObjectMesh {
    let (x0, y0, z0) = min;
    let (x1, y1, z1) = max;
    let vertices = vec![
        Point3 {
            x: x0,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z0,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z0,
        },
        Point3 {
            x: x0,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y0,
            z: z1,
        },
        Point3 {
            x: x1,
            y: y1,
            z: z1,
        },
        Point3 {
            x: x0,
            y: y1,
            z: z1,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    ObjectMesh {
        id: id.to_string(),
        mesh: IndexedTriangleSet { vertices, indices },
        transform: identity_matrix(),
        world_z_extent: Some((z0, z1)),
        ..Default::default()
    }
}

fn append_box(object: &mut ObjectMesh, min: (f32, f32, f32), max: (f32, f32, f32)) {
    let extra = box_mesh_object("tmp", min, max);
    let offset = object.mesh.vertices.len() as u32;
    object.mesh.vertices.extend(extra.mesh.vertices);
    object
        .mesh
        .indices
        .extend(extra.mesh.indices.iter().map(|index| index + offset));
}

/// One 20 × 20 × 10 mm plate: a 20 × 20 × 2 mm roof at z = 8..10 resting on a
/// 4 × 4 × 8 mm pedestal at z = 0..8. Support fills the overhang around the
/// pedestal from the build plate up, so global layers 0 and 1 carry
/// `SupportBody` geometry (the roof's top interface band sits at the top).
fn plate_on_pedestal_mesh() -> Arc<MeshIR> {
    let mut object = box_mesh_object("obj-plate", (8.0, 8.0, 0.0), (12.0, 12.0, 8.0));
    append_box(&mut object, (0.0, 0.0, 8.0), (20.0, 20.0, 10.0));
    object.world_z_extent = Some((0.0, 10.0));
    Arc::new(MeshIR {
        objects: vec![object],
        ..Default::default()
    })
}

fn write_config(dir: &Path, name: &str, value: &Value) -> PathBuf {
    let path = dir.join(name);
    fs::write(
        &path,
        serde_json::to_string_pretty(value).expect("serialize config"),
    )
    .expect("write config");
    path
}

fn config_source(holder: &str, support_angle: f64) -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("enable_support".to_string(), ConfigValue::Bool(true)),
        (
            "support_type".to_string(),
            ConfigValue::String("normal(auto)".to_string()),
        ),
        (
            "support_angle".to_string(),
            ConfigValue::Float(support_angle),
        ),
        (
            "support_base_pattern_spacing".to_string(),
            ConfigValue::Float(2.5),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        (
            "support_base_fill_holder".to_string(),
            ConfigValue::String(holder.to_string()),
        ),
    ])
}

struct HolderObservation {
    /// Committed `SupportBody` paths per captured layer (traditional family).
    body_paths: BTreeMap<u32, Vec<ExtrusionPath3D>>,
    /// Postcard bytes of the committed `SupportPlanIR`.
    plan_bytes: Vec<u8>,
}

fn observe_holder(holder: &str, support_angle: f64) -> HolderObservation {
    let context = prepare_prepass_context(
        plate_on_pedestal_mesh(),
        config_source(holder, support_angle),
        Vec::new(),
        &[],
        true,
        false,
    )
    .unwrap_or_else(|error| panic!("{holder}: prepass context failed: {error}"));
    let plan = context
        .blackboard
        .support_plan()
        .expect("prepass must commit SupportPlanIR");
    let plan_bytes = postcard::to_allocvec(plan.as_ref()).expect("SupportPlanIR postcard encode");

    let captured = execute_captured_stages_with_support_tools(
        &context.plan,
        &context.blackboard,
        &context.layer_runner,
        &context.wasm_handles,
        SupportToolSelection::default(),
        &CaptureRequest {
            stage_ids: vec!["Layer::Support".to_string()],
            layer_indices: vec![0, 1],
        },
    )
    .unwrap_or_else(|error| panic!("{holder}: Layer::Support capture failed: {error}"));

    let mut body_paths = BTreeMap::new();
    for stage_capture in &captured.captures {
        if stage_capture.stage_id != "Layer::Support" {
            continue;
        }
        let CapturedIr::Support(ir) = &stage_capture.ir else {
            panic!("Layer::Support tap must carry SupportIR");
        };
        let paths: Vec<ExtrusionPath3D> = ir
            .entries
            .iter()
            .filter(|entry| {
                entry.role == SupportRole::SupportBody && entry.family_id == "traditional"
            })
            .flat_map(|entry| entry.paths.iter().cloned())
            .collect();
        body_paths.insert(stage_capture.layer_index, paths);
    }

    HolderObservation {
        body_paths,
        plan_bytes,
    }
}

fn direction_mod_180(path: &ExtrusionPath3D) -> f64 {
    let dx = f64::from(path.points[1].x - path.points[0].x);
    let dy = f64::from(path.points[1].y - path.points[0].y);
    let degrees = dy.atan2(dx).to_degrees();
    ((degrees % 180.0) + 180.0) % 180.0
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

fn assert_all_paths_at(paths: &[ExtrusionPath3D], expected_deg: f64, context: &str) {
    assert!(!paths.is_empty(), "{context}: expected body paths");
    for path in paths {
        assert!(
            path.points.len() >= 2,
            "{context}: body path must have at least two points"
        );
        let actual = direction_mod_180(path);
        assert!(
            angle_delta(actual, expected_deg) < 0.2,
            "{context}: body path direction {actual}° differs from expected {expected_deg}°"
        );
    }
}

/// AC-3: with `support_base_fill_holder = "traditional-support-body-grid"` and
/// `support_angle = 45`, layer 0 (`support_angle`, even parity) is identical
/// to the `"traditional-support-body"` run, layer 1 differs (`135°` vs `45°`),
/// layers 0 and 1 differ inside the grid run, and `SupportPlanIR` is
/// byte-identical between the two runs.
#[test]
fn support_base_fill_holder_switches_body_angle_schedule() {
    let grid = observe_holder(GRID_HOLDER, 45.0);
    let default = observe_holder(DEFAULT_HOLDER, 45.0);

    let grid_l0 = grid
        .body_paths
        .get(&0)
        .expect("grid run must capture layer 0");
    let grid_l1 = grid
        .body_paths
        .get(&1)
        .expect("grid run must capture layer 1");
    let default_l0 = default
        .body_paths
        .get(&0)
        .expect("default run must capture layer 0");
    let default_l1 = default
        .body_paths
        .get(&1)
        .expect("default run must capture layer 1");

    // The grid holder must actually alternate: even layer at support_angle,
    // odd layer at support_angle + 90°.
    assert_all_paths_at(grid_l0, 45.0, "grid layer 0");
    assert_all_paths_at(grid_l1, 135.0, "grid layer 1");
    // The constant-angle default holder emits support_angle on both layers.
    assert_all_paths_at(default_l0, 45.0, "default layer 0");
    assert_all_paths_at(default_l1, 45.0, "default layer 1");

    assert_eq!(
        &grid.plan_bytes, &default.plan_bytes,
        "SupportPlanIR must be byte-identical between holder selections"
    );
    assert!(
        !grid.plan_bytes.is_empty(),
        "captured SupportPlanIR must not be empty"
    );
    assert_eq!(
        grid_l0, default_l0,
        "layer 0 is the even layer where the grid and default holders must agree"
    );
    assert_ne!(
        grid_l1, default_l1,
        "layer 1 must differ: grid at 135° vs default at 45°"
    );
    assert_ne!(
        grid_l0, grid_l1,
        "the grid run must emit different geometry on layers 0 and 1"
    );
}

/// AC-N1: an unmatched holder name fails startup validation with
/// `UnmatchedClaimHolder` for `claim:support-base-fill`; a loaded module that
/// does not hold the claim fails with `ClaimHolderDoesNotDeclareClaim`; and
/// neither failed slice produces G-code.
#[test]
fn support_base_fill_holder_switches_body_angle_schedule_rejects_invalid_holder() {
    let dir = TempDir::new().expect("temp dir");
    let mesh = plate_on_pedestal_mesh();

    for (name, holder, expected_code) in [
        (
            "typo.json",
            "traditional-support-body-grid-typo",
            "UnmatchedClaimHolder",
        ),
        (
            "non-holder.json",
            "traditional-support",
            "ClaimHolderDoesNotDeclareClaim",
        ),
    ] {
        let config_path = write_config(
            dir.path(),
            name,
            &json!({
                "enable_support": true,
                "support_type": "normal(auto)",
                "support_angle": 45.0,
                "support_base_pattern_spacing": 2.5,
                "line_width": 0.4,
                "layer_height": 0.2,
                "nozzle_diameter": 0.4,
                "support_base_fill_holder": holder,
            }),
        );
        let output_path = dir.path().join(format!("{name}.gcode"));
        let opts = SliceRunOptions {
            mesh: Arc::clone(&mesh),
            model_label: "support-body-grid-holder".to_string(),
            config_path: Some(config_path),
            output_path: Some(output_path.clone()),
            module_dirs: Vec::new(),
            no_default_module_paths: true,
            progress_events: false,
            ..SliceRunOptions::default()
        };
        let error = run_slice(opts).expect_err("invalid holder must fail startup validation");
        let message = error.to_string();
        assert!(
            message.contains(expected_code),
            "expected {expected_code} for holder {holder}, got: {message}"
        );
        assert!(
            message.contains("claim:support-base-fill"),
            "expected claim:support-base-fill in diagnostic, got: {message}"
        );
        assert!(
            !output_path.exists(),
            "failed startup validation for {holder} must not emit G-code"
        );
    }
}

/// AC-N3 end-to-end negative control: selecting the grid holder with
/// `enable_support = false` produces no support G-code, and with
/// `support_type = "tree(auto)"` the committed `SupportPlanIR` carries no
/// traditional-family entry, so the grid holder receives no region.
#[test]
fn support_base_fill_holder_switches_body_angle_schedule_skips_disabled_and_tree() {
    let dir = TempDir::new().expect("temp dir");
    let mesh = plate_on_pedestal_mesh();

    let disabled_config = write_config(
        dir.path(),
        "disabled.json",
        &json!({
            "enable_support": false,
            "support_angle": 45.0,
            "line_width": 0.4,
            "layer_height": 0.2,
            "nozzle_diameter": 0.4,
            "support_base_fill_holder": GRID_HOLDER,
        }),
    );
    let disabled_output = dir.path().join("disabled.gcode");
    let disabled_opts = SliceRunOptions {
        mesh: Arc::clone(&mesh),
        model_label: "support-body-grid-holder-disabled".to_string(),
        config_path: Some(disabled_config),
        output_path: Some(disabled_output),
        module_dirs: Vec::new(),
        no_default_module_paths: true,
        progress_events: false,
        ..SliceRunOptions::default()
    };
    let disabled_outcome =
        run_slice(disabled_opts).expect("disabled support with grid holder must slice");
    assert!(
        !disabled_outcome.gcode_text.contains(";TYPE:Support"),
        "disabled support must emit no support G-code"
    );

    let tree_context = prepare_prepass_context(
        mesh,
        HashMap::from([
            ("enable_support".to_string(), ConfigValue::Bool(true)),
            (
                "support_type".to_string(),
                ConfigValue::String("tree(auto)".to_string()),
            ),
            ("support_angle".to_string(), ConfigValue::Float(45.0)),
            ("line_width".to_string(), ConfigValue::Float(0.4)),
            ("layer_height".to_string(), ConfigValue::Float(0.2)),
            ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
            (
                "support_base_fill_holder".to_string(),
                ConfigValue::String(GRID_HOLDER.to_string()),
            ),
        ]),
        Vec::new(),
        &[],
        true,
        false,
    )
    .expect("tree(auto) fixture must build a prepass context");
    let plan: &SupportPlanIR = tree_context
        .blackboard
        .support_plan()
        .expect("tree(auto) fixture must commit SupportPlanIR");
    assert!(
        plan.entries
            .iter()
            .all(|entry| entry.family_id != "traditional"),
        "tree(auto) must deliver no traditional-family region to the grid holder: {:?}",
        plan.entries
            .iter()
            .map(|entry| entry.family_id.as_str())
            .collect::<Vec<_>>()
    );
}
