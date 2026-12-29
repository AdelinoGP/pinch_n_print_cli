//! Locks `docs/config/host-keys.toml` to the live code defaults it mirrors, so
//! the generated host-key tables in `docs/15_config_keys_reference.md`
//! (`cargo xtask gen-config-docs`) cannot drift from `FeedrateConfig::default()`
//! / `ResolvedConfig::default()`. doc 15 previously hand-listed these and had
//! drifted ~half its host defaults away from the code.
//!
//! Relocated from `crates/slicer-runtime/src/gcode_emit.rs` in packet 86 Step 3
//! when that file was deleted as part of the slicer-gcode extraction.

use slicer_ir::{ConfigValue, FeedrateConfig, ResolvedConfig};
use std::path::{Path, PathBuf};

fn host_keys_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/config/host-keys.toml")
}

fn host_keys() -> toml::Value {
    let text =
        std::fs::read_to_string(host_keys_path()).expect("docs/config/host-keys.toml must exist");
    toml::from_str(&text).expect("host-keys.toml must parse")
}

fn doc_num(spec: &toml::Value) -> f64 {
    let d = &spec["default"];
    d.as_float()
        .or_else(|| d.as_integer().map(|i| i as f64))
        .expect("numeric default")
}

fn resolved_num(c: &ResolvedConfig, key: &str) -> Option<f64> {
    Some(match key {
        "top_shell_layers" => c.top_shell_layers as f64,
        "bottom_shell_layers" => c.bottom_shell_layers as f64,
        "gcode_xy_decimals" => c.gcode_xy_decimals as f64,
        "gcode_resolution" => c.gcode_resolution as f64,
        // Carried in `extensions` (a typed field would break the frozen
        // RegionMapIR layout); see `ResolvedConfig::resolution`.
        "resolution" => f64::from(c.resolution()),
        "infill_resolution" => c.infill_resolution as f64,
        "support_resolution" => c.support_resolution as f64,
        "support_threshold_angle" => c.support_threshold_angle as f64,
        "min_segment_length" => c.min_segment_length as f64,
        "slice_closing_radius" => c.slice_closing_radius as f64,
        "support_expansion" => c.support_expansion as f64,
        "support_top_z_distance" => c.support_top_z_distance as f64,
        "support_bottom_z_distance" => c.support_bottom_z_distance as f64,
        "support_object_first_layer_gap" => c.support_object_first_layer_gap as f64,
        "enforce_support_layers" => c.enforce_support_layers as f64,
        "printable_height" => c.printable_height as f64,
        "mmu_segmented_region_max_width" => c.mmu_segmented_region_max_width as f64,
        "mmu_segmented_region_interlocking_depth" => {
            c.mmu_segmented_region_interlocking_depth as f64
        }
        "filament_max_volumetric_speed" => c
            .filament_max_volumetric_speed()
            .expect("the declared volumetric setting must have a valid numeric value"),
        // Float-or-percent keys lock on the numeric magnitude; the doc rows'
        // notes carry the percent semantics.
        "support_threshold_overlap" => c.support_threshold_overlap.value,
        "support_line_width" => c.support_line_width.value,
        // Packet orca-feature-gaps_29 (P49): Option<f32> printer timing/cost
        // keys; the mirror rows pin their effective canonical default 0.0.
        "machine_load_filament_time" => f64::from(c.machine_load_filament_time.unwrap_or(0.0)),
        "machine_unload_filament_time" => f64::from(c.machine_unload_filament_time.unwrap_or(0.0)),
        "machine_tool_change_time" => f64::from(c.machine_tool_change_time.unwrap_or(0.0)),
        "time_cost" => f64::from(c.time_cost.unwrap_or(0.0)),
        _ => return None,
    })
}

fn resolved_bool(c: &ResolvedConfig, key: &str) -> Option<bool> {
    Some(match key {
        "bridge_no_support" => c.bridge_no_support,
        "support_critical_regions_only" => c.support_critical_regions_only,
        "support_remove_small_overhang" => c.support_remove_small_overhang,
        "silent_mode" => c.silent_mode,
        _ => return None,
    })
}

fn resolved_str<'a>(c: &'a ResolvedConfig, key: &str) -> Option<&'a str> {
    Some(match key {
        "top_fill_holder" => c.top_fill_holder.as_str(),
        "bottom_fill_holder" => c.bottom_fill_holder.as_str(),
        "bridge_fill_holder" => c.bridge_fill_holder.as_str(),
        "sparse_fill_holder" => c.sparse_fill_holder.as_str(),
        "internal_solid_fill_holder" => c.internal_solid_fill_holder(),
        "support_interface_fill_holder" => c.support_interface_fill_holder(),
        _ => return None,
    })
}

#[test]
fn filament_volumetric_doc_lock_reads_effective_extension_value() {
    let mut config = ResolvedConfig::default();
    assert_eq!(
        resolved_num(&config, "filament_max_volumetric_speed"),
        Some(0.0)
    );
    config.extensions.insert(
        "filament_max_volumetric_speed".to_owned(),
        ConfigValue::Float(8.0),
    );
    assert_eq!(
        resolved_num(&config, "filament_max_volumetric_speed"),
        Some(8.0)
    );
}

#[test]
fn speeds_match_feedrate_default() {
    // Exhaustive destructuring makes this bidirectional at compile time:
    // adding a field to `FeedrateConfig` fails to compile here until it is
    // listed below and in host-keys.toml `[speeds]`.
    let FeedrateConfig {
        outer_wall_speed,
        inner_wall_speed,
        thin_wall_speed,
        top_surface_speed,
        bottom_surface_speed,
        sparse_infill_speed,
        internal_solid_infill_speed,
        bridge_speed,
        internal_bridge_speed,
        support_speed,
        support_interface_speed,
        gap_infill_speed,
        ironing_speed,
        skirt_speed,
        wipe_tower_max_purge_speed,
        prime_tower_speed,
        travel_speed,
        travel_speed_z,
        initial_layer_speed,
        initial_layer_infill_speed,
        initial_layer_travel_speed,
        wipe_speed,
        filament_ironing_speed,
        overhang_1_4_speed,
        overhang_2_4_speed,
        overhang_3_4_speed,
        overhang_4_4_speed,
    } = FeedrateConfig::default();
    let fields: [(&str, f64); 27] = [
        ("outer_wall_speed", outer_wall_speed as f64),
        ("inner_wall_speed", inner_wall_speed as f64),
        ("thin_wall_speed", thin_wall_speed as f64),
        ("top_surface_speed", top_surface_speed as f64),
        ("bottom_surface_speed", bottom_surface_speed as f64),
        ("sparse_infill_speed", sparse_infill_speed as f64),
        (
            "internal_solid_infill_speed",
            internal_solid_infill_speed as f64,
        ),
        ("bridge_speed", bridge_speed as f64),
        ("internal_bridge_speed", internal_bridge_speed.value),
        ("support_speed", support_speed as f64),
        ("support_interface_speed", support_interface_speed as f64),
        ("gap_infill_speed", gap_infill_speed as f64),
        ("ironing_speed", ironing_speed as f64),
        ("skirt_speed", skirt_speed as f64),
        (
            "wipe_tower_max_purge_speed",
            wipe_tower_max_purge_speed as f64,
        ),
        ("prime_tower_speed", prime_tower_speed as f64),
        ("travel_speed", travel_speed as f64),
        ("travel_speed_z", travel_speed_z as f64),
        ("initial_layer_speed", initial_layer_speed as f64),
        (
            "initial_layer_infill_speed",
            initial_layer_infill_speed as f64,
        ),
        (
            "initial_layer_travel_speed",
            initial_layer_travel_speed as f64,
        ),
        ("wipe_speed", wipe_speed as f64),
        ("filament_ironing_speed", filament_ironing_speed as f64),
        ("overhang_1_4_speed", overhang_1_4_speed as f64),
        ("overhang_2_4_speed", overhang_2_4_speed as f64),
        ("overhang_3_4_speed", overhang_3_4_speed as f64),
        ("overhang_4_4_speed", overhang_4_4_speed as f64),
    ];

    let v = host_keys();
    let speeds = v["speeds"].as_table().expect("[speeds] table");

    // The doc row must mirror the default the pipeline actually uses, not just
    // `FeedrateConfig::default()`. `ResolvedConfig::to_config_map()` is
    // overlaid onto the module config source before
    // `FeedrateConfig::from_raw_config` runs, so a typed `ResolvedConfig` field
    // wins wherever the two defaults disagree — the exact shape of wayfinder
    // ticket 164's 50-vs-60 defect. Reading the lived value here means a green
    // lock cannot coexist with a doc row the slicer ignores.
    let resolved = ResolvedConfig::default();
    let typed: std::collections::HashSet<&str> =
        ResolvedConfig::typed_field_keys().iter().copied().collect();
    let lived = resolved.to_config_map();

    // code -> toml: every struct field is present and matches the lived default.
    for (name, feedrate_default) in fields {
        let spec = speeds
            .get(name)
            .unwrap_or_else(|| panic!("[speeds.{name}] missing from host-keys.toml"));
        let doc = doc_num(spec);
        let code = if typed.contains(name) {
            match lived.get(name) {
                Some(ConfigValue::Float(value)) => *value,
                Some(ConfigValue::Int(value)) => *value as f64,
                Some(ConfigValue::FloatOrPercent { value, .. }) => *value,
                other => panic!(
                    "[speeds.{name}] is a typed ResolvedConfig field but its lived value is {other:?}"
                ),
            }
        } else {
            feedrate_default
        };
        assert!(
            (doc - code).abs() < 1e-6,
            "[speeds.{name}]: host-keys.toml={doc} != lived default={code} (typed ResolvedConfig field: {})",
            typed.contains(name)
        );
    }

    // toml -> code: no extra speed keys that no struct field backs.
    let names: std::collections::HashSet<&str> = fields.iter().map(|(n, _)| *n).collect();
    for key in speeds.keys() {
        assert!(
            names.contains(key.as_str()),
            "[speeds.{key}] has no matching FeedrateConfig field"
        );
    }
}

