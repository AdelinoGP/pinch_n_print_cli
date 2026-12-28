//! Ticket 09 (P1.0–P1.3) IMEX / iXex multi-gantry acceptance tests.
//!
//! Uses `tests/fixtures/imex/imex_copy_2tool.3mf` and `imex_copy_2tool.expected_tools`
//! to verify:
//! - `SET_PRINT_MODE MODE=COPY01` appears once, before `machine_start_gcode` and the first `T<n>`
//! - Emitted tool sequence matches `expected_tools` (`T0`, `T1`; no `T2`/`T3`)
//! - Copy path on `T1` is offset by the gantry pitch (+150 mm X), not on top of `T0`
//! - No heater command (`M104`/`M109`) names an inactive tool
//! - `imex_parallel_mode="primary"` emits `T0` only, `SET_PRINT_MODE MODE=PRIMARY`, no copy offset
//! - `imex_head_filament_map="2,1"` fails with an error naming `imex_head_filament_map`
//! - Mirror mode reflects X across the zone boundary plane
//! - Span (`S`) role fails with an error naming the mode
//! - `{imex_mode}`, `{imex_mode_index}`, `{imex_mode_gcode}` expand in `machine_start_gcode`

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use slicer_ir::ConfigValue;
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

fn fixture_dir() -> PathBuf {
    workspace_root().join("crates/slicer-runtime/tests/fixtures/imex")
}

fn slice_imex_fixture(
    extra_config: Option<serde_json::Value>,
    dir: &Path,
) -> Result<String, String> {
    let model = fixture_dir().join("imex_copy_2tool.3mf");
    let mesh = std::sync::Arc::new(slicer_model_io::load_model(&model).expect("3mf loads"));

    // Seed project_settings.config just like pnp_cli does; plate_metadata is
    // seeded automatically from the 3MF by run_slice_shared unless overridden.
    let mut overrides: HashMap<String, ConfigValue> =
        slicer_model_io::read_3mf_project_settings(&model).unwrap_or_default();
    if let Some(plate_meta) = slicer_model_io::read_3mf_plate_metadata(&model) {
        for (k, v) in plate_meta {
            overrides.insert(k, ConfigValue::String(v));
        }
    }

    let config_path = extra_config.map(|json| {
        let p = dir.join("override.json");
        std::fs::write(&p, json.to_string()).expect("config writes");
        p
    });

    run_slice(SliceRunOptions {
        mesh,
        model_label: model.to_string_lossy().into_owned(),
        module_dirs: vec![workspace_root().join("modules").join("core-modules")],
        no_default_module_paths: true,
        config_path,
        config_overrides: overrides,
        ..Default::default()
    })
    .map(|outcome| outcome.gcode_text)
    .map_err(|e| e.to_string())
}

/// Extract distinct tool commands (`T0`, `T1`, ...) in order of first appearance.
fn distinct_tool_sequence(gcode: &str) -> Vec<String> {
    let mut seq = Vec::new();
    for line in gcode.lines() {
        let code = line.split(';').next().unwrap_or("").trim();
        if let Some(rest) = code.strip_prefix('T') {
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                let tok = format!("T{rest}");
                if !seq.contains(&tok) {
                    seq.push(tok);
                }
            }
        }
    }
    seq
}

/// Extract (min_x, max_x) of extruding G1 moves per active tool `T<n>`.
fn x_bounds_by_tool(gcode: &str) -> HashMap<String, (f64, f64)> {
    let mut current_tool = String::from("T0");
    let mut bounds: HashMap<String, (f64, f64)> = HashMap::new();
    for line in gcode.lines() {
        let code = line.split(';').next().unwrap_or("").trim();
        if let Some(rest) = code.strip_prefix('T') {
            if !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit()) {
                current_tool = format!("T{rest}");
                continue;
            }
        }
        if !(code.starts_with("G1 ") || code.starts_with("G0 ")) {
            continue;
        }
        let mut x_val: Option<f64> = None;
        let mut e_val: f64 = 0.0;
        for tok in code.split_whitespace().skip(1) {
            if let Some(v) = tok.strip_prefix('X') {
                x_val = v.parse::<f64>().ok();
            } else if let Some(v) = tok.strip_prefix('E') {
                e_val = v.parse::<f64>().unwrap_or(0.0);
            }
        }
        if e_val > 0.0 {
            if let Some(x) = x_val {
                let entry = bounds
                    .entry(current_tool.clone())
                    .or_insert((f64::INFINITY, f64::NEG_INFINITY));
                entry.0 = entry.0.min(x);
                entry.1 = entry.1.max(x);
            }
        }
    }
    bounds
}

/// Collect any tool indices named in `M104`/`M109` lines.
fn heater_tools(gcode: &str) -> Vec<u32> {
    let mut out = Vec::new();
    for line in gcode.lines() {
        let code = line.split(';').next().unwrap_or("").trim();
        if !(code.starts_with("M104") || code.starts_with("M109")) {
            continue;
        }
        for tok in code.split_whitespace().skip(1) {
            if let Some(rest) = tok.strip_prefix('T') {
                if let Ok(t) = rest.parse::<u32>() {
                    out.push(t);
                }
            }
        }
    }
    out
}

