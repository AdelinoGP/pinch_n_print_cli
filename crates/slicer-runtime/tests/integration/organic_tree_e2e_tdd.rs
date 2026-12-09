// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: tests/fff_print/test_support_material.cpp
//
// This file is an LLM-generated Rust port of the original C++ integration tests,
// adapted for the Pinch 'n Print runtime pipeline (AC-5).
// -----------------------------------------------------------------------------

#![allow(missing_docs)]

use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_core::polygon_ops::intersection_ex;
use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectMesh, Point3, SupportPlanRole,
    Transform3d,
};
use slicer_runtime::run::{prepare_prepass_context, run_slice, SliceRunOptions};
use slicer_wasm_host::exact_z_query::ExactZQueryService;

use crate::common::model_cache::cached_load_model;

fn core_module_dirs() -> Vec<PathBuf> {
    vec![Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules")]
}

fn support_test_path() -> PathBuf {
    let tracked =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/support-family/SupportTest.stl");
    assert!(
        tracked.exists(),
        "required fixture missing at {}",
        tracked.display()
    );
    tracked
}

fn json_to_config_value(value: &serde_json::Value) -> Option<ConfigValue> {
    match value {
        serde_json::Value::Bool(flag) => Some(ConfigValue::Bool(*flag)),
        serde_json::Value::String(text) => Some(ConfigValue::String(text.clone())),
        serde_json::Value::Number(number) => number
            .as_i64()
            .map(ConfigValue::Int)
            .or_else(|| number.as_f64().map(ConfigValue::Float)),
        serde_json::Value::Array(items) => items
            .iter()
            .map(json_to_config_value)
            .collect::<Option<Vec<_>>>()
            .map(ConfigValue::List),
        _ => None,
    }
}

fn matched_tree_config(extra: &[(&str, ConfigValue)]) -> HashMap<String, ConfigValue> {
    let cfg_path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/support-family/orca-matched-config.json");
    let raw = fs::read_to_string(&cfg_path).expect("read orca-matched-config.json");
    let parsed: serde_json::Value = serde_json::from_str(&raw).expect("parse matched config");
    let mut config: HashMap<String, ConfigValue> = parsed
        .as_object()
        .expect("JSON object")
        .iter()
        .filter_map(|(k, v)| json_to_config_value(v).map(|cv| (k.clone(), cv)))
        .collect();
    config.insert("enable_support".into(), ConfigValue::Bool(true));
    config.insert(
        "support_type".into(),
        ConfigValue::String("tree(auto)".into()),
    );
    for (k, v) in extra {
        config.insert((*k).to_string(), v.clone());
    }
    config
}

fn identity_matrix() -> [f64; 16] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn append_box(
    vertices: &mut Vec<Point3>,
    indices: &mut Vec<u32>,
    x0: f32,
    y0: f32,
    z0: f32,
    x1: f32,
    y1: f32,
    z1: f32,
) {
    let base = vertices.len() as u32;
    let corners = [
        [x0, y0, z0],
        [x1, y0, z0],
        [x1, y1, z0],
        [x0, y1, z0],
        [x0, y0, z1],
        [x1, y0, z1],
        [x1, y1, z1],
        [x0, y1, z1],
    ];
    for [x, y, z] in corners {
        vertices.push(Point3 { x, y, z });
    }
    let tris = [
        [0, 2, 1],
        [0, 3, 2],
        [4, 5, 6],
        [4, 6, 7],
        [0, 1, 5],
        [0, 5, 4],
        [1, 2, 6],
        [1, 6, 5],
        [2, 3, 7],
        [2, 7, 6],
        [3, 0, 4],
        [3, 4, 7],
    ];
    for [a, b, c] in tris {
        indices.extend_from_slice(&[base + a, base + b, base + c]);
    }
}

/// Port of OrcaSlicer `test_support_material.cpp::support_capital()`:
/// base `[0,40]^2 x [0,2]`, central stem `[16,24]^2 x [1,13]`, cap `[0,40]^2 x [12,14]`.
fn support_capital_mesh() -> Arc<MeshIR> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    append_box(&mut vertices, &mut indices, 0.0, 0.0, 0.0, 40.0, 40.0, 2.0);
    append_box(
        &mut vertices,
        &mut indices,
        16.0,
        16.0,
        1.0,
        24.0,
        24.0,
        13.0,
    );
    append_box(
        &mut vertices,
        &mut indices,
        0.0,
        0.0,
        12.0,
        40.0,
        40.0,
        14.0,
    );
    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            id: "support-capital".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d {
                matrix: identity_matrix(),
            },
            world_z_extent: Some((0.0, 14.0)),
            ..Default::default()
        }],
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

