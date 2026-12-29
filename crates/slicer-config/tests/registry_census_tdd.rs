//! Independent, channel-derived coverage for the configuration registry.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

use slicer_config::{assemble_registry, HostChannels, ModuleDeclaration, RegistryWarning};
use slicer_ir::config_schema::{ConfigFieldEntry, ConfigSchema, VectorScope};
use slicer_ir::resolved_config::{HostKeyMeta, ResolvedConfig, HOST_RUNTIME_KEYS};

struct ParsedManifest {
    module_id: String,
    manifest_path: PathBuf,
    field_types: BTreeMap<String, String>,
    field_values: BTreeMap<String, Vec<String>>,
    claims: Vec<String>,
}

fn manifest_claims(document: &toml::Value) -> Vec<String> {
    document
        .get("claims")
        .and_then(toml::Value::as_table)
        .and_then(|claims| claims.get("holds"))
        .and_then(toml::Value::as_array)
        .map(|holds| {
            holds
                .iter()
                .map(|claim| {
                    claim
                        .as_str()
                        .expect("manifest [claims].holds entries must be strings")
                        .to_owned()
                })
                .collect()
        })
        .unwrap_or_default()
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest_paths() -> Vec<PathBuf> {
    let modules_dir = workspace_root().join("modules/core-modules");
    let mut paths = fs::read_dir(&modules_dir)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", modules_dir.display()))
        .map(|entry| {
            entry
                .unwrap_or_else(|error| panic!("cannot read module directory entry: {error}"))
                .path()
        })
        .filter(|path| path.is_dir())
        .map(|module_dir| {
            let stem = module_dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_else(|| panic!("module directory is not valid UTF-8: {module_dir:?}"));
            let manifest = module_dir.join(format!("{stem}.toml"));
            assert!(
                manifest.is_file(),
                "module directory {module_dir:?} has no same-stem manifest"
            );
            manifest
        })
        .collect::<Vec<_>>();

    paths.sort();
    assert!(
        !paths.is_empty(),
        "real core-module manifest census found no same-stem manifests"
    );
    paths
}

fn read_manifest(path: &Path) -> toml::Value {
    let text = fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("cannot read manifest {}: {error}", path.display()));
    toml::from_str(&text)
        .unwrap_or_else(|error| panic!("cannot parse manifest {}: {error}", path.display()))
}

fn manifest_module_id<'a>(document: &'a toml::Value, path: &Path) -> &'a str {
    document
        .get("module")
        .and_then(toml::Value::as_table)
        .and_then(|module| module.get("id"))
        .and_then(toml::Value::as_str)
        .unwrap_or_else(|| panic!("manifest {} has no string module.id", path.display()))
}

fn manifest_schema<'a>(
    document: &'a toml::Value,
    path: &Path,
) -> &'a toml::map::Map<String, toml::Value> {
    document
        .get("config")
        .and_then(toml::Value::as_table)
        .and_then(|config| config.get("schema"))
        .and_then(toml::Value::as_table)
        .unwrap_or_else(|| panic!("manifest {} has no [config.schema] table", path.display()))
}

fn manifest_field_type(value: &toml::Value, key: &str, path: &Path) -> String {
    if let Some(field_type) = value.as_str() {
        return field_type.to_owned();
    }

    value
        .as_table()
        .and_then(|field| field.get("type"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned)
        .unwrap_or_else(|| {
            panic!(
                "manifest {} has no string type for config.schema.{key}",
                path.display()
            )
        })
}

fn parse_real_manifests() -> Vec<ParsedManifest> {
    let manifests = manifest_paths()
        .into_iter()
        .map(|path| {
            let document = read_manifest(&path);
            let module_id = manifest_module_id(&document, &path).to_owned();
            let field_types = manifest_schema(&document, &path)
                .iter()
                .map(|(key, value)| (key.clone(), manifest_field_type(value, key, &path)))
                .collect();
            let field_values = manifest_schema(&document, &path)
                .iter()
                .filter_map(|(key, value)| {
                    let values = value
                        .as_table()
                        .and_then(|table| table.get("values"))
                        .and_then(toml::Value::as_array)?;
                    Some((
                        key.clone(),
                        values
                            .iter()
                            .filter_map(|item| item.as_str().map(str::to_owned))
                            .collect(),
                    ))
                })
                .collect();
            let claims = manifest_claims(&document);
            ParsedManifest {
                module_id,
                manifest_path: path.clone(),
                field_types,
                field_values,
                claims,
            }
        })
        .collect::<Vec<_>>();
    assert!(
        !manifests.is_empty(),
        "real core-module manifest parse produced no module schemas"
    );
    manifests
}

/// Packet orca-feature-gaps_16 AC-N2: `support_interface_pattern` is a
/// holder-only axis (ADR-0076 Authoring Rule 4). No module manifest may
/// declare it as a config schema table — asserted over the parsed manifests,
/// not over file text.
#[test]
fn no_module_declares_support_interface_pattern() {
    let offenders: Vec<String> = parse_real_manifests()
        .into_iter()
        .filter(|manifest| {
            manifest
                .field_types
                .contains_key("support_interface_pattern")
        })
        .map(|manifest| {
            format!(
                "{} ({})",
                manifest.module_id,
                manifest.manifest_path.display()
            )
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "support_interface_pattern is holder-only (ADR-0076) and must not be declared by any module manifest; offenders: {offenders:?}"
    );
}

/// Packet `orca-feature-gaps_53` AC-N2: `support_base_pattern` is undeclared
/// (ADR-0076) and the retired value-keyed `traditional-base-pattern:` selector
/// must not return. Asserted over the parsed manifests' config schema keys and
/// `[claims].holds` entries, never over file text.
#[test]
fn no_module_declares_support_base_pattern() {
    let offenders: Vec<String> = parse_real_manifests()
        .into_iter()
        .filter_map(|manifest| {
            let schema_offender = manifest
                .field_types
                .contains_key("support_base_pattern")
                .then(|| "declares [config.schema.support_base_pattern]".to_string());
            let legacy_claims: Vec<&str> = manifest
                .claims
                .iter()
                .map(String::as_str)
                .filter(|claim| claim.starts_with("traditional-base-pattern:"))
                .collect();
            let claims_offender = (!legacy_claims.is_empty())
                .then(|| format!("holds retired selector claims {legacy_claims:?}"));
            let reasons: Vec<String> = [schema_offender, claims_offender]
                .into_iter()
                .flatten()
                .collect();
            (!reasons.is_empty()).then(|| {
                format!(
                    "{} ({}): {}",
                    manifest.module_id,
                    manifest.manifest_path.display(),
                    reasons.join("; ")
                )
            })
        })
        .collect();
    assert!(
        offenders.is_empty(),
        "support_base_pattern is undeclared and holder-only (ADR-0076); offenders: {offenders:?}"
    );
}

/// Read the raw schema-table keys separately from the module declarations.
/// The table keys are the independent manifest authority for this census;
/// registry assembly is only responsible for reconciling the resulting keys.
fn real_manifest_pairs() -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for path in manifest_paths() {
        let document = read_manifest(&path);
        let module_id = manifest_module_id(&document, &path).to_owned();
        pairs.extend(
            manifest_schema(&document, &path)
                .keys()
                .cloned()
                .map(|key| (module_id.clone(), key)),
        );
    }
    assert!(
        !pairs.is_empty(),
        "real core-module manifest census produced no schema entries"
    );
    pairs
}

fn host_field_types() -> BTreeMap<String, String> {
    let mut field_types = BTreeMap::new();
    for row in ResolvedConfig::host_config_keys() {
        field_types
            .entry(row.key.to_owned())
            .or_insert_with(|| row.field_type.to_owned());
    }
    for &(key, _) in slicer_ir::feedrate::SPEED_KEYS {
        let field_type = if key == "internal_bridge_speed"
            || matches!(
                key,
                "overhang_1_4_speed"
                    | "overhang_2_4_speed"
                    | "overhang_3_4_speed"
                    | "overhang_4_4_speed"
            ) {
            "float_or_percent"
        } else {
            "float"
        };
        field_types
            .entry(key.to_owned())
            .or_insert_with(|| field_type.to_owned());
    }
    for row in HOST_RUNTIME_KEYS {
        // The reconciled declaration type is the wire-type override when one
        // is set (`"enum"` over a `"string"` row, e.g. `curr_bed_type`),
        // matching `runtime_declaration` in `slicer-config`.
        let field_type = row.meta.wire_type.unwrap_or(row.field_type);
        field_types
            .entry(row.key.to_owned())
            .or_insert_with(|| field_type.to_owned());
    }
    field_types
}

fn projected_module_declarations(manifests: &[ParsedManifest]) -> Vec<ModuleDeclaration> {
    let mut field_types = host_field_types();
    for manifest in manifests {
        for (key, field_type) in &manifest.field_types {
            field_types
                .entry(key.clone())
                .or_insert_with(|| field_type.clone());
        }
    }

    manifests
        .iter()
        .map(|manifest| ModuleDeclaration {
            module_id: manifest.module_id.clone(),
            schema: ConfigSchema {
                entries: manifest
                    .field_types
                    .keys()
                    .map(|key| {
                        let field_type = field_types
                            .get(key)
                            .unwrap_or_else(|| panic!("no census type for key {key}"));
                        (
                            key.clone(),
                            ConfigFieldEntry {
                                field_type: field_type.clone(),
                                values: manifest.field_values.get(key).cloned(),
                                ..Default::default()
                            },
                        )
                    })
                    .collect(),
            },
            claim_exclusive_group: None,
        })
        .collect()
}

fn channel_union(manifest_pairs: &[(String, String)]) -> BTreeSet<String> {
    let host_keys = ResolvedConfig::host_config_keys();
    assert!(!host_keys.is_empty(), "ResolvedConfig channel has no keys");
    assert!(
        !slicer_ir::feedrate::SPEED_KEYS.is_empty(),
        "feedrate channel has no keys"
    );
    assert!(
        !HOST_RUNTIME_KEYS.is_empty(),
        "host runtime channel has no keys"
    );

    let mut keys = host_keys
        .into_iter()
        .map(|row| row.key.to_owned())
        .collect::<BTreeSet<_>>();
    keys.extend(
        slicer_ir::feedrate::SPEED_KEYS
            .iter()
            .map(|(key, _)| (*key).to_owned()),
    );
    keys.extend(HOST_RUNTIME_KEYS.iter().map(|row| row.key.to_owned()));
    keys.extend(manifest_pairs.iter().map(|(_, key)| key.clone()));
    keys
}

fn assembled_real_registry() -> slicer_config::ConfigSchemaRegistry {
    let manifests = parse_real_manifests();
    let modules = projected_module_declarations(&manifests);
    assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("real channel census failed to assemble: {error:?}"))
        .registry
}