#[test]
fn imex_copy_2tool_acceptance_p13() {
    let dir = tempfile::tempdir().expect("tempdir");
    let gcode = slice_imex_fixture(
        Some(serde_json::json!({
            "machine_start_gcode": "; START_MARKER mode={imex_mode} idx={imex_mode_index}\nG28"
        })),
        dir.path(),
    )
    .expect("imex copy slice must succeed");

    // 1. SET_PRINT_MODE MODE=COPY01 appears exactly once, before machine_start_gcode and first T.
    let mode_lines: Vec<usize> = gcode
        .lines()
        .enumerate()
        .filter_map(|(i, l)| (l.trim() == "SET_PRINT_MODE MODE=COPY01").then_some(i))
        .collect();
    assert_eq!(
        mode_lines.len(),
        1,
        "SET_PRINT_MODE MODE=COPY01 must appear exactly once, got {mode_lines:?}"
    );
    let mode_line = mode_lines[0];

    let start_line = gcode
        .lines()
        .position(|l| l.contains("; START_MARKER mode=copy idx=1"))
        .expect("machine_start_gcode must carry expanded {imex_mode} and {imex_mode_index}");
    assert!(
        mode_line < start_line,
        "imex_mode_gcode (line {mode_line}) must precede machine_start_gcode (line {start_line})"
    );

    let first_t_line = gcode
        .lines()
        .position(|l| {
            let c = l.split(';').next().unwrap_or("").trim();
            c.starts_with('T') && c.len() > 1 && c[1..].chars().all(|ch| ch.is_ascii_digit())
        })
        .expect("gcode must contain a tool selection T<n>");
    assert!(
        mode_line < first_t_line,
        "SET_PRINT_MODE MODE=COPY01 (line {mode_line}) must precede first T<n> (line {first_t_line})"
    );

    // 2. Emitted tool sequence equals expected_tools (T0, then T1; no T2/T3).
    let expected_raw =
        std::fs::read_to_string(fixture_dir().join("imex_copy_2tool.expected_tools"))
            .expect("expected_tools reads");
    let expected: Vec<String> = expected_raw
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(str::to_string)
        .collect();
    let got_seq = distinct_tool_sequence(&gcode);
    assert_eq!(got_seq, expected, "tool sequence must match expected_tools");

    // 3. Copy path on T1 is offset by the gantry pitch (+150 mm on 300 mm bed), not on top of T0.
    let bounds = x_bounds_by_tool(&gcode);
    let (t0_min, t0_max) = bounds.get("T0").copied().expect("T0 must extrude");
    let (t1_min, t1_max) = bounds.get("T1").copied().expect("T1 must extrude");
    assert!(
        (t1_min - (t0_min + 150.0)).abs() < 0.1,
        "T1 min X ({t1_min}) must equal T0 min X ({t0_min}) + 150.0"
    );
    assert!(
        (t1_max - (t0_max + 150.0)).abs() < 0.1,
        "T1 max X ({t1_max}) must equal T0 max X ({t0_max}) + 150.0"
    );

    // 4. No heater command names an inactive tool (T2, T3).
    for t in heater_tools(&gcode) {
        assert!(
            t == 0 || t == 1,
            "heater command targeted inactive tool T{t}"
        );
    }
}

#[test]
fn imex_primary_mode_emits_t0_only_and_no_copy_offset() {
    let dir = tempfile::tempdir().expect("tempdir");
    let gcode = slice_imex_fixture(
        Some(serde_json::json!({
            "imex_parallel_mode": "primary"
        })),
        dir.path(),
    )
    .expect("primary mode slice must succeed");

    assert_eq!(
        gcode
            .lines()
            .filter(|l| l.trim() == "SET_PRINT_MODE MODE=PRIMARY")
            .count(),
        1,
        "primary mode must emit its mode gcode once"
    );
    assert_eq!(
        distinct_tool_sequence(&gcode),
        vec!["T0".to_string()],
        "primary mode must emit T0 only"
    );
    let bounds = x_bounds_by_tool(&gcode);
    assert!(bounds.contains_key("T0"));
    assert!(!bounds.contains_key("T1"), "primary mode must not emit T1");
    let (_, t0_max) = bounds["T0"];
    assert!(t0_max < 60.0, "primary mode must not offset into copy zone");
}

#[test]
fn imex_non_identity_head_filament_map_is_refused() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = slice_imex_fixture(
        Some(serde_json::json!({
            "imex_head_filament_map": "2,1"
        })),
        dir.path(),
    )
    .expect_err("non-identity imex_head_filament_map must fail");
    assert!(
        err.contains("imex_head_filament_map"),
        "error must name imex_head_filament_map, got: {err}"
    );
}