fn slice_mesh(mesh: Arc<MeshIR>, config_overrides: HashMap<String, ConfigValue>) -> String {
    let outcome = run_slice(SliceRunOptions {
        mesh,
        config_overrides,
        module_dirs: core_module_dirs(),
        ..Default::default()
    })
    .expect("run_slice");
    outcome.gcode_text
}

fn count_role_layers(plan: &slicer_ir::SupportPlanIR, role: SupportPlanRole) -> usize {
    plan.entries
        .iter()
        .filter(|e| {
            e.decline_reason.is_none()
                && e.roles
                    .iter()
                    .any(|r| r.role == role && !r.regions.is_empty())
        })
        .map(|e| e.global_layer_index)
        .collect::<BTreeSet<_>>()
        .len()
}

fn interface_extrusion_length_mm(gcode: &str) -> f64 {
    let mut in_interface = false;
    let mut relative_e = false;
    let mut cur_x = 0.0_f64;
    let mut cur_y = 0.0_f64;
    let mut cur_e = 0.0_f64;
    let mut total_len = 0.0_f64;

    for raw_line in gcode.lines() {
        let line = raw_line.trim();
        if line == ";TYPE:Support interface" {
            in_interface = true;
            continue;
        }
        if line.starts_with(";TYPE:") || line.starts_with(";LAYER_CHANGE") {
            in_interface = false;
            continue;
        }
        if line.starts_with("M82") {
            relative_e = false;
            continue;
        }
        if line.starts_with("M83") {
            relative_e = true;
            continue;
        }
        let code = line.split(';').next().unwrap_or("").trim();
        if code.starts_with("G92") {
            for tok in code.split_whitespace().skip(1) {
                if let Some(v) = tok.strip_prefix('E').and_then(|s| s.parse::<f64>().ok()) {
                    cur_e = v;
                }
            }
            continue;
        }
        if !(code.starts_with("G0 ") || code.starts_with("G1 ")) {
            continue;
        }
        let mut next_x = cur_x;
        let mut next_y = cur_y;
        let mut has_xy = false;
        let mut next_e: Option<f64> = None;
        for tok in code.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix('X').and_then(|s| s.parse::<f64>().ok()) {
                next_x = v;
                has_xy = true;
            } else if let Some(v) = tok.strip_prefix('Y').and_then(|s| s.parse::<f64>().ok()) {
                next_y = v;
                has_xy = true;
            } else if let Some(v) = tok.strip_prefix('E').and_then(|s| s.parse::<f64>().ok()) {
                next_e = Some(v);
            }
        }
        let extruding = match next_e {
            Some(e) if relative_e => e > 1e-6,
            Some(e) => {
                let d = e - cur_e;
                cur_e = e;
                d > 1e-6
            }
            None => false,
        };
        if in_interface && has_xy && extruding {
            let dx = next_x - cur_x;
            let dy = next_y - cur_y;
            total_len += (dx * dx + dy * dy).sqrt();
        }
        cur_x = next_x;
        cur_y = next_y;
    }
    total_len
}