#[test]
fn host_runtime_rows_are_exact() {
    // Base 50 (after deduplicating `support_type` into typed ResolvedConfig) +
    // five packet-57 sequential-print keys + two ADR-0075 rows + two packet-68
    // extruder-identity rows + three ADR-0076 holder rows + two packet-11
    // alignment rows + two ticket-05 lifecycle rows + fifteen packet-70
    // bed-temperature/plate rows + three packet-69 nozzle-hardness keys +
    // fifteen packet-27 machine-envelope / input-shaping / PLR rows +
    // three packet-73 top-surface-expansion rows + five packet-71 P42
    // ooze-prevention/preheat rows + seventeen packet-33 flow-ratio/SAFC keys +
    // twelve packet-35 acceleration keys + nine packet-38 per-role/travel XY
    // jerk and first-layer JD rows + four packet-74 ZAA rows + eight packet-22
    // retraction/restart/lift/cut-placeholder rows + five packet-25 spiral-vase
    // rows + four packet-24 G-code output-mode rows + one packet-48
    // counterbore-hole-bridging row + twelve packet-23 retraction/wipe/lift/
    // firmware/cut-placeholder rows + one packet orca-feature-gaps_37
    // slow_down_layers row + seventeen packet orca-feature-gaps_31
    // scarf/slope-seam and wipe rows + one packet orca-feature-gaps_30
    // enable_arc_fitting row + four packet orca-feature-gaps_45 shell /
    // infill-combination rows + one packet orca-feature-gaps_42 slicing_mode
    // row + one packet orca-feature-gaps_47 interface_shells row + two packet
    // orca-feature-gaps_46 top/bottom shell-thickness rows + two packet
    // orca-feature-gaps_39 small-perimeter rows + three packet
    // orca-feature-gaps_41 print-sequence rows + three packet
    // orca-feature-gaps_28 resonance-avoidance rows = 214.
    assert_eq!(HOST_RUNTIME_KEYS.len(), 214);

    let relative_e_distances = &HOST_RUNTIME_KEYS[0];
    assert_eq!(relative_e_distances.key, "use_relative_e_distances");
    assert_eq!(relative_e_distances.field_type, "bool");
    assert_eq!(relative_e_distances.scope, "printer");
    assert_eq!(relative_e_distances.default, Some("true"));
    assert_eq!(relative_e_distances.meta, HostKeyMeta::NONE);
    assert!(!relative_e_distances.selector);
    assert_eq!(
        relative_e_distances.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    let thumbnail_path = &HOST_RUNTIME_KEYS[1];
    assert_eq!(thumbnail_path.key, "thumbnail_path");
    assert_eq!(thumbnail_path.field_type, "string");
    assert_eq!(thumbnail_path.scope, "printer");
    assert_eq!(thumbnail_path.default, Some(""));
    assert!(!thumbnail_path.selector);
    assert_eq!(
        thumbnail_path.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );
    assert_eq!(thumbnail_path.meta.display, Some("Thumbnail path"));
    assert_eq!(
        thumbnail_path.meta.description,
        Some("File path the slicer writes its thumbnail plate into; empty disables thumbnails.")
    );
    assert_eq!(thumbnail_path.meta.group, Some("Output"));
    assert_eq!(thumbnail_path.meta.unit, None);
    assert_eq!(thumbnail_path.meta.min, None);
    assert_eq!(thumbnail_path.meta.max, None);
    assert!(thumbnail_path.meta.values.is_empty());
    assert_eq!(thumbnail_path.meta.wire_type, None);
    assert!(!thumbnail_path.meta.advanced);

    let wall_generator = &HOST_RUNTIME_KEYS[2];
    assert_eq!(wall_generator.key, "wall_generator");
    assert_eq!(wall_generator.field_type, "string");
    assert_eq!(wall_generator.scope, "print");
    assert_eq!(wall_generator.default, Some("classic"));
    assert_eq!(wall_generator.meta, HostKeyMeta::NONE);
    assert!(wall_generator.selector);
    assert_eq!(
        wall_generator.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    // Packet 57 appended the sequential-print clearance keys. `print_sequence`
    // is canonical `coEnum`; the four hardware keys are `coFloat` with min 0.
    let print_sequence = &HOST_RUNTIME_KEYS[50];
    assert_eq!(print_sequence.key, "print_sequence");
    assert_eq!(print_sequence.field_type, "string");
    assert_eq!(print_sequence.scope, "print");
    assert_eq!(print_sequence.default, Some("by layer"));
    assert_eq!(print_sequence.meta.wire_type, Some("enum"));
    assert_eq!(
        print_sequence.meta.values,
        ["by layer", "by object"].as_slice()
    );
    assert_eq!(print_sequence.meta.display, Some("Print Sequence"));
    assert_eq!(print_sequence.meta.group, Some("Others"));
    assert!(!print_sequence.selector);
    assert_eq!(
        print_sequence.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    for (offset, (key, default)) in [
        ("nozzle_height", "2.5"),
        ("extruder_clearance_radius", "40"),
        ("extruder_clearance_height_to_rod", "40"),
        ("extruder_clearance_height_to_lid", "120"),
    ]
    .iter()
    .enumerate()
    {
        let row = &HOST_RUNTIME_KEYS[51 + offset];
        assert_eq!(row.key, *key);
        assert_eq!(row.field_type, "float", "clearance {key} type");
        assert_eq!(row.scope, "printer", "clearance {key} scope");
        assert_eq!(row.default, Some(*default), "clearance {key} default");
        assert_eq!(row.meta.min, Some(0.0), "clearance {key} min");
        assert!(!row.selector, "clearance {key} is not a selector");
        assert_eq!(
            row.denied_scopes,
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool"
            ]
            .as_slice(),
            "clearance {key} is a machine-frame key and must deny narrower scopes"
        );
    }
}

/// Packet 57's `print_sequence` is canonical `coEnum`: the host row's
/// `wire_type`/`values` must survive registry assembly, and the four clearance
/// floats must carry their canonical `min = 0`.
#[test]
fn sequential_print_keys_register_with_canonical_wire_shapes() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .unwrap()
        .registry;

    let print_sequence = registry
        .entry("print_sequence")
        .expect("print_sequence must be registered from its host row");
    assert_eq!(print_sequence.field_type, "enum");
    assert_eq!(print_sequence.default.as_deref(), Some("by layer"));
    assert_eq!(
        print_sequence.values,
        Some(vec!["by layer".to_owned(), "by object".to_owned()])
    );
    assert!(!print_sequence.selector);

    for (key, default) in [
        ("nozzle_height", "2.5"),
        ("extruder_clearance_radius", "40"),
        ("extruder_clearance_height_to_rod", "40"),
        ("extruder_clearance_height_to_lid", "120"),
    ] {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("{key} must be registered from its host row"));
        assert_eq!(entry.field_type, "float", "{key} type");
        assert_eq!(entry.default.as_deref(), Some(default), "{key} default");
        assert_eq!(entry.min, Some(0.0), "{key} min");
        assert!(!entry.selector, "{key} is not a selector");
    }
}

