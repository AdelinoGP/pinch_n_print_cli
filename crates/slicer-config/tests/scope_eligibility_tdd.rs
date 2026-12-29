//! Packet `config-scope-resolution_07_scope-eligibility` — per-key
//! `denied_scopes` roster (AC-1, ADR-0069) and registry-derived admission
//! enforcement (AC-3, AC-4, AC-N1, AC-N2).
//!
//! Two tests share one hand-authored oracle:
//!
//! - [`host_denial_roster_is_exact_across_host_declaration_channels`] is the
//!   host half: every host declaration channel (`ResolvedConfig` DSL rows,
//!   `SPEED_DENIED_SCOPES`, `HOST_RUNTIME_KEYS`) must produce exactly AC-1's
//!   policy, and nothing else.
//! - [`authored_denial_roster_is_exact_across_all_declarers`] adds the module
//!   half: every core-module manifest that declares an AC-1 key must author
//!   that key's policy itself, discovered mechanically from the manifests (no
//!   hand-maintained declarer roster). It stays red until Step 3 authors the
//!   module declarers.
//!
//! The oracle is AC-1 as written in the packet, not a snapshot of current
//! behaviour: the expected key sets are hand-authored, and the declarer side
//! is derived from the declaration channels themselves, so a key added
//! anywhere without its policy (or a policy for a key no declarer states)
//! fails here rather than drifting silently.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use slicer_ir::feedrate::{SPEED_DENIED_SCOPES, SPEED_KEYS, SPEED_KEY_COUNT, SPEED_META};
use slicer_ir::resolved_config::{
    ResolvedConfig, EXTRUDER_CAPABLE_SCOPES, HOST_RUNTIME_KEYS, MODEL_ROTATION_DENIED_SCOPES,
    SCOPE_FILAMENT, SCOPE_PRINT, SCOPE_PRINTER, TOOL_CAPABLE_SCOPES, WHOLE_PRINT_ONLY_SCOPES,
};

use slicer_config::{
    assemble_registry, resolve_scope_stack, ConfigSchemaRegistry, ConfigScope, ExpansionContext,
    HostChannels, ModuleDeclaration, ResolutionError, ResolutionTarget, ScopeDelta, ScopedConfig,
};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema};
use slicer_ir::{ConfigValue, VectorScope};

/// AC-1 whole-print-only keys authored on host declaration channels, other
/// than the 27 [`SPEED_KEYS`].
const AC1_WHOLE_PRINT_ONLY: &[&str] = &[
    // Machine / emitter keys authored on the host DSL rows.
    "printable_area",
    "disable_m73",
    "gcode_xy_decimals",
    "machine_max_acceleration_extruding",
    "machine_max_acceleration_travel",
    "machine_max_jerk_e",
    "machine_max_jerk_x",
    "machine_max_jerk_y",
    "machine_max_jerk_z",
    "machine_max_speed_e",
    "machine_max_speed_x",
    "machine_max_speed_y",
    "machine_max_speed_z",
    // Packet orca-feature-gaps_29 (P49): printer timing and cost keys.
    "machine_load_filament_time",
    "machine_unload_filament_time",
    "machine_tool_change_time",
    "time_cost",
    // Authored on the `HOST_RUNTIME_KEYS` rows.
    "use_relative_e_distances",
    "thumbnail_path",
    "wall_generator",
    "gcode_add_line_number",
    "post_process",
    // Ticket 10 (P2.1) belt-printer machine-frame keys, also `HOST_RUNTIME_KEYS`.
    "belt_printer",
    "belt_printer_infinite_y",
    "belt_slice_rotation",
    "belt_slice_rotation_angle",
    "build_plate_tilt_x",
    "gcode_remap_x",
    "gcode_remap_y",
    "gcode_remap_z",
    "printer_extruder_id",
    "build_plate_tilt_y",
    "belt_frame_tilt_decouple",
    "belt_purge_tower_enabled",
    "belt_purge_tower_width",
    "belt_purge_tower_object",
    "belt_support_floor_offset",
    "belt_frame_tilt_angle",
    "belt_z_shift",
    // Ticket 09 (P1.1) IMEX multi-gantry machine-frame keys, also `HOST_RUNTIME_KEYS`.
    "is_imex",
    "imex_gantry_count",
    "imex_tools_per_gantry",
    "imex_tool_layout",
    "imex_nozzle_clearance_x",
    "imex_mode_names",
    "imex_mode_active_tools",
    "imex_mode_gcodes",
    // Packet 57 sequential-print clearance keys, also `HOST_RUNTIME_KEYS`.
    "print_sequence",
    "nozzle_height",
    "extruder_clearance_radius",
    "extruder_clearance_height_to_rod",
    "extruder_clearance_height_to_lid",
    // ADR-0075 slot -> extruder map, also `HOST_RUNTIME_KEYS`.
    "filament_map",
    // Packet 68 logical -> physical tool map, also `HOST_RUNTIME_KEYS`.
    "physical_extruder_map",
    // Ticket 05: disabled-module lifecycle is print-wide. Generic claim
    // holders intentionally allow every scope and have no denial roster.
    "pnp_disabled_modules",
    // P38 + P78 (packet 70): printer-level bed selection and compatibility gate.
    "curr_bed_type",
    "bed_temperature_formula",
    "support_multi_bed_types",
    // Packet orca-feature-gaps_69: scalar nozzle hardness override.
    "nozzle_hrc",
    // Packet 27: machine envelope, input shaping, and power-loss recovery.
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
    // Packet 71 (P42): multimaterial ooze prevention & preheat backtrace.
    "ooze_prevention",
    "standby_temperature_delta",
    "preheat_time",
    "preheat_steps",
    // Packet orca-feature-gaps_33: flow ratios and small-area infill flow
    // compensation.
    "print_flow_ratio",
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
    // Packet orca-feature-gaps_35: Klipper accel_to_decel print-wide flags.
    "accel_to_decel_enable",
    "accel_to_decel_factor",
    // Packet orca-feature-gaps_25: spiral vase mode selector.
    "spiral_mode",
    // Packet orca-feature-gaps_24: G-code output modes.
    "exclude_object",
    "gcode_label_objects",
    "gcode_comments",
    "gcode_skip_config_block",
    // Packet orca-feature-gaps_23: firmware retraction and Z offset.
    "use_firmware_retraction",
    "z_offset",
    // Packet orca-feature-gaps_37: first-layer speeds and slow-down ramp.
    "slow_down_layers",
    // Packet orca-feature-gaps_41 (P66): print-wide tool-order sequences.
    "first_layer_print_sequence",
    "other_layers_print_sequence",
    "other_layers_print_sequence_nums",
    // Packet orca-feature-gaps_30: arc fitting toggle.
    "enable_arc_fitting",
    // Packet orca-feature-gaps_28 (P48): resonance avoidance is print-global
    // (`MachineEnvelopeConfig`) with a scalar emitter adjustment; the ADR-0075
    // whole-print roster denies both `extruder` and `tool`.
    "resonance_avoidance",
    "min_resonance_avoidance_speed",
    "max_resonance_avoidance_speed",
    // Packet orca-feature-gaps_10: fuzzy-skin noise-type selector.
    "fuzzy_skin_noise_type",
];