#[test]
fn host_runtime_keys_match_constants() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    assert_eq!(
        t["use_relative_e_distances"]["default"].as_bool().unwrap(),
        slicer_runtime::run::DEFAULT_USE_RELATIVE_E_DISTANCES,
        "host-keys.toml use_relative_e_distances != run::DEFAULT_USE_RELATIVE_E_DISTANCES"
    );
    assert_eq!(
        t["thumbnail_path"]["default"].as_str().unwrap(),
        slicer_runtime::pipeline::DEFAULT_THUMBNAIL_PATH,
        "host-keys.toml thumbnail_path != pipeline::DEFAULT_THUMBNAIL_PATH"
    );
    assert_eq!(
        t["gcode_add_line_number"]["default"].as_bool().unwrap(),
        slicer_runtime::run::DEFAULT_GCODE_ADD_LINE_NUMBER,
        "host-keys.toml gcode_add_line_number != run::DEFAULT_GCODE_ADD_LINE_NUMBER"
    );
    let post_process: Vec<&str> = t["post_process"]["default"]
        .as_array()
        .expect("[host_runtime.post_process] default must be a list")
        .iter()
        .map(|entry| {
            entry
                .as_str()
                .expect("post_process entries must be strings")
        })
        .collect();
    assert_eq!(
        post_process,
        slicer_runtime::run::DEFAULT_POST_PROCESS,
        "host-keys.toml post_process != run::DEFAULT_POST_PROCESS"
    );
    // ADR-0075: the two-tier extruder/tool rows mirror their live
    // `HOST_RUNTIME_KEYS` declarations rather than a hand-copied value, so the
    // generated doc-15 rows cannot drift from the registry.
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let nozzle = rows
        .iter()
        .find(|row| row.key == "nozzle_diameter")
        .expect("HOST_RUNTIME_KEYS must declare nozzle_diameter");
    assert_eq!(
        t["nozzle_diameter"]["type"].as_str().unwrap(),
        nozzle.field_type,
        "host-keys.toml nozzle_diameter type != HOST_RUNTIME_KEYS field_type"
    );
    assert_eq!(
        doc_num(&t["nozzle_diameter"]),
        nozzle
            .default
            .expect("nozzle_diameter has a default")
            .parse::<f64>()
            .expect("nozzle_diameter default is numeric"),
        "host-keys.toml nozzle_diameter default != HOST_RUNTIME_KEYS default"
    );
    assert_eq!(
        nozzle.vector_scope,
        slicer_ir::VectorScope::Extruder,
        "nozzle_diameter must explode per extruder (ADR-0075)"
    );
    let filament_map = rows
        .iter()
        .find(|row| row.key == "filament_map")
        .expect("HOST_RUNTIME_KEYS must declare filament_map");
    assert_eq!(
        t["filament_map"]["type"].as_str().unwrap(),
        filament_map.field_type,
        "host-keys.toml filament_map type != HOST_RUNTIME_KEYS field_type"
    );
    assert_eq!(
        t["filament_map"]["default"]
            .as_array()
            .expect("filament_map doc default must be a list")
            .len(),
        0,
        "host-keys.toml filament_map default must render as the empty, unauthored map"
    );
    assert!(
        filament_map.default.is_none(),
        "filament_map must carry no registry default, so absence stays distinguishable \
         from an authored map"
    );
    // Packet 68: extruder_offset and physical_extruder_map doc rows mirror their
    // live HOST_RUNTIME_KEYS declarations.
    let extruder_offset = rows
        .iter()
        .find(|row| row.key == "extruder_offset")
        .expect("HOST_RUNTIME_KEYS must declare extruder_offset");
    assert_eq!(
        t["extruder_offset"]["type"].as_str().unwrap(),
        extruder_offset.field_type,
        "host-keys.toml extruder_offset type != HOST_RUNTIME_KEYS field_type"
    );
    assert_eq!(
        t["extruder_offset"]["default"].as_str(),
        extruder_offset.default,
        "host-keys.toml extruder_offset default != HOST_RUNTIME_KEYS default"
    );
    assert_eq!(
        extruder_offset.vector_scope,
        slicer_ir::VectorScope::Extruder,
        "extruder_offset must explode per extruder (ADR-0075)"
    );
    let physical_extruder_map = rows
        .iter()
        .find(|row| row.key == "physical_extruder_map")
        .expect("HOST_RUNTIME_KEYS must declare physical_extruder_map");
    assert_eq!(
        t["physical_extruder_map"]["type"].as_str().unwrap(),
        physical_extruder_map.field_type,
        "host-keys.toml physical_extruder_map type != HOST_RUNTIME_KEYS field_type"
    );
    assert!(
        t["physical_extruder_map"]["default"]
            .as_array()
            .expect("physical_extruder_map doc default must be a list")
            .is_empty(),
        "host-keys.toml physical_extruder_map default must render as the empty, unauthored map"
    );
    assert!(
        physical_extruder_map.default.is_none(),
        "physical_extruder_map must carry no registry default, so absence stays distinguishable \
         from an authored map"
    );
    assert_eq!(
        physical_extruder_map.vector_scope,
        slicer_ir::VectorScope::None,
        "physical_extruder_map is a whole-print int-list, not a vector-scope key"
    );

    // Packet orca-feature-gaps_37: `slow_down_layers` doc row mirrors its live
    // `HOST_RUNTIME_KEYS` declaration (int, default 0, min 0, scalar-global).
    let slow_down_layers = rows
        .iter()
        .find(|row| row.key == "slow_down_layers")
        .expect("HOST_RUNTIME_KEYS must declare slow_down_layers");
    assert_eq!(slow_down_layers.field_type, "int");
    assert_eq!(slow_down_layers.scope, "print");
    assert_eq!(slow_down_layers.default, Some("0"));
    assert_eq!(slow_down_layers.meta.min, Some(0.0));
    assert!(!slow_down_layers.meta.omit_from_config_block);
    assert_eq!(slow_down_layers.vector_scope, slicer_ir::VectorScope::None);
    assert_eq!(
        t["slow_down_layers"]["type"].as_str(),
        Some(slow_down_layers.field_type),
        "host-keys.toml slow_down_layers type != HOST_RUNTIME_KEYS field_type"
    );
    assert_eq!(
        doc_num(&t["slow_down_layers"]),
        slow_down_layers
            .default
            .expect("slow_down_layers has a default")
            .parse::<f64>()
            .expect("slow_down_layers default is numeric"),
        "host-keys.toml slow_down_layers default != HOST_RUNTIME_KEYS default"
    );
    let mut config = ResolvedConfig::default();
    assert_eq!(config.slow_down_layers(), 0);
    config
        .extensions
        .insert("slow_down_layers".to_owned(), ConfigValue::Int(3));
    assert_eq!(config.slow_down_layers(), 3);

    // Packet orca-feature-gaps_28: the three resonance-avoidance rows mirror
    // their live `HOST_RUNTIME_KEYS` declarations (print-global, scalar,
    // canonical false / 70 / 120 defaults, min 0 on the two speeds).
    for (key, field_type, default, min) in [
        ("resonance_avoidance", "bool", "false", None),
        ("min_resonance_avoidance_speed", "float", "70.0", Some(0.0)),
        ("max_resonance_avoidance_speed", "float", "120.0", Some(0.0)),
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field_type");
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(row.meta.min, min, "{key} min");
        assert_eq!(row.meta.max, None, "{key} max");
        assert!(!row.meta.omit_from_config_block, "{key} CONFIG_BLOCK");
        assert_eq!(
            row.denied_scopes,
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool"
            ],
            "{key} denied scopes"
        );
        assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);
        assert_eq!(
            t[key]["type"].as_str(),
            Some(field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        if field_type == "bool" {
            assert_eq!(
                t[key]["default"].as_bool(),
                Some(false),
                "host-keys.toml {key} default != false"
            );
        } else {
            assert_eq!(
                doc_num(&t[key]),
                default.parse::<f64>().expect("numeric default"),
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            );
        }
    }
    let resonance_defaults = ResolvedConfig::default();
    assert!(!resonance_defaults
        .resonance_avoidance()
        .expect("default resonance_avoidance must parse"));
    assert_eq!(
        resonance_defaults
            .min_resonance_avoidance_speed()
            .expect("default min resonance speed must parse"),
        70.0
    );
    assert_eq!(
        resonance_defaults
            .max_resonance_avoidance_speed()
            .expect("default max resonance speed must parse"),
        120.0
    );

    // Packet orca-feature-gaps_69: the nozzle hardness trio doc rows mirror
    // their live `HOST_RUNTIME_KEYS` declarations.
    for key in ["nozzle_hrc", "nozzle_type", "required_nozzle_HRC"] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let expected_type = row.meta.wire_type.unwrap_or(row.field_type);
        assert_eq!(
            t[key]["type"].as_str(),
            Some(expected_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS wire type"
        );
        let expected_default = row.default.expect("nozzle hardness rows carry defaults");
        match &t[key]["default"] {
            toml::Value::Integer(number) => assert_eq!(
                number.to_string(),
                expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            toml::Value::String(text) => assert_eq!(
                text, expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            other => panic!("host-keys.toml {key} default has unexpected type {other:?}"),
        }
    }

    // Packet orca-feature-gaps_33: the seventeen flow-ratio / SAFC rows mirror
    // their live HOST_RUNTIME_KEYS declarations (type, default, vector_scope).
    for key in [
        "print_flow_ratio",
        "filament_flow_ratio",
        "top_solid_infill_flow_ratio",
        "bottom_solid_infill_flow_ratio",
        "brim_flow_ratio",
        "set_other_flow_ratios",
        "outer_wall_flow_ratio",
        "inner_wall_flow_ratio",
        "overhang_flow_ratio",
        "sparse_infill_flow_ratio",
        "internal_solid_infill_flow_ratio",
        "gap_fill_flow_ratio",
        "support_flow_ratio",
        "support_interface_flow_ratio",
        "first_layer_flow_ratio",
        "small_area_infill_flow_compensation",
        "small_area_infill_flow_compensation_model",
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let expected_default = row
            .default
            .unwrap_or_else(|| panic!("{key} must carry a canonical default"));
        match (row.field_type, &doc["default"]) {
            ("float", toml::Value::Float(value)) => assert_eq!(
                *value,
                expected_default
                    .parse::<f64>()
                    .expect("float default must parse"),
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            ("bool", toml::Value::Boolean(value)) => assert_eq!(
                value.to_string(),
                expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            ("string", toml::Value::String(value)) => assert_eq!(
                value, expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            (field_type, value) => panic!(
                "host-keys.toml {key} default {value:?} has unexpected shape for {field_type}"
            ),
        }
        let expected_scope = match row.vector_scope {
            slicer_ir::VectorScope::None => None,
            slicer_ir::VectorScope::Tool => Some("tool"),
            slicer_ir::VectorScope::Extruder => Some("extruder"),
        };
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            expected_scope,
            "host-keys.toml {key} vector_scope != HOST_RUNTIME_KEYS vector_scope"
        );
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain emitted in CONFIG_BLOCK"
        );
    }

    // Packet orca-feature-gaps_35: the twelve acceleration / accel_to_decel
    // rows mirror their live HOST_RUNTIME_KEYS declarations (wire type, default,
    // vector scope, and base key), matching the packet-70 precedent above.
    for key in [
        "accel_to_decel_enable",
        "accel_to_decel_factor",
        "default_acceleration",
        "initial_layer_acceleration",
        "inner_wall_acceleration",
        "outer_wall_acceleration",
        "top_surface_acceleration",
        "travel_acceleration",
        "bridge_acceleration",
        "sparse_infill_acceleration",
        "internal_solid_infill_acceleration",
        "initial_layer_travel_acceleration",
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let expected_default = row
            .default
            .unwrap_or_else(|| panic!("{key} must carry a canonical default"));
        let doc_default = match &doc["default"] {
            toml::Value::String(value) => value.clone(),
            toml::Value::Boolean(value) => value.to_string(),
            toml::Value::Integer(value) => value.to_string(),
            toml::Value::Float(value) => value.to_string(),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        };
        assert_eq!(
            doc_default, expected_default,
            "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
        );
        let expected_scope = match row.vector_scope {
            slicer_ir::VectorScope::None => None,
            slicer_ir::VectorScope::Tool => Some("tool"),
            slicer_ir::VectorScope::Extruder => Some("extruder"),
        };
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            expected_scope,
            "host-keys.toml {key} vector_scope != HOST_RUNTIME_KEYS vector_scope"
        );
        assert_eq!(
            doc.get("base_key").and_then(toml::Value::as_str),
            row.meta.base_key,
            "host-keys.toml {key} base_key != HOST_RUNTIME_KEYS base_key"
        );
    }

    for key in ["pnp_disabled_modules", "pnp_claim_holders"] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(
            t[key]["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type must match HOST_RUNTIME_KEYS"
        );
        assert_eq!(
            t[key]["omit_from_config_block"].as_bool(),
            Some(row.meta.omit_from_config_block),
            "host-keys.toml {key} omission must match HOST_RUNTIME_KEYS"
        );
        assert!(
            t[key]["default"].as_array().is_some_and(Vec::is_empty),
            "host-keys.toml {key} default must be an empty list"
        );
        assert!(
            row.default.is_none(),
            "{key} must remain unseeded so absence stays distinguishable from an authored value"
        );
    }
}

/// Packet `orca-feature-gaps_70`: locks the 15 P38 + P78 bed-temperature rows
/// in `docs/config/host-keys.toml` (type, default, and `vector_scope`) against
/// their `HOST_RUNTIME_KEYS` declarations, matching the `nozzle_diameter` /
/// `filament_map` precedent above. Oracle: the registry table in
/// `crates/slicer-ir/src/resolved_config.rs` and canonical
/// `PrintConfig.cpp` `init_fff_params`.
#[test]
fn p38_p78_bed_temperature_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let keys = [
        "curr_bed_type",
        "bed_temperature_formula",
        "support_multi_bed_types",
        "cool_plate_temp",
        "cool_plate_temp_initial_layer",
        "eng_plate_temp",
        "eng_plate_temp_initial_layer",
        "hot_plate_temp",
        "hot_plate_temp_initial_layer",
        "textured_plate_temp",
        "textured_plate_temp_initial_layer",
        "textured_cool_plate_temp",
        "textured_cool_plate_temp_initial_layer",
        "supertack_plate_temp",
        "supertack_plate_temp_initial_layer",
    ];
    for key in keys {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let expected_default = row
            .default
            .unwrap_or_else(|| panic!("{key} must carry a canonical default"));
        match &doc["default"] {
            toml::Value::String(value) => assert_eq!(
                value, expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            toml::Value::Boolean(value) => assert_eq!(
                value.to_string(),
                expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            toml::Value::Integer(value) => assert_eq!(
                value.to_string(),
                expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        }
        let expected_scope = match row.vector_scope {
            slicer_ir::VectorScope::None => None,
            slicer_ir::VectorScope::Tool => Some("tool"),
            slicer_ir::VectorScope::Extruder => Some("extruder"),
        };
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            expected_scope,
            "host-keys.toml {key} vector_scope != HOST_RUNTIME_KEYS vector_scope"
        );
    }
}

/// Packet 27: locks the 15 machine-envelope / input-shaping / PLR rows in
/// `docs/config/host-keys.toml` against their `HOST_RUNTIME_KEYS`
/// declarations (type, default, and unseeded `VectorScope::None`).
#[test]
fn packet27_machine_motion_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let keys = [
        "emit_machine_limits_to_gcode",
        "enable_power_loss_recovery",
        "input_shaping_emit",
        "input_shaping_type",
        "input_shaping_freq_x",
        "input_shaping_freq_y",
        "input_shaping_damp_x",
        "input_shaping_damp_y",
        "machine_max_acceleration_x",
        "machine_max_acceleration_y",
        "machine_max_acceleration_z",
        "machine_max_acceleration_e",
        "machine_max_junction_deviation",
        "machine_min_extruding_rate",
        "machine_min_travel_rate",
    ];
    for key in keys {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        match row.default {
            Some(expected) => match expected.parse::<f64>() {
                Ok(expected_number) => {
                    let documented = doc["default"]
                        .as_float()
                        .or_else(|| doc["default"].as_integer().map(|n| n as f64))
                        .unwrap_or_else(|| {
                            panic!(
                                "host-keys.toml {key} default must be numeric, got {:?}",
                                doc["default"]
                            )
                        });
                    assert!(
                        (documented - expected_number).abs() < 1e-9,
                        "host-keys.toml {key} default {documented} != HOST_RUNTIME_KEYS default {expected_number}"
                    );
                }
                Err(_) => match &doc["default"] {
                    toml::Value::String(value) => assert_eq!(
                        value, expected,
                        "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
                    ),
                    toml::Value::Boolean(value) => assert_eq!(
                        value.to_string(),
                        expected,
                        "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
                    ),
                    other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
                },
            },
            None => assert!(
                doc["default"].as_array().is_some_and(Vec::is_empty),
                "host-keys.toml {key} default must render as the empty, unseeded value"
            ),
        }
        assert_eq!(
            row.vector_scope,
            slicer_ir::VectorScope::None,
            "{key} is a scalar/whole-print key, not a vector-scope key"
        );
    }
}

/// Packet `orca-feature-gaps_71` (P42): locks the 5 ooze-prevention /
/// preheat-backtrace rows in `docs/config/host-keys.toml` (type, default,
/// bounds, `vector_scope`, `denied_scopes`) against their `HOST_RUNTIME_KEYS`
/// declarations. Oracle: the registry table in
/// `crates/slicer-ir/src/resolved_config.rs` and canonical `PrintConfig.cpp`
/// `init_fff_params` (`max_temp = 1500`).
#[test]
fn p42_ooze_prevention_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let expected: [(
        &str,
        &str,
        &str,
        &str,
        Option<f64>,
        Option<f64>,
        Option<&str>,
        Option<&str>,
    ); 5] = [
        (
            "ooze_prevention",
            "bool",
            "print",
            "false",
            None,
            None,
            None,
            None,
        ),
        (
            "standby_temperature_delta",
            "int",
            "print",
            "-5",
            Some(-1500.0),
            Some(1500.0),
            Some("-1500 to 1500"),
            None,
        ),
        (
            "preheat_time",
            "float",
            "print",
            "30.0",
            Some(0.0),
            Some(120.0),
            Some("0 to 120"),
            None,
        ),
        (
            "preheat_steps",
            "int",
            "print",
            "1",
            Some(1.0),
            Some(10.0),
            Some("1 to 10"),
            None,
        ),
        (
            "idle_temperature",
            "int",
            "filament",
            "0",
            Some(0.0),
            Some(1500.0),
            Some("0 to 1500"),
            Some("tool"),
        ),
    ];
    for (key, field_type, scope, default, min, max, range, vector_scope) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field_type");
        assert_eq!(row.scope, scope, "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(row.meta.min, min, "{key} min");
        assert_eq!(row.meta.max, max, "{key} max");
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let doc_default = match &doc["default"] {
            toml::Value::String(value) => value.clone(),
            toml::Value::Boolean(value) => value.to_string(),
            toml::Value::Integer(value) => value.to_string(),
            toml::Value::Float(value) => value.to_string(),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        };
        let defaults_match = match (doc_default.parse::<f64>(), default.parse::<f64>()) {
            (Ok(doc_number), Ok(row_number)) => doc_number == row_number,
            _ => doc_default == default,
        };
        assert!(
            defaults_match,
            "host-keys.toml {key} default {doc_default:?} != HOST_RUNTIME_KEYS default {default:?}"
        );
        assert_eq!(
            doc.get("range").and_then(toml::Value::as_str),
            range,
            "host-keys.toml {key} range != canonical bounds"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            vector_scope,
            "host-keys.toml {key} vector_scope != HOST_RUNTIME_KEYS vector_scope"
        );
        let expected_vector_scope = match vector_scope {
            Some("tool") => slicer_ir::VectorScope::Tool,
            None => slicer_ir::VectorScope::None,
            other => panic!("unexpected vector_scope fixture {other:?}"),
        };
        assert_eq!(
            row.vector_scope, expected_vector_scope,
            "{key} vector_scope"
        );
        let expected_denied = if vector_scope.is_some() {
            slicer_ir::resolved_config::TOOL_CAPABLE_SCOPES
        } else {
            slicer_ir::resolved_config::WHOLE_PRINT_ONLY_SCOPES
        };
        assert_eq!(row.denied_scopes, expected_denied, "{key} denied_scopes");
    }
}

/// Packet 38: locks the nine per-role/travel XY jerk and first-layer junction
/// deviation rows in `docs/config/host-keys.toml` against their
/// `HOST_RUNTIME_KEYS` declarations (type, default, `vector_scope`, `base_key`).
#[test]
fn packet38_speed_jerk_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let keys = [
        "default_jerk",
        "default_junction_deviation",
        "infill_jerk",
        "initial_layer_jerk",
        "inner_wall_jerk",
        "outer_wall_jerk",
        "top_surface_jerk",
        "travel_jerk",
        "initial_layer_travel_jerk",
    ];
    for key in keys {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let expected_default = row
            .default
            .unwrap_or_else(|| panic!("{key} must carry a canonical default"));
        match &doc["default"] {
            toml::Value::String(value) => assert_eq!(
                value, expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            toml::Value::Integer(value) => assert_eq!(
                value.to_string(),
                expected_default,
                "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
            ),
            toml::Value::Float(value) => {
                let documented: f64 = *value;
                let expected: f64 = expected_default.parse().unwrap_or_else(|_| {
                    panic!("{key} default {expected_default:?} is not numeric")
                });
                assert!(
                    (documented - expected).abs() < 1e-9,
                    "host-keys.toml {key} default {documented} != HOST_RUNTIME_KEYS default {expected}"
                );
            }
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        }
        assert_eq!(
            row.vector_scope,
            slicer_ir::VectorScope::Extruder,
            "{key} must be per-extruder (ADR-0075)"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            Some("extruder"),
            "host-keys.toml {key} vector_scope != extruder"
        );
        assert_eq!(
            doc.get("base_key").and_then(toml::Value::as_str),
            row.meta.base_key,
            "host-keys.toml {key} base_key != HOST_RUNTIME_KEYS base_key"
        );
    }
}

#[test]
fn resolved_config_keys_match_default() {
    let v = host_keys();
    let rc = ResolvedConfig::default();
    let table = v["resolved_config"].as_table().expect("[resolved_config]");
    for (key, spec) in table {
        if let Some(expected) = spec["default"].as_bool() {
            let code = resolved_bool(&rc, key).unwrap_or_else(|| {
                panic!("[resolved_config.{key}] has no matching ResolvedConfig bool field")
            });
            assert_eq!(
                expected, code,
                "[resolved_config.{key}]: host-keys.toml={expected} != default={code}"
            );
        } else if let Some(expected) = spec["default"].as_str() {
            let code = resolved_str(&rc, key).unwrap_or_else(|| {
                panic!("[resolved_config.{key}] has no matching ResolvedConfig string field")
            });
            assert_eq!(
                expected, code,
                "[resolved_config.{key}]: host-keys.toml={expected:?} != default={code:?}"
            );
        } else {
            let doc = doc_num(spec);
            let code = resolved_num(&rc, key).unwrap_or_else(|| {
                panic!("[resolved_config.{key}] has no matching ResolvedConfig numeric field or accessor")
            });
            assert!(
                (doc - code).abs() < 1e-6,
                "[resolved_config.{key}]: host-keys.toml={doc} != default={code}"
            );
        }
    }
}

/// Packet `orca-feature-gaps_73`: locks the three P94 top-surface expansion
/// rows in `docs/config/host-keys.toml` against `HOST_RUNTIME_KEYS`.
#[test]
fn p94_top_surface_expansion_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    for key in [
        "top_surface_expansion",
        "top_surface_expansion_margin",
        "top_surface_expansion_direction",
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let expected_default = row
            .default
            .unwrap_or_else(|| panic!("{key} must carry a canonical default"));
        match &doc["default"] {
            toml::Value::String(value) => assert_eq!(value, expected_default),
            toml::Value::Float(value) => assert_eq!(
                *value,
                expected_default
                    .parse::<f64>()
                    .expect("documented float default parses")
            ),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        }
        assert_eq!(
            doc.get("omit_from_config_block")
                .and_then(toml::Value::as_bool),
            None,
            "host-keys.toml {key} omits nothing; default emission stays on"
        );
        assert!(!row.meta.omit_from_config_block);
    }
}