#[test]
fn overhang_organic_and_default_emit_support_body_and_top_interface() {
    let mesh = cached_load_model(&support_test_path());
    for style in ["organic", "default"] {
        let cfg = matched_tree_config(&[("support_style", ConfigValue::String(style.into()))]);
        let prepass = prepare_prepass_context(
            Arc::clone(&mesh),
            cfg.clone(),
            Vec::new(),
            &core_module_dirs(),
            true,
            false,
        )
        .expect("prepare_prepass_context");

        let plan = prepass
            .blackboard
            .support_plan()
            .expect("SupportPlanIR must be committed");
        assert!(
            plan.entries.iter().all(|e| e.family_id == "tree"),
            "all entries must belong to tree family for style={style}"
        );
        assert!(
            count_role_layers(plan, SupportPlanRole::SupportBody) > 0,
            "AC-5(a): expected non-empty SupportBody for style={style}"
        );
        assert!(
            count_role_layers(plan, SupportPlanRole::TopInterface) > 0,
            "AC-5(a): expected non-empty TopInterface for style={style}"
        );

        let gcode = slice_mesh(Arc::clone(&mesh), cfg);
        assert!(
            gcode.lines().any(|l| l.trim_end() == ";TYPE:Support"),
            "AC-5(a): expected ;TYPE:Support in G-code for style={style}"
        );
        assert!(
            gcode
                .lines()
                .any(|l| l.trim_end() == ";TYPE:Support interface"),
            "AC-5(a): expected ;TYPE:Support interface in G-code for style={style}"
        );
    }
}

/// AC-8 "zero model penetration" on `SupportTest.stl`: host aggregation only reports
/// problems, so assert directly that no accepted organic support role region intersects
/// model occupancy at the exact physical Z it is printed on (pattern of
/// `support_family_closure::support_never_intersects_model_at_exact_z`).
#[test]
fn organic_support_never_penetrates_model_on_support_test_stl() {
    let mesh = cached_load_model(&support_test_path());
    let cfg = matched_tree_config(&[("support_style", ConfigValue::String("organic".into()))]);
    let prepass = prepare_prepass_context(
        Arc::clone(&mesh),
        cfg,
        Vec::new(),
        &core_module_dirs(),
        true,
        false,
    )
    .expect("prepare_prepass_context");
    let layer_plan = prepass
        .blackboard
        .layer_plan()
        .expect("LayerPlanIR must be committed");
    let layer_z_mm: HashMap<i32, f32> = layer_plan
        .global_layers
        .iter()
        .map(|layer| (layer.index as i32, layer.z))
        .collect();
    let plan = prepass
        .blackboard
        .support_plan()
        .expect("SupportPlanIR must be committed");
    let exact_z = ExactZQueryService::new(Arc::clone(&mesh));

    let mut checked_regions = 0usize;
    for entry in plan.entries.iter().filter(|e| e.decline_reason.is_none()) {
        let z_mm = layer_z_mm
            .get(&entry.global_layer_index)
            .copied()
            .unwrap_or_else(|| slicer_ir::units_to_mm(entry.anchor_z));
        let query = exact_z
            .query(
                entry.object_id.as_str(),
                entry.region_id,
                &entry.variant_chain,
                z_mm,
            )
            .unwrap_or_else(|e| panic!("exact-Z query at z={z_mm:.4}mm failed: {e}"));
        for role in entry.roles.iter().filter(|r| !r.regions.is_empty()) {
            checked_regions += role.regions.len();
            let overlap = intersection_ex(&role.regions, &query.occupancy);
            assert!(
                overlap.is_empty(),
                "organic role {:?} at layer {} (z={z_mm:.4}mm) intersects model occupancy ({} region(s))",
                role.role,
                entry.global_layer_index,
                overlap.len()
            );
        }
    }
    assert!(
        checked_regions > 0,
        "SupportTest.stl organic run produced no support regions; non-penetration check was vacuous"
    );
}