/// AC-1 tool-capable roster: a per-tool statement is meaningful, so the tool
/// scope stays statable. `nozzle_diameter` is a `HOST_RUNTIME_KEYS` row also
/// declared by module manifests; its authored host policy is
/// `EXTRUDER_CAPABLE_SCOPES`, which denies the same sub-print scopes.
const AC1_TOOL_CAPABLE: &[&str] = &[
    "filament_density",
    "filament_diameter",
    "filament_max_volumetric_speed",
    "nozzle_diameter",
    // Packet 68: carries `EXTRUDER_CAPABLE_SCOPES`, whose denied set equals
    // `TOOL_CAPABLE_SCOPES` (`extruder` and `tool` stay statable).
    "extruder_offset",
    "retract_length",
    // P38 + P78 (packet 70): the 12 per-filament plate-temperature vectors.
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
    // Packet orca-feature-gaps_69: per-extruder type and per-tool HRC.
    "nozzle_type",
    "required_nozzle_HRC",
    // Packet 71 (P42): per-filament absolute standby temperature.
    "idle_temperature",
    // Packet orca-feature-gaps_33: per-filament flow ratio (ADR-0075).
    "filament_flow_ratio",
    // Packet orca-feature-gaps_35: per-extruder accelerations
    // (`EXTRUDER_CAPABLE_SCOPES`, equal denied set to `TOOL_CAPABLE_SCOPES`).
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
    // Packet 38: per-extruder XY jerk and first-layer junction deviation.
    "default_jerk",
    "default_junction_deviation",
    "infill_jerk",
    "initial_layer_jerk",
    "inner_wall_jerk",
    "outer_wall_jerk",
    "top_surface_jerk",
    "travel_jerk",
    "initial_layer_travel_jerk",
    // Packet orca-feature-gaps_22: retraction toolchange/restart/lift/cut keys.
    "retract_length_toolchange",
    "retract_restart_extra",
    "retract_restart_extra_toolchange",
    "deretraction_speed",
    "retract_lift_above",
    "retract_lift_below",
    "retract_lift_enforce",
    "long_retractions_when_cut",
    // Packet orca-feature-gaps_23: retraction minimum travel, layer-change
    // retract, wipe split, Z-hop style/slope, and cut/EC placeholders.
    "retraction_minimum_travel",
    "retract_when_changing_layer",
    "wipe",
    "wipe_distance",
    "retract_before_wipe",
    "retract_after_wipe",
    "z_hop_types",
    "travel_slope",
    "retraction_distances_when_cut",
    "retraction_distances_when_ec",
];

/// Packet 11's host-published per-object key: canonical-model denied set
/// `MODEL_ROTATION_DENIED_SCOPES` keeps `object` statable and denies the
/// narrower scopes and `tool`.
const AC1_MODEL_ROTATION: &[&str] = &["model_rotation_deg"];

/// Packet `orca-feature-gaps_31` / `42` / `46` / `47`: canonical
/// `PrintRegionConfig` / `PrintObjectConfig` scalar keys (object/region/layer
/// statable) denied at both `extruder` and `tool` scopes.
const AC1_EXTRUDER_AND_TOOL_DENIED: &[&str] = &[
    "seam_gap",
    "slicing_mode",
    "interface_shells",
    "top_shell_thickness",
    "bottom_shell_thickness",
];
const EXTRUDER_AND_TOOL_DENIED_SCOPES: &[&str] = &["extruder", "tool"];

/// The policy AC-1 authors for `key`, in canonical scope order.
fn ac1_policy(key: &str) -> &'static [&'static str] {
    if AC1_WHOLE_PRINT_ONLY.contains(&key) {
        WHOLE_PRINT_ONLY_SCOPES
    } else if AC1_TOOL_CAPABLE.contains(&key) {
        TOOL_CAPABLE_SCOPES
    } else if AC1_MODEL_ROTATION.contains(&key) {
        MODEL_ROTATION_DENIED_SCOPES
    } else if AC1_EXTRUDER_AND_TOOL_DENIED.contains(&key) {
        EXTRUDER_AND_TOOL_DENIED_SCOPES
    } else {
        panic!("AC-1 oracle has no roster entry for {key}");
    }
}

/// Every host-channel declaration of a key, as the ADR-0069 **union** of its
/// denials in first-seen (canonical) order.
///
/// Union, not agreement: `outer_wall_speed` and `inner_wall_speed` are declared
/// by both the DSL rows and the speed table, and a scope denied by either
/// declarer is denied (ADR-0069 amendment). Union preserves order because the
/// canonical sets are prefix-consistent, so the "denial order differs" exit
/// condition stays falsifiable.
fn host_channel_policies() -> BTreeMap<String, Vec<&'static str>> {
    let mut out: BTreeMap<String, Vec<&'static str>> = BTreeMap::new();
    let mut record = |key: &str, policy: &'static [&'static str]| {
        let entry = out.entry(key.to_owned()).or_default();
        for scope in policy {
            if !entry.iter().any(|seen| seen == scope) {
                entry.push(*scope);
            }
        }
    };

    for row in ResolvedConfig::host_config_keys() {
        record(row.key, row.denied_scopes);
    }
    for (index, (key, _)) in SPEED_KEYS.iter().enumerate() {
        record(key, SPEED_DENIED_SCOPES[index]);
    }
    for row in HOST_RUNTIME_KEYS {
        record(row.key, row.denied_scopes);
    }
    out
}