/// Packet 06 Step 2a registered eleven host-consumed keys after the three
/// pre-existing rows. Packet 10 appended one declared-extension row after the
/// eleven. The original eleven carry `default: None` by design (synthesized,
/// defaulted at the consuming site, or seeded elsewhere); the appended
/// `filament_max_volumetric_speed` row carries `Some("0.0")`. This pin derives
/// its expectations from those authored rows rather than restating them as
/// captured output: the ordered key list is asserted first, then the original
/// eleven rows are checked as typed declarations for the key that list names.
#[test]
fn host_runtime_step_2a_rows_are_registered_with_option_defaults() {
    let registered = HOST_RUNTIME_KEYS
        .iter()
        .map(|row| row.key)
        .collect::<Vec<_>>();
    assert_eq!(
        registered,
        [
            "use_relative_e_distances",
            "thumbnail_path",
            "wall_generator",
            "gcode_flavor",
            "printer_model",
            "filament_colour",
            "extruder_colour",
            "filament_cost",
            "printable_area",
            "support_family",
            "thumbnails",
            "machine_max_acceleration_retracting",
            "extruder",
            "filament_max_volumetric_speed",
            "support_filament",
            "support_interface_filament",
            "sparse_infill_filament_id",
            "internal_solid_filament_id",
            "top_surface_filament_id",
            "bottom_surface_filament_id",
            "inner_wall_filament_id",
            "outer_wall_filament_id",
            "nozzle_temperature_range_high",
            "gcode_add_line_number",
            "post_process",
            // Ticket 10 (P2.1): belt-printer keys appended after post_process.
            "belt_printer",
            "belt_printer_infinite_y",
            "belt_slice_rotation",
            "belt_slice_rotation_angle",
            "build_plate_tilt_x",
            "gcode_remap_x",
            "gcode_remap_y",
            "gcode_remap_z",
            "printer_extruder_id",
            // Ticket 10 re-open: the remaining upstream belt keys, and the
            // host-computed plate lift (never user-set).
            "build_plate_tilt_y",
            "belt_frame_tilt_decouple",
            "belt_purge_tower_enabled",
            "belt_purge_tower_width",
            "belt_purge_tower_object",
            "belt_support_floor_offset",
            "belt_frame_tilt_angle",
            "belt_z_shift",
            // Ticket 09 (P1.1): IMEX multi-gantry printer keys.
            "is_imex",
            "imex_gantry_count",
            "imex_tools_per_gantry",
            "imex_tool_layout",
            "imex_nozzle_clearance_x",
            "imex_mode_names",
            "imex_mode_active_tools",
            "imex_mode_gcodes",
            // Packet 57: sequential-print clearance keys.
            "print_sequence",
            "nozzle_height",
            "extruder_clearance_radius",
            "extruder_clearance_height_to_rod",
            "extruder_clearance_height_to_lid",
            // ADR-0075: per-extruder nozzle authority and the slot map.
            "nozzle_diameter",
            "filament_map",
            // Packet 68: per-extruder XY geometry and logical -> physical tool map.
            "extruder_offset",
            "physical_extruder_map",
            // ADR-0076: internal-solid fill holder extension key.
            "internal_solid_fill_holder",
            // ADR-0076: holder-only traditional support base-fill selection.
            "support_base_fill_holder",
            // Packet 11: infill alignment keys.
            "align_infill_direction_to_model",
            "model_rotation_deg",
            // ADR-0076: holder-only traditional support interface-fill selection.
            "support_interface_fill_holder",
            // PnpModularFrontendMap ticket 05: generic lifecycle keys.
            "pnp_disabled_modules",
            "pnp_claim_holders",
            // P38 + P78 (packet orca-feature-gaps_70): bed-temperature selection
            // and plate-temperature vectors.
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
            // Packet orca-feature-gaps_69: nozzle hardness compatibility trio.
            "nozzle_hrc",
            "nozzle_type",
            "required_nozzle_HRC",
            // Packet 27: machine envelope, input shaping, and PLR.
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
            // P94 (packet orca-feature-gaps_73): top-surface expansion keys.
            "top_surface_expansion",
            "top_surface_expansion_margin",
            "top_surface_expansion_direction",
            // P42 (packet orca-feature-gaps_71): multimaterial ooze prevention
            // and the advance-preheat backtrace.
            "ooze_prevention",
            "standby_temperature_delta",
            "preheat_time",
            "preheat_steps",
            "idle_temperature",
            // Packet orca-feature-gaps_33: extrusion flow ratios and
            // small-area infill flow compensation.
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
            // Packet orca-feature-gaps_35: acceleration / accel_to_decel keys.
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
            // Packet 38: per-role/travel XY jerk and first-layer JD.
            "default_jerk",
            "default_junction_deviation",
            "infill_jerk",
            "initial_layer_jerk",
            "inner_wall_jerk",
            "outer_wall_jerk",
            "top_surface_jerk",
            "travel_jerk",
            "initial_layer_travel_jerk",
            // P93 (packet orca-feature-gaps_74): Z Anti-Aliasing (ZAA).
            "zaa_enabled",
            "zaa_min_z",
            "zaa_minimize_perimeter_height",
            "zaa_dont_alternate_fill_direction",
            // Packet orca-feature-gaps_22: retraction toolchange/restart/lift/
            // cut-placeholder keys.
            "retract_length_toolchange",
            "retract_restart_extra",
            "retract_restart_extra_toolchange",
            "deretraction_speed",
            "retract_lift_above",
            "retract_lift_below",
            "retract_lift_enforce",
            "long_retractions_when_cut",
            // Packet orca-feature-gaps_25: spiral vase mode and SpiralVase
            // post-stage parameters.
            "spiral_mode",
            "spiral_mode_smooth",
            "spiral_mode_max_xy_smoothing",
            "spiral_starting_flow_ratio",
            "spiral_finishing_flow_ratio",
            // Packet orca-feature-gaps_24: G-code output modes.
            "exclude_object",
            "gcode_label_objects",
            "gcode_comments",
            "gcode_skip_config_block",
            // Packet orca-feature-gaps_48 (`_48(b)`): counterbore hole bridging.
            "counterbore_hole_bridging",
            // Packet orca-feature-gaps_23: retraction minimum travel,
            // layer-change retract, wipe split, firmware retraction, Z-hop
            // style/slope, Z offset, and cut/EC distance placeholders.
            "retraction_minimum_travel",
            "retract_when_changing_layer",
            "wipe",
            "wipe_distance",
            "retract_before_wipe",
            "retract_after_wipe",
            "use_firmware_retraction",
            "z_hop_types",
            "travel_slope",
            "z_offset",
            "retraction_distances_when_cut",
            "retraction_distances_when_ec",
            // Packet orca-feature-gaps_37: first-layer speeds and slow-down ramp.
            "slow_down_layers",
            // Packet orca-feature-gaps_31: scarf/slope seam, seam gap, and
            // loop/inward wipes.
            "seam_slope_type",
            "seam_slope_conditional",
            "scarf_angle_threshold",
            "scarf_overhang_threshold",
            "scarf_joint_speed",
            "scarf_joint_flow_ratio",
            "seam_slope_start_height",
            "seam_slope_entire_loop",
            "seam_slope_min_length",
            "seam_slope_steps",
            "seam_slope_inner_walls",
            "seam_gap",
            "role_based_wipe_speed",
            "wipe_on_loops",
            "wipe_before_external_loop",
            "wipe_inward",
            "wipe_inward_distance",
            // Packet orca-feature-gaps_30: arc fitting toggle.
            "enable_arc_fitting",
            // Packet orca-feature-gaps_45: object-level shell and infill-combination planning.
            "ensure_vertical_shell_thickness",
            "extra_solid_infills",
            "infill_combination",
            "infill_combination_max_layer_height",
            // Packet orca-feature-gaps_42: mesh-slice fill rule.
            "slicing_mode",
            // Packet orca-feature-gaps_47 (P76): interface shells gate.
            "interface_shells",
            // Packet orca-feature-gaps_46: top/bottom shell thickness.
            "top_shell_thickness",
            "bottom_shell_thickness",
            // Packet orca-feature-gaps_39 (P60): small-perimeter speed gate.
            "small_perimeter_speed",
            "small_perimeter_threshold",
            // Packet orca-feature-gaps_41 (P66): print-sequence tool ordering.
            "first_layer_print_sequence",
            "other_layers_print_sequence",
            "other_layers_print_sequence_nums",
            // Packet orca-feature-gaps_28 (P48): resonance avoidance.
            "resonance_avoidance",
            "min_resonance_avoidance_speed",
            "max_resonance_avoidance_speed",
        ]
    );

    let expected = [
        ("gcode_flavor", "string", "printer"),
        ("printer_model", "string", "printer"),
        ("filament_colour", "string-list", "filament"),
        ("extruder_colour", "string-list", "printer"),
        ("filament_cost", "float-list", "filament"),
        ("printable_area", "float-list", "printer"),
        ("support_family", "string", "print"),
        ("thumbnails", "string", "print"),
        (
            "machine_max_acceleration_retracting",
            "float-list",
            "printer",
        ),
        ("extruder", "int", "print"),
    ];
    for (offset, (key, field_type, scope)) in expected.iter().enumerate() {
        let row = &HOST_RUNTIME_KEYS[3 + offset];
        assert_eq!(row.key, *key);
        assert_eq!(row.field_type, *field_type, "runtime {key} type");
        assert_eq!(row.scope, *scope, "runtime {key} scope");
        assert_eq!(row.default, None, "runtime {key} must stay unseeded");
        assert_eq!(row.meta, HostKeyMeta::NONE, "runtime {key} meta");
        assert!(!row.selector, "runtime {key} is not a selector");
        assert!(
            row.denied_scopes.is_empty(),
            "runtime {key} has no denied scopes"
        );
    }

    // Ticket 152 appended the six canonical feature-filament selectors (P39):
    // int, print-scoped, unseeded (0 = inherit), min 0.
    for (offset, key) in [
        "sparse_infill_filament_id",
        "internal_solid_filament_id",
        "top_surface_filament_id",
        "bottom_surface_filament_id",
        "inner_wall_filament_id",
        "outer_wall_filament_id",
    ]
    .iter()
    .enumerate()
    {
        let row = &HOST_RUNTIME_KEYS[16 + offset];
        assert_eq!(row.key, *key);
        assert_eq!(row.field_type, "int", "runtime {key} type");
        assert_eq!(row.scope, "print", "runtime {key} scope");
        assert_eq!(row.default, None, "runtime {key} must stay unseeded");
        assert_eq!(row.meta.min, Some(0.0), "runtime {key} min");
        assert!(!row.selector, "runtime {key} is not a selector");
        assert!(row.denied_scopes.is_empty(), "runtime {key} denied scopes");
    }

    // The canonical flush-temperature fallback row carries its declared
    // default and canonical bounds.
    let nozzle_high = &HOST_RUNTIME_KEYS[22];
    assert_eq!(nozzle_high.key, "nozzle_temperature_range_high");
    assert_eq!(nozzle_high.field_type, "int");
    assert_eq!(nozzle_high.scope, "print");
    assert_eq!(nozzle_high.default, Some("240"));
    assert_eq!(nozzle_high.meta.min, Some(0.0));
    assert_eq!(nozzle_high.meta.max, Some(1500.0));
    assert!(!nozzle_high.selector);
    assert!(nozzle_high.denied_scopes.is_empty());

    let nozzle = &HOST_RUNTIME_KEYS[55];
    assert_eq!(nozzle.key, "nozzle_diameter");
    assert_eq!(nozzle.field_type, "float");
    assert_eq!(nozzle.scope, "printer");
    assert_eq!(nozzle.default, Some("0.4"));
    assert_eq!((nozzle.meta.min, nozzle.meta.max), (Some(0.01), Some(2.0)));
    assert_eq!(nozzle.vector_scope, VectorScope::Extruder);
    assert_eq!(
        nozzle.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"].as_slice()
    );

    let map = &HOST_RUNTIME_KEYS[56];
    assert_eq!(map.key, "filament_map");
    assert_eq!(map.field_type, "int-list");
    assert_eq!(map.scope, "printer");
    assert_eq!(map.default, None, "an unauthored map must stay absent");
    assert_eq!(map.vector_scope, VectorScope::None);
    assert_eq!(
        map.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    let extruder_offset = &HOST_RUNTIME_KEYS[57];
    assert_eq!(extruder_offset.key, "extruder_offset");
    assert_eq!(extruder_offset.field_type, "string");
    assert_eq!(extruder_offset.scope, "printer");
    assert_eq!(extruder_offset.default, Some("0x0"));
    assert_eq!(extruder_offset.meta, HostKeyMeta::NONE);
    assert!(!extruder_offset.selector);
    assert_eq!(extruder_offset.vector_scope, VectorScope::Extruder);
    assert_eq!(
        extruder_offset.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"].as_slice()
    );

    let physical_map = &HOST_RUNTIME_KEYS[58];
    assert_eq!(physical_map.key, "physical_extruder_map");
    assert_eq!(physical_map.field_type, "int-list");
    assert_eq!(physical_map.scope, "printer");
    assert_eq!(physical_map.default, None);
    assert_eq!(physical_map.meta, HostKeyMeta::NONE);
    assert!(!physical_map.selector);
    assert_eq!(physical_map.vector_scope, VectorScope::None);
    assert_eq!(
        physical_map.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    // Packet orca-feature-gaps_69: nozzle hardness trio.
    let nozzle_hrc = &HOST_RUNTIME_KEYS[81];
    assert_eq!(nozzle_hrc.key, "nozzle_hrc");
    assert_eq!(nozzle_hrc.field_type, "int");
    assert_eq!(nozzle_hrc.scope, "printer");
    assert_eq!(nozzle_hrc.default, Some("0"));
    assert_eq!(
        (nozzle_hrc.meta.min, nozzle_hrc.meta.max),
        (Some(0.0), Some(500.0))
    );
    assert_eq!(nozzle_hrc.vector_scope, VectorScope::None);
    assert_eq!(
        nozzle_hrc.denied_scopes,
        [
            "object",
            "layer_range",
            "modifier",
            "paint_semantic",
            "extruder",
            "tool"
        ]
        .as_slice()
    );

    let nozzle_type = &HOST_RUNTIME_KEYS[82];
    assert_eq!(nozzle_type.key, "nozzle_type");
    assert_eq!(nozzle_type.field_type, "string");
    assert_eq!(nozzle_type.scope, "printer");
    assert_eq!(nozzle_type.default, Some("undefine"));
    assert_eq!(
        nozzle_type.meta.values,
        [
            "undefine",
            "hardened_steel",
            "stainless_steel",
            "tungsten_carbide",
            "brass"
        ]
        .as_slice()
    );
    assert_eq!(nozzle_type.meta.wire_type, Some("enum"));
    assert_eq!(nozzle_type.vector_scope, VectorScope::Extruder);
    assert_eq!(
        nozzle_type.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"].as_slice()
    );

    let required = &HOST_RUNTIME_KEYS[83];
    assert_eq!(required.key, "required_nozzle_HRC");
    assert_eq!(required.field_type, "int");
    assert_eq!(required.scope, "filament");
    assert_eq!(required.default, Some("0"));
    assert_eq!(
        (required.meta.min, required.meta.max),
        (Some(0.0), Some(500.0))
    );
    assert_eq!(required.vector_scope, VectorScope::Tool);
    assert_eq!(
        required.denied_scopes,
        ["object", "layer_range", "modifier", "paint_semantic"].as_slice()
    );
    // Packet orca-feature-gaps_33: the seventeen flow-ratio / SAFC rows
    // appended after the nozzle-hardness trio.
    let expected_flow_ratios = [
        (
            "print_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.01), Some(2.0)),
            VectorScope::None,
        ),
        (
            "filament_flow_ratio",
            "float",
            "filament",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::Tool,
        ),
        (
            "top_solid_infill_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "bottom_solid_infill_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "brim_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "set_other_flow_ratios",
            "bool",
            "print",
            "false",
            (None, None),
            VectorScope::None,
        ),
        (
            "outer_wall_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "inner_wall_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "overhang_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "sparse_infill_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "internal_solid_infill_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "gap_fill_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "support_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "support_interface_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "first_layer_flow_ratio",
            "float",
            "print",
            "1.0",
            (Some(0.0), Some(2.0)),
            VectorScope::None,
        ),
        (
            "small_area_infill_flow_compensation",
            "bool",
            "print",
            "false",
            (None, None),
            VectorScope::None,
        ),
        (
            "small_area_infill_flow_compensation_model",
            "string",
            "print",
            "0,0
0.2,0.4444
0.4,0.6145
0.6,0.7059
0.8,0.7619
1.5,0.8571
2,0.8889
3,0.9231
5,0.9520
10,1",
            (None, None),
            VectorScope::None,
        ),
    ];
    for (key, field_type, scope, default, (min, max), vector_scope) in expected_flow_ratios {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.key, key);
        assert_eq!(row.field_type, field_type, "flow ratio {key} type");
        assert_eq!(row.scope, scope, "flow ratio {key} scope");
        assert_eq!(row.default, Some(default), "flow ratio {key} default");
        assert_eq!(
            (row.meta.min, row.meta.max),
            (min, max),
            "flow ratio {key} bounds"
        );
        assert_eq!(
            row.vector_scope, vector_scope,
            "flow ratio {key} vector scope"
        );
        assert!(!row.selector, "flow ratio {key} is not a selector");
        assert!(
            !row.meta.omit_from_config_block,
            "flow ratio {key} emits in CONFIG_BLOCK"
        );
    }

    // Packet orca-feature-gaps_16: the support interface-fill holder key mirrors
    // packet 61's `support_base_fill_holder` field for field.
    let interface_holder = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == "support_interface_fill_holder")
        .expect("HOST_RUNTIME_KEYS must declare support_interface_fill_holder");
    assert_eq!(interface_holder.field_type, "string");
    assert_eq!(interface_holder.scope, "print");
    assert_eq!(interface_holder.default, Some("traditional-support"));
    assert!(interface_holder.meta.omit_from_config_block);
    assert_eq!(
        interface_holder.meta.display,
        Some("Support Interface Fill Holder")
    );
    assert_eq!(interface_holder.meta.group, Some("Support"));
    assert!(!interface_holder.selector);
    assert!(interface_holder.denied_scopes.is_empty());

    let base_holder = HOST_RUNTIME_KEYS
        .iter()
        .find(|row| row.key == "support_base_fill_holder")
        .expect("HOST_RUNTIME_KEYS must declare support_base_fill_holder");
    assert_eq!(interface_holder.scope, base_holder.scope);
    assert_eq!(interface_holder.selector, base_holder.selector);
    assert_eq!(interface_holder.denied_scopes, base_holder.denied_scopes);
    assert_eq!(
        interface_holder.meta.omit_from_config_block,
        base_holder.meta.omit_from_config_block
    );
}

