//! Packet `orca-feature-gaps_70` AC-3, AC-7, AC-N3, AC-N4: pre-slice
//! `support_multi_bed_types` compatibility gate and full `run_slice` plate
//! selection through the rebuilt `machine-gcode-emit.wasm`.
//!
//! Canonical oracles: `Print::validate` (`Print.cpp`), `GCode::get_bed_temperature`
//! / `GCode::get_highest_bed_temperature` / `GCode::_do_export` (`GCode.cpp`),
//! and `PrintConfig.cpp` `init_fff_params` defaults.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigDelta, ConfigValue, FacetPaintData, IndexedTriangleSet, MeshIR,
    ModifierKind, ModifierVolume, ObjectConfig, ObjectMesh, PaintLayer, PaintSemantic, PaintValue,
    Point3, Transform3d,
};
use slicer_runtime::run::{run_slice, SliceRunOptions};
use slicer_runtime::{SliceOutcome, SliceRunError, SliceRunErrorKind};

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
        objects: vec![object("bed-temp-single", cube(0.0, 10.0), 0.0, 10.0)],
        build_volume: build_volume(),
        ..Default::default()
    })
}

/// Two cubes on the same Z layer range: the first on default tool 0, the
/// second translated +20 mm in X and authored `extruder = 1`, so both tools
/// print every layer (including the first).
fn two_tool_mesh() -> Arc<MeshIR> {
    let mut tool_one = object("bed-temp-tool-one", cube(0.0, 10.0), 0.0, 10.0);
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
            object("bed-temp-tool-zero", cube(0.0, 10.0), 0.0, 10.0),
            tool_one,
        ],
        build_volume: build_volume(),
        ..Default::default()
    })
}