/// The host half of AC-1, shared by both tests so the full test cannot go
/// green while the host half is red.
fn assert_host_denial_roster_is_exact() {
    // The speed table is positionally aligned and length-locked; a drift in
    // any of the three tables is this exit condition.
    assert_eq!(
        SPEED_KEY_COUNT, 27,
        "one row per host speed key; 26 -> 27 when wayfinder ticket 133 \
         added `internal_solid_infill_speed`"
    );
    assert_eq!(SPEED_KEYS.len(), SPEED_KEY_COUNT);
    assert_eq!(SPEED_META.len(), SPEED_KEY_COUNT);
    assert_eq!(SPEED_DENIED_SCOPES.len(), SPEED_KEY_COUNT);
    for (index, (key, _)) in SPEED_KEYS.iter().enumerate() {
        assert_eq!(
            SPEED_DENIED_SCOPES[index], WHOLE_PRINT_ONLY_SCOPES,
            "speed {key} must deny every sub-print scope"
        );
    }

    let policies = host_channel_policies();

    // AC-1's whole-print-only keys, each present and exactly right.
    for key in AC1_WHOLE_PRINT_ONLY {
        let policy = policies
            .get(*key)
            .unwrap_or_else(|| panic!("AC-1 whole-print-only key {key} is not declared"));
        assert_eq!(
            policy.as_slice(),
            WHOLE_PRINT_ONLY_SCOPES,
            "{key} must deny object/layer_range/modifier/paint_semantic/extruder/tool in order"
        );
    }

    // ADR-0075: the per-extruder hardware policy admits exactly what the
    // tool-capable policy admits (`extruder` and `tool` both statable).
    assert_eq!(EXTRUDER_CAPABLE_SCOPES, TOOL_CAPABLE_SCOPES);
    assert_eq!(
        policies.get("nozzle_diameter").map(Vec::as_slice),
        Some(EXTRUDER_CAPABLE_SCOPES),
        "the nozzle_diameter host row carries the extruder-capable policy"
    );
    assert_eq!(
        policies.get("extruder_offset").map(Vec::as_slice),
        Some(EXTRUDER_CAPABLE_SCOPES),
        "the extruder_offset host row carries the extruder-capable policy"
    );

    // The tool-capable host keys.
    for key in AC1_TOOL_CAPABLE {
        let policy = policies
            .get(*key)
            .unwrap_or_else(|| panic!("AC-1 tool-capable key {key} is not declared"));
        assert_eq!(
            policy.as_slice(),
            TOOL_CAPABLE_SCOPES,
            "{key} must deny object/layer_range/modifier/paint_semantic and allow tool"
        );
    }

    // Packet 11's host-published per-object key.
    for key in AC1_MODEL_ROTATION {
        let policy = policies
            .get(*key)
            .unwrap_or_else(|| panic!("AC-1 model-rotation key {key} is not declared"));
        assert_eq!(
            policy.as_slice(),
            MODEL_ROTATION_DENIED_SCOPES,
            "{key} must deny layer_range/modifier/paint_semantic/tool and allow object"
        );
    }

    // Packet orca-feature-gaps_31: the canonical PrintRegionConfig seam_gap
    // key denies extruder and tool while keeping object/region/layer statable.
    for key in AC1_EXTRUDER_AND_TOOL_DENIED {
        let policy = policies
            .get(*key)
            .unwrap_or_else(|| panic!("AC-1 seam_gap key {key} is not declared"));
        assert_eq!(
            policy.as_slice(),
            EXTRUDER_AND_TOOL_DENIED_SCOPES,
            "{key} must deny extruder/tool in order and keep object scopes statable"
        );
    }

    // No spurious denials: a host key outside AC-1's roster (and outside the
    // 27 speed keys, which the feedrate table pins) is not denied.
    for (key, policy) in &policies {
        if policy.is_empty() {
            continue;
        }
        let is_speed_key = SPEED_KEYS.iter().any(|(speed_key, _)| speed_key == key);
        assert!(
            is_speed_key
                || AC1_WHOLE_PRINT_ONLY.contains(&key.as_str())
                || AC1_TOOL_CAPABLE.contains(&key.as_str())
                || AC1_MODEL_ROTATION.contains(&key.as_str())
                || AC1_EXTRUDER_AND_TOOL_DENIED.contains(&key.as_str()),
            "{key} carries authored denials but is absent from AC-1's roster"
        );
    }
}

/// Every core-module manifest path, as `(module id, path)`, sorted by id.
///
/// Discovery is mechanical (`modules/core-modules/<id>/<id>.toml`), so the
/// declarer set is derived from the tree rather than hand-listed.
fn core_module_manifest_paths() -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("modules/core-modules");
    let mut out = Vec::new();
    let entries = fs::read_dir(&root)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", root.display()));
    for entry in entries {
        let entry = entry.expect("core-modules directory entry");
        if !entry.file_type().expect("entry type").is_dir() {
            continue;
        }
        let module = entry.file_name().to_string_lossy().into_owned();
        let manifest = entry.path().join(format!("{module}.toml"));
        if !manifest.is_file() {
            panic!(
                "core module {module} has no manifest at {}",
                manifest.display()
            );
        }
        out.push((module, manifest));
    }
    out.sort();
    assert!(!out.is_empty(), "no core module manifests discovered");
    out
}

/// The `denied_scopes` a manifest authors for `key`, in authored order.
///
/// `None` means the manifest declares the key but authors no denial — which
/// is a mismatch for every AC-1 key, not a skip.
fn manifest_denied_scopes(document: &toml::Value, key: &str) -> Option<Vec<String>> {
    let authored = document
        .get("config")?
        .get("schema")?
        .get(key)?
        .get("denied_scopes")?;
    let array = authored
        .as_array()
        .unwrap_or_else(|| panic!("{key}: denied_scopes must be an array"));
    Some(
        array
            .iter()
            .map(|scope| {
                scope
                    .as_str()
                    .unwrap_or_else(|| panic!("{key}: denied_scopes entries must be strings"))
                    .to_owned()
            })
            .collect(),
    )
}