/// Ticket 10 (P2.1) belt rows: all printer-scoped, whole-print-only, carrying
/// real defaults so the registry seed materializes them into `extensions`
/// for [`ResolvedConfig::belt_config`] to read.
#[test]
fn host_runtime_belt_rows_carry_p21_types_scopes_and_defaults() {
    let expected = [
        ("belt_printer", "bool", Some("false")),
        ("belt_printer_infinite_y", "bool", Some("true")),
        ("belt_slice_rotation", "string", Some("x")),
        ("belt_slice_rotation_angle", "float", Some("45")),
        ("build_plate_tilt_x", "float", Some("0")),
        ("gcode_remap_x", "string", Some("pos_x")),
        ("gcode_remap_y", "string", Some("pos_y")),
        ("gcode_remap_z", "string", Some("pos_z")),
        ("printer_extruder_id", "int-list", Some("1")),
        ("build_plate_tilt_y", "float", Some("0")),
        ("belt_frame_tilt_decouple", "bool", Some("false")),
        ("belt_purge_tower_enabled", "bool", Some("false")),
        ("belt_purge_tower_width", "float", Some("35")),
        ("belt_purge_tower_object", "bool", Some("false")),
        ("belt_support_floor_offset", "float", Some("0")),
        ("belt_frame_tilt_angle", "float", Some("45")),
        ("belt_z_shift", "float", Some("0")),
    ];
    for (offset, (key, field_type, default)) in expected.iter().enumerate() {
        let row = &HOST_RUNTIME_KEYS[25 + offset];
        assert_eq!(row.key, *key);
        assert_eq!(row.field_type, *field_type, "belt {key} type");
        assert_eq!(row.scope, "printer", "belt {key} scope");
        assert_eq!(row.default, *default, "belt {key} default");
        assert!(!row.selector, "belt {key} is not a selector");
        assert_eq!(
            row.denied_scopes,
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool"
            ]
            .as_slice(),
            "belt {key} is a machine-frame key and must deny object/layer_range/modifier/paint_semantic/extruder/tool"
        );
    }
}