#[test]
fn imex_mirror_mode_reflects_across_zone_boundary() {
    let dir = tempfile::tempdir().expect("tempdir");
    let gcode = slice_imex_fixture(
        Some(serde_json::json!({
            "imex_mode_names": ["primary", "copy", "mirror"],
            "imex_mode_active_tools": ["0:P", "0:P,1:C", "0:P,1:M"],
            "imex_mode_gcodes": [
                "SET_PRINT_MODE MODE=PRIMARY",
                "SET_PRINT_MODE MODE=COPY01",
                "SET_PRINT_MODE MODE=MIRROR01"
            ],
            "imex_parallel_mode": "mirror"
        })),
        dir.path(),
    )
    .expect("mirror mode slice must succeed");

    let bounds = x_bounds_by_tool(&gcode);
    let (t0_min, t0_max) = bounds.get("T0").copied().expect("T0 must extrude");
    let (t1_min, t1_max) = bounds.get("T1").copied().expect("T1 must extrude");
    // Zone boundary at X = 150 -> x' = 300 - x.
    assert!(
        (t1_min - (300.0 - t0_max)).abs() < 0.1,
        "mirrored T1 min X ({t1_min}) must equal 300 - T0 max X ({})",
        300.0 - t0_max
    );
    assert!(
        (t1_max - (300.0 - t0_min)).abs() < 0.1,
        "mirrored T1 max X ({t1_max}) must equal 300 - T0 min X ({})",
        300.0 - t0_min
    );
}

#[test]
fn imex_span_role_is_refused_naming_the_mode() {
    let dir = tempfile::tempdir().expect("tempdir");
    let err = slice_imex_fixture(
        Some(serde_json::json!({
            "imex_mode_names": ["primary", "mc-copy"],
            "imex_mode_active_tools": ["0:P", "0:P,1:S,2:C,3:C"],
            "imex_mode_gcodes": ["SET_PRINT_MODE MODE=PRIMARY", "SET_PRINT_MODE MODE=MCCOPY"],
            "imex_parallel_mode": "mc-copy"
        })),
        dir.path(),
    )
    .expect_err("Span role must be refused in v1");
    assert!(
        err.contains("mc-copy"),
        "error must name the refused mode, got: {err}"
    );
}

/// Packet orca-feature-gaps_23 AC-10: `apply_imex_to_gcode` transforms emitted
/// wipe `Move` coordinates onto secondary heads under a parallel Copy plan
/// without re-running wipe/travel logic.
#[test]
fn imex_acceptance_tdd_transforms_wipe_moves_onto_secondary_heads() {
    use slicer_ir::imex::{apply_imex_to_gcode, ImexHeadTransform, ImexPlan, ImexSecondaryHead};
    use slicer_ir::{ExtrusionRole, GCodeCommand, GCodeIR, PrintMetadata, RetractMode};

    let plan = ImexPlan {
        active: true,
        mode_name: "copy".to_string(),
        mode_index: 1,
        mode_gcode: "SET_PRINT_MODE MODE=COPY01".to_string(),
        primary_tool: 0,
        secondary_heads: vec![ImexSecondaryHead {
            grid_index: 1,
            physical_tool: 1,
            role: slicer_ir::imex::ImexRole::Copy,
            transform: ImexHeadTransform::Copy { dx: 150.0, dy: 0.0 },
        }],
        active_physical_tools: [0u32, 1u32].into_iter().collect(),
        ..slicer_ir::imex::ImexPlan::disabled()
    };
    let wipe = |x: f32| GCodeCommand::Move {
        x: Some(x),
        y: Some(0.0),
        z: None,
        e: None,
        f: Some(3600.0),
        role: ExtrusionRole::Custom("Wipe".to_string()),
    };
    let mut ir = GCodeIR {
        commands: vec![
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".to_string(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".to_string(),
            },
            GCodeCommand::Move {
                x: Some(10.0),
                y: Some(0.0),
                z: Some(0.2),
                e: Some(0.5),
                f: Some(1800.0),
                role: ExtrusionRole::OuterWall,
            },
            GCodeCommand::Retract {
                length: 0.8,
                speed: 1800.0,
                mode: RetractMode::Gcode,
            },
            wipe(8.0),
            GCodeCommand::Unretract {
                length: 0.8,
                speed: 1800.0,
                mode: RetractMode::Gcode,
            },
        ],
        metadata: PrintMetadata {
            filament_used_mm: vec![0.0, 0.0],
            ..Default::default()
        },
        ..Default::default()
    };

    apply_imex_to_gcode(&mut ir, &plan);

    let wipe_xy: Vec<(f32, f32)> = ir
        .commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move {
                x: Some(x),
                y: Some(y),
                z: None,
                e: None,
                role: ExtrusionRole::Custom(name),
                ..
            } if name == "Wipe" => Some((*x, *y)),
            _ => None,
        })
        .collect();
    assert_eq!(
        wipe_xy,
        vec![(8.0, 0.0), (158.0, 0.0)],
        "the wipe Move must remain on the primary head at x=8 and be copied to the \
         secondary head at x=158 (+150 gantry pitch)"
    );
    assert!(
        ir.commands
            .iter()
            .any(|command| matches!(command, GCodeCommand::ToolChange { to: 1, .. })),
        "the secondary pass must be selected by a T1 toolchange"
    );
}