#[test]
fn host_denial_roster_is_exact_across_host_declaration_channels() {
    assert_host_denial_roster_is_exact();
}

#[test]
fn authored_denial_roster_is_exact_across_all_declarers() {
    // The host half must hold whenever the full roster holds.
    assert_host_denial_roster_is_exact();

    let manifests = core_module_manifest_paths();
    let mut nozzle_declarers = Vec::new();
    let mut failures = Vec::new();

    for (module, path) in &manifests {
        let text = fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("{} is not valid TOML: {error}", path.display()));

        for key in AC1_WHOLE_PRINT_ONLY
            .iter()
            .chain(AC1_TOOL_CAPABLE.iter())
            .chain(AC1_EXTRUDER_AND_TOOL_DENIED.iter())
        {
            let declared = document
                .get("config")
                .and_then(|config| config.get("schema"))
                .and_then(|schema| schema.get(*key))
                .is_some();
            if !declared {
                continue;
            }
            if *key == "nozzle_diameter" {
                nozzle_declarers.push(module.clone());
            }
            let expected: Vec<String> = ac1_policy(key)
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect();
            let actual = manifest_denied_scopes(&document, key).unwrap_or_default();
            if actual != expected {
                failures.push(format!(
                    "{module} declares {key}: expected {expected:?}, authored {actual:?}"
                ));
            }
        }
    }

    // Mechanical guard against a vacuous module half.
    assert!(
        !nozzle_declarers.is_empty(),
        "no module manifest declares nozzle_diameter, so the module half of AC-1 is vacuous"
    );
    nozzle_declarers.sort();
    nozzle_declarers.dedup();
    assert!(
        failures.is_empty(),
        "module declarers have not authored AC-1 policies yet (Step 3); {} declarer(s) of nozzle_diameter: {nozzle_declarers:?}\n{}",
        nozzle_declarers.len(),
        failures.join("\n")
    );
}

/// ADR-0075: a key that cannot be stated per tool cannot be stated per
/// extruder either, unless it is a hardware key that says so. No such hardware
/// key exists yet, so every whole-print denial — authored in a manifest or
/// reconciled by the registry — must name `extruder`.
#[test]
fn whole_print_denials_include_extruder_in_every_manifest_and_registry_entry() {
    let mut authored_whole_print = 0usize;
    for (module, path) in core_module_manifest_paths() {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("{} is not valid TOML: {error}", path.display()));
        let Some(schema) = document
            .get("config")
            .and_then(|config| config.get("schema"))
            .and_then(|schema| schema.as_table())
        else {
            continue;
        };
        for key in schema.keys() {
            let Some(denied) = manifest_denied_scopes(&document, key) else {
                continue;
            };
            if denied.iter().any(|scope| scope == "tool") {
                authored_whole_print += 1;
                assert!(
                    denied.iter().any(|scope| scope == "extruder")
                        || AC1_MODEL_ROTATION.contains(&key.as_str())
                        // Packet 72 (DEV-239): `flush_multiplier_fast` is intentionally
                        // extruder-only (`tool` denied, `extruder` statable).
                        || key == "flush_multiplier_fast",
                    "{module} denies {key} at tool scope but leaves it statable per extruder"
                );
            }
        }
    }
    assert!(
        authored_whole_print > 0,
        "no manifest authors a whole-print denial, so this check is vacuous"
    );

    let registry = eligibility_registry();
    let mut denied_entries = 0usize;
    for key in registry.keys() {
        let entry = registry.entry(key).expect("registry key has an entry");
        if entry.denied_scopes.iter().any(|scope| scope == "tool") {
            denied_entries += 1;
            assert!(
                entry.denied_scopes.iter().any(|scope| scope == "extruder")
                    || AC1_MODEL_ROTATION.contains(&key)
                    || key == "flush_multiplier_fast",
                "{key} is whole-print but statable per extruder"
            );
        }
    }
    assert!(
        denied_entries > 0,
        "the live host channels carry no whole-print key"
    );
}

// ── AC-3, AC-4, AC-N1, AC-N2 (Step 5) ─────────────────────────────────────
//
// These tests exercise admission and enforcement against the live host
// channels plus one module declaration carrying the module-only
// `nozzle_diameter`. The registry is assembled here rather than snapshotted,
// so every expectation is derived from the same AC-1 policy the tests above
// pin.

/// A module-authored `float` field carrying `denied` verbatim.
fn declared_float(default: &str, denied: &[&str]) -> ConfigFieldEntry {
    ConfigFieldEntry {
        field_type: "float".to_owned(),
        default: Some(default.to_owned()),
        denied_scopes: denied.iter().map(|scope| (*scope).to_owned()).collect(),
        ..ConfigFieldEntry::default()
    }
}

/// Live host channels plus a module re-declaring `nozzle_diameter` (an AC-1
/// tool-capable key) and one ordinary key with no denials.
fn eligibility_registry() -> ConfigSchemaRegistry {
    assemble_registry(
        &[ModuleDeclaration {
            module_id: "dev.pinch.test.scope-eligibility".to_owned(),
            schema: ConfigSchema {
                entries: BTreeMap::from([
                    (
                        "nozzle_diameter".to_owned(),
                        declared_float("0.4", TOOL_CAPABLE_SCOPES),
                    ),
                    ("ordinary_key".to_owned(), declared_float("1.0", &[])),
                ]),
            },
            ..ModuleDeclaration::default()
        }],
        &HostChannels::from_live(),
    )
    .expect("eligibility fixture registry must assemble")
    .registry
}

fn delta(entries: impl IntoIterator<Item = (&'static str, ConfigValue)>) -> ScopeDelta {
    ScopeDelta {
        values: entries
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect(),
    }
}

fn scoped(deltas: impl IntoIterator<Item = (ConfigScope, ScopeDelta)>) -> ScopedConfig {
    ScopedConfig {
        deltas: deltas.into_iter().collect(),
        ..ScopedConfig::default()
    }
}

fn expansion() -> ExpansionContext {
    ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    }
}