/// Packet 27: the 15 new machine-envelope / input-shaping / PLR rows carry
/// canonical wire types, defaults, bounds, enum domains, printer scope, and
/// whole-print-only denials in the assembled registry.
#[test]
fn packet27_motion_rows_carry_canonical_registry_shape() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .unwrap()
        .registry;
    let rows = HOST_RUNTIME_KEYS;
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
    let whole_print_only = [
        "object",
        "layer_range",
        "modifier",
        "paint_semantic",
        "extruder",
        "tool",
    ];
    for key in keys {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, "printer", "{key} scope");
        assert!(!row.selector, "{key} is not a selector");
        assert_eq!(row.denied_scopes, whole_print_only, "{key} denied scopes");
        assert_eq!(row.vector_scope, VectorScope::None, "{key} vector scope");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain in CONFIG_BLOCK"
        );
        assert!(
            registry.entry(key).is_some(),
            "assembled registry must include {key}"
        );
    }

    let power_loss = registry
        .entry("enable_power_loss_recovery")
        .expect("enable_power_loss_recovery entry");
    assert_eq!(power_loss.field_type, "enum");
    assert_eq!(power_loss.default.as_deref(), Some("printer_configuration"));
    assert_eq!(
        power_loss.values,
        Some(vec![
            "printer_configuration".to_owned(),
            "enable".to_owned(),
            "disable".to_owned()
        ])
    );

    let shaper_type = registry
        .entry("input_shaping_type")
        .expect("input_shaping_type entry");
    assert_eq!(shaper_type.field_type, "enum");
    assert_eq!(shaper_type.default.as_deref(), Some("Default"));
    assert_eq!(
        shaper_type.values.as_ref().map(Vec::len),
        Some(13),
        "input_shaping_type enum domain must carry all 13 canonical values"
    );

    let freq_x = registry
        .entry("input_shaping_freq_x")
        .expect("input_shaping_freq_x entry");
    assert_eq!(freq_x.field_type, "float");
    assert_eq!((freq_x.min, freq_x.max), (Some(0.0), Some(1000.0)));

    let damp_y = registry
        .entry("input_shaping_damp_y")
        .expect("input_shaping_damp_y entry");
    assert_eq!(damp_y.field_type, "float");
    assert_eq!((damp_y.min, damp_y.max), (Some(0.0), Some(1.0)));

    let junction_deviation = registry
        .entry("machine_max_junction_deviation")
        .expect("machine_max_junction_deviation entry");
    assert_eq!(junction_deviation.field_type, "float-list");
    assert_eq!(
        (junction_deviation.min, junction_deviation.max),
        (Some(0.0), Some(0.3))
    );

    for key in [
        "machine_max_acceleration_x",
        "machine_max_acceleration_y",
        "machine_max_acceleration_z",
        "machine_max_acceleration_e",
        "machine_min_extruding_rate",
        "machine_min_travel_rate",
    ] {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("{key} entry must exist"));
        assert_eq!(entry.field_type, "float-list", "{key} field_type");
        assert_eq!(entry.min, Some(0.0), "{key} min");
        assert_eq!(entry.default, None, "{key} must stay unseeded");
    }
}