fn slice(
    mesh: Arc<MeshIR>,
    overrides: HashMap<String, ConfigValue>,
) -> Result<SliceOutcome, SliceRunError> {
    run_slice(SliceRunOptions {
        mesh,
        model_label: "bed-temperature-selection-fixture".to_string(),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: overrides,
        ..SliceRunOptions::default()
    })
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

fn m140_lines(gcode: &str) -> Vec<&str> {
    gcode
        .lines()
        .filter(|line| line.trim_start().starts_with("M140"))
        .collect()
}

fn config_str(value: &str) -> ConfigValue {
    ConfigValue::String(value.to_string())
}

fn int_list(values: &[&str]) -> ConfigValue {
    ConfigValue::List(
        values
            .iter()
            .map(|value| ConfigValue::String((*value).to_string()))
            .collect(),
    )
}

/// AC-7: a 2-tool slice through the rebuilt guest selects the highest initial
/// (85) and highest other-layer (80) plate temperatures, emits `M190 S85` in
/// the start block and the layer-2 `M140 S80 ; set bed temperature`, and
/// publishes the plate keys in `CONFIG_BLOCK` with per-tool vectors intact.
#[test]
fn two_tool_by_highest_temp_selects_plate_vectors_end_to_end() {
    let overrides = HashMap::from([
        (
            "curr_bed_type".to_string(),
            config_str("Textured PEI Plate"),
        ),
        (
            "bed_temperature_formula".to_string(),
            config_str("by_highest_temp"),
        ),
        (
            "textured_plate_temp_initial_layer".to_string(),
            int_list(&["60", "85"]),
        ),
        ("textured_plate_temp".to_string(), int_list(&["55", "80"])),
    ]);
    let outcome = slice(two_tool_mesh(), overrides).expect("two-tool slice must succeed");
    let gcode = outcome.gcode_text.as_str();

    assert_eq!(
        gcode
            .lines()
            .filter(|line| line.trim() == "M190 S85")
            .count(),
        1,
        "start G-code must carry M190 S85 from the highest initial-layer tool temp; head:\n{}",
        gcode.lines().take(40).collect::<Vec<_>>().join("\n")
    );
    assert_eq!(
        gcode
            .lines()
            .filter(|line| line.trim() == "M140 S80 ; set bed temperature")
            .count(),
        1,
        "layer 2 must carry exactly one M140 S80 from the highest other-layer tool temp; M140 lines: {:?}",
        m140_lines(gcode)
    );
    // Layer-2 M140 follows the second marker triple's ;HEIGHT:.
    let lines: Vec<&str> = gcode.lines().collect();
    let second_layer = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (*line == ";LAYER_CHANGE").then_some(index))
        .nth(1)
        .expect("two-layer slice must emit a second ;LAYER_CHANGE");
    let height_after = lines[second_layer..]
        .iter()
        .position(|line| *line == ";HEIGHT:0.2")
        .map(|offset| second_layer + offset)
        .unwrap_or_else(|| {
            panic!(
                "layer 2 must emit ;HEIGHT:; context:\n{}",
                lines[second_layer..second_layer.min(lines.len())].join("\n")
            )
        });
    assert_eq!(
        lines[height_after + 1].trim(),
        "M140 S80 ; set bed temperature",
        "M140 must immediately follow ;HEIGHT: on layer 2"
    );

    let block = config_block(gcode);
    for expected in [
        "; curr_bed_type = Textured PEI Plate",
        "; bed_temperature_formula = by_highest_temp",
        "; textured_plate_temp_initial_layer = 60,85",
        "; textured_plate_temp = 55,80",
    ] {
        assert!(
            block.lines().any(|line| line.trim_end() == expected),
            "CONFIG_BLOCK must contain `{expected}` exactly; got:\n{}",
            block
                .lines()
                .filter(|line| line.contains("curr_bed_type")
                    || line.contains("bed_temperature_formula")
                    || line.contains("textured_plate_temp"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
}

/// AC-7: switching `curr_bed_type` across all six plates routes to that plate's
/// exact initial/other vector pair. Each plate gets distinct override values so
/// a wrong key mapping would emit the wrong temperatures.
#[test]
fn every_plate_type_routes_to_its_own_vector_pair() {
    let plates: [(&str, &str, &str); 6] = [
        (
            "Cool Plate",
            "cool_plate_temp_initial_layer",
            "cool_plate_temp",
        ),
        (
            "Engineering Plate",
            "eng_plate_temp_initial_layer",
            "eng_plate_temp",
        ),
        (
            "High Temp Plate",
            "hot_plate_temp_initial_layer",
            "hot_plate_temp",
        ),
        (
            "Textured PEI Plate",
            "textured_plate_temp_initial_layer",
            "textured_plate_temp",
        ),
        (
            "Textured Cool Plate",
            "textured_cool_plate_temp_initial_layer",
            "textured_cool_plate_temp",
        ),
        (
            "Supertack Plate",
            "supertack_plate_temp_initial_layer",
            "supertack_plate_temp",
        ),
    ];
    for (index, (plate, initial_key, other_key)) in plates.into_iter().enumerate() {
        let initial = 61 + index as i64;
        let other = 51 + index as i64;
        let overrides = HashMap::from([
            ("curr_bed_type".to_string(), config_str(plate)),
            (
                "bed_temperature_formula".to_string(),
                config_str("by_highest_temp"),
            ),
            (initial_key.to_string(), ConfigValue::Int(initial)),
            (other_key.to_string(), ConfigValue::Int(other)),
        ]);
        let outcome = slice(single_object_mesh(), overrides)
            .unwrap_or_else(|error| panic!("{plate}: slice must succeed: {error:?}"));
        let gcode = outcome.gcode_text.as_str();
        let expected_m190 = format!("M190 S{initial}");
        assert_eq!(
            gcode
                .lines()
                .filter(|line| line.trim() == expected_m190)
                .count(),
            1,
            "{plate}: {expected_m190} must appear from {initial_key}={initial}; got:\n{}",
            gcode.lines().take(60).collect::<Vec<_>>().join("\n")
        );
        let expected_m140 = format!("M140 S{other} ; set bed temperature");
        assert_eq!(
            gcode
                .lines()
                .filter(|line| line.trim() == expected_m140)
                .count(),
            1,
            "{plate}: {expected_m140} must appear on layer 2 from {other_key}={other}; M140 lines: {:?}",
            m140_lines(gcode)
        );
        let block = config_block(gcode);
        assert!(
            block
                .lines()
                .any(|line| line.trim_end() == format!("; curr_bed_type = {plate}")),
            "{plate}: CONFIG_BLOCK must name the plate"
        );
    }
}

/// AC-7: default single-tool slice uses canonical Cool Plate defaults 35 / 35:
/// `M190 S35` in the start block and zero layer-2 `M140` (35 == 35 de-dupe).
#[test]
fn default_single_tool_slice_emits_cool_plate_35_and_no_m140() {
    let outcome = slice(single_object_mesh(), HashMap::new()).expect("default slice must succeed");
    let gcode = outcome.gcode_text.as_str();
    assert_eq!(
        gcode
            .lines()
            .filter(|line| line.trim() == "M190 S35")
            .count(),
        1,
        "default Cool Plate start must be M190 S35; head:\n{}",
        &gcode[..gcode.len().min(1000)]
    );
    assert!(
        m140_lines(gcode).is_empty(),
        "cool_plate_temp_initial_layer == cool_plate_temp == 35 must de-dupe layer 2; got {:?}",
        m140_lines(gcode)
    );
    let block = config_block(gcode);
    assert!(
        block
            .lines()
            .any(|line| line.trim_end() == "; curr_bed_type = Cool Plate"),
        "default CONFIG_BLOCK must publish curr_bed_type = Cool Plate"
    );
}

/// AC-3: `support_multi_bed_types = true` rejects a used tool whose other-layers
/// plate temp is 0 with ConfigResolution naming the plate, filament, and key.
/// With the gate off (default), the same config slices. An initial-layer-only
/// zero (`eng_plate_temp_initial_layer = 0`, `eng_plate_temp = 60`) is allowed
/// because `Print::validate` checks the other-layers key.
#[test]
fn multi_bed_gate_rejects_zero_other_layer_temp_for_used_tool() {
    let rejected = HashMap::from([
        (
            "support_multi_bed_types".to_string(),
            ConfigValue::Bool(true),
        ),
        ("curr_bed_type".to_string(), config_str("Engineering Plate")),
        ("eng_plate_temp".to_string(), ConfigValue::Int(0)),
    ]);
    let error = slice(single_object_mesh(), rejected)
        .expect_err("support_multi_bed_types must reject a used zero-temp tool");
    assert_eq!(
        error.kind(),
        SliceRunErrorKind::ConfigResolution,
        "gate failure must be ConfigResolution; got {error:?}"
    );
    let message = error.message();
    assert!(
        message.contains("Engineering Plate"),
        "error must name the plate: {message}"
    );
    assert!(
        message.contains("filament 1"),
        "error must name the 1-based filament/tool: {message}"
    );
    assert!(
        message.contains("eng_plate_temp"),
        "error must name the checked other-layers key: {message}"
    );
    assert!(
        !message.contains("eng_plate_temp_initial_layer"),
        "Print::validate checks the other-layers key, not the initial-layer key: {message}"
    );

    // Default support_multi_bed_types = false bypasses the gate.
    let gate_off = HashMap::from([
        ("curr_bed_type".to_string(), config_str("Engineering Plate")),
        ("eng_plate_temp".to_string(), ConfigValue::Int(0)),
    ]);
    slice(single_object_mesh(), gate_off)
        .expect("support_multi_bed_types = false must not reject the same config");

    // Initial-layer zero with a valid other-layers value is allowed.
    let initial_only_zero = HashMap::from([
        (
            "support_multi_bed_types".to_string(),
            ConfigValue::Bool(true),
        ),
        ("curr_bed_type".to_string(), config_str("Engineering Plate")),
        (
            "eng_plate_temp_initial_layer".to_string(),
            ConfigValue::Int(0),
        ),
        ("eng_plate_temp".to_string(), ConfigValue::Int(60)),
    ]);
    slice(single_object_mesh(), initial_only_zero)
        .expect("Print::validate checks the other-layers key, so initial-layer 0 with 60 passes");
}

/// AC-N3: a zero plate temp on an unreferenced filament slot never rejects the
/// print (canonical `this->extruders()` semantics). The array authors tool 1 =
/// 0, but the only object prints with tool 0.
#[test]
fn multi_bed_gate_ignores_unused_tool() {
    let overrides = HashMap::from([
        (
            "support_multi_bed_types".to_string(),
            ConfigValue::Bool(true),
        ),
        ("curr_bed_type".to_string(), config_str("Engineering Plate")),
        ("eng_plate_temp".to_string(), int_list(&["60", "0"])),
    ]);
    slice(single_object_mesh(), overrides)
        .expect("an unused tool with eng_plate_temp = 0 must not reject the print");
}

/// AC-N4: tool 1 with `eng_plate_temp = 0` rejects when referenced through any
/// of the three model channels: paint, a modifier `extruder`, or support.
#[test]
fn multi_bed_gate_checks_used_tools() {
    let base = [
        ("support_multi_bed_types", ConfigValue::Bool(true)),
        ("curr_bed_type", config_str("Engineering Plate")),
        ("eng_plate_temp", int_list(&["60", "0"])),
    ];
    let base_overrides = || -> HashMap<String, ConfigValue> {
        base.iter()
            .map(|(key, value)| ((*key).to_string(), value.clone()))
            .collect()
    };

    // Paint channel: every facet painted tool 1.
    let mut painted = object("painted-tool-one", cube(0.0, 10.0), 0.0, 10.0);
    let facet_count = painted.mesh.indices.len() / 3;
    painted.paint_data = Some(FacetPaintData {
        layers: vec![PaintLayer {
            semantic: PaintSemantic::Material,
            facet_values: vec![Some(PaintValue::ToolIndex(1)); facet_count],
            strokes: vec![],
        }],
    });
    let painted_mesh = Arc::new(MeshIR {
        objects: vec![painted],
        build_volume: build_volume(),
        ..Default::default()
    });

    // Modifier channel: a parameter modifier carrying `extruder = 1`.
    let mut modified = object("modified-tool-one", cube(0.0, 10.0), 0.0, 10.0);
    modified.modifier_volumes = vec![ModifierVolume::new(
        "modifier-tool-one".to_string(),
        cube(0.0, 10.0),
        ConfigDelta {
            fields: HashMap::from([("extruder".to_string(), ConfigValue::Int(1))]),
        },
        0,
        ModifierKind::ParameterModifier,
    )];
    let modified_mesh = Arc::new(MeshIR {
        objects: vec![modified],
        build_volume: build_volume(),
        ..Default::default()
    });

    // Support channel: `support_enabled = true` and `support_filament = 2`
    // (Orca 1-based -> tool 1).
    let support_overrides = {
        let mut overrides = base_overrides();
        overrides.insert("enable_support".to_string(), ConfigValue::Bool(true));
        overrides.insert("support_filament".to_string(), ConfigValue::Int(2));
        overrides
    };

    let cases: [(&str, Arc<MeshIR>, HashMap<String, ConfigValue>); 3] = [
        ("paint", painted_mesh, base_overrides()),
        ("modifier", modified_mesh, base_overrides()),
        ("support", single_object_mesh(), support_overrides),
    ];
    for (label, mesh, overrides) in cases {
        let error = match slice(mesh, overrides) {
            Err(error) => error,
            Ok(_) => panic!("{label}: expected the multi-bed gate to reject tool 1"),
        };
        assert_eq!(
            error.kind(),
            SliceRunErrorKind::ConfigResolution,
            "{label}: gate failure must be ConfigResolution; got {error:?}"
        );
        let message = error.message();
        assert!(
            message.contains("Engineering Plate"),
            "{label}: error must name the plate: {message}"
        );
        assert!(
            message.contains("filament 2"),
            "{label}: error must name the used tool 1 as filament 2: {message}"
        );
        assert!(
            message.contains("eng_plate_temp"),
            "{label}: error must name the checked key: {message}"
        );
    }
}