/// The `(scope, denial label)` pairs of the deny-list vocabulary.
fn scope_pairs() -> [(ConfigScope, &'static str); 4] {
    [
        (ConfigScope::Object("obj-a".to_owned()), "object"),
        (
            ConfigScope::Modifier {
                object_id: "obj-a".to_owned(),
                modifier_id: "mod-1".to_owned(),
            },
            "modifier",
        ),
        (
            ConfigScope::PaintSemantic("material".to_owned()),
            "paint_semantic",
        ),
        (ConfigScope::Tool(0), "tool"),
    ]
}

// ── AC-3 ───────────────────────────────────────────────────────────────────

/// AC-3: `admission_set` is exactly the registry keys whose `denied_scopes`
/// omit the queried scope — no separate roster. Object admission excludes every
/// AC-1 key; tool admission includes the four tool-capable keys and excludes
/// the whole-print-only ones.
#[test]
fn admission_sets_are_derived_only_from_registry_denials() {
    let registry = eligibility_registry();

    // AC-1 whole-print-only keys, including the 27 speed keys, are excluded
    // from every sub-print admission set.
    for key in AC1_WHOLE_PRINT_ONLY {
        for (scope, label) in scope_pairs() {
            assert!(
                !registry.admission_set(&scope).contains(*key),
                "{key} is denied at {label} scope but was admitted"
            );
        }
    }
    for (key, _) in SPEED_KEYS {
        for (scope, label) in scope_pairs() {
            assert!(
                !registry.admission_set(&scope).contains(*key),
                "speed key {key} is denied at {label} scope but was admitted"
            );
        }
    }

    let object_admission = registry.admission_set(&ConfigScope::Object("obj-a".to_owned()));
    let tool_admission = registry.admission_set(&ConfigScope::Tool(0));
    for key in AC1_TOOL_CAPABLE {
        assert!(
            tool_admission.contains(*key),
            "tool-capable {key} must be admissible at tool scope"
        );
        assert!(
            !object_admission.contains(*key),
            "tool-capable {key} must be denied at object scope"
        );
    }
    assert!(
        !tool_admission.contains("printable_area") && !tool_admission.contains("thumbnail_path"),
        "whole-print-only keys must not be tool-admissible"
    );

    // A key with no denials is admitted at every scope; derivation, not a
    // hand-authored allow list, must say so.
    for (scope, label) in scope_pairs() {
        assert!(
            registry.admission_set(&scope).contains("ordinary_key"),
            "ordinary_key has no denials, so it must be admitted at {label}"
        );
    }

    // Exhaustive derivation check: membership equals the reconciled entry's
    // own `denied_scopes` for every registry key and every sub-print scope.
    for (scope, label) in scope_pairs() {
        let admission = registry.admission_set(&scope);
        for key in registry.keys() {
            let entry = registry
                .entry(key)
                .unwrap_or_else(|| panic!("{key} must have a reconciled entry"));
            let expected = entry.denied_scopes.iter().all(|denied| denied != label);
            assert_eq!(
                admission.contains(key),
                expected,
                "{key} membership at {label} must come from its registry denials"
            );
        }
    }
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

/// AC-4: allowed values resolve normally — the two tool-capable keys at tool
/// scope, and an ordinary key at object, modifier, paint-semantic and tool
/// scopes.
#[test]
fn allowed_scope_values_resolve_normally() {
    let registry = eligibility_registry();

    let tool_resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Tool(1),
            delta([
                ("retract_length", ConfigValue::Float(5.5)),
                ("nozzle_diameter", ConfigValue::Float(0.6)),
            ]),
        )]),
        &ResolutionTarget {
            tool_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("tool-capable keys must resolve at tool scope");
    assert_eq!(
        tool_resolved.retract_length, 5.5,
        "authored retract_length must apply at tool scope"
    );
    assert_eq!(
        tool_resolved.extensions.get("nozzle_diameter"),
        Some(&ConfigValue::Float(0.6)),
        "authored nozzle_diameter must reach the resolved extensions at tool scope"
    );

    let cases = [
        (
            ConfigScope::Object("obj-a".to_owned()),
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                ..ResolutionTarget::default()
            },
            0.11_f64,
        ),
        (
            ConfigScope::Modifier {
                object_id: "obj-a".to_owned(),
                modifier_id: "mod-1".to_owned(),
            },
            ResolutionTarget {
                object_id: "obj-a".to_owned(),
                modifier_ids: vec!["mod-1".to_owned()],
                ..ResolutionTarget::default()
            },
            0.22_f64,
        ),
        (
            ConfigScope::PaintSemantic("material".to_owned()),
            ResolutionTarget {
                paint_semantics: vec!["material".to_owned()],
                ..ResolutionTarget::default()
            },
            0.33_f64,
        ),
        (
            ConfigScope::Tool(2),
            ResolutionTarget {
                tool_index: Some(2),
                ..ResolutionTarget::default()
            },
            0.44_f64,
        ),
    ];
    for (scope, target, value) in cases {
        let resolved = resolve_scope_stack(
            &registry,
            &scoped([(
                scope.clone(),
                delta([("ordinary_key", ConfigValue::Float(value))]),
            )]),
            &target,
            &expansion(),
        )
        .unwrap_or_else(|error| panic!("ordinary_key must resolve at {scope:?}: {error}"));
        assert_eq!(
            resolved.extensions.get("ordinary_key"),
            Some(&ConfigValue::Float(value)),
            "ordinary_key authored at {scope:?} must be applied"
        );
    }
}

// ── AC-N1 ──────────────────────────────────────────────────────────────────