/// Packet `orca-feature-gaps_22`: locks the eight retraction/toolchange/
/// restart/lift/cut-placeholder rows in `docs/config/host-keys.toml` (type,
/// default, `vector_scope`, bounds) against their `HOST_RUNTIME_KEYS`
/// declarations.
#[test]
fn packet22_retraction_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let expected: [(&str, &str, &str, Option<&str>); 8] = [
        (
            "retract_length_toolchange",
            "float",
            "10.0",
            Some("extruder"),
        ),
        ("retract_restart_extra", "float", "0.0", Some("extruder")),
        (
            "retract_restart_extra_toolchange",
            "float",
            "0.0",
            Some("extruder"),
        ),
        ("deretraction_speed", "float", "0.0", Some("extruder")),
        ("retract_lift_above", "float", "0.0", Some("extruder")),
        ("retract_lift_below", "float", "0.0", Some("extruder")),
        (
            "retract_lift_enforce",
            "string",
            "all_surfaces",
            Some("extruder"),
        ),
        ("long_retractions_when_cut", "bool", "false", Some("tool")),
    ];
    for (key, field_type, default, vector_scope) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field_type");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(
            row.denied_scopes,
            slicer_ir::resolved_config::TOOL_CAPABLE_SCOPES,
            "{key} denied_scopes"
        );
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        let doc_default = match &doc["default"] {
            toml::Value::String(value) => value.clone(),
            toml::Value::Boolean(value) => value.to_string(),
            toml::Value::Integer(value) => value.to_string(),
            toml::Value::Float(value) => value.to_string(),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        };
        let defaults_match = match (doc_default.parse::<f64>(), default.parse::<f64>()) {
            (Ok(doc_number), Ok(row_number)) => doc_number == row_number,
            _ => doc_default == default,
        };
        assert!(
            defaults_match,
            "host-keys.toml {key} default {doc_default:?} != HOST_RUNTIME_KEYS default {default:?}"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            vector_scope,
            "host-keys.toml {key} vector_scope mismatch"
        );
        let expected_scope = match vector_scope {
            Some("tool") => slicer_ir::VectorScope::Tool,
            Some("extruder") => slicer_ir::VectorScope::Extruder,
            other => panic!("unexpected vector_scope fixture {other:?}"),
        };
        assert_eq!(row.vector_scope, expected_scope, "{key} vector_scope");
    }
    assert_eq!(
        t["retract_lift_above"]
            .get("range")
            .and_then(toml::Value::as_str),
        Some(">= 0"),
        "retract_lift_above min bound documented"
    );
    assert_eq!(
        t["retract_lift_below"]
            .get("range")
            .and_then(toml::Value::as_str),
        Some(">= 0"),
        "retract_lift_below min bound documented"
    );
}

