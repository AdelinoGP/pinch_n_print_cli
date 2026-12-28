//! Packet `orca-feature-gaps_71` (P42) AC-7: full `run_slice` integration for
//! multimaterial ooze prevention and the advance-preheat backtrace, plus the
//! single-tool default silence.
//!
//! Canonical oracles: `OozePrevention::pre_toolchange` / `post_toolchange` /
//! `_get_temp` and `GCode::process_layer` (`GCode.cpp`),
//! `GCodeProcessor::apply_config` / `post_process` (`GCodeProcessor.cpp`), and
//! `PrintConfig.cpp` `init_fff_params`.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, ObjectConfig, ObjectMesh, Point3,
    Transform3d,
};
use slicer_runtime::run::{run_slice, SliceRunOptions};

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

/// Axis-aligned cube `[origin, origin + extent]` in millimetres.
fn cube(origin: f32, extent: f32) -> IndexedTriangleSet {
    let lo = origin;
    let hi = origin + extent;
    let point = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            point(lo, lo, lo),
            point(hi, lo, lo),
            point(hi, hi, lo),
            point(lo, hi, lo),
            point(lo, lo, hi),
            point(hi, lo, hi),
            point(hi, hi, hi),
            point(lo, hi, hi),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn build_volume() -> BoundingBox3 {
    BoundingBox3 {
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
    }
}

fn object(id: &str, mesh: IndexedTriangleSet, origin: f32, extent: f32) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh,
        transform: identity_transform(),
        world_z_extent: Some((origin, origin + extent)),
        ..Default::default()
    }
}

fn single_object_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects: vec![object("ooze-single", cube(0.0, 10.0), 0.0, 10.0)],
        build_volume: build_volume(),
        ..Default::default()
    })
}

/// Two cubes on the same Z layer range: the first on default tool 0, the
/// second translated +20 mm in X and authored `extruder = 1`, so both tools
/// print every layer and the print alternates tools across layers.
fn two_tool_mesh() -> Arc<MeshIR> {
    let mut tool_one = object("ooze-tool-one", cube(0.0, 10.0), 0.0, 10.0);
    tool_one.transform = Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 20.0, 0.0, 0.0, 1.0,
        ],
    };
    tool_one.config = ObjectConfig {
        data: HashMap::from([("extruder".to_string(), ConfigValue::Int(1))]),
    };
    Arc::new(MeshIR {
        objects: vec![
            object("ooze-tool-zero", cube(0.0, 10.0), 0.0, 10.0),
            tool_one,
        ],
        build_volume: build_volume(),
        ..Default::default()
    })
}

fn slice(mesh: Arc<MeshIR>, overrides: HashMap<String, ConfigValue>) -> String {
    run_slice(SliceRunOptions {
        mesh,
        model_label: "ooze-prevention-end-to-end".to_string(),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: overrides,
        ..SliceRunOptions::default()
    })
    .expect("ooze-prevention slice must succeed")
    .gcode_text
}

fn config_block(gcode: &str) -> &str {
    let start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present")
        + "; CONFIG_BLOCK_START".len();
    let end = gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present");
    &gcode[start..end]
}

fn int_list(values: &[&str]) -> ConfigValue {
    ConfigValue::List(
        values
            .iter()
            .map(|value| ConfigValue::String((*value).to_string()))
            .collect(),
    )
}

fn assert_contains(gcode: &str, needle: &str) {
    assert!(
        gcode.contains(needle),
        "expected {needle:?} in G-code; head:\n{}",
        gcode.lines().take(60).collect::<Vec<_>>().join("\n")
    );
}

#[test]
fn ooze_prevention_end_to_end() {
    let overrides = HashMap::from([
        ("ooze_prevention".to_string(), ConfigValue::Bool(true)),
        (
            "standby_temperature_delta".to_string(),
            ConfigValue::Int(-10),
        ),
        ("idle_temperature".to_string(), int_list(&["0", "160"])),
        ("preheat_time".to_string(), ConfigValue::Float(10.0)),
        ("preheat_steps".to_string(), ConfigValue::Int(1)),
        ("nozzle_temperature".to_string(), int_list(&["210", "235"])),
        // Slow the outer wall so each layer takes far longer than the 10 s
        // preheat backtrace window, guaranteeing the returning toolchange has
        // a preheat line to place.
        ("outer_wall_speed".to_string(), ConfigValue::Float(1.0)),
    ]);
    let gcode = slice(two_tool_mesh(), overrides);

    // Standby cooldowns: layer-1 tool 0 uses the initial-layer default 200 and
    // the delta -10 (190); later layers use other-layer 210 - 10 (200); tool 1
    // has an absolute idle_temperature of 160.
    assert_contains(&gcode, "M104 T0 S190 ;cooldown");
    assert_contains(&gcode, "M104 T0 S200 ;cooldown");
    assert_contains(&gcode, "M104 T1 S160 ;cooldown");

    // Blocking restores after toolchanges.
    assert_contains(&gcode, "M109 T0 S210");
    assert_contains(&gcode, "M109 T1 S235");

    // Advance preheat before a returning toolchange to tool 0; the preheat
    // line must precede a subsequent `T0` select command.
    let preheat_needle = "M104 T0 S210 ; preheat T0 time: ";
    let preheat_at = gcode.find(preheat_needle).unwrap_or_else(|| {
        panic!(
            "expected returning-tool preheat {preheat_needle:?}; head:\n{}",
            gcode.lines().take(80).collect::<Vec<_>>().join("\n")
        )
    });
    assert!(
        gcode[preheat_at..].contains("\nT0\n"),
        "preheat line at {preheat_at} must precede a returning T0 toolchange"
    );

    // CONFIG_BLOCK carries the scalar keys and the comma-separated per-tool
    // idle_temperature vector.
    let block = config_block(&gcode);
    assert_contains(block, "; ooze_prevention = 1");
    assert_contains(block, "; standby_temperature_delta = -10");
    assert_contains(block, "; preheat_time = 10");
    assert_contains(block, "; preheat_steps = 1");
    assert_contains(block, "; idle_temperature = 0,160");
}

#[test]
fn ooze_prevention_default_single_tool_is_silent() {
    let gcode = slice(single_object_mesh(), HashMap::new());
    for forbidden in [";cooldown", "; preheat T", "; removed M104", "M104 "] {
        assert!(
            !gcode.contains(forbidden),
            "single-tool default slice must stay silent on {forbidden:?}; head:\n{}",
            gcode.lines().take(40).collect::<Vec<_>>().join("\n")
        );
    }
}