/// AC-N1: a denied pair is rejected atomically — `printable_area` at object scope
/// and `nozzle_diameter` at modifier scope return `ScopeDenied` naming the
/// exact pair, and the same deltas without the denied key still resolve.
#[test]
fn denied_scope_is_rejected_atomically() {
    let registry = eligibility_registry();
    let object_scope = ConfigScope::Object("obj-a".to_owned());
    let modifier_scope = ConfigScope::Modifier {
        object_id: "obj-a".to_owned(),
        modifier_id: "mod-1".to_owned(),
    };
    let object_target = ResolutionTarget {
        object_id: "obj-a".to_owned(),
        ..ResolutionTarget::default()
    };

    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            object_scope.clone(),
            delta([
                ("sparse_infill_density", ConfigValue::Float(0.9)),
                (
                    "printable_area",
                    ConfigValue::String("0,0,250,250".to_owned()),
                ),
            ]),
        )]),
        &object_target,
        &expansion(),
    )
    .expect_err("printable_area must be rejected at object scope");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "printable_area".to_owned(),
            scope: object_scope.clone(),
        },
        "the error must name the exact denied pair"
    );
    let rendered = error.to_string();
    assert!(
        rendered.contains("printable_area") && rendered.contains("object"),
        "display must name the key and scope, got {rendered:?}"
    );

    // Non-vacuous: the same delta without the denied key resolves, so the
    // rejection is the pair, not the delta as a whole.
    let allowed = resolve_scope_stack(
        &registry,
        &scoped([(
            object_scope,
            delta([("sparse_infill_density", ConfigValue::Float(0.9))]),
        )]),
        &object_target,
        &expansion(),
    )
    .expect("the same delta without the denied key must resolve");
    assert_eq!(allowed.sparse_infill_density, 0.9);

    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            modifier_scope.clone(),
            delta([
                ("layer_height", ConfigValue::Float(0.3)),
                ("nozzle_diameter", ConfigValue::Float(0.6)),
            ]),
        )]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            modifier_ids: vec!["mod-1".to_owned()],
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect_err("nozzle_diameter must be rejected at modifier scope");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "nozzle_diameter".to_owned(),
            scope: modifier_scope,
        },
        "the error must name the exact denied pair"
    );
}

/// Packet orca-feature-gaps_35 AC-4: the per-extruder acceleration rows carry
/// `EXTRUDER_CAPABLE_SCOPES`, so an object-scope override is rejected naming
/// the key while the extruder scope is admitted and reaches the resolved
/// extension carrier.
#[test]
fn acceleration_object_scope_is_denied_while_extruder_scope_resolves() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("live host registry must assemble")
        .registry;

    let object_scope = ConfigScope::Object("obj-a".to_owned());
    let error = resolve_scope_stack(
        &registry,
        &scoped([(
            object_scope.clone(),
            delta([("outer_wall_acceleration", ConfigValue::Float(2000.0))]),
        )]),
        &ResolutionTarget {
            object_id: "obj-a".to_owned(),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect_err("object-scope outer_wall_acceleration must be rejected");
    assert_eq!(
        error,
        ResolutionError::ScopeDenied {
            key: "outer_wall_acceleration".to_owned(),
            scope: object_scope.clone(),
        }
    );
    assert!(
        error.to_string().contains("outer_wall_acceleration"),
        "the rejection must name the key, got {error}"
    );

    let resolved = resolve_scope_stack(
        &registry,
        &scoped([(
            ConfigScope::Extruder(1),
            delta([("outer_wall_acceleration", ConfigValue::Float(2000.0))]),
        )]),
        &ResolutionTarget {
            extruder_index: Some(1),
            ..ResolutionTarget::default()
        },
        &expansion(),
    )
    .expect("extruder-scope outer_wall_acceleration must resolve");
    assert_eq!(
        resolved.extensions.get("outer_wall_acceleration"),
        Some(&ConfigValue::Float(2000.0)),
        "the extruder override must reach the resolved extensions"
    );
    assert_eq!(
        resolved.extensions.get("bridge_acceleration"),
        Some(&ConfigValue::FloatOrPercent {
            value: 1000.0,
            is_percent: false,
        }),
        "bridge_acceleration 50% must expand against the extruder outer_wall_acceleration"
    );
}

// ── AC-N2 ──────────────────────────────────────────────────────────────────

/// A one-key module declaration authoring `denied` for `key`.
fn denial_module(module_id: &str, key: &str, denied: &[&str]) -> ModuleDeclaration {
    ModuleDeclaration {
        module_id: module_id.to_owned(),
        schema: ConfigSchema {
            entries: BTreeMap::from([(key.to_owned(), declared_float("1.0", denied))]),
        },
        ..ModuleDeclaration::default()
    }
}

/// AC-N2: a denial authored by one declarer binds the union even when another
/// declarer omits it, in either discovery/declaration order.
#[test]
fn multi_declarer_denial_union_is_order_independent() {
    // `union_key`: alpha denies, beta omits. `other_key`: beta omits, alpha
    // denies — the two directions of the same union rule.
    let mut alpha = denial_module("dev.pinch.test.alpha", "union_key", &["object", "modifier"]);
    alpha
        .schema
        .entries
        .insert("other_key".to_owned(), declared_float("2.0", &[]));
    let mut beta = denial_module("dev.pinch.test.beta", "union_key", &[]);
    beta.schema
        .entries
        .insert("other_key".to_owned(), declared_float("2.0", &["tool"]));

    let orders = [[alpha.clone(), beta.clone()], [beta.clone(), alpha.clone()]];
    let mut registries = Vec::new();
    for order in orders {
        let registry = assemble_registry(&order, &HostChannels::from_live())
            .expect("union fixture registry must assemble")
            .registry;

        let union_entry = registry.entry("union_key").expect("union_key reconciled");
        assert_eq!(
            union_entry.denied_scopes,
            ["object".to_owned(), "modifier".to_owned()],
            "union must keep alpha's denials in canonical scope order"
        );
        let other_entry = registry.entry("other_key").expect("other_key reconciled");
        assert_eq!(
            other_entry.denied_scopes,
            ["tool".to_owned()],
            "union must keep beta's denial even though alpha omits it"
        );

        assert!(
            !registry
                .admission_set(&ConfigScope::Object("obj-a".to_owned()))
                .contains("union_key"),
            "object must stay denied although beta omits the denial"
        );
        assert!(
            !registry
                .admission_set(&ConfigScope::Modifier {
                    object_id: "obj-a".to_owned(),
                    modifier_id: "mod-1".to_owned(),
                })
                .contains("union_key"),
            "modifier must stay denied although beta omits the denial"
        );
        assert!(
            registry
                .admission_set(&ConfigScope::Tool(0))
                .contains("union_key"),
            "a scope no declarer denies stays admissible"
        );

        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Object("obj-a".to_owned()),
                delta([("union_key", ConfigValue::Float(0.7))]),
            )]),
            &ResolutionTarget {
                object_id: "obj-a".to_owned(),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("the union denial must reject resolution at object scope");
        assert_eq!(
            error,
            ResolutionError::ScopeDenied {
                key: "union_key".to_owned(),
                scope: ConfigScope::Object("obj-a".to_owned()),
            }
        );

        let error = resolve_scope_stack(
            &registry,
            &scoped([(
                ConfigScope::Tool(1),
                delta([("other_key", ConfigValue::Float(2.5))]),
            )]),
            &ResolutionTarget {
                tool_index: Some(1),
                ..ResolutionTarget::default()
            },
            &expansion(),
        )
        .expect_err("the union denial must reject resolution at tool scope");
        assert_eq!(
            error,
            ResolutionError::ScopeDenied {
                key: "other_key".to_owned(),
                scope: ConfigScope::Tool(1),
            }
        );

        registries.push(registry);
    }

    assert_eq!(
        registries[0], registries[1],
        "discovery/declaration order must not change the reconciled registry"
    );
}