#[test]
fn packet25_spiral_rows_match_host_runtime_declarations() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let expected = [
        ("spiral_mode", "bool", "false", None, None),
        ("spiral_mode_smooth", "bool", "false", None, None),
        (
            "spiral_mode_max_xy_smoothing",
            "float_or_percent",
            "200%",
            Some(0.0),
            Some(1000.0),
        ),
        (
            "spiral_starting_flow_ratio",
            "float",
            "0.0",
            Some(0.0),
            Some(1.0),
        ),
        (
            "spiral_finishing_flow_ratio",
            "float",
            "0.0",
            Some(0.0),
            Some(1.0),
        ),
    ];
    for (key, field_type, default, min, max) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} code type");
        assert_eq!(row.default, Some(default), "{key} code default");
        assert_eq!(doc["type"].as_str(), Some(field_type), "{key} doc type");
        match field_type {
            "bool" => assert_eq!(
                doc["default"].as_bool(),
                Some(default.parse::<bool>().expect("bool default")),
                "{key} doc default"
            ),
            "float" => assert_eq!(
                doc_num(doc),
                default.parse::<f64>().expect("float default"),
                "{key} doc default"
            ),
            _ => assert_eq!(doc["default"].as_str(), Some(default), "{key} doc default"),
        }
        assert_eq!((row.meta.min, row.meta.max), (min, max), "{key} bounds");
    }
    let spiral_mode = rows
        .iter()
        .find(|row| row.key == "spiral_mode")
        .expect("spiral_mode row");
    assert!(spiral_mode.selector, "spiral_mode is a selector key");
    assert_eq!(
        spiral_mode.denied_scopes,
        slicer_ir::resolved_config::WHOLE_PRINT_ONLY_SCOPES
    );
    let smoothing = rows
        .iter()
        .find(|row| row.key == "spiral_mode_max_xy_smoothing")
        .expect("spiral_mode_max_xy_smoothing row");
    assert_eq!(smoothing.meta.base_key, Some("nozzle_diameter"));
    assert_eq!(
        t["spiral_mode_max_xy_smoothing"]["base_key"].as_str(),
        Some("nozzle_diameter")
    );
}