/// Packet 38: the nine per-role/travel jerk and first-layer junction
/// deviation rows carry canonical `PrintConfig.cpp` wire shapes, defaults,
/// bounds, per-extruder scope, and base-key expansion through the assembled
/// registry.
#[test]
fn packet38_speed_jerk_rows_carry_canonical_registry_shape() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .unwrap()
        .registry;
    let rows = HOST_RUNTIME_KEYS;
    let expected = [
        ("default_jerk", "float", "0.0", Some(0.0), None),
        (
            "default_junction_deviation",
            "float",
            "0.0",
            Some(0.0),
            Some(0.3),
        ),
        ("infill_jerk", "float", "9.0", Some(0.0), None),
        ("initial_layer_jerk", "float", "9.0", Some(0.0), None),
        ("inner_wall_jerk", "float", "9.0", Some(0.0), None),
        ("outer_wall_jerk", "float", "9.0", Some(0.0), None),
        ("top_surface_jerk", "float", "9.0", Some(0.0), None),
        ("travel_jerk", "float", "12.0", Some(0.0), None),
        (
            "initial_layer_travel_jerk",
            "float_or_percent",
            "100%",
            Some(0.0),
            None,
        ),
    ];
    for (key, field_type, default, min, max) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.field_type, field_type, "{key} declared type");
        assert_eq!(row.default, Some(default), "{key} declared default");
        assert!(!row.selector, "{key} is not a selector");
        assert_eq!(
            row.denied_scopes, TOOL_CAPABLE_OR_EXTRUDER_SCOPES,
            "{key} must carry EXTRUDER_CAPABLE_SCOPES"
        );
        assert_eq!(
            row.vector_scope,
            VectorScope::Extruder,
            "{key} vector scope"
        );
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain in CONFIG_BLOCK"
        );
        assert_eq!((row.meta.min, row.meta.max), (min, max), "{key} bounds");

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        assert_eq!(entry.field_type, field_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!(
            (entry.min, entry.max),
            (min, max),
            "{key} reconciled bounds"
        );
        assert_eq!(
            entry.vector_scope,
            VectorScope::Extruder,
            "{key} reconciled vector scope"
        );
    }

    let travel_jerk = registry.entry("travel_jerk").expect("travel_jerk entry");
    assert_eq!(travel_jerk.base_key, None, "travel_jerk has no base key");
    let initial_layer_travel = registry
        .entry("initial_layer_travel_jerk")
        .expect("initial_layer_travel_jerk entry");
    assert_eq!(
        initial_layer_travel.base_key.as_deref(),
        Some("travel_jerk"),
        "initial_layer_travel_jerk must expand percents against travel_jerk"
    );
}

const TOOL_CAPABLE_OR_EXTRUDER_SCOPES: &[&str] =
    &["object", "layer_range", "modifier", "paint_semantic"];

#[test]
fn registry_covers_every_declared_key_from_every_channel() {
    let registry = assembled_real_registry();
    assert!(
        !registry.is_empty(),
        "real channel census assembled no keys"
    );

    let host_keys = ResolvedConfig::host_config_keys();
    assert!(!host_keys.is_empty(), "ResolvedConfig channel has no keys");
    for row in host_keys {
        assert!(
            registry.entry(row.key).is_some(),
            "registry omitted ResolvedConfig key {}",
            row.key
        );
    }
    assert!(
        !slicer_ir::feedrate::SPEED_KEYS.is_empty(),
        "feedrate channel has no keys"
    );
    for &(key, _) in slicer_ir::feedrate::SPEED_KEYS {
        assert!(
            registry.entry(key).is_some(),
            "registry omitted feedrate key {key}"
        );
    }
    assert!(
        !HOST_RUNTIME_KEYS.is_empty(),
        "host runtime channel has no keys"
    );
    for row in HOST_RUNTIME_KEYS {
        assert!(
            registry.entry(row.key).is_some(),
            "registry omitted runtime key {}",
            row.key
        );
    }
    for (module_id, key) in real_manifest_pairs() {
        assert!(
            registry.entry(&key).is_some(),
            "registry omitted manifest key {key} declared by {module_id}"
        );
    }
}

#[test]
fn host_support_filament_keys_are_typed_without_shadow_defaults() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .unwrap()
        .registry;
    for key in ["support_filament", "support_interface_filament"] {
        let entry = registry
            .entry(key)
            .expect("host routing key must be registered");
        assert_eq!(entry.field_type, "int");
        assert_eq!(
            entry.default, None,
            "absence must not seed a selection override"
        );
        assert_eq!(entry.min, Some(0.0));
        assert_eq!(entry.max, None);
        assert!(
            entry.denied_scopes.is_empty(),
            "object-authored selections remain admissible"
        );
    }
}

/// Packet orca-feature-gaps_35: the twelve acceleration rows reconcile to
/// their canonical `PrintConfig.cpp` types, defaults, bounds, base keys and
/// per-extruder vector scope, with zero omission from the config block.
#[test]
fn acceleration_keys_register_with_canonical_shapes_and_base_keys() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host registry must assemble")
        .registry;
    let expected = [
        (
            "accel_to_decel_enable",
            "bool",
            Some("true"),
            None,
            None,
            None,
            "print",
            VectorScope::None,
        ),
        (
            "accel_to_decel_factor",
            "percent",
            Some("50"),
            Some(1.0),
            Some(100.0),
            None,
            "print",
            VectorScope::None,
        ),
        (
            "default_acceleration",
            "float",
            Some("500"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "initial_layer_acceleration",
            "float",
            Some("300"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "inner_wall_acceleration",
            "float",
            Some("10000"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "outer_wall_acceleration",
            "float",
            Some("500"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "top_surface_acceleration",
            "float",
            Some("500"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "travel_acceleration",
            "float",
            Some("10000"),
            Some(0.0),
            None,
            None,
            "print",
            VectorScope::Extruder,
        ),
        (
            "bridge_acceleration",
            "float_or_percent",
            Some("50%"),
            Some(0.0),
            None,
            Some("outer_wall_acceleration"),
            "print",
            VectorScope::Extruder,
        ),
        (
            "sparse_infill_acceleration",
            "float_or_percent",
            Some("100%"),
            Some(0.0),
            None,
            Some("default_acceleration"),
            "print",
            VectorScope::Extruder,
        ),
        (
            "internal_solid_infill_acceleration",
            "float_or_percent",
            Some("100%"),
            Some(0.0),
            None,
            Some("default_acceleration"),
            "print",
            VectorScope::Extruder,
        ),
        (
            "initial_layer_travel_acceleration",
            "float_or_percent",
            Some("100%"),
            Some(0.0),
            None,
            Some("travel_acceleration"),
            "print",
            VectorScope::Extruder,
        ),
    ];
    for (key, field_type, default, min, max, base_key, scope, vector_scope) in expected {
        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("{key} must be registered from HOST_RUNTIME_KEYS"));
        assert_eq!(entry.field_type, field_type, "{key} field type");
        assert_eq!(entry.default.as_deref(), default, "{key} default");
        assert_eq!(entry.min, min, "{key} min");
        assert_eq!(entry.max, max, "{key} max");
        assert_eq!(entry.base_key.as_deref(), base_key, "{key} base_key");
        assert_eq!(entry.vector_scope, vector_scope, "{key} vector_scope");
        assert!(
            !entry.omit_from_config_block,
            "{key} must stay emitted in the config block"
        );
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, scope, "{key} preset scope");
        let expected_denied = if vector_scope == VectorScope::Extruder {
            ["object", "layer_range", "modifier", "paint_semantic"].as_slice()
        } else {
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool",
            ]
            .as_slice()
        };
        assert_eq!(
            row.denied_scopes, expected_denied,
            "{key} denied scopes must follow its vector axis"
        );
        assert_eq!(
            entry.denied_scopes,
            expected_denied
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect::<Vec<_>>(),
            "{key} reconciled denied scopes"
        );
    }
}

#[test]
fn registry_keys_equal_channel_union() {
    let manifest_pairs = real_manifest_pairs();
    let expected = channel_union(&manifest_pairs);
    assert!(!expected.is_empty(), "channel union has no declared keys");

    let actual = assembled_real_registry()
        .keys()
        .map(str::to_owned)
        .collect::<BTreeSet<_>>();
    assert_eq!(actual, expected);
}

/// Packet orca-feature-gaps_22 AC-8: the eight retraction/toolchange/restart/
/// lift/cut-placeholder rows carry their canonical types, defaults, bounds,
/// `vector_scope` axes, and `TOOL_CAPABLE_SCOPES` denials through registry
/// assembly, and the co-declared module `long_retractions_when_cut` raises zero
/// `ModuleDefaultForHostKey` warnings.
#[test]
fn packet22_retraction_rows_carry_canonical_registry_shape() {
    let modules = projected_module_declarations(&parse_real_manifests());
    let outcome = assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("registry assembly failed: {error:?}"));
    let registry = outcome.registry;
    let rows = HOST_RUNTIME_KEYS;
    let expected = [
        (
            "retract_length_toolchange",
            "float",
            "printer",
            "10.0",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "retract_restart_extra",
            "float",
            "printer",
            "0.0",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "retract_restart_extra_toolchange",
            "float",
            "printer",
            "0.0",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "deretraction_speed",
            "float",
            "printer",
            "0.0",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "retract_lift_above",
            "float",
            "printer",
            "0.0",
            (Some(0.0), None),
            VectorScope::Extruder,
        ),
        (
            "retract_lift_below",
            "float",
            "printer",
            "0.0",
            (Some(0.0), None),
            VectorScope::Extruder,
        ),
        (
            "retract_lift_enforce",
            "string",
            "printer",
            "all_surfaces",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "long_retractions_when_cut",
            "bool",
            "filament",
            "false",
            (None, None),
            VectorScope::Tool,
        ),
    ];
    let tool_capable = ["object", "layer_range", "modifier", "paint_semantic"];
    for (key, field_type, scope, default, bounds, vector_scope) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.field_type, field_type, "{key} declared type");
        assert_eq!(row.scope, scope, "{key} scope");
        assert_eq!(row.default, Some(default), "{key} declared default");
        assert_eq!((row.meta.min, row.meta.max), bounds, "{key} bounds");
        assert_eq!(row.vector_scope, vector_scope, "{key} vector scope");
        assert_eq!(row.denied_scopes, tool_capable, "{key} denied scopes");
        assert!(!row.selector, "{key} is not a selector");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain in CONFIG_BLOCK"
        );

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        let wire_type = if key == "retract_lift_enforce" {
            "enum"
        } else {
            field_type
        };
        assert_eq!(entry.field_type, wire_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!((entry.min, entry.max), bounds, "{key} reconciled bounds");
        assert_eq!(
            entry.vector_scope, vector_scope,
            "{key} reconciled vector scope"
        );
        assert_eq!(
            entry.denied_scopes,
            tool_capable
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect::<Vec<_>>(),
            "{key} reconciled denied scopes"
        );
    }

    let enforce_row = rows
        .iter()
        .find(|row| row.key == "retract_lift_enforce")
        .expect("retract_lift_enforce row");
    assert_eq!(
        enforce_row.meta.values,
        ["all_surfaces", "top_only", "bottom_only", "top_and_bottom"].as_slice()
    );
    assert_eq!(enforce_row.meta.wire_type, Some("enum"));
    let enforce_entry = registry
        .entry("retract_lift_enforce")
        .expect("retract_lift_enforce registry entry");
    assert_eq!(enforce_entry.field_type, "enum");
    assert_eq!(
        enforce_entry.values,
        Some(vec![
            "all_surfaces".to_owned(),
            "top_only".to_owned(),
            "bottom_only".to_owned(),
            "top_and_bottom".to_owned(),
        ])
    );

    assert!(
        !outcome.warnings.iter().any(|warning| matches!(
            warning,
            RegistryWarning::ModuleDefaultForHostKey { key, .. }
                if key == "long_retractions_when_cut"
        )),
        "long_retractions_when_cut must raise zero ModuleDefaultForHostKey warnings: {:?}",
        outcome.warnings
    );
}

