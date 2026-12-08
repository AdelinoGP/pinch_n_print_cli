//! Live-fixture regressions for seam painting and per-region shell settings.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{ConfigValue, MeshIR};
use slicer_runtime::run::prepare_prepass_context;
use slicer_runtime::{run_slice, SliceRunOptions};

const SEAM_MODEL: &str = "resources/painted_seams.3mf";

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules/core-modules")
}

/// Load a fixture model once so a test can feed the same `Arc<MeshIR>` to the
/// ordinary slice and to the prepass entry point.
fn fixture_mesh(model: &str) -> Arc<MeshIR> {
    let model_path = workspace_root().join(model);
    Arc::new(slicer_model_io::load_model(&model_path).expect("model load"))
}

fn slice_mesh(model: &str, mesh: Arc<MeshIR>, config: HashMap<String, ConfigValue>) -> String {
    run_slice(SliceRunOptions {
        mesh,
        model_label: model.to_string(),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: config,
        ..Default::default()
    })
    .expect("fixture slice must succeed")
    .gcode_text
}

fn slice_fixture(model: &str, config: HashMap<String, ConfigValue>) -> String {
    let mesh = fixture_mesh(model);
    slice_mesh(model, mesh, config)
}

fn first_outer_wall_start(gcode: &str) -> (f32, f32) {
    let mut outer_wall = false;
    for line in gcode.lines() {
        if line == ";TYPE:Outer wall" {
            outer_wall = true;
            continue;
        }
        if outer_wall {
            if let Some(rest) = line.strip_prefix("G1 X") {
                let (x, rest) = rest.split_once(" Y").expect("outer-wall X/Y move");
                let (y, _) = rest.split_once(' ').expect("outer-wall Y/Z separator");
                return (
                    x.parse().expect("outer-wall X"),
                    y.parse().expect("outer-wall Y"),
                );
            }
        }
    }
    panic!("fixture G-code has no outer-wall start");
}

#[test]
fn painted_seam_fixture_reaches_emitted_outer_wall() {
    let mut config = HashMap::new();
    config.insert(
        "seam_position".to_string(),
        ConfigValue::String("aligned".to_string()),
    );
    let mesh = fixture_mesh(SEAM_MODEL);
    let gcode = slice_mesh(SEAM_MODEL, Arc::clone(&mesh), config.clone());
    let (x, y) = first_outer_wall_start(&gcode);

    // Packet layer-module-preparation_01_shared-selection-prerequisite's
    // complete-identity ordering mandate (design; SW-DET amendment) selects
    // this object's seam first. Per-source first-layer PerimeterRegion/seam
    // snapshots were byte-identical with previous-drop/HashMap delivery;
    // only the emitted object order changed.
    assert!((x - 102.496).abs() < 0.5, "unexpected seam X: {x}");
    assert!((y - 88.628).abs() < 0.5, "unexpected seam Y: {y}");

    // The same mesh and config through the prepass entry point: the emitted
    // outer-wall start must be the seam the production planner chose on the
    // first model layer, not a coordinate that merely looks plausible.
    let context =
        prepare_prepass_context(mesh, config, Vec::new(), &[core_modules_dir()], true, false)
            .expect("prepare_prepass_context must accept the same mesh and config");

    let first_model_layer = context
        .plan
        .global_layers
        .iter()
        .filter(|layer| !layer.is_raft)
        .map(|layer| layer.index)
        .min()
        .expect("fixture plan must hold at least one model layer");

    let seam_plan = context
        .blackboard
        .seam_plan()
        .expect("prepass must commit a seam plan for the painted-seam fixture");
    let layer_entries: Vec<_> = seam_plan
        .entries
        .iter()
        .filter(|entry| entry.region_key.global_layer_index == first_model_layer)
        .collect();
    assert!(
        !layer_entries.is_empty(),
        "seam plan must hold at least one entry on the first model layer \
         (layer {first_model_layer}); plan entries={}, plan layers={:?}",
        seam_plan.entries.len(),
        seam_plan
            .entries
            .iter()
            .map(|entry| entry.region_key.global_layer_index)
            .collect::<Vec<_>>()
    );

    let min_distance = layer_entries
        .iter()
        .map(|entry| {
            let point = &entry.chosen_candidate.point;
            ((point.x - x).powi(2) + (point.y - y).powi(2)).sqrt()
        })
        .fold(f32::INFINITY, f32::min);
    assert!(
        min_distance < 0.5,
        "emitted first outer-wall start ({x}, {y}) must lie within 0.5 mm in XY \
         of a planned seam candidate on the first model layer {first_model_layer}; \
         nearest planned candidate is {min_distance} mm away over {} entry/entries",
        layer_entries.len()
    );
}

#[test]
fn shell_config_fixture_changes_projection_depth() {
    let root = workspace_root();
    let config_text =
        std::fs::read_to_string(root.join("resources/test_config/cube_4color-shell-config.json"))
            .expect("shell config fixture");
    let config: HashMap<String, ConfigValue> = serde_json::from_str(&config_text)
        .map(|source: serde_json::Map<String, serde_json::Value>| {
            source
                .into_iter()
                .map(|(key, value)| {
                    let config_value = match value {
                        serde_json::Value::Number(number) if number.is_i64() => {
                            ConfigValue::Int(number.as_i64().expect("integer config"))
                        }
                        serde_json::Value::Number(number) => {
                            ConfigValue::Float(number.as_f64().expect("float config"))
                        }
                        other => panic!("unsupported fixture config value: {other}"),
                    };
                    (key, config_value)
                })
                .collect()
        })
        .expect("shell config JSON object");

    let base = slice_fixture(
        "resources/cube_4color.3mf",
        config
            .iter()
            .filter(|(key, _)| !key.starts_with("paint_config:"))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    let painted = slice_fixture("resources/cube_4color.3mf", config);

    assert_ne!(
        base, painted,
        "painted shell override must affect emitted G-code"
    );
}