/// Packet orca-feature-gaps_24: locks the four G-code output-mode rows in
/// `docs/config/host-keys.toml` against their `HOST_RUNTIME_KEYS` declarations
/// (type, canonical default, scope, denied scopes, and unseeded vector scope).
/// Oracle: `crates/slicer-ir/src/resolved_config.rs::HOST_RUNTIME_KEYS` and
/// `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`).
#[test]
fn gcode_output_modes_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    for (key, default) in [
        ("exclude_object", "false"),
        ("gcode_label_objects", "true"),
        ("gcode_comments", "false"),
        ("gcode_skip_config_block", "false"),
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, "bool", "{key} field_type");
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(
            row.denied_scopes,
            slicer_ir::resolved_config::WHOLE_PRINT_ONLY_SCOPES,
            "{key} denied_scopes"
        );
        assert_eq!(
            row.vector_scope,
            slicer_ir::VectorScope::None,
            "{key} vector_scope"
        );
        assert_eq!(
            doc["type"].as_str(),
            Some(row.field_type),
            "host-keys.toml {key} type != HOST_RUNTIME_KEYS field_type"
        );
        assert_eq!(
            doc["default"].as_bool(),
            Some(default == "true"),
            "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
        );
    }
}

/// Packet `orca-feature-gaps_23`: locks the twelve retraction/wipe/lift/
/// firmware/cut-placeholder rows in `docs/config/host-keys.toml` (type,
/// default, bounds, `vector_scope`) against their `HOST_RUNTIME_KEYS`
/// declarations.
#[test]
fn packet23_retraction_wipe_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let expected: [(&str, &str, &str, Option<&str>, (Option<f64>, Option<f64>)); 12] = [
        (
            "retraction_minimum_travel",
            "float",
            "2.0",
            Some("extruder"),
            (None, None),
        ),
        (
            "retract_when_changing_layer",
            "bool",
            "false",
            Some("extruder"),
            (None, None),
        ),
        ("wipe", "bool", "false", Some("extruder"), (None, None)),
        (
            "wipe_distance",
            "float",
            "1.0",
            Some("extruder"),
            (Some(0.0), None),
        ),
        (
            "retract_before_wipe",
            "percent",
            "100",
            Some("extruder"),
            (None, None),
        ),
        (
            "retract_after_wipe",
            "percent",
            "0",
            Some("tool"),
            (None, None),
        ),
        (
            "use_firmware_retraction",
            "bool",
            "false",
            None,
            (None, None),
        ),
        (
            "z_hop_types",
            "string",
            "slope",
            Some("extruder"),
            (None, None),
        ),
        (
            "travel_slope",
            "float",
            "3.0",
            Some("extruder"),
            (Some(1.0), Some(90.0)),
        ),
        ("z_offset", "float", "0.0", None, (None, None)),
        (
            "retraction_distances_when_cut",
            "float",
            "18.0",
            Some("tool"),
            (Some(10.0), Some(18.0)),
        ),
        (
            "retraction_distances_when_ec",
            "float",
            "10.0",
            Some("tool"),
            (Some(0.0), Some(10.0)),
        ),
    ];
    for (key, field_type, default, vector_scope, bounds) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} code type");
        assert_eq!(row.default, Some(default), "{key} code default");
        assert_eq!((row.meta.min, row.meta.max), bounds, "{key} code bounds");
        assert_eq!(
            doc["type"].as_str(),
            Some(field_type),
            "host-keys.toml {key} type"
        );
        let doc_default = match field_type {
            "bool" => doc["default"]
                .as_bool()
                .unwrap_or_else(|| panic!("{key} bool default"))
                .to_string(),
            "float" | "percent" => doc_num(doc).to_string(),
            _ => doc["default"]
                .as_str()
                .unwrap_or_else(|| panic!("{key} string default"))
                .to_string(),
        };
        let defaults_match = match (doc_default.parse::<f64>(), default.parse::<f64>()) {
            (Ok(doc_number), Ok(row_number)) => doc_number == row_number,
            _ => doc_default == default,
        };
        assert!(
            defaults_match,
            "host-keys.toml {key} default {doc_default:?} != HOST_RUNTIME_KEYS default {default:?}"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            vector_scope,
            "host-keys.toml {key} vector_scope mismatch"
        );
        let expected_scope = match vector_scope {
            Some("tool") => slicer_ir::VectorScope::Tool,
            Some("extruder") => slicer_ir::VectorScope::Extruder,
            None => slicer_ir::VectorScope::None,
            other => panic!("unexpected vector_scope fixture {other:?}"),
        };
        assert_eq!(row.vector_scope, expected_scope, "{key} vector_scope");
    }
    assert_eq!(
        t["wipe_distance"]["range"].as_str(),
        Some(">= 0"),
        "wipe_distance min bound documented"
    );
    assert_eq!(
        t["travel_slope"]["range"].as_str(),
        Some("[1, 90]"),
        "travel_slope bounds documented"
    );
    assert_eq!(
        t["retraction_distances_when_cut"]["range"].as_str(),
        Some("[10, 18]"),
        "retraction_distances_when_cut bounds documented"
    );
    assert_eq!(
        t["retraction_distances_when_ec"]["range"].as_str(),
        Some("[0, 10]"),
        "retraction_distances_when_ec bounds documented"
    );
}