/// Packet orca-feature-gaps_23 AC-9: the twelve retraction/wipe/lift/firmware/
/// cut-placeholder rows carry their canonical types, defaults, bounds,
/// `vector_scope` axes, and denied scopes through registry assembly, and the
/// co-declared module cut/EC distance keys raise zero
/// `ModuleDefaultForHostKey` warnings.
#[test]
fn packet23_retraction_wipe_rows_carry_canonical_registry_shape() {
    let modules = projected_module_declarations(&parse_real_manifests());
    let outcome = assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("registry assembly failed: {error:?}"));
    let registry = outcome.registry;
    let rows = HOST_RUNTIME_KEYS;
    let expected = [
        (
            "retraction_minimum_travel",
            "float",
            "printer",
            "2.0",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "retract_when_changing_layer",
            "bool",
            "printer",
            "false",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "wipe",
            "bool",
            "printer",
            "false",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "wipe_distance",
            "float",
            "printer",
            "1.0",
            (Some(0.0), None),
            VectorScope::Extruder,
        ),
        (
            "retract_before_wipe",
            "percent",
            "printer",
            "100",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "retract_after_wipe",
            "percent",
            "filament",
            "0",
            (None, None),
            VectorScope::Tool,
        ),
        (
            "use_firmware_retraction",
            "bool",
            "print",
            "false",
            (None, None),
            VectorScope::None,
        ),
        (
            "z_hop_types",
            "string",
            "printer",
            "slope",
            (None, None),
            VectorScope::Extruder,
        ),
        (
            "travel_slope",
            "float",
            "printer",
            "3.0",
            (Some(1.0), Some(90.0)),
            VectorScope::Extruder,
        ),
        (
            "z_offset",
            "float",
            "print",
            "0.0",
            (None, None),
            VectorScope::None,
        ),
        (
            "retraction_distances_when_cut",
            "float",
            "filament",
            "18.0",
            (Some(10.0), Some(18.0)),
            VectorScope::Tool,
        ),
        (
            "retraction_distances_when_ec",
            "float",
            "filament",
            "10.0",
            (Some(0.0), Some(10.0)),
            VectorScope::Tool,
        ),
    ];
    let tool_capable = ["object", "layer_range", "modifier", "paint_semantic"];
    let whole_print = [
        "object",
        "layer_range",
        "modifier",
        "paint_semantic",
        "extruder",
        "tool",
    ];
    for (key, field_type, scope, default, bounds, vector_scope) in expected {
        let row = rows
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        let denied: &[&str] = match vector_scope {
            VectorScope::None => &whole_print,
            _ => &tool_capable,
        };
        assert_eq!(row.field_type, field_type, "{key} declared type");
        assert_eq!(row.scope, scope, "{key} scope");
        assert_eq!(row.default, Some(default), "{key} declared default");
        assert_eq!((row.meta.min, row.meta.max), bounds, "{key} bounds");
        assert_eq!(row.vector_scope, vector_scope, "{key} vector scope");
        assert_eq!(row.denied_scopes, denied, "{key} denied scopes");
        assert!(!row.selector, "{key} is not a selector");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} must remain in CONFIG_BLOCK"
        );

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        let wire_type = if key == "z_hop_types" {
            "enum"
        } else {
            field_type
        };
        assert_eq!(entry.field_type, wire_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!((entry.min, entry.max), bounds, "{key} reconciled bounds");
        assert_eq!(
            entry.vector_scope, vector_scope,
            "{key} reconciled vector scope"
        );
        assert_eq!(
            entry.denied_scopes,
            denied
                .iter()
                .map(|scope| (*scope).to_owned())
                .collect::<Vec<_>>(),
            "{key} reconciled denied scopes"
        );
    }

    let z_hop_types_row = rows
        .iter()
        .find(|row| row.key == "z_hop_types")
        .expect("z_hop_types row");
    assert_eq!(
        z_hop_types_row.meta.values,
        ["auto", "normal", "slope", "spiral"].as_slice()
    );
    assert_eq!(z_hop_types_row.meta.wire_type, Some("enum"));
    let z_hop_types_entry = registry
        .entry("z_hop_types")
        .expect("z_hop_types registry entry");
    assert_eq!(z_hop_types_entry.field_type, "enum");
    assert_eq!(
        z_hop_types_entry.values,
        Some(vec![
            "auto".to_owned(),
            "normal".to_owned(),
            "slope".to_owned(),
            "spiral".to_owned(),
        ])
    );

    for key in [
        "retraction_distances_when_cut",
        "retraction_distances_when_ec",
    ] {
        assert!(
            !outcome.warnings.iter().any(|warning| matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { key: reported, .. }
                    if reported == key
            )),
            "{key} must raise zero ModuleDefaultForHostKey warnings: {:?}",
            outcome.warnings
        );
    }
}

/// Packet 63 (AC-10): `gap_fill_target` is a module-declared `enum` with the
/// three canonical `GapFillTarget` keys, default `nowhere`, and `tool` denied;
/// `filter_out_gap_fill` gains a second declarer (`classic-perimeters` and
/// `infill-gap-fill`) without a `RegistryLoadError`.
#[test]
fn gap_fill_target_is_a_module_enum_key() {
    let manifests = parse_real_manifests();
    let modules = projected_module_declarations(&manifests);
    // A second declarer of an existing key must reconcile, not fail.
    let outcome = assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("registry assembly failed: {error:?}"));
    let registry = outcome.registry;

    let entry = registry
        .entry("gap_fill_target")
        .expect("infill-gap-fill must declare gap_fill_target");
    assert_eq!(entry.field_type, "enum");
    assert_eq!(
        entry.values.as_deref(),
        Some(
            ["everywhere", "topbottom", "nowhere"]
                .map(str::to_owned)
                .to_vec()
                .as_slice()
        ),
        "values must be exactly the canonical GapFillTarget keys"
    );
    // The census projection carries types and enum domains but not defaults, so
    // the declared default is read from the manifest; its *effective* value is
    // pinned through `resolve_scope_stack` by
    // `resolver_validation_tdd::gap_fill_target_resolves_default_and_object_scope`.
    let manifest_text = fs::read_to_string(
        workspace_root().join("modules/core-modules/infill-gap-fill/infill-gap-fill.toml"),
    )
    .expect("read infill-gap-fill manifest");
    let manifest: toml::Value = toml::from_str(&manifest_text).expect("parse manifest");
    assert_eq!(
        manifest["config"]["schema"]["gap_fill_target"]["default"].as_str(),
        Some("nowhere"),
        "canonical default is gftNowhere"
    );
    assert_eq!(
        manifest["config"]["schema"]["gap_fill_target"]["denied_scopes"]
            .as_array()
            .expect("denied_scopes array"),
        &vec![
            toml::Value::String("extruder".to_string()),
            toml::Value::String("tool".to_string()),
        ],
        "gap scope is not an extruder/filament property, so `extruder` and `tool` are denied"
    );
    assert!(registry.entry("filter_out_gap_fill").is_some());

    // Both modules declare `filter_out_gap_fill` with identical tables.
    let declarers: Vec<&ParsedManifest> = manifests
        .iter()
        .filter(|manifest| manifest.field_types.contains_key("filter_out_gap_fill"))
        .collect();
    let declarer_ids: BTreeSet<&str> = declarers
        .iter()
        .map(|manifest| manifest.module_id.as_str())
        .collect();
    for expected in ["com.core.classic-perimeters", "com.core.infill-gap-fill"] {
        assert!(
            declarer_ids.contains(expected),
            "{expected} must declare filter_out_gap_fill; got {declarer_ids:?}"
        );
    }
}