#[test]
fn top_interface_layer_count_matches_configured_four_layers() {
    let mesh = cached_load_model(&support_test_path());
    let cfg = matched_tree_config(&[
        ("support_style", ConfigValue::String("organic".into())),
        ("support_interface_top_layers", ConfigValue::Int(4)),
        ("support_interface_bottom_layers", ConfigValue::Int(0)),
    ]);
    let prepass = prepare_prepass_context(
        Arc::clone(&mesh),
        cfg.clone(),
        Vec::new(),
        &core_module_dirs(),
        true,
        false,
    )
    .expect("prepare_prepass_context");
    let plan = prepass.blackboard.support_plan().expect("SupportPlanIR");
    assert_eq!(
        count_role_layers(plan, SupportPlanRole::TopInterface),
        4,
        "AC-5(b): TopInterface layer count must equal configured support_interface_top_layers=4"
    );

    let gcode = slice_mesh(mesh, cfg);
    let block_count = gcode
        .lines()
        .filter(|l| l.trim_end() == ";TYPE:Support interface")
        .count();
    assert_eq!(
        block_count, 4,
        "AC-5(b): G-code ;TYPE:Support interface layer block count must equal 4"
    );
}

#[test]
fn support_capital_produces_bottom_interface_without_off_by_one_decrement() {
    let mesh = support_capital_mesh();
    let cfg = matched_tree_config(&[
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_on_build_plate_only", ConfigValue::Bool(false)),
        ("support_style", ConfigValue::String("organic".into())),
        ("support_interface_top_layers", ConfigValue::Int(0)),
        ("support_interface_bottom_layers", ConfigValue::Int(6)),
    ]);

    let prepass = prepare_prepass_context(
        Arc::clone(&mesh),
        cfg.clone(),
        Vec::new(),
        &core_module_dirs(),
        true,
        false,
    )
    .expect("prepare_prepass_context");
    let plan = prepass.blackboard.support_plan().expect("SupportPlanIR");
    let bottom_layers = count_role_layers(plan, SupportPlanRole::BottomInterface);
    assert!(
        bottom_layers >= 6,
        "AC-5(c): organic tree BottomInterface count must not decrement configured 6 layers; got {bottom_layers}"
    );

    let gcode = slice_mesh(mesh, cfg);
    let iface_blocks = gcode
        .lines()
        .filter(|l| l.trim_end() == ";TYPE:Support interface")
        .count();
    assert!(
        iface_blocks >= 6,
        "AC-5(c): expected >= 6 G-code ;TYPE:Support interface blocks on support_capital; got {iface_blocks}"
    );
}

#[test]
fn bottom_interface_spacing_controls_extrusion_density_on_support_capital() {
    let mesh = support_capital_mesh();
    let base = |spacing: f64| {
        matched_tree_config(&[
            ("layer_height", ConfigValue::Float(0.2)),
            ("support_on_build_plate_only", ConfigValue::Bool(false)),
            ("support_style", ConfigValue::String("organic".into())),
            ("support_interface_top_layers", ConfigValue::Int(0)),
            ("support_interface_bottom_layers", ConfigValue::Int(6)),
            (
                "support_bottom_interface_spacing",
                ConfigValue::Float(spacing),
            ),
        ])
    };

    let dense_gcode = slice_mesh(Arc::clone(&mesh), base(0.0));
    let sparse_gcode = slice_mesh(mesh, base(4.0));
    let dense_len = interface_extrusion_length_mm(&dense_gcode);
    let sparse_len = interface_extrusion_length_mm(&sparse_gcode);
    assert!(
        sparse_len > 0.0,
        "AC-5(d): spacing=4.0 must still produce non-zero bottom-interface extrusion"
    );
    assert!(
        dense_len > sparse_len * 1.5,
        "AC-5(d): spacing=0.0 ({dense_len:.2} mm) must exceed 1.5x spacing=4.0 ({sparse_len:.2} mm)"
    );
}