/// Packet `orca-feature-gaps_31`: the seventeen scarf/slope-seam, seam-gap,
/// and loop-wipe rows in `docs/config/host-keys.toml` mirror their live
/// `HOST_RUNTIME_KEYS` declarations (wire type, default, bounds, `base_key`,
/// scalar-global `vector_scope`).
#[test]
fn packet31_scarf_seam_and_wipe_keys_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let expected: [(&str, &str, &str, Option<&str>, (Option<f64>, Option<f64>)); 17] = [
        ("seam_slope_type", "enum", "none", None, (None, None)),
        (
            "seam_slope_conditional",
            "bool",
            "false",
            None,
            (None, None),
        ),
        (
            "scarf_angle_threshold",
            "int",
            "155",
            None,
            (Some(0.0), Some(180.0)),
        ),
        (
            "scarf_overhang_threshold",
            "percent",
            "40",
            None,
            (Some(0.0), None),
        ),
        (
            "scarf_joint_speed",
            "float_or_percent",
            "100%",
            None,
            (Some(1.0), None),
        ),
        (
            "scarf_joint_flow_ratio",
            "float",
            "1.0",
            None,
            (Some(0.0), Some(2.0)),
        ),
        (
            "seam_slope_start_height",
            "float_or_percent",
            "0",
            Some("layer_height"),
            (Some(0.0), None),
        ),
        (
            "seam_slope_entire_loop",
            "bool",
            "false",
            None,
            (None, None),
        ),
        (
            "seam_slope_min_length",
            "float",
            "20.0",
            None,
            (Some(0.0), None),
        ),
        ("seam_slope_steps", "int", "10", None, (Some(1.0), None)),
        (
            "seam_slope_inner_walls",
            "bool",
            "false",
            None,
            (None, None),
        ),
        (
            "seam_gap",
            "float_or_percent",
            "10%",
            Some("nozzle_diameter"),
            (Some(0.0), None),
        ),
        ("role_based_wipe_speed", "bool", "true", None, (None, None)),
        ("wipe_on_loops", "bool", "false", None, (None, None)),
        (
            "wipe_before_external_loop",
            "bool",
            "false",
            None,
            (None, None),
        ),
        ("wipe_inward", "bool", "false", None, (None, None)),
        (
            "wipe_inward_distance",
            "float_or_percent",
            "50%",
            None,
            (Some(0.0), Some(100.0)),
        ),
    ];
    for (key, field_type, default, base_key, bounds) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} code default");
        assert_eq!((row.meta.min, row.meta.max), bounds, "{key} code bounds");
        assert_eq!(row.meta.base_key, base_key, "{key} code base key");
        assert_eq!(
            row.vector_scope,
            slicer_ir::VectorScope::None,
            "{key} vector scope"
        );
        assert_eq!(
            doc["type"].as_str(),
            Some(field_type),
            "host-keys.toml {key} type"
        );
        let doc_default = match field_type {
            "bool" => doc["default"]
                .as_bool()
                .unwrap_or_else(|| panic!("{key} bool default"))
                .to_string(),
            "int" => doc["default"]
                .as_integer()
                .unwrap_or_else(|| panic!("{key} int default"))
                .to_string(),
            "percent" | "float" => doc_num(doc).to_string(),
            _ => doc["default"]
                .as_str()
                .unwrap_or_else(|| panic!("{key} string default"))
                .to_string(),
        };
        let defaults_match = match (doc_default.parse::<f64>(), default.parse::<f64>()) {
            (Ok(doc_number), Ok(row_number)) => doc_number == row_number,
            _ => doc_default == default,
        };
        assert!(
            defaults_match,
            "host-keys.toml {key} default {doc_default:?} != HOST_RUNTIME_KEYS default {default:?}"
        );
        assert_eq!(
            doc.get("base_key").and_then(toml::Value::as_str),
            base_key,
            "host-keys.toml {key} base_key mismatch"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            None,
            "host-keys.toml {key} must stay scalar-global"
        );
    }
    assert_eq!(
        t["seam_gap"]["range"].as_str(),
        Some(">= 0"),
        "seam_gap min bound documented"
    );
    assert_eq!(
        t["wipe_inward_distance"]["range"].as_str(),
        Some("[0, 100]"),
        "wipe_inward_distance bounds documented"
    );
}