/// Packet `orca-feature-gaps_31` AC-1: all seventeen scarf/slope-seam, seam
/// gap, and loop-wipe keys are live `HOST_RUNTIME_KEYS` declarations with
/// canonical schema shapes, zero typed `ResolvedConfig` fields, and
/// `has_scarf_joint_seam` stays undeclared.
#[test]
fn packet31_seam_scarf_and_wipe_keys_carry_canonical_registry_shape() {
    let expected: [(&str, &str, &str, Option<f64>, Option<f64>, Option<&str>); 17] = [
        ("seam_slope_type", "enum", "none", None, None, None),
        ("seam_slope_conditional", "bool", "false", None, None, None),
        (
            "scarf_angle_threshold",
            "int",
            "155",
            Some(0.0),
            Some(180.0),
            None,
        ),
        (
            "scarf_overhang_threshold",
            "percent",
            "40",
            Some(0.0),
            None,
            None,
        ),
        (
            "scarf_joint_speed",
            "float_or_percent",
            "100%",
            Some(1.0),
            None,
            None,
        ),
        (
            "scarf_joint_flow_ratio",
            "float",
            "1.0",
            Some(0.0),
            Some(2.0),
            None,
        ),
        (
            "seam_slope_start_height",
            "float_or_percent",
            "0",
            Some(0.0),
            None,
            Some("layer_height"),
        ),
        ("seam_slope_entire_loop", "bool", "false", None, None, None),
        (
            "seam_slope_min_length",
            "float",
            "20.0",
            Some(0.0),
            None,
            None,
        ),
        ("seam_slope_steps", "int", "10", Some(1.0), None, None),
        ("seam_slope_inner_walls", "bool", "false", None, None, None),
        (
            "seam_gap",
            "float_or_percent",
            "10%",
            Some(0.0),
            None,
            Some("nozzle_diameter"),
        ),
        ("role_based_wipe_speed", "bool", "true", None, None, None),
        ("wipe_on_loops", "bool", "false", None, None, None),
        (
            "wipe_before_external_loop",
            "bool",
            "false",
            None,
            None,
            None,
        ),
        ("wipe_inward", "bool", "false", None, None, None),
        (
            "wipe_inward_distance",
            "float_or_percent",
            "50%",
            Some(0.0),
            Some(100.0),
            None,
        ),
    ];
    let manifests = parse_real_manifests();
    let modules = projected_module_declarations(&manifests);
    let outcome = assemble_registry(&modules, &HostChannels::from_live())
        .unwrap_or_else(|error| panic!("real channel census failed to assemble: {error:?}"));
    let registry = outcome.registry;
    let typed: BTreeSet<&str> = ResolvedConfig::typed_field_keys().iter().copied().collect();

    for (key, field_type, default, min, max, base_key) in expected {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(
            row.field_type,
            if key == "seam_slope_type" {
                "string"
            } else {
                field_type
            }
        );
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!((row.meta.min, row.meta.max), (min, max), "{key} bounds");
        assert_eq!(row.meta.base_key, base_key, "{key} base key");
        assert!(!row.selector, "{key} is not a selector");
        assert_eq!(row.vector_scope, VectorScope::None, "{key} vector scope");
        assert!(
            !row.meta.omit_from_config_block,
            "{key} stays in CONFIG_BLOCK"
        );
        if key == "seam_slope_type" {
            assert_eq!(row.meta.wire_type, Some("enum"));
            assert_eq!(row.meta.values, ["none", "external", "all"]);
        }
        if key == "seam_gap" {
            assert_eq!(row.denied_scopes, ["extruder", "tool"]);
        } else {
            assert!(
                row.denied_scopes.is_empty(),
                "{key} must stay scope-permissive"
            );
        }
        assert!(
            !typed.contains(key),
            "{key} must not add a typed ResolvedConfig field"
        );

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        assert_eq!(entry.field_type, field_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!((entry.min, entry.max), (min, max), "{key} registry bounds");
        assert_eq!(
            entry.base_key.as_deref(),
            base_key,
            "{key} registry base key"
        );
        assert_eq!(
            entry.vector_scope,
            VectorScope::None,
            "{key} registry vector scope"
        );
        if key == "seam_gap" {
            assert_eq!(entry.denied_scopes, ["extruder", "tool"]);
        }
        if key == "seam_slope_type" {
            assert_eq!(
                entry.values,
                Some(vec![
                    "none".to_owned(),
                    "external".to_owned(),
                    "all".to_owned()
                ])
            );
        }
        assert!(
            !outcome.warnings.iter().any(|warning| matches!(
                warning,
                RegistryWarning::ModuleDefaultForHostKey { key: reported, .. } if reported == key
            )),
            "{key} must raise no ModuleDefaultForHostKey warning: {:?}",
            outcome.warnings
        );
    }
    assert!(
        !HOST_RUNTIME_KEYS
            .iter()
            .any(|row| row.key == "has_scarf_joint_seam"),
        "has_scarf_joint_seam is viewer-only and must stay undeclared"
    );
    assert!(registry.entry("has_scarf_joint_seam").is_none());
}

/// Packet `orca-feature-gaps_39` (P60): the two small-perimeter rows ride the
/// `HOST_RUNTIME_KEYS` extensions carrier (no typed `ResolvedConfig` field, so
/// the frozen `RegionMapIR` Postcard layout is unchanged), carry canonical
/// `50%` / `0.0` defaults and `min = 0`, are omitted from `CONFIG_BLOCK`, and
/// reconcile through registry assembly.
#[test]
fn packet39_small_perimeter_rows_carry_canonical_shape() {
    let registry = assemble_registry(&[], &HostChannels::from_live())
        .expect("host-only registry must assemble")
        .registry;
    for (key, field_type, default, min) in [
        (
            "small_perimeter_speed",
            "float_or_percent",
            "50%",
            Some(0.0),
        ),
        ("small_perimeter_threshold", "float", "0.0", Some(0.0)),
    ] {
        let row = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("HOST_RUNTIME_KEYS must declare {key}"));
        assert_eq!(row.scope, "print", "{key} scope");
        assert_eq!(row.field_type, field_type, "{key} type");
        assert_eq!(row.default, Some(default), "{key} default");
        assert_eq!(
            (row.meta.min, row.meta.max),
            (min, None),
            "{key} canonical min and no max"
        );
        assert_eq!(
            row.meta.base_key, None,
            "{key} resolves percent at emission"
        );
        assert!(
            row.meta.omit_from_config_block,
            "{key} is host-only omitted"
        );
        assert!(row.denied_scopes.is_empty(), "{key} scope-permissive");
        assert_eq!(row.vector_scope, VectorScope::None, "{key} scalar-global");
        assert!(!row.selector, "{key} is not a selector");

        let entry = registry
            .entry(key)
            .unwrap_or_else(|| panic!("assembled registry must include {key}"));
        assert_eq!(entry.field_type, field_type, "{key} registry type");
        assert_eq!(
            entry.default.as_deref(),
            Some(default),
            "{key} registry default"
        );
        assert_eq!(entry.min, min, "{key} registry min");
        assert!(entry.omit_from_config_block, "{key} omitted from block");
        assert!(
            !ResolvedConfig::FIELD_NAMES.contains(&key),
            "{key} must stay in extensions"
        );
        assert!(
            !ResolvedConfig::typed_field_keys().contains(&key),
            "{key} must stay in extensions"
        );
    }
}