// ── AC-2 (Step 4) ─────────────────────────────────────────────────────────
//
// AC-2: the registry's denials for the AC-1 roster are reproducible by a
// mechanical usage-shape rule — never by reading the authored
// `denied_scopes` values — and the comparison is sensitive to registry
// mutation (control test below). `derive_expected_denials` is the shared
// oracle of both tests.

/// Host-scope declarations of every key, `key -> preset scope string`
/// (`SCOPE_PRINTER` / `SCOPE_FILAMENT`), across both host declaration
/// channels.
fn host_scope_declarations() -> BTreeMap<String, &'static str> {
    let mut out = BTreeMap::new();
    for row in ResolvedConfig::host_config_keys() {
        out.insert(row.key.to_owned(), row.scope);
    }
    for row in HOST_RUNTIME_KEYS {
        out.insert(row.key.to_owned(), row.scope);
    }
    out
}

/// Every key declared by a `Layer::*` module manifest, as
/// `key -> [(layer module id, stage id)]`.
///
/// Layer granularity is read from each manifest's `[stage] id` and the
/// declaration set from its `[config.schema]` keys — a runtime `std::fs`
/// scan, not a source grep and not a hand-maintained roster. The stage id is
/// kept so a mismatch message can name the declarer.
fn layer_granular_declarers() -> BTreeMap<String, Vec<(String, String)>> {
    let mut out: BTreeMap<String, Vec<(String, String)>> = BTreeMap::new();
    let mut layer_modules = 0usize;
    for (module, path) in core_module_manifest_paths() {
        let text = fs::read_to_string(&path)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let document: toml::Value = toml::from_str(&text)
            .unwrap_or_else(|error| panic!("{} is not valid TOML: {error}", path.display()));
        let stage_id = document
            .get("stage")
            .and_then(|stage| stage.get("id"))
            .and_then(|id| id.as_str())
            .map_or_else(|| "".to_owned(), |id| id.to_owned());
        // A `Layer::*` stage id marks layer granularity, and so does
        // `PostPass::LayerFinalization` — wipe-tower runs once per layer and
        // consumes its tool-scoped keys (`retract_length`) at that
        // granularity. Ids that merely *contain* "layer" elsewhere are other
        // stages and must not count as layer declarers.
        if !(stage_id.starts_with("Layer") || stage_id == "PostPass::LayerFinalization") {
            continue;
        }
        layer_modules += 1;
        let Some(schema) = document
            .get("config")
            .and_then(|config| config.get("schema"))
            .and_then(|schema| schema.as_table())
        else {
            continue;
        };
        for key in schema.keys() {
            out.entry(key.clone())
                .or_default()
                .push((module.clone(), stage_id.clone()));
        }
    }
    assert!(
        layer_modules > 0,
        "no module manifest carries a Layer stage id — the AC-2 layer clause is vacuous"
    );
    out
}

/// The AC-2 shared oracle: expected `denied_scopes` for every key of the
/// roster universe, derived from usage shape alone.
///
/// 1. A [`SPEED_KEYS`] key is whole-print only — a sub-print statement cannot
///    mean anything for a feedrate key.
/// 2. A host key authored at whole-print preset scope ([`SCOPE_PRINT`] or
///    [`SCOPE_PRINTER`]) with no per-tool consumer, no layer-granular
///    declarer, and no per-extruder hardware axis is whole-print only.
/// 3. Every other key — filament preset ([`SCOPE_FILAMENT`]; consumed per
///    tool by `ResolvedConfig::filament_density_for`, which is why a tool
///    scope statement can narrow it), a per-extruder hardware key declared
///    with `VectorScope::Extruder` (ADR-0075, e.g. `nozzle_diameter` /
///    `nozzle_type`), a layer-granular declarer, or a key only a module
///    declares — stays tool-capable.
///
/// Nothing here reads an authored `denied_scopes` value; both AC-2 tests
/// compare this derivation against the assembled registry.
fn derive_expected_denials(
    host_scopes: &BTreeMap<String, &'static str>,
    per_extruder_keys: &BTreeSet<String>,
    layer_declarers: &BTreeMap<String, Vec<(String, String)>>,
    universe: &BTreeSet<String>,
) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for key in universe {
        let is_speed = SPEED_KEYS
            .iter()
            .any(|(speed_key, _)| *speed_key == key.as_str());
        let layer_declared = layer_declarers.contains_key(key);
        let host_scope = host_scopes.get(key.as_str()).copied();
        let per_extruder_hardware = per_extruder_keys.contains(key)
            || HOST_RUNTIME_KEYS
                .iter()
                .any(|row| row.key == key.as_str() && row.vector_scope == VectorScope::Extruder);
        let per_tool_consumer = host_scope == Some(SCOPE_FILAMENT);
        let whole_print_preset =
            host_scope == Some(SCOPE_PRINT) || host_scope == Some(SCOPE_PRINTER);
        // AC-1's authored whole-print-only roster is authoritative for keys
        // that a per-layer finalization module also declares (`printable_area`
        // is read once per print by wipe-tower, not per layer). Without this
        // carve-out the PostPass layer clause below would misclassify it.
        let authored_whole_print_only = AC1_WHOLE_PRINT_ONLY.contains(&key.as_str());
        let whole_print_only = is_speed
            || authored_whole_print_only
            || (whole_print_preset
                && !layer_declared
                && !per_tool_consumer
                && !per_extruder_hardware);
        let policy = if whole_print_only {
            WHOLE_PRINT_ONLY_SCOPES
        } else {
            TOOL_CAPABLE_SCOPES
        };
        out.insert(
            key.clone(),
            policy.iter().map(|scope| (*scope).to_owned()).collect(),
        );
    }
    out
}