/// Packet `orca-feature-gaps_45`: locks the four object-level shell and
/// infill-combination rows in `docs/config/host-keys.toml` against their
/// `HOST_RUNTIME_KEYS` declarations.
#[test]
fn packet45_shell_and_combination_rows_match_host_runtime_declarations() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let expected = [
        (
            "ensure_vertical_shell_thickness",
            "string",
            "ensure_all",
            (None, None),
            None,
        ),
        ("extra_solid_infills", "string", "", (None, None), None),
        ("infill_combination", "bool", "false", (None, None), None),
        (
            "infill_combination_max_layer_height",
            "float_or_percent",
            "100%",
            (Some(0.0), None),
            Some("nozzle_diameter"),
        ),
    ];
    for (key, field_type, default, bounds, base_key) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} code type");
        assert_eq!(row.default, Some(default), "{key} code default");
        assert_eq!((row.meta.min, row.meta.max), bounds, "{key} code bounds");
        assert_eq!(row.meta.base_key, base_key, "{key} code base_key");
        assert_eq!(
            row.meta.wire_type,
            if key == "ensure_vertical_shell_thickness" {
                Some("enum")
            } else {
                None
            },
            "{key} code wire_type"
        );
        assert!(
            row.denied_scopes.is_empty(),
            "{key} must stay object-capable"
        );
        assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must stay emitted in CONFIG_BLOCK"
        );
        assert_eq!(
            doc["type"].as_str(),
            Some(field_type),
            "host-keys.toml {key} type"
        );
        let doc_default = match &doc["default"] {
            toml::Value::String(value) => value.clone(),
            toml::Value::Boolean(value) => value.to_string(),
            toml::Value::Integer(value) => value.to_string(),
            toml::Value::Float(value) => value.to_string(),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        };
        assert_eq!(
            doc_default, default,
            "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
        );
        assert_eq!(
            doc.get("base_key").and_then(toml::Value::as_str),
            base_key,
            "host-keys.toml {key} base_key mismatch"
        );
    }
}

/// Packet orca-feature-gaps_42: lock `slicing_mode` in `host-keys.toml` against
/// its `HOST_RUNTIME_KEYS` declaration and default accessor.
#[test]
fn slicing_mode_matches_host_runtime_declaration() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let row = rows
        .iter()
        .find(|row| row.key == "slicing_mode")
        .expect("HOST_RUNTIME_KEYS must declare slicing_mode");
    assert_eq!(row.field_type, "string");
    assert_eq!(row.scope, "print");
    assert_eq!(row.default, Some("regular"));
    assert_eq!(row.meta.wire_type, Some("enum"));
    assert_eq!(
        row.meta.values,
        ["regular", "even_odd", "close_holes"].as_slice()
    );
    assert_eq!(row.denied_scopes, ["extruder", "tool"]);
    assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);

    let v = host_keys();
    let doc = &v["host_runtime"]["slicing_mode"];
    assert_eq!(doc["type"].as_str(), Some("enum"));
    assert_eq!(doc["default"].as_str(), Some("regular"));
    assert_eq!(
        doc["values"]
            .as_array()
            .expect("host-keys.toml slicing_mode values must be a list")
            .iter()
            .map(|value| value.as_str().expect("string value"))
            .collect::<Vec<_>>(),
        ["regular", "even_odd", "close_holes"]
    );

    let mut config = ResolvedConfig::default();
    assert_eq!(config.slicing_mode(), Ok(slicer_ir::SlicingMode::Regular));
    config.extensions.insert(
        "slicing_mode".to_owned(),
        ConfigValue::String("close_holes".to_owned()),
    );
    assert_eq!(
        config.slicing_mode(),
        Ok(slicer_ir::SlicingMode::CloseHoles)
    );
}

/// Packet `orca-feature-gaps_47` (P76): locks the `interface_shells` row in
/// `docs/config/host-keys.toml` against its `HOST_RUNTIME_KEYS` declaration and
/// pins the extension accessor's canonical default plus `to_config_map`
/// emission.
#[test]
fn p76_interface_shells_matches_host_runtime_declaration() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let row = rows
        .iter()
        .find(|row| row.key == "interface_shells")
        .expect("HOST_RUNTIME_KEYS must declare interface_shells");
    assert_eq!(row.field_type, "bool");
    assert_eq!(row.scope, "print");
    assert_eq!(row.default, Some("false"));
    assert_eq!(row.denied_scopes, ["extruder", "tool"]);
    assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);
    assert!(!row.selector);
    assert!(!row.meta.omit_from_config_block);

    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let doc = t
        .get("interface_shells")
        .expect("host-keys.toml [host_runtime] must declare interface_shells");
    assert_eq!(doc["type"].as_str(), Some(row.field_type));
    assert_eq!(doc["default"].as_bool(), Some(false));

    let default = ResolvedConfig::default();
    assert!(!default.interface_shells());
    let mut enabled = ResolvedConfig::default();
    enabled
        .extensions
        .insert("interface_shells".to_owned(), ConfigValue::Bool(true));
    assert!(enabled.interface_shells());
    assert_eq!(
        enabled.to_config_map().get("interface_shells"),
        Some(&ConfigValue::Bool(true)),
        "the resolved config map must carry the live bool value"
    );
}

/// Packet `orca-feature-gaps_46`: locks the two shell-thickness rows in
/// `docs/config/host-keys.toml` against their `HOST_RUNTIME_KEYS`
/// declarations and pins the canonical defaults / saturation on the
/// `ResolvedConfig` accessors.
#[test]
fn packet46_shell_thickness_rows_match_host_runtime_declarations() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let expected = [
        ("top_shell_thickness", "0.6", "Top shell thickness"),
        ("bottom_shell_thickness", "0.0", "Bottom shell thickness"),
    ];
    for (key, default, display) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(row.field_type, "float", "{key} code type");
        assert_eq!(row.default, Some(default), "{key} code default");
        assert_eq!(
            (row.meta.min, row.meta.max),
            (Some(0.0), None),
            "{key} bounds"
        );
        assert_eq!(row.meta.unit, Some("mm"), "{key} unit");
        assert_eq!(row.meta.group, Some("Strength"), "{key} group");
        assert_eq!(row.meta.display, Some(display), "{key} display");
        assert_eq!(
            row.denied_scopes,
            ["extruder", "tool"],
            "{key} must deny extruder/tool and stay object/region capable"
        );
        assert_eq!(row.vector_scope, slicer_ir::VectorScope::None);
        assert!(!row.selector, "{key} is not a selector");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must stay emitted in CONFIG_BLOCK"
        );
        assert_eq!(doc["type"].as_str(), Some("float"), "{key} doc type");
        let doc_default = match &doc["default"] {
            toml::Value::String(value) => value.clone(),
            toml::Value::Float(value) => value.to_string(),
            toml::Value::Integer(value) => format!("{value}.0"),
            other => panic!("host-keys.toml {key} default has unexpected shape {other:?}"),
        };
        assert_eq!(
            doc_default.parse::<f64>().ok(),
            default.parse::<f64>().ok(),
            "host-keys.toml {key} default != HOST_RUNTIME_KEYS default"
        );
        assert_eq!(
            doc.get("range").and_then(toml::Value::as_str),
            Some(">= 0"),
            "host-keys.toml {key} range"
        );
        assert_eq!(
            doc.get("owner").and_then(toml::Value::as_str),
            Some("resolved_config.rs::HOST_RUNTIME_KEYS"),
            "host-keys.toml {key} owner"
        );
    }

    let defaults = ResolvedConfig::default();
    assert_eq!(defaults.top_shell_thickness(), 0.6);
    assert_eq!(defaults.bottom_shell_thickness(), 0.0);

    let mut configured = ResolvedConfig::default();
    configured
        .extensions
        .insert("top_shell_thickness".to_owned(), ConfigValue::Float(1.4));
    configured
        .extensions
        .insert("bottom_shell_thickness".to_owned(), ConfigValue::Float(0.3));
    assert_eq!(configured.top_shell_thickness(), 1.4);
    assert_eq!(configured.bottom_shell_thickness(), 0.3);

    // Negative direct-fixture values saturate to disabled rather than reject
    // or flip the walk threshold.
    let mut negative = ResolvedConfig::default();
    negative
        .extensions
        .insert("top_shell_thickness".to_owned(), ConfigValue::Float(-2.0));
    negative.extensions.insert(
        "bottom_shell_thickness".to_owned(),
        ConfigValue::Float(-0.5),
    );
    assert_eq!(negative.top_shell_thickness(), 0.0);
    assert_eq!(negative.bottom_shell_thickness(), 0.0);

    // Registry-level resolution enforces the declared canonical min bound.
    let registry = slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
        .expect("live registry")
        .registry;
    let scoped = slicer_config::ScopedConfig {
        deltas: std::collections::BTreeMap::from([(
            slicer_config::ConfigScope::Global,
            slicer_config::ScopeDelta {
                values: std::collections::BTreeMap::from([(
                    "top_shell_thickness".to_owned(),
                    ConfigValue::Float(-1.0),
                )]),
            },
        )]),
        ..Default::default()
    };
    let error = slicer_config::resolve_scope_stack(
        &registry,
        &scoped,
        &slicer_config::ResolutionTarget::default(),
        &slicer_config::ExpansionContext::default(),
    )
    .expect_err("negative top_shell_thickness must be rejected at resolution");
    assert!(
        matches!(
            error,
            slicer_config::ResolutionError::Application(
                slicer_ir::ConfigResolutionError::OutOfRange { ref key, .. }
            ) if key == "top_shell_thickness"
        ),
        "expected OutOfRange naming top_shell_thickness, got {error:?}"
    );
}

/// Packet `orca-feature-gaps_39` (P60): locks the two small-perimeter rows in
/// `docs/config/host-keys.toml` against their `HOST_RUNTIME_KEYS` declarations
/// and pins the extension accessors' canonical defaults plus config-map
/// emission. The internal-solid speed row is already covered by
/// `speeds_match_feedrate_default`.
#[test]
fn packet39_small_perimeter_keys_match_host_runtime_declarations() {
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");

    for (key, field_type, default, min) in [
        ("small_perimeter_speed", "float_or_percent", "50%", 0.0),
        ("small_perimeter_threshold", "float", "0.0", 0.0),
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.field_type, field_type, "{key} type");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(row.meta.min, Some(min), "{key} min");
        assert_eq!(row.meta.max, None, "{key} max");
        assert_eq!(row.meta.base_key, None, "{key} base_key");
        assert!(row.meta.omit_from_config_block, "{key} host-only omitted");
        assert!(row.denied_scopes.is_empty(), "{key} permissive");
        assert_eq!(
            row.vector_scope,
            slicer_ir::VectorScope::None,
            "{key} scalar-global"
        );
        assert!(!row.selector, "{key} not a selector");

        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(doc["type"].as_str(), Some(field_type), "{key} doc type");
        assert_eq!(
            doc["omit_from_config_block"].as_bool(),
            Some(true),
            "{key} doc omission"
        );
        assert_eq!(
            doc["owner"].as_str(),
            Some("resolved_config.rs::HOST_RUNTIME_KEYS"),
            "{key} doc owner"
        );
        assert_eq!(
            doc.get("base_key").and_then(toml::Value::as_str),
            None,
            "{key} doc base_key"
        );
        assert_eq!(
            doc.get("vector_scope").and_then(toml::Value::as_str),
            None,
            "{key} doc vector_scope"
        );
        if field_type == "float" {
            assert!(
                (doc_num(doc) - default.parse::<f64>().expect("numeric default")).abs() < 1e-9,
                "{key} doc default"
            );
        } else {
            assert_eq!(doc["default"].as_str(), Some(default), "{key} doc default");
        }
    }

    let default = ResolvedConfig::default();
    assert_eq!(
        default.small_perimeter_speed(),
        slicer_ir::resolved_config::ResolvedFloatOrPercent {
            value: 50.0,
            is_percent: true,
        }
    );
    assert_eq!(default.small_perimeter_threshold(), 0.0);

    let mut configured = ResolvedConfig::default();
    configured.extensions.insert(
        "small_perimeter_speed".to_owned(),
        ConfigValue::FloatOrPercent {
            value: 50.0,
            is_percent: true,
        },
    );
    configured.extensions.insert(
        "small_perimeter_threshold".to_owned(),
        ConfigValue::Float(10.0),
    );
    assert_eq!(
        configured.to_config_map().get("small_perimeter_speed"),
        Some(&ConfigValue::FloatOrPercent {
            value: 50.0,
            is_percent: true
        })
    );
    assert_eq!(configured.small_perimeter_threshold(), 10.0);
}

/// Packet `orca-feature-gaps_41` (P66): locks the three print-sequence rows in
/// `docs/config/host-keys.toml` against their `HOST_RUNTIME_KEYS` declarations
/// and pins canonical defaults plus the extension accessors.
#[test]
fn print_sequence_rows_match_host_runtime_declarations() {
    let v = host_keys();
    let t = v["host_runtime"].as_table().expect("[host_runtime] table");
    let rows = slicer_ir::resolved_config::HOST_RUNTIME_KEYS;
    for (key, field_type, default) in [
        ("first_layer_print_sequence", "float-list", "0"),
        ("other_layers_print_sequence", "float-list", "0"),
        ("other_layers_print_sequence_nums", "int", "0"),
    ] {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} field type");
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert!(
            row.denied_scopes.contains(&"extruder") && row.denied_scopes.contains(&"tool"),
            "{key} must deny extruder/tool scopes"
        );
        assert_eq!(row.vector_scope, slicer_ir::VectorScope::None, "{key} axis");
        assert!(!row.meta.omit_from_config_block, "{key} emits naturally");

        let doc = t
            .get(key)
            .unwrap_or_else(|| panic!("host-keys.toml [host_runtime] must declare {key}"));
        assert_eq!(doc["type"].as_str(), Some(field_type), "{key} doc type");
        assert_eq!(
            doc["default"].as_integer(),
            Some(0),
            "{key} doc default must mirror HOST_RUNTIME_KEYS default {default}"
        );
    }

    let default = ResolvedConfig::default();
    assert_eq!(default.first_layer_print_sequence(), Ok(vec![0]));
    assert_eq!(default.other_layers_print_sequence(), Ok(vec![0]));
    assert_eq!(default.other_layers_print_sequence_nums(), Ok(0));

    let mut config = ResolvedConfig::default();
    config.extensions.insert(
        "first_layer_print_sequence".to_owned(),
        ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.0)]),
    );
    config.extensions.insert(
        "other_layers_print_sequence".to_owned(),
        ConfigValue::List(vec![ConfigValue::Float(1.0), ConfigValue::Float(0.0)]),
    );
    config.extensions.insert(
        "other_layers_print_sequence_nums".to_owned(),
        ConfigValue::Int(2),
    );
    assert_eq!(config.first_layer_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(config.other_layers_print_sequence(), Ok(vec![1, 0]));
    assert_eq!(config.other_layers_print_sequence_nums(), Ok(2));
    assert_eq!(
        config
            .to_config_map()
            .get("other_layers_print_sequence_nums"),
        Some(&ConfigValue::Int(2))
    );
}