/// The AC-2 fixture triple: the mechanical derivation over the roster
/// universe (host `host_channel_policies` keys ∪ assembled registry keys —
/// no hard-coded key list), the denials as the registry actually assembled
/// them, and the layer-declarer map for diagnostics. Shared by the derivation
/// test and its mutation-control test so the control cannot go green while
/// the derivation is red.
fn ac2_derived_and_assembled() -> (
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<String>>,
    BTreeMap<String, Vec<(String, String)>>,
) {
    let registry = eligibility_registry();
    let host_scopes = host_scope_declarations();
    let per_extruder_keys: BTreeSet<String> = HOST_RUNTIME_KEYS
        .iter()
        .filter(|row| row.vector_scope == VectorScope::Extruder)
        .map(|row| row.key.to_owned())
        .collect();
    let layer_declarers = layer_granular_declarers();

    let mut universe: BTreeSet<String> = host_channel_policies().keys().cloned().collect();
    universe.extend(registry.keys().map(|key| key.to_owned()));
    assert!(
        !universe.is_empty() && !layer_declarers.is_empty(),
        "AC-2 oracle inputs must be non-empty, or the derivation is vacuous"
    );

    let derived = derive_expected_denials(
        &host_scopes,
        &per_extruder_keys,
        &layer_declarers,
        &universe,
    );
    let assembled: BTreeMap<String, Vec<String>> = registry
        .keys()
        .map(|key| {
            let denied = registry
                .entry(key)
                .unwrap_or_else(|| panic!("{key} must have a reconciled entry"))
                .denied_scopes
                .clone();
            (key.to_owned(), denied)
        })
        .collect();
    assert!(
        !derived.is_empty() && !assembled.is_empty(),
        "AC-2 comparison maps must be non-empty, or the comparison is vacuous"
    );
    (derived, assembled, layer_declarers)
}

/// AC-2 derivation: the mechanical usage-shape rule reproduces AC-1's
/// author-confirmed policy for every roster key, and the assembled registry
/// agrees with the derivation for those same keys.
#[test]
fn mechanical_derivation_matches_author_confirmed_denials() {
    let (derived, assembled, layer_declarers) = ac2_derived_and_assembled();
    assert!(
        !AC1_WHOLE_PRINT_ONLY.is_empty() && !AC1_TOOL_CAPABLE.is_empty(),
        "AC-1 rosters must be non-empty for the comparison to be non-vacuous"
    );

    for key in AC1_WHOLE_PRINT_ONLY.iter().chain(AC1_TOOL_CAPABLE.iter()) {
        let derived_policy = derived
            .get(*key)
            .unwrap_or_else(|| panic!("derivation must cover AC-1 key {key}"));
        let assembled_policy = assembled
            .get(*key)
            .unwrap_or_else(|| panic!("registry must cover AC-1 key {key}"));
        let authored: Vec<String> = ac1_policy(key)
            .iter()
            .map(|scope| (*scope).to_owned())
            .collect();
        let declarers = layer_declarers
            .get(*key)
            .map(|declarers| format!("; layer declarers: {declarers:?}"))
            .unwrap_or_default();
        assert_eq!(
            derived_policy, &authored,
            "{key}: the mechanical usage-shape rule must reproduce AC-1's authored policy{declarers}"
        );
        assert_eq!(
            derived_policy, assembled_policy,
            "{key}: the mechanical derivation must agree with the assembled registry{declarers}"
        );
    }
}

/// The AC-1 roster, projected from either comparison map — the only keys AC-2
/// claims (the derivation rule is stated over the full universe, but its
/// contract is the author-confirmed roster).
fn roster_projection(map: &BTreeMap<String, Vec<String>>) -> BTreeMap<String, Vec<String>> {
    AC1_WHOLE_PRINT_ONLY
        .iter()
        .chain(AC1_TOOL_CAPABLE.iter())
        .map(|key| {
            (
                key.to_string(),
                map.get(*key)
                    .cloned()
                    .unwrap_or_else(|| panic!("projected map must cover AC-1 key {key}")),
            )
        })
        .collect()
}

/// AC-2 mutation control: the shared oracle is not insensitive — deleting one
/// (key, scope) pair from the assembled map's roster projection must change the
/// comparison's outcome.
#[test]
fn derivation_control_detects_removed_denial_pair() {
    let (derived, assembled, _) = ac2_derived_and_assembled();
    let mut projected = roster_projection(&assembled);
    assert_eq!(
        roster_projection(&derived),
        projected,
        "control baseline: derivation and assembled registry must agree on every roster key"
    );

    // Remove one (key, scope) pair mechanically: the first scope of the
    // sorted-first roster key's denial list.
    let first_key = projected
        .keys()
        .next()
        .cloned()
        .expect("the roster projection must be non-empty");
    let removed_scope = {
        let denied = projected
            .get_mut(&first_key)
            .unwrap_or_else(|| panic!("{first_key} must be in the roster projection"));
        assert!(
            !denied.is_empty(),
            "{first_key} must carry denials to mutate"
        );
        denied.remove(0)
    };
    assert!(
        derived
            .get(&first_key)
            .unwrap_or_else(|| panic!("derived must cover {first_key}"))
            .contains(&removed_scope),
        "the removed (key, scope) pair must be part of the derived policy"
    );
    assert_ne!(
        roster_projection(&derived),
        projected,
        "removing ({first_key}, {removed_scope}) from the registry denials must change the oracle outcome"
    );
}
