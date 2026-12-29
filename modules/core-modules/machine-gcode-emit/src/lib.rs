// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/[Various]
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Core module: emits custom G-code through a closed injection-point registry.
//! `machine_start_gcode` prepends ahead of every command; the layer-scoped
//! points (`before_layer_change_gcode`, `time_lapse_gcode`,
//! `layer_change_gcode`) splice after each layer's `;LAYER_CHANGE` / `;Z:` /
//! `;HEIGHT:` marker triple, in that order; filament toolchange points bracket
//! each `ToolChange`; `machine_end_gcode` appends after the last command. Every
//! template goes through single-pass [key]
//! substitution against the effective ConfigView plus per-site layer
//! variables. Substitution lives in the WASM guest; the host serializer just
//! renders the command list.
//! The twelve registered points are machine_start_gcode,
//! before_layer_change_gcode, time_lapse_gcode, layer_change_gcode,
//! filament_end_gcode, change_filament_gcode, filament_start_gcode,
//! change_extrusion_role_gcode, filament_change_extrusion_role_gcode,
//! process_change_extrusion_role_gcode, printing_by_object_gcode, and
//! machine_end_gcode. The four unreachable points are file_start_gcode,
//! wrapping_detection_gcode, machine_pause_gcode, and template_custom_gcode;
//! they remain intentionally unimplemented.
//!
//! Per `docs/adr/0051-gcode-marker-contract-ownership.md` (amendment recorded
//! as `D-285-ADR-0051-AMENDED` in `docs/DEVIATION_LOG.md`), a malformed
//! `;LAYER_CHANGE` — one not followed within two commands by a `;Z:` marker —
//! is surfaced via exactly one `ERR_MALFORMED_LAYER_MARKER` warning, the walk
//! reuses the prior layer Z (or, for layer 1, layer 1's own initial Z
//! context), and `run_gcode_postprocess` returns `Ok`. The warning is the
//! obligation; the prior Z is the documented fallback. See the test
//! `malformed_layer_marker_warns_and_uses_prior_z_per_adr_0051` for the
//! pinning case.

#![warn(missing_docs)]
#![warn(unused_imports)]

use std::collections::{BTreeSet, HashMap};

use slicer_ir::ConfigView;
use slicer_ir::{ConfigValue, ExtrusionRole, GCodeCommand};
use slicer_sdk::error::ModuleError;
use slicer_sdk::postpass_builders::{GcodeMoveCmd, GcodeOutputBuilder};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::PostpassModule;

/// Machine-gcode-emit GCodePostProcess module.
pub struct MachineGcodeEmit;

/// Legacy placeholder names that canonical accepts as aliases of a current
/// config key.
///
/// Ported from canonical `GCode::update_placeholder_parser_with_variant_params`,
/// which sets `first_layer_temperature` unconditionally under the comment
/// "first_layer_temperature is a legacy alias of nozzle_temperature_initial_layer".
/// Applied *after* the `config.keys()` sweep, so a real config key of the same
/// name would win if one ever appeared. These are not manifest keys.
const PLACEHOLDER_ALIASES: &[(&str, &str)] = &[
    (
        "first_layer_temperature",
        "nozzle_temperature_initial_layer",
    ),
    // Canonical `GCode::_do_export` publishes `temperature` as the
    // `nozzle_temperature` vector and `first_layer_temperature` as
    // `nozzle_temperature_initial_layer`.
    ("temperature", "nozzle_temperature"),
];

/// Raw adaptive bed-mesh config keys owned by this module.
///
/// Canonical `GCode::_do_export` reads these inputs to derive the adaptive mesh
/// placeholders but never exposes the raw keys themselves; the generic
/// `config.keys()` placeholder sweep therefore skips them so a template cannot
/// resolve `[bed_mesh_min]` / `[bed_mesh_max]` / `[bed_mesh_probe_distance]` /
/// `[adaptive_bed_mesh_margin]`.
const BED_MESH_RAW_KEYS: &[&str] = &[
    "bed_mesh_min",
    "bed_mesh_max",
    "bed_mesh_probe_distance",
    "adaptive_bed_mesh_margin",
];

/// Canonical `PrintConfig.cpp` `init_fff_params` defaults for the bed-mesh
/// point inputs (`coPoint`), used when a minimal `ConfigView::from_map` fixture
/// omits the declared keys.
const DEFAULT_BED_MESH_MIN: [f64; 2] = [-99999.0, -99999.0];
const DEFAULT_BED_MESH_MAX: [f64; 2] = [99999.0, 99999.0];
const DEFAULT_BED_MESH_PROBE_DISTANCE: [f64; 2] = [50.0, 50.0];

/// Config keys declared with `vector_scope = "tool"` in
/// `machine-gcode-emit.toml`; exposed as `[key[i]]` / scalar `[key]`
/// placeholders (index 0) plus per-tool emission gates.
const TOOL_VECTOR_KEYS: &[&str] = &[
    "nozzle_temperature",
    "nozzle_temperature_initial_layer",
    "chamber_temperature",
    "chamber_minimal_temperature",
    "temperature_vitrification",
    "activate_chamber_temp_control",
    "activate_air_filtration",
    "activate_air_filtration_during_print",
    "activate_air_filtration_on_completion",
    "during_print_exhaust_fan_speed",
    "complete_print_exhaust_fan_speed",
    "filament_cooling_before_tower",
    "filament_flush_temp_fast",
];

/// Injection sites recognized by the registry.
///
/// The three layer-scoped sites resolve `layer_num`, `layer_z` and
/// `max_layer_z` against the layer boundary they follow; `PrintEnd` resolves
/// them against the final layer context; `PrintStart` has no layer context,
/// so a layer variable there passes through verbatim (with one warning).
enum InjectionSite {
    /// Ahead of every command, including the M73 progress pair and the
    /// ExtrusionMode declaration.
    PrintStart,
    /// Immediately after the layer marker triple, first of the three.
    BeforeLayerChange,
    /// Between before-layer-change and layer-change.
    TimeLapse,
    /// Immediately after the layer marker triple, last of the three.
    LayerChange,
    /// Immediately before a toolchange, first of the two pre-toolchange points.
    FilamentEnd,
    /// Immediately before a toolchange, after `FilamentEnd`.
    FilamentChange,
    /// Immediately after a toolchange.
    FilamentStart,
    /// Immediately before each by-object `;OBJECT:` marker after the first,
    /// after the automatic bed and nozzle temperature lines (canonical
    /// `GCode::_do_export`'s `finished_objects > 0` block).
    ByObjectTransition,
    /// Immediately before each `;TYPE:` extrusion-role marker.
    ExtrusionRoleChange,
    /// After the last command (ahead of the host's CONFIG_BLOCK, which is not
    /// part of this stream).
    PrintEnd,
}

impl InjectionSite {
    /// Stable contract name used in diagnostics.
    fn name(&self) -> &'static str {
        match self {
            Self::PrintStart => "PrintStart",
            Self::BeforeLayerChange => "BeforeLayerChange",
            Self::TimeLapse => "TimeLapse",
            Self::LayerChange => "LayerChange",
            Self::FilamentEnd => "FilamentEnd",
            Self::FilamentChange => "FilamentChange",
            Self::FilamentStart => "FilamentStart",
            Self::ExtrusionRoleChange => "ExtrusionRoleChange",
            Self::ByObjectTransition => "ByObjectTransition",
            Self::PrintEnd => "PrintEnd",
        }
    }
}

/// One registry entry: the config key that supplies the template and the site
/// it is spliced at.
struct InjectionPoint {
    config_key: &'static str,
    site: InjectionSite,
}

/// Closed registry of custom-G-code injection points, in declaration order.
///
/// Declaration order is the emission precedence: `machine_start_gcode`
/// prepends, the three layer-scoped points splice after each layer's marker
/// triple in the order listed here, the filament points bracket each
/// `ToolChange`, `printing_by_object_gcode` splices before every by-object
/// `;OBJECT:` marker after the first, and `machine_end_gcode` appends.
const INJECTION_POINTS: &[InjectionPoint] = &[
    InjectionPoint {
        config_key: "machine_start_gcode",
        site: InjectionSite::PrintStart,
    },
    InjectionPoint {
        config_key: "before_layer_change_gcode",
        site: InjectionSite::BeforeLayerChange,
    },
    InjectionPoint {
        config_key: "time_lapse_gcode",
        site: InjectionSite::TimeLapse,
    },
    InjectionPoint {
        config_key: "layer_change_gcode",
        site: InjectionSite::LayerChange,
    },
    InjectionPoint {
        config_key: "filament_end_gcode",
        site: InjectionSite::FilamentEnd,
    },
    InjectionPoint {
        config_key: "change_filament_gcode",
        site: InjectionSite::FilamentChange,
    },
    InjectionPoint {
        config_key: "filament_start_gcode",
        site: InjectionSite::FilamentStart,
    },
    InjectionPoint {
        config_key: "change_extrusion_role_gcode",
        site: InjectionSite::ExtrusionRoleChange,
    },
    InjectionPoint {
        config_key: "filament_change_extrusion_role_gcode",
        site: InjectionSite::ExtrusionRoleChange,
    },
    InjectionPoint {
        config_key: "process_change_extrusion_role_gcode",
        site: InjectionSite::ExtrusionRoleChange,
    },
    InjectionPoint {
        config_key: "printing_by_object_gcode",
        site: InjectionSite::ByObjectTransition,
    },
    InjectionPoint {
        config_key: "machine_end_gcode",
        site: InjectionSite::PrintEnd,
    },
];

/// Per-layer substitution context carried across the command walk.
///
/// `layer_num` is 1-based: the Nth `;LAYER_CHANGE` marker opens layer N.
/// `layer_z` / `max_layer_z` hold the verbatim text after `;Z:` — never a
/// re-rendered float — and `max_layer_z` is the running maximum over layers
/// seen so far, inclusive of the current one.
struct LayerContext {
    layer_num: u32,
    layer_z: String,
    max_layer_z: String,
}

/// Values available while processing one `ToolChange` command.
struct ToolChangeContext {
    previous_extruder: String,
    next_extruder: String,
    toolchange_count: u32,
}

/// Values available while processing one `;TYPE:` marker.
struct ExtrusionRoleContext {
    current_role: String,
    last_role: String,
}

/// Diagnostic identifier for a `;LAYER_CHANGE` marker not followed by a `;Z:`
/// marker within two commands. Distinct from the push-failure codes 1-11 and
/// 13 used below; surfaced in the warning text, not as a fatal error.
const ERR_MALFORMED_LAYER_MARKER: u32 = 12;

#[slicer_module]
impl PostpassModule for MachineGcodeEmit {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Validate the four typed bed-mesh inputs at construction so malformed
        // point lists / margins reject before the post-pass runs (the shared
        // resolver validates manifest bounds/types; this enforces the
        // two-element shape the resolver's float-list arm leaves to consumers).
        let _ = parse_bed_mesh_inputs(config)?;
        Ok(Self)
    }

    fn run_gcode_postprocess(
        &self,
        commands: &[GCodeCommand],
        output: &mut GcodeOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Step 1: Read the nozzle temperature scalar. `nozzle_temperature_initial_layer`
        // is declared `int` in this module's manifest, so an always-resolved view
        // holds it; a missing or wrong-typed value is a config defect, not a
        // 200 °C fallback.
        let nozzle_temp: i64 = config.require_int("nozzle_temperature_initial_layer")?;

        // Tools that actually print in this stream (canonical
        // `m_writer.extruders()`): a tool is used when a `Move` executes while
        // it is live. A unit-test fixture with no `Move` commands falls back to
        // the host-computed tool set `0..tool_count()`, matching canonical's
        // single-extruder default when the writer has not been primed.
        let tool_count = slicer_sdk::host::tool_count();
        let used_tools = used_tools_from_commands(commands, tool_count);

        // Canonical bed-plate selection (`GCode.cpp` `GCode::_print_first_layer_bed_temperature`
        // / `GCode::process_layer`): derive the initial-layer and other-layers
        // bed temperatures from `curr_bed_type`, `bed_temperature_formula`, and
        // the active plate's `*_plate_temp[_initial_layer]` vectors over the tools
        // the command stream actually uses. The legacy scalar
        // `bed_temperature_initial_layer_single` is the fallback only for
        // minimal standalone `ConfigView::from_map` fixtures without plate keys.
        let plate_bed_type = match config.get("curr_bed_type") {
            Some(ConfigValue::String(name)) => slicer_ir::bed_temp::BedType::parse_config_str(name),
            _ => None,
        };
        let plate_bed_selection = plate_bed_type
            .filter(|bed_type| config.get(bed_type.initial_layer_temp_key()).is_some());
        let (bed_temp, other_layer_bed_temp, plate_present) =
            if let Some(bed_type) = plate_bed_selection {
                let formula = match config.get("bed_temperature_formula") {
                    Some(ConfigValue::String(name)) => {
                        slicer_ir::bed_temp::BedTempFormula::parse_config_str(name)
                            .unwrap_or(slicer_ir::bed_temp::BedTempFormula::HighestTemp)
                    }
                    _ => slicer_ir::bed_temp::BedTempFormula::HighestTemp,
                };
                let stream_tools = collect_stream_tools(commands);
                let initial = slicer_ir::bed_temp::select_bed_temperature(
                    formula,
                    stream_tools.first_layer_used_tools.iter().copied(),
                    stream_tools.first_extruder_id,
                    |tool| tool_config_int(config, tool, bed_type.initial_layer_temp_key()),
                )
                .unwrap_or(0);
                let other = slicer_ir::bed_temp::select_bed_temperature(
                    formula,
                    stream_tools.other_layer_used_tools.iter().copied(),
                    stream_tools.first_extruder_id,
                    |tool| tool_config_int(config, tool, bed_type.temp_key()),
                )
                .unwrap_or(0);
                (initial, other, true)
            } else {
                let legacy = config.require_int("bed_temperature_initial_layer_single")?;
                (legacy, legacy, false)
            };

        // `gcode_flavor` is host-owned with no module default; an absent value
        // means Marlin, matching `run_slice_shared`'s fallback. Only Klipper
        // (bed start-sync gate and adaptive bed-mesh probe floor) and
        // RepRapFirmware (`G10` spelling and `include_g10`) change behaviour
        // here.
        let flavor = match config.get("gcode_flavor") {
            Some(ConfigValue::String(s)) => match s.as_str() {
                "klipper" => FlavorClass::Klipper,
                "reprapfirmware" => FlavorClass::RepRapFirmware,
                _ => FlavorClass::Other,
            },
            _ => FlavorClass::Other,
        };

        // Step 2: Build the base substitution lookup.
        let mut base_lookup: HashMap<String, String> = HashMap::new();
        base_lookup.insert(
            "bed_temperature_initial_layer_single".to_string(),
            bed_temp.to_string(),
        );
        base_lookup.insert(
            "nozzle_temperature_initial_layer".to_string(),
            nozzle_temp.to_string(),
        );
        if plate_present {
            if let Some(bed_type) = plate_bed_selection {
                if let Some(initial) = tool_config_int(config, 0, bed_type.initial_layer_temp_key())
                {
                    base_lookup.insert(
                        "bed_temperature_initial_layer".to_string(),
                        initial.to_string(),
                    );
                    // Canonical `GCode::_do_export`: `first_layer_bed_temperature`
                    // is the legacy alias of `bed_temperature_initial_layer`.
                    base_lookup.insert(
                        "first_layer_bed_temperature".to_string(),
                        initial.to_string(),
                    );
                }
                if let Some(other) = tool_config_int(config, 0, bed_type.temp_key()) {
                    base_lookup.insert("bed_temperature".to_string(), other.to_string());
                }
            }
        }
        // Canonical `GCode::_do_export` adaptive bed-mesh placeholders: derive
        // bounds, probe counts, and interpolation algorithm from the XY bounds
        // of every `Move` carrying both coordinates, then publish the derived
        // scalars in the module site-variable map. Raw inputs stay raw config
        // values and are never published (see `BED_MESH_RAW_KEYS`).
        let bed_mesh_inputs = parse_bed_mesh_inputs(config)?;
        let bed_mesh = compute_adaptive_bed_mesh(
            &bed_mesh_inputs,
            commands,
            matches!(flavor, FlavorClass::Klipper),
        );
        base_lookup.insert(
            "adaptive_bed_mesh_min_x".to_string(),
            format_bed_mesh_scalar(bed_mesh.min[0]),
        );
        base_lookup.insert(
            "adaptive_bed_mesh_min_y".to_string(),
            format_bed_mesh_scalar(bed_mesh.min[1]),
        );
        base_lookup.insert(
            "adaptive_bed_mesh_max_x".to_string(),
            format_bed_mesh_scalar(bed_mesh.max[0]),
        );
        base_lookup.insert(
            "adaptive_bed_mesh_max_y".to_string(),
            format_bed_mesh_scalar(bed_mesh.max[1]),
        );
        base_lookup.insert(
            "bed_mesh_probe_count_x".to_string(),
            bed_mesh.probe_count[0].to_string(),
        );
        base_lookup.insert(
            "bed_mesh_probe_count_y".to_string(),
            bed_mesh.probe_count[1].to_string(),
        );
        base_lookup.insert("bed_mesh_algo".to_string(), bed_mesh.algo.to_string());
        // Also include all other string/int/float keys from config for completeness.
        for key in config.keys() {
            if base_lookup.contains_key(&key) || BED_MESH_RAW_KEYS.contains(&key.as_str()) {
                continue;
            }
            let val_str = match config.get(&key).and_then(format_placeholder_value) {
                Some(s) => s,
                None => continue,
            };
            base_lookup.insert(key, val_str);
        }
        // Vector-indexed `[key[i]]` substitution seam plus scalar `[key]`
        // values read from index 0 (canonical `GCode::_do_export` publishes
        // these vectors to the placeholder parser).
        let vector_lookup = build_vector_lookup(config);
        for (key, values) in &vector_lookup {
            if let Some(first) = values.first() {
                base_lookup.insert(key.clone(), first.clone());
            }
        }
        // Canonical `GCode::update_placeholder_parser_with_variant_params`:
        // singular `[long_retraction_when_cut]` is the active tool's `1`/`0`
        // (inserted per site in `site_lookup`), while plural
        // `[long_retractions_when_cut]` is the full comma-separated vector.
        if let Some(values) = vector_lookup.get("long_retractions_when_cut") {
            base_lookup.insert("long_retractions_when_cut".to_string(), values.join(","));
        }
        // Canonical `GCode::update_placeholder_parser_with_variant_params`:
        // plural `[retraction_distances_when_cut]` / `_ec` are the full
        // comma-separated per-tool vectors; singular spellings are inserted per
        // site in `site_lookup` from the active tool.
        for key in [
            "retraction_distances_when_cut",
            "retraction_distances_when_ec",
        ] {
            if let Some(values) = vector_lookup.get(key) {
                base_lookup.insert(key.to_string(), values.join(","));
            }
        }
        // Canonical `GCode::_do_export` derived scalars over the used tools:
        // `overall_chamber_temperature` is the max `chamber_temperature`
        // (initial 0) and `min_vitrification_temperature` is the min
        // `temperature_vitrification` (initial `INT_MAX`).
        let overall_chamber_temperature = used_tools
            .iter()
            .map(|&tool| tool_config_i64(config, tool, "chamber_temperature").unwrap_or(0))
            .max()
            .unwrap_or(0);
        base_lookup.insert(
            "overall_chamber_temperature".to_string(),
            overall_chamber_temperature.to_string(),
        );
        let min_vitrification_temperature = used_tools
            .iter()
            .filter_map(|&tool| tool_config_i64(config, tool, "temperature_vitrification"))
            .min()
            .unwrap_or(i32::MAX as i64);
        base_lookup.insert(
            "min_vitrification_temperature".to_string(),
            min_vitrification_temperature.to_string(),
        );
        // Canonical fallbacks (`PrintConfig.cpp` tooltips; the `GCode.cpp`
        // toolchange/placeholder builders): a zero flush temperature means the
        // upper bound of the recommended nozzle temperature range, and a zero
        // flush volumetric speed means the filament's maximum volumetric speed.
        // Only the substitution lookup uses the effective value; CONFIG_BLOCK
        // still publishes the raw zero, matching canonical.
        let flush_temp_zero = config
            .get("filament_flush_temp")
            .and_then(format_placeholder_value)
            .is_some_and(|value| placeholder_is_zero(&value));
        if flush_temp_zero {
            if let Some(high) = config
                .get("nozzle_temperature_range_high")
                .and_then(format_placeholder_value)
                .filter(|value| !placeholder_is_zero(value))
            {
                base_lookup.insert("filament_flush_temp".to_string(), high);
            }
        }
        let flush_speed_zero = config
            .get("filament_flush_volumetric_speed")
            .and_then(format_placeholder_value)
            .is_some_and(|value| placeholder_is_zero(&value));
        if flush_speed_zero {
            if let Some(max) = config
                .get("filament_max_volumetric_speed")
                .and_then(format_placeholder_value)
                .filter(|value| !placeholder_is_zero(value))
            {
                base_lookup.insert("filament_flush_volumetric_speed".to_string(), max);
            }
        }
        // Legacy aliases resolve only where the sweep above left a gap.
        for (alias, target) in PLACEHOLDER_ALIASES {
            if base_lookup.contains_key(*alias) {
                continue;
            }
            if let Some(val) = base_lookup.get(*target).cloned() {
                base_lookup.insert((*alias).to_string(), val);
            }
        }

        // Step 3: Fetch every template through the registry, in declaration
        // order. Empty or absent templates are skipped at their site.
        let templates: Vec<Option<String>> = INJECTION_POINTS
            .iter()
            .map(|point| {
                let configured = config.get(point.config_key);
                match configured {
                    Some(ConfigValue::String(s)) if !s.is_empty() => Some(s.clone()),
                    _ => None,
                }
            })
            .collect();
        // `printer_structure` gates time-lapse injection, matching canonical
        // `GCode::process_layer`'s `need_insert_timelapse_gcode_for_traditional`
        // (`(is_i3_printer && !m_spiral_vase) || is_multi_extruder`). Suppression
        // is applied to the template itself, so every emission site observes it.
        //
        // Two recorded divergences from canonical, documented on the
        // ticket-27 rows of `docs/DEVIATION_LOG.md`:
        //  - `undefine` (the default) does **not** suppress here; canonical
        //    injects nothing on an undefined single-extruder machine. This port
        //    had no structure gate at all, and setting `time_lapse_gcode` has
        //    always been sufficient to get injection; suppressing at the default
        //    would silently drop output for every existing user.
        //  - `is_multi_extruder` is `nozzle_diameter.size() > 1` in canonical
        //    (`Print::extruder_count` / `GCode::process_layer`). ADR-0075 closes
        //    `DEV-168` clause (c): the host now answers the extruder count
        //    through `host-services.extruder-count`, so this reads the real
        //    machine instead of inferring it from toolchanges in the stream.
        // The `!m_spiral_vase` clause is wired (packet 25): an i3 printer in
        // spiral mode suppresses traditional time-lapse injection, while a
        // multi-extruder machine still injects.
        let multi_tool = slicer_sdk::host::extruder_count() > 1;
        let spiral_mode = config.get_bool("spiral_mode").unwrap_or(false);
        let is_i3 = matches!(
            config.get("printer_structure"),
            Some(ConfigValue::String(s)) if s == "i3"
        );
        let structure_suppresses_timelapse = (!multi_tool
            && (is_i3 && spiral_mode
                || matches!(
                    config.get("printer_structure"),
                    Some(ConfigValue::String(s))
                        if matches!(s.as_str(), "corexy" | "hbot" | "delta")
                )))
            || (config.get_bool("enable_prime_tower").unwrap_or(false)
                && matches!(
                    config.get("timelapse_type"),
                    Some(ConfigValue::String(s)) if matches!(s.as_str(), "smooth" | "1")
                ));
        let single_extruder_multi_material = config
            .get_bool("single_extruder_multi_material")
            .unwrap_or(true);
        // Canonical `WipeTower2::wait_for_temp_enabled`:
        // `wait_for_temp_on_wipe_tower && !single_extruder_multi_material`.
        let wait_for_temp_on_wipe_tower = config
            .get_bool("wait_for_temp_on_wipe_tower")
            .unwrap_or(false)
            && !single_extruder_multi_material;
        let enable_tower_interface_features = config
            .get_bool("enable_tower_interface_features")
            .unwrap_or(false);
        let cooldown_during_tower = config
            .get_bool("enable_tower_interface_cooldown_during_tower")
            .unwrap_or(false);
        // Maximal wipe-tower runs: packet 03 hosts the per-run interface
        // temperature and cooling sequence on this module's per-tool thermal
        // seam (re-seamed off a separate prime-tower-interface module).
        let wipe_tower_runs = scan_wipe_tower_runs(commands);
        let run_starts: HashMap<usize, usize> = wipe_tower_runs
            .iter()
            .enumerate()
            .map(|(run_index, run)| (run.start, run_index))
            .collect();
        let run_ends: HashMap<usize, usize> = wipe_tower_runs
            .iter()
            .enumerate()
            .map(|(run_index, run)| (run.end, run_index))
            .collect();
        // Canonical `GCode.cpp::WipeTowerIntegration::append_tcr` zeroes the
        // whole `filament_cooling_before_tower` vector on contact/first-layer
        // toolchanges; the zeroed copy backs both the scalar (`site_lookup`)
        // and `[filament_cooling_before_tower[i]]` spellings.
        let mut zeroed_cooling_vector = vector_lookup.clone();
        zeroed_cooling_vector.insert(
            "filament_cooling_before_tower".to_string(),
            vec!["0".to_string(); tool_count.max(1) as usize],
        );
        let templates: Vec<Option<String>> = if structure_suppresses_timelapse {
            INJECTION_POINTS
                .iter()
                .zip(templates)
                .map(|(point, template)| match &point.site {
                    InjectionSite::TimeLapse => None,
                    _ => template,
                })
                .collect()
        } else {
            templates
        };
        // `manual_filament_change` skips the first `change_filament_gcode`
        // injection, matching canonical `GCode.cpp`'s toolchange path
        // (`m_toolchange_count == 1`). Wayfinder ticket 50 (P43): manual
        // multi-material printing drives the swap via M600/PAUSE, so the
        // custom filament-change template is omitted at the first toolchange
        // only — later toolchanges still inject. Default false injects
        // everywhere, as before.
        let manual_filament_change = matches!(
            config.get("manual_filament_change"),
            Some(ConfigValue::Bool(true))
        );
        // Unresolved [key]s gathered per site, so one aggregated warning at
        // the end can name every contributing site. An unresolved key is
        // **not** a slice error: a module's `ConfigView` is scoped to its own
        // manifest, so "unknown to machine-gcode-emit" is not "unknown to the
        // slicer" — a template may legitimately name a key owned by a module
        // that is not loaded in this pipeline. Aborting would break
        // composition; the key passes through verbatim instead.
        let mut unresolved_per_site: Vec<BTreeSet<String>> =
            INJECTION_POINTS.iter().map(|_| BTreeSet::new()).collect();
        let layer_change_label = INJECTION_POINTS
            .iter()
            .find(|point| matches!(&point.site, &InjectionSite::LayerChange))
            .map(injection_point_label)
            .expect("the injection registry must contain LayerChange");

        // By-object transition state (canonical `GCode::_do_export`'s
        // `finished_objects > 0` block, packet
        // orca-feature-gaps_59_inter-object-block-completeness).
        //
        // `multi_extruder` is the port's analogue of canonical
        // `GCodeWriter::set_extruders`' `multiple_extruders` (max used
        // extruder id > 0): any toolchange touching a tool other than 0.
        let multi_extruder = commands.iter().any(
            |cmd| matches!(cmd, GCodeCommand::ToolChange { from, to, .. } if *from > 0 || *to > 0),
        );
        let is_rrf = matches!(flavor, FlavorClass::RepRapFirmware);
        // SEMM unload/cooling/park/load choreography: gated on
        // `enable_prime_tower && single_extruder_multi_material &&
        // enable_filament_ramming` (`WipeTower2::tool_change`).
        let semm_choreography = SemmChoreography::from_config(config, flavor);
        let semm_toolchanges: HashMap<usize, (u32, u32)> =
            if config.get_bool("enable_prime_tower").unwrap_or(false)
                && single_extruder_multi_material
                && config.get_bool("enable_filament_ramming").unwrap_or(true)
            {
                wipe_tower_runs
                    .iter()
                    .filter_map(|run| {
                        run.toolchange_index
                            .map(|index| (index, (run.from_tool, run.tool)))
                    })
                    .collect()
            } else {
                HashMap::new()
            };
        // Bed writer state. Canonical `GCode::_do_export` syncs it through the
        // start-time `_print_first_layer_bed_temperature` call only when
        // `gcode_flavor != gcfKlipper`; under Klipper it stays at the
        // `GCodeWriter` constructor value 0. The start template is not parsed
        // (canonical's template-`S` adoption is inside `#if 0`).
        let mut last_bed_temperature: i64 = if matches!(flavor, FlavorClass::Klipper) {
            0
        } else {
            bed_temp
        };
        // Number of `;OBJECT:` markers walked so far. `current_object_idx` is
        // canonical persistent parser state: 0 from export start, then
        // `finished_objects` from each transition onward.
        let mut object_markers = 0u32;
        // `;LAYER_CHANGE`s walked since the latest `;OBJECT:` marker.
        let mut instance_layer_changes = 0u32;
        // The tool live at the current command: the `to` of the last
        // `ToolChange` walked, initially 0.
        let mut current_tool = 0u32;

        // Chamber / exhaust gates are reduced over the used tools, matching
        // canonical `GCode::_do_export`'s `m_writer.extruders()` loops.
        let activate_chamber_temp_control_any = used_tools.iter().any(|&tool| {
            tool_config_bool(config, tool, "activate_chamber_temp_control").unwrap_or(false)
        });
        let max_chamber_temp = overall_chamber_temperature;
        let auxiliary_fan = matches!(config.get("auxiliary_fan"), Some(ConfigValue::Bool(true)));

        // Step 4: PrintStart. Canonical `GCode::_do_export` resolves
        // `machine_start_gcode` first, writes the optional first-layer bed wait
        // (M190) for non-Klipper flavors when the template does not already set
        // a bed temperature, writes the optional chamber set (M191) when the
        // template does not already set one, writes the resolved start G-code,
        // then writes the optional during-print exhaust fan (M106 P3).
        let start_idx = INJECTION_POINTS
            .iter()
            .position(|point| matches!(point.site, InjectionSite::PrintStart))
            .expect("the injection registry must contain PrintStart");
        let rendered_start = match &templates[start_idx] {
            Some(template) => {
                let lookup = site_lookup(
                    config,
                    &base_lookup,
                    &InjectionSite::PrintStart,
                    None,
                    None,
                    None,
                    0,
                    0,
                );
                let (resolved, unresolved) =
                    substitute_placeholders(template, &lookup, &vector_lookup);
                unresolved_per_site[start_idx].extend(unresolved);
                resolved
            }
            None => String::new(),
        };
        if plate_present
            && !matches!(flavor, FlavorClass::Klipper)
            && !custom_gcode_sets_temperature(&rendered_start, 140, 190, false)
        {
            output
                .push_raw(format!(
                    "M190 S{bed_temp} ; set bed temperature and wait for it to be reached"
                ))
                .map_err(|e| ModuleError::fatal(1, format!("push_raw start bed: {e}")))?;
        }
        if activate_chamber_temp_control_any
            && max_chamber_temp > 0
            && !custom_gcode_sets_temperature(&rendered_start, 141, 191, false)
        {
            if auxiliary_fan {
                output.push_raw("M106 P2 S255 ".to_string()).map_err(|e| {
                    ModuleError::fatal(1, format!("push_raw start chamber fan: {e}"))
                })?;
            }
            output
                .push_raw(format!(
                    "M191 S{max_chamber_temp} ;set chamber_temperature and wait for it to be reached"
                ))
                .map_err(|e| ModuleError::fatal(1, format!("push_raw start chamber: {e}")))?;
            if auxiliary_fan {
                output.push_raw("M106 P2 S0 ".to_string()).map_err(|e| {
                    ModuleError::fatal(1, format!("push_raw start chamber fan: {e}"))
                })?;
            }
        }
        if !rendered_start.trim().is_empty() {
            output
                .push_raw(rendered_start)
                .map_err(|e| ModuleError::fatal(1, format!("push_raw start: {e}")))?;
        }
        if let Some(line) = exhaust_fan_line(
            config,
            &used_tools,
            "activate_air_filtration_during_print",
            "during_print_exhaust_fan_speed",
        ) {
            output
                .push_raw(line)
                .map_err(|e| ModuleError::fatal(1, format!("push_raw start exhaust: {e}")))?;
        }

        // Step 5: Single forward walk over the input stream. Every command is
        // re-emitted unchanged; toolchange points splice around each
        // `ToolChange`, and at each `;LAYER_CHANGE` the layer context is
        // updated from the marker triple before the three layer-scoped points
        // splice immediately after the `;HEIGHT:` marker, in declaration
        // order.
        let mut ctx = LayerContext {
            layer_num: 0,
            layer_z: String::new(),
            max_layer_z: String::new(),
        };
        // Running absolute-E position mirroring the serializer's accumulator so
        // synthesized `Move` commands carry correct absolute anchors.
        let mut e_position: f64 = 0.0;
        let mut toolchange_count = 0u32;
        let mut last_extrusion_role = String::new();
        // Deferred blocking temperature wait for `wait_for_temp_on_wipe_tower`:
        // set by the non-blocking pre-Tx raise, consumed immediately before
        // the first wipe-tower extrusion of that tool change.
        let mut pending_tower_wait: Option<(u32, f32)> = None;
        let mut i = 0usize;
        while i < commands.len() {
            // By-object transition: every `;OBJECT:` marker after the first
            // gets canonical's bed, nozzle and `printing_by_object_gcode`
            // spliced immediately before it, then the marker is re-emitted by
            // the shared `reemit_command` below.
            if matches!(&commands[i], GCodeCommand::Raw { text } if text.starts_with(";OBJECT:")) {
                object_markers += 1;
                instance_layer_changes = 0;
                if object_markers >= 2 {
                    let current_object_idx = object_markers - 1;
                    for (idx, point) in INJECTION_POINTS.iter().enumerate() {
                        if !matches!(&point.site, &InjectionSite::ByObjectTransition) {
                            continue;
                        }
                        // Canonical resolves the template before the
                        // temperature writers, which scan the resolved text.
                        let resolved = match &templates[idx] {
                            Some(template) => {
                                let lookup = site_lookup(
                                    config,
                                    &base_lookup,
                                    &point.site,
                                    Some(&ctx),
                                    None,
                                    None,
                                    current_object_idx,
                                    current_tool,
                                );
                                let (resolved, unresolved) =
                                    substitute_placeholders(template, &lookup, &vector_lookup);
                                unresolved_per_site[idx].extend(unresolved);
                                resolved
                            }
                            None => String::new(),
                        };
                        // `GCode::_print_first_layer_bed_temperature(..., wait =
                        // false)`: writer state always syncs; the line is written
                        // only when the template sets no bed temperature and
                        // `GCodeWriter::set_bed_temperature`'s equality de-dupe
                        // does not suppress it.
                        let template_sets_bed =
                            custom_gcode_sets_temperature(&resolved, 140, 190, false);
                        if !template_sets_bed && last_bed_temperature != bed_temp {
                            output
                                .push_raw(format!("M140 S{bed_temp} ; set bed temperature"))
                                .map_err(|e| {
                                    ModuleError::fatal(
                                        13,
                                        format!("push_raw {} bed: {e}", point.config_key),
                                    )
                                })?;
                        }
                        last_bed_temperature = bed_temp;
                        // `GCode::_print_first_layer_extruder_temperatures(...,
                        // wait = false)` + `GCodeWriter::set_temperature`: no
                        // de-dupe; the tool is printed only when the stream
                        // uses more than one extruder.
                        let template_sets_nozzle =
                            custom_gcode_sets_temperature(&resolved, 104, 109, is_rrf);
                        if !template_sets_nozzle && nozzle_temp > 0 {
                            let line = match (is_rrf, multi_extruder) {
                                (false, false) => {
                                    format!("M104 S{nozzle_temp} ; set nozzle temperature")
                                }
                                (false, true) => format!(
                                    "M104 S{nozzle_temp} T{current_tool} ; set nozzle temperature"
                                ),
                                (true, false) => {
                                    format!("G10 S{nozzle_temp} ; set nozzle temperature")
                                }
                                (true, true) => format!(
                                    "G10 S{nozzle_temp} P{current_tool} ; set nozzle temperature"
                                ),
                            };
                            output.push_raw(line).map_err(|e| {
                                ModuleError::fatal(
                                    13,
                                    format!("push_raw {} nozzle: {e}", point.config_key),
                                )
                            })?;
                        }
                        if !resolved.trim().is_empty() {
                            output.push_raw(resolved).map_err(|e| {
                                ModuleError::fatal(
                                    13,
                                    format!("push_raw {}: {e}", point.config_key),
                                )
                            })?;
                        }
                    }
                }
            }
            let current_object_idx = object_markers.saturating_sub(1);

            let toolchange = match &commands[i] {
                GCodeCommand::ToolChange { from, to, .. } => {
                    toolchange_count += 1;
                    current_tool = *to;
                    Some(ToolChangeContext {
                        previous_extruder: from.to_string(),
                        next_extruder: to.to_string(),
                        toolchange_count,
                    })
                }
                _ => None,
            };

            if let Some(&(old_tool, _new_tool)) = semm_toolchanges.get(&i) {
                semm_choreography.emit_unload(output, config, old_tool, &mut e_position)?;
            }

            if let Some(toolchange) = toolchange.as_ref() {
                for (idx, point) in INJECTION_POINTS.iter().enumerate() {
                    if matches!(
                        &point.site,
                        &InjectionSite::FilamentEnd | &InjectionSite::FilamentChange
                    ) {
                        // First-toolchange `change_filament_gcode` is skipped
                        // under `manual_filament_change` (see above); the
                        // count is 1-based, matching canonical's
                        // `m_toolchange_count == 1`.
                        if manual_filament_change
                            && toolchange.toolchange_count == 1
                            && matches!(&point.site, &InjectionSite::FilamentChange)
                        {
                            continue;
                        }
                        if let Some(template) = &templates[idx] {
                            let active_tool = match &point.site {
                                InjectionSite::FilamentEnd => toolchange
                                    .previous_extruder
                                    .parse::<u32>()
                                    .unwrap_or(current_tool),
                                _ => toolchange
                                    .next_extruder
                                    .parse::<u32>()
                                    .unwrap_or(current_tool),
                            };
                            let lookup = site_lookup(
                                config,
                                &base_lookup,
                                &point.site,
                                Some(&ctx),
                                Some(toolchange),
                                None,
                                current_object_idx,
                                active_tool,
                            );
                            let cooling_zeroed =
                                matches!(&point.site, &InjectionSite::FilamentChange)
                                    && (ctx.layer_num <= 1 || enable_tower_interface_features);
                            let active_vector_lookup = if cooling_zeroed {
                                &zeroed_cooling_vector
                            } else {
                                &vector_lookup
                            };
                            let (resolved, unresolved) =
                                substitute_placeholders(template, &lookup, active_vector_lookup);
                            unresolved_per_site[idx].extend(unresolved);
                            if !resolved.trim().is_empty() {
                                output.push_raw(resolved).map_err(|e| {
                                    ModuleError::fatal(
                                        13,
                                        format!("push_raw {}: {e}", point.config_key),
                                    )
                                })?;
                            }
                        }
                    }
                }
            }

            let extrusion_role = match &commands[i] {
                GCodeCommand::Raw { text } => {
                    text.strip_prefix(";TYPE:")
                        .map(|current_role| ExtrusionRoleContext {
                            current_role: current_role.to_string(),
                            last_role: last_extrusion_role.clone(),
                        })
                }
                _ => None,
            };

            if let Some(extrusion_role) = extrusion_role.as_ref() {
                for (idx, point) in INJECTION_POINTS.iter().enumerate() {
                    if matches!(&point.site, &InjectionSite::ExtrusionRoleChange) {
                        if let Some(template) = &templates[idx] {
                            let lookup = site_lookup(
                                config,
                                &base_lookup,
                                &point.site,
                                Some(&ctx),
                                None,
                                Some(extrusion_role),
                                current_object_idx,
                                current_tool,
                            );
                            let (resolved, unresolved) =
                                substitute_placeholders(template, &lookup, &vector_lookup);
                            unresolved_per_site[idx].extend(unresolved);
                            if !resolved.trim().is_empty() {
                                output.push_raw(resolved).map_err(|e| {
                                    ModuleError::fatal(
                                        13,
                                        format!("push_raw {}: {e}", point.config_key),
                                    )
                                })?;
                            }
                        }
                    }
                }
            }

            if wait_for_temp_on_wipe_tower {
                if let GCodeCommand::ToolChange { to, .. } = &commands[i] {
                    let on_first_layer = ctx.layer_num <= 1;
                    let target = wait_target_temperature(config, *to, on_first_layer);
                    if target > 0 {
                        let celsius = target as f32;
                        output.push_temperature(*to, celsius, false).map_err(|e| {
                            ModuleError::fatal(
                                14,
                                format!("push_temperature wait-for-temp preheat: {e}"),
                            )
                        })?;
                        pending_tower_wait = Some((*to, celsius));
                    } else {
                        pending_tower_wait = None;
                    }
                } else if let Some((tool, celsius)) = pending_tower_wait {
                    if matches!(
                        &commands[i],
                        GCodeCommand::Move { role, .. }
                            if matches!(role, ExtrusionRole::WipeTower | ExtrusionRole::PrimeTower)
                    ) {
                        output.push_temperature(tool, celsius, true).map_err(|e| {
                            ModuleError::fatal(
                                15,
                                format!("push_temperature wait-for-temp tower wait: {e}"),
                            )
                        })?;
                        pending_tower_wait = None;
                    }
                }
            }

            if let Some(&run_index) = run_starts.get(&i) {
                let run = &wipe_tower_runs[run_index];
                let on_first_layer = run.layer_num <= 1;
                let base_temp = filament_temp_for_tool(config, run.tool, on_first_layer);
                if enable_tower_interface_features {
                    let interface_temp = interface_temperature(config, run.tool);
                    if interface_temp > 0 && interface_temp != base_temp {
                        if !wait_for_temp_on_wipe_tower {
                            push_run_temperature(
                                output,
                                run.tool,
                                interface_temp as f32,
                                true,
                                16,
                                "interface temp",
                            )?;
                        }
                        if cooldown_during_tower {
                            push_run_temperature(
                                output,
                                run.tool,
                                base_temp as f32,
                                false,
                                17,
                                "interface cooldown during tower",
                            )?;
                        }
                    }
                } else if run.layer_num > 1
                    && tool_config_f32(config, run.tool, "filament_cooling_before_tower")
                        .unwrap_or(0.0)
                        > 0.0
                {
                    // Canonical `WipeTower::toolchange_wipe_new` `should_heating`:
                    // non-blocking M104 at tower entry on non-first layers.
                    push_run_temperature(
                        output,
                        run.tool,
                        base_temp as f32,
                        false,
                        18,
                        "cooling before tower",
                    )?;
                }
            }

            reemit_command(&commands[i], output)?;
            advance_e_position(&commands[i], &mut e_position);

            if let Some(&run_index) = run_ends.get(&i) {
                let run = &wipe_tower_runs[run_index];
                if enable_tower_interface_features && !cooldown_during_tower {
                    let on_first_layer = run.layer_num <= 1;
                    let base_temp = filament_temp_for_tool(config, run.tool, on_first_layer);
                    let interface_temp = interface_temperature(config, run.tool);
                    if interface_temp > 0 && interface_temp != base_temp {
                        push_run_temperature(
                            output,
                            run.tool,
                            base_temp as f32,
                            false,
                            19,
                            "interface cooldown after tower",
                        )?;
                    }
                }
            }

            if let Some(extrusion_role) = extrusion_role.as_ref() {
                last_extrusion_role = extrusion_role.current_role.clone();
            }

            if let Some(toolchange) = toolchange.as_ref() {
                for (idx, point) in INJECTION_POINTS.iter().enumerate() {
                    if matches!(&point.site, &InjectionSite::FilamentStart) {
                        if let Some(template) = &templates[idx] {
                            let active_tool = toolchange
                                .next_extruder
                                .parse::<u32>()
                                .unwrap_or(current_tool);
                            let lookup = site_lookup(
                                config,
                                &base_lookup,
                                &point.site,
                                Some(&ctx),
                                Some(toolchange),
                                None,
                                current_object_idx,
                                active_tool,
                            );
                            let (resolved, unresolved) =
                                substitute_placeholders(template, &lookup, &vector_lookup);
                            unresolved_per_site[idx].extend(unresolved);
                            if !resolved.trim().is_empty() {
                                output.push_raw(resolved).map_err(|e| {
                                    ModuleError::fatal(
                                        13,
                                        format!("push_raw {}: {e}", point.config_key),
                                    )
                                })?;
                            }
                        }
                    }
                }
            }

            if let Some(&(_old_tool, new_tool)) = semm_toolchanges.get(&i) {
                semm_choreography.emit_load(output, config, new_tool, &mut e_position)?;
            }

            if matches!(&commands[i], GCodeCommand::Raw { text } if text == ";LAYER_CHANGE") {
                ctx.layer_num += 1;
                // Canonical `GCode::process_layer`'s per-object second-layer
                // temperature transition: the writer state becomes the
                // other-layers bed temperature, so a later ByObjectTransition
                // de-dupes against the layer-2 `M140` `DefaultGCodeEmitter`
                // emitted for this instance.
                if object_markers > 0 {
                    instance_layer_changes += 1;
                    if instance_layer_changes == 2 {
                        last_bed_temperature = other_layer_bed_temp;
                    }
                }
                // The emitter always writes `;Z:` and `;HEIGHT:` as the two
                // commands right after `;LAYER_CHANGE`; tolerate one
                // intervening command before declaring the marker malformed.
                let window_end = (i + 2).min(commands.len() - 1);
                let mut found_z = false;
                let mut splice_at = i;
                for (j, ahead) in commands.iter().enumerate().take(window_end + 1).skip(i + 1) {
                    if let GCodeCommand::Raw { text } = ahead {
                        if !found_z && text.starts_with(";Z:") {
                            let z_text = text[";Z:".len()..].to_string();
                            // Running maximum, compared numerically but stored
                            // as the verbatim source text.
                            let is_max =
                                match (z_text.parse::<f64>(), ctx.max_layer_z.parse::<f64>()) {
                                    (Ok(new_z), Ok(max_z)) => new_z > max_z,
                                    (Ok(_), Err(_)) => true,
                                    (Err(_), _) => false,
                                };
                            if is_max {
                                ctx.max_layer_z = z_text.clone();
                            }
                            ctx.layer_z = z_text;
                            found_z = true;
                        }
                        if text.starts_with(";HEIGHT:") {
                            splice_at = j;
                            break;
                        }
                    }
                }
                if !found_z {
                    // Warn-and-pass: keep the prior layer Z context (layer 1
                    // keeps its initial context) and carry on.
                    slicer_sdk::host::log_warn(&format!(
                        "machine-gcode-emit: ERR_MALFORMED_LAYER_MARKER (code \
                         {ERR_MALFORMED_LAYER_MARKER}): ;LAYER_CHANGE at command index {i} is \
                          not followed by a ;Z: marker within two commands at injection point \
                          {layer_change_label}; reusing prior layer Z context"
                    ));
                }
                // Re-emit the marker triple (or whatever occupies the window)
                // unchanged, then splice.
                if splice_at > i {
                    for cmd in &commands[i + 1..=splice_at] {
                        reemit_command(cmd, output)?;
                        advance_e_position(cmd, &mut e_position);
                    }
                    i = splice_at;
                }
                for (idx, point) in INJECTION_POINTS.iter().enumerate() {
                    if matches!(
                        &point.site,
                        &InjectionSite::BeforeLayerChange
                            | &InjectionSite::TimeLapse
                            | &InjectionSite::LayerChange
                    ) {
                        if let Some(template) = &templates[idx] {
                            let lookup = site_lookup(
                                config,
                                &base_lookup,
                                &point.site,
                                Some(&ctx),
                                None,
                                None,
                                current_object_idx,
                                current_tool,
                            );
                            let (resolved, unresolved) =
                                substitute_placeholders(template, &lookup, &vector_lookup);
                            unresolved_per_site[idx].extend(unresolved);
                            if !resolved.trim().is_empty() {
                                output.push_raw(resolved).map_err(|e| {
                                    ModuleError::fatal(
                                        13,
                                        format!("push_raw {}: {e}", point.config_key),
                                    )
                                })?;
                            }
                        }
                    }
                }
            }
            i += 1;
        }

        // Step 6: PrintEnd appends after the last command, resolving layer
        // variables against the final layer context. Canonical
        // `GCode::_do_export` writes `machine_end_gcode`, then the chamber-off
        // `M141 S0` (without a template-suppression check), then the optional
        // completion exhaust fan `M106 P3`.
        let end_idx = INJECTION_POINTS
            .iter()
            .position(|point| matches!(point.site, InjectionSite::PrintEnd))
            .expect("the injection registry must contain PrintEnd");
        let rendered_end = match &templates[end_idx] {
            Some(template) => {
                let lookup = site_lookup(
                    config,
                    &base_lookup,
                    &InjectionSite::PrintEnd,
                    Some(&ctx),
                    None,
                    None,
                    object_markers.saturating_sub(1),
                    current_tool,
                );
                let (resolved, unresolved) =
                    substitute_placeholders(template, &lookup, &vector_lookup);
                unresolved_per_site[end_idx].extend(unresolved);
                resolved
            }
            None => String::new(),
        };
        if !rendered_end.trim().is_empty() {
            output
                .push_raw(rendered_end)
                .map_err(|e| ModuleError::fatal(11, format!("push_raw end: {e}")))?;
        }
        if activate_chamber_temp_control_any && max_chamber_temp > 0 {
            output
                .push_raw("M141 S0;set chamber_temperature".to_string())
                .map_err(|e| ModuleError::fatal(11, format!("push_raw end chamber: {e}")))?;
        }
        if let Some(line) = exhaust_fan_line(
            config,
            &used_tools,
            "activate_air_filtration_on_completion",
            "complete_print_exhaust_fan_speed",
        ) {
            output
                .push_raw(line)
                .map_err(|e| ModuleError::fatal(11, format!("push_raw end exhaust: {e}")))?;
        }

        // Step 7: One aggregated warn-and-pass across every site, keys sorted
        // and deduplicated, contributing sites named in declaration order.
        let mut all_keys: BTreeSet<String> = BTreeSet::new();
        let mut sites: Vec<String> = Vec::new();
        for (idx, keys) in unresolved_per_site.iter().enumerate() {
            if !keys.is_empty() {
                all_keys.extend(keys.iter().cloned());
                sites.push(injection_point_label(&INJECTION_POINTS[idx]));
            }
        }
        if !all_keys.is_empty() {
            let key_list = all_keys
                .iter()
                .map(|k| format!("[{k}]"))
                .collect::<Vec<_>>()
                .join(", ");
            slicer_sdk::host::log_warn(&format!(
                "machine-gcode-emit: unresolved custom G-code placeholder(s): \
                 {key_list} (in {sites}); emitted verbatim",
                sites = sites.join(", ")
            ));
        }

        Ok(())
    }
}

/// Tool usage read from the command stream before `PrintStart`, mirroring
/// canonical `GCode::get_highest_bed_temperature`'s `print.get_slice_used_filaments`
/// inputs.
struct StreamToolUsage {
    /// Tools carrying a `Move` on the first layer of an instance (before the
    /// second `;LAYER_CHANGE` since the latest `;OBJECT:`).
    first_layer_used_tools: BTreeSet<u32>,
    /// Every tool carrying a `Move` anywhere in the stream.
    other_layer_used_tools: BTreeSet<u32>,
    /// Tool of the first `Move` in the stream (`GCode::get_bed_temperature`
    /// first printing extruder), defaulting to `0`.
    first_extruder_id: u32,
}

/// Scan the command stream once to collect the tools the bed-temperature
/// formula selects over. Tracks `ToolChange.to` as the live tool and resets the
/// per-object layer counter on each `;OBJECT:` marker. With no `Move` commands
/// at all (minimal unit-test fixtures), falls back to every configured tool
/// and first extruder `0`.
fn collect_stream_tools(commands: &[GCodeCommand]) -> StreamToolUsage {
    let mut usage = StreamToolUsage {
        first_layer_used_tools: BTreeSet::new(),
        other_layer_used_tools: BTreeSet::new(),
        first_extruder_id: 0,
    };
    let mut current_tool = 0u32;
    let mut object_layers = 0u32;
    let mut saw_move = false;
    for command in commands {
        match command {
            GCodeCommand::ToolChange { to, .. } => current_tool = *to,
            GCodeCommand::Raw { text } if text.starts_with(";OBJECT:") => object_layers = 0,
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE" => object_layers += 1,
            GCodeCommand::Move { .. } => {
                if !saw_move {
                    usage.first_extruder_id = current_tool;
                    saw_move = true;
                }
                usage.other_layer_used_tools.insert(current_tool);
                if object_layers <= 1 {
                    usage.first_layer_used_tools.insert(current_tool);
                }
            }
            _ => {}
        }
    }
    if !saw_move {
        usage.first_layer_used_tools = (0..slicer_sdk::host::tool_count().max(1)).collect();
        usage.other_layer_used_tools = usage.first_layer_used_tools.clone();
        usage.first_extruder_id = 0;
    }
    usage
}

/// Validated adaptive bed-mesh inputs read from the module `ConfigView`.
struct BedMeshInputs {
    min: [f64; 2],
    max: [f64; 2],
    probe_distance: [f64; 2],
    margin: f64,
}

/// Derived adaptive bed-mesh placeholder values.
struct AdaptiveBedMesh {
    min: [f64; 2],
    max: [f64; 2],
    probe_count: [i64; 2],
    algo: &'static str,
}

/// Canonical `GCode::_do_export` adaptive-mesh interpolation selector.
///
/// Canonical `GCode.cpp` selects `"lagrange"` when
/// `probe_count_x * probe_count_y <= 6` and `"bicubic"` otherwise. Because the
/// same block floors each axis at 3 probes, emitted products are at least 9 and
/// the `lagrange` branch is unreachable through placeholder emission; the
/// selector is kept exact and pinned directly by the boundary test.
#[must_use]
pub fn bed_mesh_algorithm(probe_count_x: i64, probe_count_y: i64) -> &'static str {
    if probe_count_x.saturating_mul(probe_count_y) <= 6 {
        "lagrange"
    } else {
        "bicubic"
    }
}

/// Canonical `ConfigOptionFloats` serialization for adaptive-mesh bounds:
/// stream-default double formatting (`%.6g` — six significant digits, general
/// notation, trailing zeros trimmed).
fn format_bed_mesh_scalar(value: f64) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    if value == 0.0 {
        return "0".to_string();
    }
    let scientific = format!("{value:.5e}");
    let (mantissa, exponent_text) = scientific
        .split_once('e')
        .expect("Rust scientific formatting always contains 'e'");
    let exponent: i32 = exponent_text
        .parse()
        .expect("Rust scientific exponent parses as i32");
    let negative = mantissa.starts_with('-');
    let digits: String = mantissa.chars().filter(|c| c.is_ascii_digit()).collect();
    if (-4..6).contains(&exponent) {
        let mut rendered = String::new();
        if negative {
            rendered.push('-');
        }
        if exponent >= 0 {
            let integer_digits = exponent as usize + 1;
            if integer_digits >= digits.len() {
                rendered.push_str(&digits);
                for _ in digits.len()..integer_digits {
                    rendered.push('0');
                }
            } else {
                rendered.push_str(&digits[..integer_digits]);
                rendered.push('.');
                rendered.push_str(&digits[integer_digits..]);
            }
        } else {
            rendered.push_str("0.");
            for _ in 0..(-exponent - 1) {
                rendered.push('0');
            }
            rendered.push_str(&digits);
        }
        if rendered.contains('.') {
            while rendered.ends_with('0') {
                rendered.pop();
            }
            if rendered.ends_with('.') {
                rendered.pop();
            }
        }
        return rendered;
    }
    let trimmed = digits.trim_end_matches('0');
    let trimmed = if trimmed.is_empty() { "0" } else { trimmed };
    let mantissa_out = if trimmed.len() > 1 {
        format!("{}.{}", &trimmed[..1], &trimmed[1..])
    } else {
        trimmed.to_string()
    };
    let sign = if exponent < 0 { '-' } else { '+' };
    let magnitude = exponent.unsigned_abs();
    let exponent_out = if magnitude < 10 {
        format!("0{magnitude}")
    } else {
        magnitude.to_string()
    };
    format!(
        "{}{}e{}{}",
        if negative { "-" } else { "" },
        mantissa_out,
        sign,
        exponent_out
    )
}

fn bed_mesh_type_error(key: &str, detail: impl std::fmt::Display) -> ModuleError {
    ModuleError::fatal(
        20,
        format!("TypeMismatch: {key} must be a two-element float-list ({detail})"),
    )
}

/// Read one canonical `coPoint` input (`bed_mesh_min`, `bed_mesh_max`,
/// `bed_mesh_probe_distance`) as a two-element float pair. Absent keys use the
/// canonical manifest default so minimal `ConfigView::from_map` fixtures keep
/// working; present values must be exactly two finite numeric elements.
fn read_bed_mesh_point(
    config: &ConfigView,
    key: &str,
    default: [f64; 2],
) -> Result<[f64; 2], ModuleError> {
    let Some(value) = config.get(key) else {
        return Ok(default);
    };
    let ConfigValue::List(items) = value else {
        return Err(bed_mesh_type_error(key, "expected a list"));
    };
    if items.len() != 2 {
        return Err(bed_mesh_type_error(
            key,
            format!("got {} element(s)", items.len()),
        ));
    }
    let mut point = [0.0_f64; 2];
    for (index, item) in items.iter().enumerate() {
        let coordinate = match item {
            ConfigValue::Float(value) => *value,
            ConfigValue::Int(value) => *value as f64,
            _ => {
                return Err(bed_mesh_type_error(
                    key,
                    format!("element {index} is not numeric"),
                ))
            }
        };
        if !coordinate.is_finite() {
            return Err(bed_mesh_type_error(
                key,
                format!("element {index} is not finite"),
            ));
        }
        point[index] = coordinate;
    }
    Ok(point)
}

/// Parse and validate the four bed-mesh config inputs.
fn parse_bed_mesh_inputs(config: &ConfigView) -> Result<BedMeshInputs, ModuleError> {
    let min = read_bed_mesh_point(config, "bed_mesh_min", DEFAULT_BED_MESH_MIN)?;
    let max = read_bed_mesh_point(config, "bed_mesh_max", DEFAULT_BED_MESH_MAX)?;
    let probe_distance = read_bed_mesh_point(
        config,
        "bed_mesh_probe_distance",
        DEFAULT_BED_MESH_PROBE_DISTANCE,
    )?;
    if probe_distance[0] < 0.0 || probe_distance[1] < 0.0 {
        return Err(ModuleError::fatal(
            20,
            format!(
                "bed_mesh_probe_distance must be >= 0.0 per component, got [{}, {}]",
                probe_distance[0], probe_distance[1]
            ),
        ));
    }
    let margin = match config.get("adaptive_bed_mesh_margin") {
        None => 0.0,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(_) => {
            return Err(ModuleError::fatal(
                20,
                "TypeMismatch: adaptive_bed_mesh_margin must be a float",
            ))
        }
    };
    if !margin.is_finite() || margin < 0.0 {
        return Err(ModuleError::fatal(
            20,
            format!("adaptive_bed_mesh_margin must be a finite value >= 0.0, got {margin}"),
        ));
    }
    Ok(BedMeshInputs {
        min,
        max,
        probe_distance,
        margin,
    })
}

/// Canonical per-axis probe count: floor the configured distance at `1.0` mm,
/// then `max(3, ceil(size / distance) + 1)`.
fn bed_mesh_probe_count(size: f64, distance: f64) -> i64 {
    let effective_distance = distance.max(1.0);
    let steps = (size / effective_distance).ceil();
    if !steps.is_finite() {
        return i64::MAX;
    }
    let whole = steps as i64;
    whole.saturating_add(1).max(3)
}

/// Compute the canonical `GCode::_do_export` adaptive bed-mesh placeholders.
///
/// The bbox spans every `GCodeCommand::Move` carrying both `x` and `y`
/// (including custom-G-code moves). Bounds expand by `margin`, then clamp to
/// `bed_mesh_min` / `bed_mesh_max`; probe counts use the distance floor and
/// minimum 3; the algorithm is chosen before the Klipper-only 4-per-axis floor.
fn compute_adaptive_bed_mesh(
    inputs: &BedMeshInputs,
    commands: &[GCodeCommand],
    klipper: bool,
) -> AdaptiveBedMesh {
    let mut bounds: Option<([f64; 2], [f64; 2])> = None;
    for command in commands {
        let GCodeCommand::Move {
            x: Some(x),
            y: Some(y),
            ..
        } = command
        else {
            continue;
        };
        let x = f64::from(*x);
        let y = f64::from(*y);
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        match &mut bounds {
            Some((min, max)) => {
                min[0] = min[0].min(x);
                min[1] = min[1].min(y);
                max[0] = max[0].max(x);
                max[1] = max[1].max(y);
            }
            None => bounds = Some(([x, y], [x, y])),
        }
    }
    // Canonical `BoundingBoxf` on an empty point list leaves min = max = (0, 0)
    // with no early-out; the same degenerate box feeds the bounds and clamps.
    let (bbox_min, bbox_max) = bounds.unwrap_or(([0.0, 0.0], [0.0, 0.0]));
    let min = [
        inputs.min[0].max(bbox_min[0] - inputs.margin),
        inputs.min[1].max(bbox_min[1] - inputs.margin),
    ];
    let max = [
        inputs.max[0].min(bbox_max[0] + inputs.margin),
        inputs.max[1].min(bbox_max[1] + inputs.margin),
    ];
    let size = [max[0] - min[0], max[1] - min[1]];
    let mut probe_count = [
        bed_mesh_probe_count(size[0], inputs.probe_distance[0]),
        bed_mesh_probe_count(size[1], inputs.probe_distance[1]),
    ];
    let algo = bed_mesh_algorithm(probe_count[0], probe_count[1]);
    // Canonical `GCode::_do_export` raises each axis to at least 4 only in the
    // `bicubic` (`product > 6`) branch; `lagrange` keeps the minimum-3 counts.
    if algo == "bicubic" && klipper {
        probe_count[0] = probe_count[0].max(4);
        probe_count[1] = probe_count[1].max(4);
    }
    AdaptiveBedMesh {
        min,
        max,
        probe_count,
        algo,
    }
}

/// Read an `int` config value from `tool`'s child view, falling back to the
/// root view (global element 0).
fn tool_config_int(config: &ConfigView, tool: u32, key: &str) -> Option<i64> {
    config
        .for_tool(tool)
        .and_then(|view| view.get(key))
        .and_then(config_value_int)
        .or_else(|| config.get(key).and_then(config_value_int))
}

/// Extract a `ConfigValue::Int`, ignoring other variants.
fn config_value_int(value: &ConfigValue) -> Option<i64> {
    match value {
        ConfigValue::Int(value) => Some(*value),
        _ => None,
    }
}

/// Formats a registry point for diagnostics without losing either identity.
fn injection_point_label(point: &InjectionPoint) -> String {
    format!("{} ({})", point.config_key, point.site.name())
}

/// Re-emit one input command into the output builder, preserving variant,
/// fields, and order. Push-failure codes 2-10 are stable and keyed by
/// variant.
fn reemit_command(cmd: &GCodeCommand, output: &mut GcodeOutputBuilder) -> Result<(), ModuleError> {
    match cmd {
        GCodeCommand::Move {
            x,
            y,
            z,
            e,
            f,
            role,
        } => {
            output
                .push_move(GcodeMoveCmd::new(*x, *y, *z, *e, *f, role.clone()))
                .map_err(|e| ModuleError::fatal(2, format!("push_move: {e}")))?;
        }
        GCodeCommand::Retract {
            length,
            speed,
            mode,
        } => {
            output
                .push_retract(*length, *speed, *mode)
                .map_err(|e| ModuleError::fatal(3, format!("push_retract: {e}")))?;
        }
        GCodeCommand::Unretract {
            length,
            speed,
            mode,
        } => {
            output
                .push_unretract(*length, *speed, *mode)
                .map_err(|e| ModuleError::fatal(4, format!("push_unretract: {e}")))?;
        }
        GCodeCommand::FanSpeed { value } => {
            output
                .push_fan_speed(*value)
                .map_err(|e| ModuleError::fatal(5, format!("push_fan_speed: {e}")))?;
        }
        GCodeCommand::Temperature {
            tool,
            celsius,
            wait,
        } => {
            output
                .push_temperature(*tool, *celsius, *wait)
                .map_err(|e| ModuleError::fatal(6, format!("push_temperature: {e}")))?;
        }
        GCodeCommand::ToolChange {
            after_entity_index,
            from,
            to,
        } => {
            output
                .push_tool_change(*after_entity_index, *from, *to)
                .map_err(|e| ModuleError::fatal(7, format!("push_tool_change: {e}")))?;
        }
        GCodeCommand::Comment { text } => {
            output
                .push_comment(text.clone())
                .map_err(|e| ModuleError::fatal(8, format!("push_comment: {e}")))?;
        }
        GCodeCommand::Raw { text } => {
            output
                .push_raw(text.clone())
                .map_err(|e| ModuleError::fatal(9, format!("push_raw: {e}")))?;
        }
        GCodeCommand::ExtrusionMode { absolute } => {
            // Step 3 bridged ExtrusionMode → Raw at the host dispatch boundary,
            // so the guest normally receives Raw("M82") or Raw("M83") at index 0.
            // If the guest-side WIT variant is present, re-emit as raw text.
            let text = if *absolute {
                "M82".to_string()
            } else {
                "M83".to_string()
            };
            output
                .push_raw(text)
                .map_err(|e| ModuleError::fatal(10, format!("push_raw extrusion_mode: {e}")))?;
        }
    }
    Ok(())
}

const LAYER_VARIABLES: &[&str] = &["layer_num", "layer_z", "max_layer_z"];
const FILAMENT_END_VARIABLES: &[&str] = &[
    "layer_num",
    "layer_z",
    "max_layer_z",
    "filament_extruder_id",
];
const FILAMENT_CHANGE_VARIABLES: &[&str] = &[
    "layer_num",
    "layer_z",
    "max_layer_z",
    "previous_extruder",
    "next_extruder",
    "toolchange_count",
    "old_filament_temp",
    "new_filament_temp",
];
const FILAMENT_START_VARIABLES: &[&str] = &[
    "layer_num",
    "layer_z",
    "max_layer_z",
    "filament_extruder_id",
];
const EXTRUSION_ROLE_VARIABLES: &[&str] = &[
    "layer_num",
    "layer_z",
    "extrusion_role",
    "last_extrusion_role",
];
const SITE_VARIABLES: &[&str] = &[
    "layer_num",
    "layer_z",
    "max_layer_z",
    "filament_extruder_id",
    "previous_extruder",
    "next_extruder",
    "toolchange_count",
    "old_filament_temp",
    "new_filament_temp",
    "extrusion_role",
    "last_extrusion_role",
    "current_object_idx",
];

/// Returns the dynamic variables permitted at one injection site.
fn site_variables(site: &InjectionSite) -> &'static [&'static str] {
    match site {
        // `layer_num` / `layer_z` are bound in canonical only through per-call
        // `DynamicConfig` overrides (`GCode::process_layer`, the toolchange
        // builders), never the persistent `placeholder_parser().set`, so
        // they are unbound at `printing_by_object_gcode`.
        InjectionSite::PrintStart | InjectionSite::ByObjectTransition => &[],
        InjectionSite::BeforeLayerChange
        | InjectionSite::TimeLapse
        | InjectionSite::LayerChange
        | InjectionSite::PrintEnd => LAYER_VARIABLES,
        InjectionSite::FilamentEnd => FILAMENT_END_VARIABLES,
        InjectionSite::FilamentChange => FILAMENT_CHANGE_VARIABLES,
        InjectionSite::FilamentStart => FILAMENT_START_VARIABLES,
        InjectionSite::ExtrusionRoleChange => EXTRUSION_ROLE_VARIABLES,
    }
}

/// Tools that actually print in `commands`, matching canonical
/// `m_writer.extruders()`: a tool is recorded on every `Move` while it is the
/// live tool, and `ToolChange { to, .. }` updates the live tool. An empty set
/// (unit-test streams with no `Move`) falls back to `0..tool_count`.
fn used_tools_from_commands(commands: &[GCodeCommand], tool_count: u32) -> BTreeSet<u32> {
    let mut used_tools = BTreeSet::new();
    let mut current_tool = 0u32;
    for command in commands {
        match command {
            GCodeCommand::Move { .. } => {
                used_tools.insert(current_tool);
            }
            GCodeCommand::ToolChange { to, .. } => {
                current_tool = *to;
            }
            _ => {}
        }
    }
    if used_tools.is_empty() {
        used_tools.extend(0..tool_count);
    }
    used_tools
}

/// Reads `key` from the per-tool child view when the module view carries one,
/// falling back to the root view so `ConfigView::from_map` fixtures without
/// child `tool_views` resolve the root vector/scalar for `tool`.
fn tool_config_value<'a>(config: &'a ConfigView, tool: u32, key: &str) -> Option<&'a ConfigValue> {
    if let Some(value) = config.for_tool(tool).and_then(|view| view.get(key)) {
        return Some(value);
    }
    match config.get(key)? {
        // A root-level vector stands in for the per-tool child views on
        // fixture paths that call `ConfigView::from_map` directly: index by
        // the tool being read, falling back to the first element for
        // scalar-typed fixtures (`get_at(0)` shape leniency).
        ConfigValue::List(items) => items.get(tool as usize).or_else(|| items.first()),
        other => Some(other),
    }
}

/// Typed `Int` read through [`tool_config_value`]. A nested `List` (for
/// example a per-tool child view carrying a vector) contributes its first
/// element for scalar-typed fixtures, mirroring canonical's `get_at(0)`
/// scalar reads.
fn tool_config_i64(config: &ConfigView, tool: u32, key: &str) -> Option<i64> {
    match tool_config_value(config, tool, key)? {
        ConfigValue::Int(value) => Some(*value),
        ConfigValue::List(items) => match items.first()? {
            ConfigValue::Int(value) => Some(*value),
            _ => None,
        },
        _ => None,
    }
}

/// Typed `Float` read through [`tool_config_value`]. Accepts integer spellings
/// and a nested list's first element, mirroring [`tool_config_i64`].
fn tool_config_f32(config: &ConfigView, tool: u32, key: &str) -> Option<f32> {
    match tool_config_value(config, tool, key)? {
        ConfigValue::Float(value) => Some(*value as f32),
        ConfigValue::Int(value) => Some(*value as f32),
        ConfigValue::List(items) => match items.first()? {
            ConfigValue::Float(value) => Some(*value as f32),
            ConfigValue::Int(value) => Some(*value as f32),
            _ => None,
        },
        _ => None,
    }
}

/// Canonical interface temperature for `tool`: the raw
/// `filament_tower_interface_print_temp` with the canonical sentinel `-1`
/// resolved to `nozzle_temperature_range_high(tool)` (`WipeTower::set_extruder`,
/// `WipeTower2::set_extruder`).
fn interface_temperature(config: &ConfigView, tool: u32) -> i64 {
    let raw = tool_config_i64(config, tool, "filament_tower_interface_print_temp").unwrap_or(-1);
    if raw == -1 {
        tool_config_i64(config, tool, "nozzle_temperature_range_high").unwrap_or(0)
    } else {
        raw
    }
}

/// One maximal wipe-tower command run: from the first
/// `GCodeCommand::Move { role: ExtrusionRole::WipeTower, .. }` through the last
/// contiguous wipe-tower move and any intervening non-extruding commands
/// (`Move` with no/zero E, `Retract`, `Unretract`). Records the active tool from
/// the preceding `ToolChange` (default 0) and the 1-based layer index at run
/// entry, plus the immediately governing `ToolChange` command index (and its
/// `from` tool) when the run is a tool-change purge run.
struct WipeTowerRun {
    start: usize,
    end: usize,
    tool: u32,
    layer_num: u32,
    toolchange_index: Option<usize>,
    from_tool: u32,
}

/// Group the stream into maximal wipe-tower runs (packet 03).
///
/// Intervening non-extruding commands (zero-E `Move`s, retracts, and
/// annotation comments/raw lines such as `; path-optimization layer ...`) do
/// not split a run, so a single purge block is never split into multiple
/// temperature sequences. Extruding moves of other roles, `ToolChange`s,
/// `;TYPE:` role markers, and layer boundary markers close a run.
fn scan_wipe_tower_runs(commands: &[GCodeCommand]) -> Vec<WipeTowerRun> {
    let mut runs = Vec::new();
    let mut layer_num = 0u32;
    let mut active_tool = 0u32;
    // `(command index, from tool)` of the most recent `ToolChange` not yet
    // consumed by (or disqualified from) a wipe-tower purge run.
    let mut pending_toolchange: Option<(usize, u32)> = None;
    let mut i = 0usize;
    while i < commands.len() {
        match &commands[i] {
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE" => {
                layer_num += 1;
                pending_toolchange = None;
                i += 1;
            }
            GCodeCommand::ToolChange { from, to, .. } => {
                active_tool = *to;
                pending_toolchange = Some((i, *from));
                i += 1;
            }
            GCodeCommand::Move {
                role: ExtrusionRole::WipeTower,
                ..
            } => {
                let start = i;
                let tool = active_tool;
                let run_layer = layer_num;
                let governing = pending_toolchange.take();
                let mut end = i;
                i += 1;
                while i < commands.len() {
                    match &commands[i] {
                        GCodeCommand::Move {
                            role: ExtrusionRole::WipeTower,
                            ..
                        } => {
                            end = i;
                            i += 1;
                        }
                        GCodeCommand::Move { e, .. } if e.is_none() || *e == Some(0.0) => {
                            end = i;
                            i += 1;
                        }
                        GCodeCommand::Retract { .. } | GCodeCommand::Unretract { .. } => {
                            end = i;
                            i += 1;
                        }
                        GCodeCommand::Comment { .. } => {
                            // Intervening annotation (e.g. path-optimization
                            // layer comment): skipped, does not split the run.
                            i += 1;
                        }
                        GCodeCommand::Raw { text }
                            if text != ";LAYER_CHANGE"
                                && !text.starts_with(";Z:")
                                && !text.starts_with(";HEIGHT:")
                                && !text.starts_with(";TYPE:") =>
                        {
                            i += 1;
                        }
                        _ => break,
                    }
                }
                runs.push(WipeTowerRun {
                    start,
                    end,
                    tool,
                    layer_num: run_layer,
                    toolchange_index: governing.map(|(index, _)| index),
                    from_tool: governing.map(|(_, from)| from).unwrap_or(tool),
                });
            }
            GCodeCommand::Move { .. } => {
                // An extruding move of another role closes the association
                // window: a later wipe-tower body run is not the toolchange
                // purge choreography.
                pending_toolchange = None;
                i += 1;
            }
            _ => i += 1,
        }
    }
    runs
}

/// Push one temperature command, mapping builder failure to a fatal module
/// error with a stable code and action label.
fn push_run_temperature(
    output: &mut GcodeOutputBuilder,
    tool: u32,
    celsius: f32,
    wait: bool,
    code: u32,
    what: &str,
) -> Result<(), ModuleError> {
    output
        .push_temperature(tool, celsius, wait)
        .map_err(|e| ModuleError::fatal(code, format!("push_temperature {what}: {e}")))
}

/// Typed `Bool` read through [`tool_config_value`].
fn tool_config_bool(config: &ConfigView, tool: u32, key: &str) -> Option<bool> {
    match tool_config_value(config, tool, key)? {
        ConfigValue::Bool(value) => Some(*value),
        ConfigValue::List(items) => match items.first()? {
            ConfigValue::Bool(value) => Some(*value),
            _ => None,
        },
        _ => None,
    }
}

/// Canonical `GCodeWriter::set_exhaust_fan`: `(int)(speed / 100.0 * 255)`.
/// Truncates toward zero — distinct from `set_fan`'s `255.5` bias (at 98%:
/// `trunc(98.0 / 100.0 * 255.0) = 249`, whereas `trunc(255.5 * 98 / 100) = 250`).
fn exhaust_fan_pwm(percent: i64) -> i64 {
    (percent as f64 / 100.0 * 255.0) as i64
}

/// Canonical toolchange filament temperature for `tool`: on the first layer
/// (`ctx.layer_num <= 1`), or when `nozzle_temperature == 0`, falls back to
/// `nozzle_temperature_initial_layer`; otherwise `nozzle_temperature`
/// (`GCode::set_extruder`, `WipeTowerIntegration::append_tcr`).
fn filament_temp_for_tool(config: &ConfigView, tool: u32, on_first_layer: bool) -> i64 {
    let other = tool_config_i64(config, tool, "nozzle_temperature").unwrap_or(0);
    if on_first_layer || other == 0 {
        tool_config_i64(config, tool, "nozzle_temperature_initial_layer").unwrap_or(0)
    } else {
        other
    }
}

/// Target temperature for `wait_for_temp_on_wipe_tower` (`GCode::set_extruder`
/// `defer_temp_wait` / `WipeTower2::toolchange_Change`): the interface
/// temperature when `enable_tower_interface_features` is active and positive,
/// else the print temperature, or the initial-layer temperature on the first
/// layer / when `nozzle_temperature` is zero. Falls back to whichever of the
/// two is positive so a fixture carrying only one of them still gets a target.
fn wait_target_temperature(config: &ConfigView, tool: u32, on_first_layer: bool) -> i64 {
    if config
        .get_bool("enable_tower_interface_features")
        .unwrap_or(false)
    {
        let interface_temp = interface_temperature(config, tool);
        if interface_temp > 0 {
            return interface_temp;
        }
    }
    let other = tool_config_i64(config, tool, "nozzle_temperature").unwrap_or(0);
    let initial = tool_config_i64(config, tool, "nozzle_temperature_initial_layer").unwrap_or(0);
    let target = if on_first_layer || other <= 0 {
        initial
    } else {
        other
    };
    if target > 0 {
        target
    } else if other > 0 {
        other
    } else {
        initial
    }
}

/// Builds the vector-indexed placeholder table over `0..tool_count()` for every
/// declared `vector_scope = "tool"` key, the derived
/// `during_print_exhaust_fan_speed_num`, and the vector aliases
/// (`temperature`, `first_layer_temperature`).
fn build_vector_lookup(config: &ConfigView) -> HashMap<String, Vec<String>> {
    let tool_count = slicer_sdk::host::tool_count().max(1);
    let mut vector_lookup: HashMap<String, Vec<String>> = HashMap::new();
    for &key in TOOL_VECTOR_KEYS {
        let mut values = Vec::with_capacity(tool_count as usize);
        let mut complete = true;
        for tool in 0..tool_count {
            match tool_config_value(config, tool, key).and_then(format_placeholder_value) {
                Some(value) => values.push(value),
                None => {
                    complete = false;
                    break;
                }
            }
        }
        if complete && !values.is_empty() {
            vector_lookup.insert(key.to_string(), values);
        }
    }
    // Canonical `GCode::update_placeholder_parser_with_variant_params`,
    // `GCode::set_extruder`, and `WipeTowerIntegration::append_tcr`: the
    // derived `flush_temperatures` vector switches to `filament_flush_temp_fast`
    // under `prime_volume_mode = Fast`; a zero entry falls back to
    // `nozzle_temperature_range_high(t)`.
    let use_fast_flush = matches!(
        config.get("prime_volume_mode"),
        Some(ConfigValue::String(mode)) if mode == "Fast"
    );
    let flush_key = if use_fast_flush {
        "filament_flush_temp_fast"
    } else {
        "filament_flush_temp"
    };
    let mut flush_temperatures = Vec::with_capacity(tool_count as usize);
    let mut flush_complete = true;
    for tool in 0..tool_count {
        let selected = tool_config_value(config, tool, flush_key)
            .and_then(format_placeholder_value)
            .filter(|value| !placeholder_is_zero(value));
        let value = selected.or_else(|| {
            tool_config_value(config, tool, "nozzle_temperature_range_high")
                .and_then(format_placeholder_value)
                .filter(|value| !placeholder_is_zero(value))
        });
        match value {
            Some(value) => flush_temperatures.push(value),
            None => {
                flush_complete = false;
                break;
            }
        }
    }
    if flush_complete && !flush_temperatures.is_empty() {
        vector_lookup.insert("flush_temperatures".to_string(), flush_temperatures);
    }
    // Canonical `GCode::_do_export`: the whole `during_print_exhaust_fan_speed`
    // vector is published pre-scaled as `during_print_exhaust_fan_speed_num`.
    let mut during_print_exhaust_fan_speed_num = Vec::with_capacity(tool_count as usize);
    let mut during_complete = true;
    for tool in 0..tool_count {
        match tool_config_i64(config, tool, "during_print_exhaust_fan_speed") {
            Some(speed) => {
                during_print_exhaust_fan_speed_num.push(exhaust_fan_pwm(speed).to_string())
            }
            None => {
                during_complete = false;
                break;
            }
        }
    }
    if during_complete && !during_print_exhaust_fan_speed_num.is_empty() {
        vector_lookup.insert(
            "during_print_exhaust_fan_speed_num".to_string(),
            during_print_exhaust_fan_speed_num,
        );
    }
    // Canonical `GCode::update_placeholder_parser_with_variant_params` /
    // `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`: plural
    // `[long_retractions_when_cut]` is the comma-separated per-tool list.
    let mut long_retractions_when_cut = Vec::with_capacity(tool_count as usize);
    for tool in 0..tool_count {
        long_retractions_when_cut.push(
            if tool_config_bool(config, tool, "long_retractions_when_cut").unwrap_or(false) {
                "1".to_string()
            } else {
                "0".to_string()
            },
        );
    }
    vector_lookup.insert(
        "long_retractions_when_cut".to_string(),
        long_retractions_when_cut,
    );
    // Canonical `GCode::update_placeholder_parser_with_variant_params` /
    // `GCode::set_extruder`: plural per-filament cut/EC distances as
    // comma-separated lists over `0..tool_count()`.
    for (key, default) in [
        ("retraction_distances_when_cut", 18.0_f32),
        ("retraction_distances_when_ec", 10.0_f32),
    ] {
        let values: Vec<String> = (0..tool_count)
            .map(|tool| {
                tool_config_f32(config, tool, key)
                    .unwrap_or(default)
                    .to_string()
            })
            .collect();
        vector_lookup.insert(key.to_string(), values);
    }
    for (alias, target) in PLACEHOLDER_ALIASES {
        if vector_lookup.contains_key(*alias) {
            continue;
        }
        if let Some(values) = vector_lookup.get(*target).cloned() {
            vector_lookup.insert((*alias).to_string(), values);
        }
    }
    vector_lookup
}

/// Builds the canonical `GCodeWriter::set_exhaust_fan` line for one end of the
/// print, or `None` when `support_air_filtration` is off or no used tool
/// enables both `activate_air_filtration` and the end-specific gate key.
/// The speed is the max across the matching used tools.
fn exhaust_fan_line(
    config: &ConfigView,
    used_tools: &BTreeSet<u32>,
    gate_key: &str,
    speed_key: &str,
) -> Option<String> {
    if !matches!(
        config.get("support_air_filtration"),
        Some(ConfigValue::Bool(true))
    ) {
        return None;
    }
    let mut enabled = false;
    let mut max_speed = 0i64;
    for &tool in used_tools {
        let activated = tool_config_bool(config, tool, "activate_air_filtration").unwrap_or(false);
        let gated = tool_config_bool(config, tool, gate_key).unwrap_or(false);
        if activated && gated {
            enabled = true;
            let speed = tool_config_i64(config, tool, speed_key).unwrap_or(0);
            if speed > max_speed {
                max_speed = speed;
            }
        }
    }
    if !enabled {
        return None;
    }
    let comment = if max_speed == 0 {
        "disable exhaust fan"
    } else {
        "enable exhaust fan"
    };
    Some(format!(
        "M106 P3 S{} ; {} ",
        exhaust_fan_pwm(max_speed),
        comment
    ))
}

/// Build the per-site substitution lookup from the base config plus only the
/// dynamic variables registered for that site.
///
/// `current_object_idx` is bound at every site: canonical `GCode::_do_export`
/// sets it as persistent parser state (0 at export start, then
/// `finished_objects` at each by-object transition), so every later template
/// sees the latest value. It is inserted after the `SITE_VARIABLES` strip, so
/// a config key of that name can never shadow it.
fn site_lookup(
    config: &ConfigView,
    base: &HashMap<String, String>,
    site: &InjectionSite,
    layer: Option<&LayerContext>,
    toolchange: Option<&ToolChangeContext>,
    role_context: Option<&ExtrusionRoleContext>,
    current_object_idx: u32,
    active_tool: u32,
) -> HashMap<String, String> {
    let mut lookup = base.clone();
    for variable in SITE_VARIABLES {
        lookup.remove(*variable);
    }
    // Canonical `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`:
    // singular `[long_retraction_when_cut]` follows the active filament.
    lookup.insert(
        "long_retraction_when_cut".to_string(),
        if tool_config_bool(config, active_tool, "long_retractions_when_cut").unwrap_or(false) {
            "1".to_string()
        } else {
            "0".to_string()
        },
    );
    // Canonical `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`:
    // singular `[retraction_distance_when_cut]` / `_ec` follow the active tool.
    for (singular, plural, default) in [
        (
            "retraction_distance_when_cut",
            "retraction_distances_when_cut",
            18.0_f32,
        ),
        (
            "retraction_distance_when_ec",
            "retraction_distances_when_ec",
            10.0_f32,
        ),
    ] {
        let value = tool_config_f32(config, active_tool, plural).unwrap_or(default);
        lookup.insert(singular.to_string(), value.to_string());
    }
    lookup.insert(
        "current_object_idx".to_string(),
        current_object_idx.to_string(),
    );
    for variable in site_variables(site) {
        let value = if *variable == "layer_num" {
            layer.map(|ctx| {
                if matches!(site, InjectionSite::ExtrusionRoleChange) {
                    (ctx.layer_num + 1).to_string()
                } else {
                    ctx.layer_num.to_string()
                }
            })
        } else if *variable == "layer_z" {
            layer.map(|ctx| ctx.layer_z.clone())
        } else if *variable == "max_layer_z" {
            layer.map(|ctx| ctx.max_layer_z.clone())
        } else if *variable == "extrusion_role" {
            role_context.map(|role| role.current_role.clone())
        } else if *variable == "last_extrusion_role" {
            role_context.map(|role| role.last_role.clone())
        } else if *variable == "filament_extruder_id" {
            match site {
                InjectionSite::FilamentEnd => {
                    toolchange.map(|toolchange| toolchange.previous_extruder.clone())
                }
                InjectionSite::FilamentStart => {
                    toolchange.map(|toolchange| toolchange.next_extruder.clone())
                }
                InjectionSite::PrintStart
                | InjectionSite::BeforeLayerChange
                | InjectionSite::TimeLapse
                | InjectionSite::LayerChange
                | InjectionSite::FilamentChange
                | InjectionSite::ExtrusionRoleChange
                | InjectionSite::ByObjectTransition
                | InjectionSite::PrintEnd => None,
            }
        } else if *variable == "previous_extruder" {
            toolchange.map(|toolchange| toolchange.previous_extruder.clone())
        } else if *variable == "next_extruder" {
            toolchange.map(|toolchange| toolchange.next_extruder.clone())
        } else if *variable == "toolchange_count" {
            toolchange.map(|toolchange| toolchange.toolchange_count.to_string())
        } else if *variable == "old_filament_temp" || *variable == "new_filament_temp" {
            // Canonical `GCode::set_extruder` / `WipeTowerIntegration::append_tcr`:
            // `on_first_layer()` (or `nozzle_temperature == 0`) selects the
            // initial-layer temperature, else the other-layers temperature.
            toolchange.and_then(|toolchange| {
                let raw_tool = if *variable == "old_filament_temp" {
                    &toolchange.previous_extruder
                } else {
                    &toolchange.next_extruder
                };
                let tool = raw_tool.parse::<u32>().ok()?;
                let on_first_layer = layer.map(|ctx| ctx.layer_num <= 1).unwrap_or(true);
                Some(filament_temp_for_tool(config, tool, on_first_layer).to_string())
            })
        } else {
            None
        };
        if let Some(value) = value {
            lookup.insert((*variable).to_string(), value);
        }
    }
    // Canonical `WipeTowerIntegration::append_tcr` / `append_tcr2` zero
    // `filament_cooling_before_tower` on contact toolchanges and the first
    // layer (modelled here as `enable_tower_interface_features` / layer 1).
    if matches!(site, InjectionSite::FilamentChange) {
        let on_first_layer = layer.map(|ctx| ctx.layer_num <= 1).unwrap_or(true);
        let interface_features = config
            .get_bool("enable_tower_interface_features")
            .unwrap_or(false);
        if on_first_layer || interface_features {
            lookup.insert("filament_cooling_before_tower".to_string(), "0".to_string());
        }
    }
    lookup
}

/// The `gcode_flavor` distinctions this module acts on.
#[derive(Clone, Copy)]
enum FlavorClass {
    /// `klipper`: canonical skips the start-time bed writer-state sync.
    Klipper,
    /// `reprapfirmware`: nozzle temperature is spelled `G10 S.. P..`, and a
    /// template `G10 S..` counts as setting the nozzle temperature.
    RepRapFirmware,
    /// Every other flavour, and an absent value (Marlin).
    Other,
}

/// Resolved SEMM unload/cooling/park/load choreography parameters and tower
/// X-axis span for canonical `WipeTower2::toolchange_Unload` /
/// `toolchange_Load` emission.
struct SemmChoreography {
    flavor_klipper: bool,
    flavor_rrf: bool,
    cooling_tube_retraction: f32,
    cooling_tube_length: f32,
    parking_pos_retraction: f32,
    extra_loading_move: f32,
    high_current: bool,
    tower_x: f32,
    tower_width: f32,
    line_width: f32,
    travel_speed: f32,
}

/// Mutable nozzle motion state for stationary/advancing SEMM moves.
struct SemmMotion {
    x: f32,
    y: f32,
}

impl SemmChoreography {
    fn from_config(config: &ConfigView, flavor: FlavorClass) -> Self {
        Self {
            flavor_klipper: matches!(flavor, FlavorClass::Klipper),
            flavor_rrf: matches!(flavor, FlavorClass::RepRapFirmware),
            cooling_tube_retraction: config.get_float("cooling_tube_retraction").unwrap_or(91.5)
                as f32,
            cooling_tube_length: config.get_float("cooling_tube_length").unwrap_or(5.0) as f32,
            parking_pos_retraction: config.get_float("parking_pos_retraction").unwrap_or(92.0)
                as f32,
            extra_loading_move: config.get_float("extra_loading_move").unwrap_or(-2.0) as f32,
            high_current: config
                .get_bool("high_current_on_filament_swap")
                .unwrap_or(false),
            tower_x: config.get_float("wipe_tower_x").unwrap_or(10.0) as f32,
            tower_width: config.get_float("prime_tower_width").unwrap_or(60.0) as f32,
            line_width: config.get_float("line_width").unwrap_or(0.4) as f32,
            travel_speed: config.get_float("travel_speed").unwrap_or(120.0) as f32,
        }
    }

    /// Unload span `xl = wipe_tower_x + line_width`.
    fn unload_xl(&self) -> f32 {
        self.tower_x + self.line_width
    }

    /// Unload span `xr = wipe_tower_x + prime_tower_width - line_width`.
    fn unload_xr(&self) -> f32 {
        self.tower_x + self.tower_width - self.line_width
    }

    /// Load span with the canonical `0.75 * line_width` inset.
    fn load_xl(&self) -> f32 {
        self.tower_x + 0.75 * self.line_width
    }

    /// Load span right edge with the canonical `0.75 * line_width` inset.
    fn load_xr(&self) -> f32 {
        self.tower_x + self.tower_width - 0.75 * self.line_width
    }

    /// `WipeTowerWriter2::set_extruder_trimpot`: Marlin/other `M907 E<n>`,
    /// RepRapFirmware `M906 E<n>`, Klipper emits nothing.
    fn trimpot(&self, current: i32) -> Option<String> {
        if !self.high_current || self.flavor_klipper {
            None
        } else if self.flavor_rrf {
            Some(format!("M906 E{current}"))
        } else {
            Some(format!("M907 E{current}"))
        }
    }

    /// `WipeTowerWriter2::disable_linear_advance`.
    fn disable_linear_advance(&self, old_tool: u32) -> String {
        if self.flavor_klipper {
            "SET_PRESSURE_ADVANCE ADVANCE=0".to_string()
        } else if self.flavor_rrf {
            format!("M572 D{old_tool} S0")
        } else {
            "M900 K0".to_string()
        }
    }

    /// `wait_command` (`WipeTower.cpp`): Klipper `G4 P<ms>`, else
    /// `G4 S<seconds to 3 dp>`.
    fn wait_command(&self, seconds: f32) -> String {
        if self.flavor_klipper {
            format!("G4 P{}", (seconds * 1000.0).round() as i64)
        } else {
            format!("G4 S{seconds:.3}")
        }
    }

    /// `flush_planner_queue_command` (`WipeTower.cpp`): Klipper `M400`, else
    /// `G4 S0`.
    fn flush_queue(&self) -> &'static str {
        if self.flavor_klipper {
            "M400"
        } else {
            "G4 S0"
        }
    }

    /// Canonical `WipeTower2::toolchange_Unload` SEMM sequence: optional
    /// trimpot 750, linear-advance disable, unload retraction ladder, cooling
    /// shuttle + stamping, dwell, cooling park retract, and planner flush.
    fn emit_unload(
        &self,
        output: &mut GcodeOutputBuilder,
        config: &ConfigView,
        old_tool: u32,
        e_position: &mut f64,
    ) -> Result<(), ModuleError> {
        let push_raw = |output: &mut GcodeOutputBuilder, text: String, what: &str| {
            output
                .push_raw(text)
                .map_err(|error| ModuleError::fatal(21, format!("push_raw SEMM {what}: {error}")))
        };
        let push_retract = |output: &mut GcodeOutputBuilder,
                            length: f32,
                            speed: f32,
                            what: &str,
                            e_position: &mut f64|
         -> Result<(), ModuleError> {
            output
                .push_retract(length, speed, slicer_ir::RetractMode::Gcode)
                .map_err(|error| {
                    ModuleError::fatal(22, format!("push_retract SEMM {what}: {error}"))
                })?;
            *e_position -= f64::from(length);
            Ok(())
        };
        if let Some(text) = self.trimpot(750) {
            push_raw(output, text, "trimpot 750")?;
        }
        push_raw(
            output,
            self.disable_linear_advance(old_tool),
            "linear advance",
        )?;

        let unloading_speed_start =
            tool_config_f32(config, old_tool, "filament_unloading_speed_start").unwrap_or(100.0);
        let unloading_speed =
            tool_config_f32(config, old_tool, "filament_unloading_speed").unwrap_or(90.0);

        if self.cooling_tube_retraction != 0.0 || self.cooling_tube_length != 0.0 {
            let total_retraction_distance =
                self.cooling_tube_retraction + self.cooling_tube_length / 2.0 - 15.0;
            push_retract(
                output,
                15.0,
                unloading_speed_start * 60.0,
                "unload initial",
                e_position,
            )?;
            push_retract(
                output,
                0.70 * total_retraction_distance,
                unloading_speed * 60.0,
                "unload 0.70",
                e_position,
            )?;
            push_retract(
                output,
                0.20 * total_retraction_distance,
                0.5 * unloading_speed * 60.0,
                "unload 0.20",
                e_position,
            )?;
            push_retract(
                output,
                0.10 * total_retraction_distance,
                0.3 * unloading_speed * 60.0,
                "unload 0.10",
                e_position,
            )?;
        }

        let xl = self.unload_xl();
        let xr = self.unload_xr();
        let mut motion = SemmMotion {
            x: xl,
            y: self.line_width / 2.0,
        };
        let cooling_moves =
            tool_config_i64(config, old_tool, "filament_cooling_moves").unwrap_or(4);
        if cooling_moves > 0 && self.cooling_tube_length != 0.0 {
            let initial_speed =
                tool_config_f32(config, old_tool, "filament_cooling_initial_speed").unwrap_or(2.2);
            let final_speed =
                tool_config_f32(config, old_tool, "filament_cooling_final_speed").unwrap_or(3.4);
            let speed_inc = (final_speed - initial_speed) / (2.0 * cooling_moves as f32 - 1.0);
            let stamping_distance =
                tool_config_f32(config, old_tool, "filament_stamping_distance").unwrap_or(0.0);
            let stamping_loading_speed =
                tool_config_f32(config, old_tool, "filament_stamping_loading_speed").unwrap_or(0.0);
            let stamping_dist_e = stamping_distance + self.cooling_tube_length / 2.0;
            let old_x = xl;
            let turning_point = xr;
            for i in 0..cooling_moves {
                if i > 0 && stamping_distance != 0.0 && stamping_loading_speed > 0.0 {
                    let dir = if turning_point - old_x > 0.0 {
                        1.0
                    } else {
                        -1.0
                    };
                    let stamping_turning_point = (old_x + 20.0 * dir).clamp(xl, xr);
                    if stamping_dist_e > 5.0 {
                        let cent = motion.x;
                        load_move_x_advanced(
                            output,
                            &mut motion,
                            stamping_turning_point,
                            stamping_dist_e - 5.0,
                            stamping_loading_speed,
                            200.0,
                            e_position,
                        )?;
                        load_move_x_advanced(
                            output,
                            &mut motion,
                            cent,
                            5.0,
                            stamping_loading_speed,
                            self.travel_speed,
                            e_position,
                        )?;
                        push_semm_move(
                            output,
                            cent,
                            motion.y,
                            None,
                            Some(self.travel_speed * 60.0),
                            e_position,
                        )?;
                        motion.x = cent;
                    } else {
                        load_move_x_advanced_there_and_back(
                            output,
                            &mut motion,
                            stamping_turning_point,
                            stamping_dist_e,
                            stamping_loading_speed,
                            self.travel_speed,
                            e_position,
                        )?;
                    }
                    push_retract(
                        output,
                        stamping_dist_e,
                        unloading_speed * 60.0,
                        "stamping",
                        e_position,
                    )?;
                }
                let s0 = initial_speed + speed_inc * (2.0 * i as f32);
                if s0 > 0.0 {
                    load_move_x_advanced(
                        output,
                        &mut motion,
                        turning_point,
                        self.cooling_tube_length,
                        s0,
                        50.0,
                        e_position,
                    )?;
                }
                let s1 = s0 + speed_inc;
                if s1 > 0.0 {
                    load_move_x_advanced(
                        output,
                        &mut motion,
                        old_x,
                        -self.cooling_tube_length,
                        s1,
                        50.0,
                        e_position,
                    )?;
                }
            }
        }

        let delay = tool_config_f32(config, old_tool, "filament_toolchange_delay").unwrap_or(0.0);
        if delay > 0.0 {
            push_raw(output, self.wait_command(delay), "dwell")?;
        }
        let e_park = -self.cooling_tube_length / 2.0 + self.parking_pos_retraction
            - self.cooling_tube_retraction;
        if e_park != 0.0 {
            push_retract(output, e_park, 2000.0, "park", e_position)?;
        }
        push_raw(output, self.flush_queue().to_string(), "unload flush")?;
        Ok(())
    }

    /// Canonical `WipeTower2::toolchange_Load` SEMM sequence: three-phase load
    /// ladder with return travel, planner flush, and optional trimpot 550.
    fn emit_load(
        &self,
        output: &mut GcodeOutputBuilder,
        config: &ConfigView,
        new_tool: u32,
        e_position: &mut f64,
    ) -> Result<(), ModuleError> {
        let loading_speed_start =
            tool_config_f32(config, new_tool, "filament_loading_speed_start").unwrap_or(3.0);
        let loading_speed =
            tool_config_f32(config, new_tool, "filament_loading_speed").unwrap_or(28.0);
        if self.parking_pos_retraction != 0.0 || self.extra_loading_move != 0.0 {
            let old_x = self.load_xl();
            let turning_point = self.load_xr();
            let edist = self.parking_pos_retraction + self.extra_loading_move;
            let mut motion = SemmMotion {
                x: old_x,
                y: self.line_width / 2.0,
            };
            let unretract_length = 0.2 * edist;
            output
                .push_unretract(
                    unretract_length,
                    60.0 * loading_speed_start,
                    slicer_ir::RetractMode::Gcode,
                )
                .map_err(|error| {
                    ModuleError::fatal(23, format!("push_unretract SEMM load: {error}"))
                })?;
            *e_position += f64::from(unretract_length);
            load_move_x_advanced(
                output,
                &mut motion,
                turning_point,
                0.7 * edist,
                loading_speed,
                50.0,
                e_position,
            )?;
            load_move_x_advanced(
                output,
                &mut motion,
                old_x,
                0.1 * edist,
                0.1 * loading_speed,
                50.0,
                e_position,
            )?;
            push_semm_move(
                output,
                old_x,
                motion.y,
                None,
                Some(self.travel_speed * 60.0),
                e_position,
            )?;
        }
        output
            .push_raw(self.flush_queue().to_string())
            .map_err(|error| {
                ModuleError::fatal(24, format!("push_raw SEMM load flush: {error}"))
            })?;
        if let Some(text) = self.trimpot(550) {
            output.push_raw(text).map_err(|error| {
                ModuleError::fatal(24, format!("push_raw SEMM trimpot 550: {error}"))
            })?;
        }
        Ok(())
    }
}

/// Advance the running absolute-E position over one command exactly as the
/// serializer's accumulator does (`Move { e: Some }` is an absolute anchor,
/// retracts/unretracts are deltas, `G92 E` resets).
fn advance_e_position(command: &GCodeCommand, e_position: &mut f64) {
    match command {
        GCodeCommand::Move { e: Some(e), .. } => *e_position = f64::from(*e),
        GCodeCommand::Retract {
            length,
            mode: slicer_ir::RetractMode::Gcode,
            ..
        } => *e_position -= f64::from(*length),
        GCodeCommand::Unretract {
            length,
            mode: slicer_ir::RetractMode::Gcode,
            ..
        } => *e_position += f64::from(*length),
        GCodeCommand::Raw { text } => {
            if let Some(value) = parse_g92_e(text) {
                *e_position = value;
            }
        }
        _ => {}
    }
}

/// Parse a `G92 E<value>` raw command's E coordinate.
fn parse_g92_e(text: &str) -> Option<f64> {
    let trimmed = text.trim();
    if !trimmed.starts_with("G92") {
        return None;
    }
    for token in trimmed.split_whitespace().skip(1) {
        if let Some(value) = token.strip_prefix('E') {
            return value.parse::<f64>().ok();
        }
    }
    None
}

/// Push one `ExtrusionRole::WipeTower` move for SEMM choreography. `e` is the
/// relative extrusion delta (zero-E when `None`); the IR command carries the
/// absolute-E anchor derived from `e_position`.
fn push_semm_move(
    output: &mut GcodeOutputBuilder,
    x: f32,
    y: f32,
    e: Option<f32>,
    f: Option<f32>,
    e_position: &mut f64,
) -> Result<(), ModuleError> {
    let absolute_e = e.map(|delta| {
        let target = (*e_position + f64::from(delta)) as f32;
        *e_position = f64::from(target);
        target
    });
    output
        .push_move(GcodeMoveCmd::new(
            Some(x),
            Some(y),
            None,
            absolute_e,
            f,
            ExtrusionRole::WipeTower,
        ))
        .map_err(|error| ModuleError::fatal(20, format!("push_move SEMM: {error}")))
}

/// `WipeTower2::WipeTowerWriter2::load_move_x_advanced`: extrude `loading_dist`
/// while moving toward `farthest_x` in time `|loading_dist / loading_speed|`,
/// clamping the X speed to `max_x_speed` by shortening the X travel.
fn load_move_x_advanced(
    output: &mut GcodeOutputBuilder,
    motion: &mut SemmMotion,
    farthest_x: f32,
    loading_dist: f32,
    loading_speed: f32,
    max_x_speed: f32,
    e_position: &mut f64,
) -> Result<(), ModuleError> {
    if loading_speed <= 0.0 || loading_dist == 0.0 {
        return Ok(());
    }
    let time = (loading_dist / loading_speed).abs();
    if time <= 0.0 || !time.is_finite() {
        return Ok(());
    }
    let mut x_distance = (farthest_x - motion.x).abs();
    let mut x_speed = x_distance / time;
    if x_speed > max_x_speed {
        x_distance = max_x_speed * time;
        x_speed = max_x_speed;
    }
    let dir = if farthest_x >= motion.x { 1.0 } else { -1.0 };
    let end_x = motion.x + dir * x_distance;
    push_semm_move(
        output,
        end_x,
        motion.y,
        Some(loading_dist),
        Some(x_speed * 60.0),
        e_position,
    )?;
    motion.x = end_x;
    Ok(())
}

/// `WipeTower2::WipeTowerWriter2::load_move_x_advanced_there_and_back`: `n`
/// out-and-back pairs distributing `e_dist` across X travel limited to
/// `x_speed` (mm/s).
fn load_move_x_advanced_there_and_back(
    output: &mut GcodeOutputBuilder,
    motion: &mut SemmMotion,
    farthest_x: f32,
    e_dist: f32,
    e_speed: f32,
    x_speed: f32,
    e_position: &mut f64,
) -> Result<(), ModuleError> {
    if e_speed <= 0.0 || e_dist == 0.0 || x_speed <= 0.0 {
        return Ok(());
    }
    let old_x = motion.x;
    let time = (e_dist / e_speed).abs();
    if time <= 0.0 || !time.is_finite() {
        return Ok(());
    }
    let x_max_dist = (farthest_x - old_x).abs();
    let x_dist = x_speed * time;
    if x_max_dist <= 0.0 || x_dist <= 0.0 {
        return Ok(());
    }
    let n = (x_dist / (2.0 * x_max_dist) + 1.0).trunc() as usize;
    if n == 0 {
        return Ok(());
    }
    let r = 2.0 * n as f32 * x_max_dist / x_dist;
    let dir = if farthest_x > old_x { 1.0 } else { -1.0 };
    let end_x = old_x + dir * x_max_dist / r;
    let e_each = e_dist / (2.0 * n as f32);
    let f = x_speed * 60.0;
    for _ in 0..n {
        push_semm_move(output, end_x, motion.y, Some(e_each), Some(f), e_position)?;
        push_semm_move(output, old_x, motion.y, Some(e_each), Some(f), e_position)?;
    }
    motion.x = old_x;
    Ok(())
}

/// Whether a resolved custom G-code sets a temperature.
///
/// Ported from canonical `custom_gcode_sets_temperature` (anonymous namespace
/// in `GCode.cpp`). Every line is scanned after skipping leading spaces and
/// tabs: a line starting `M<int>` with `<int>` equal to `set` or `wait` counts
/// whether or not an `S` follows; a line starting `G10` counts only when
/// `include_g10` is set and an `S<int>` parses before any `;`. Comment-led
/// lines, lowercase codes and other numbers (`M1040`) do not count. The
/// parsed `S` value is not returned: canonical's bed consumer ignores it
/// (`#if 0` in `GCode::_print_first_layer_bed_temperature`) and the port has
/// no nozzle writer state to feed it to.
fn custom_gcode_sets_temperature(gcode: &str, set: u32, wait: u32, include_g10: bool) -> bool {
    gcode
        .split(['\r', '\n'])
        .any(|line| line_sets_temperature(line.as_bytes(), set, wait, include_g10))
}

/// One line of [`custom_gcode_sets_temperature`]'s scan.
fn line_sets_temperature(line: &[u8], set: u32, wait: u32, include_g10: bool) -> bool {
    let mut p = 0;
    while p < line.len() && matches!(line[p], b' ' | b'\t') {
        p += 1;
    }
    let is_g = match line.get(p) {
        Some(b'M') => false,
        Some(b'G') if include_g10 => true,
        _ => return false,
    };
    p += 1;
    let Some((code, used)) = parse_c_long(&line[p..]) else {
        return false;
    };
    if !is_g {
        return code == i64::from(set) || code == i64::from(wait);
    }
    if code != 10 {
        return false;
    }
    p += used;
    // G10 counts only once an `S<int>` parses on the same line, before any
    // comment, because G10 has other uses.
    while p < line.len() && line[p] != b';' {
        while p < line.len() && matches!(line[p], b' ' | b'\t') {
            p += 1;
        }
        if line.get(p) == Some(&b'S') {
            p += 1;
            while p < line.len() && matches!(line[p], b' ' | b'\t') {
                p += 1;
            }
            if parse_c_long(&line[p..]).is_some() {
                return true;
            }
        } else {
            while p < line.len() && !matches!(line[p], b' ' | b'\t' | b';') {
                p += 1;
            }
        }
    }
    false
}

/// `strtol(.., 10)` on a byte slice: skips leading blanks, accepts one sign,
/// and returns the value plus the bytes consumed, or `None` when no digit
/// follows.
fn parse_c_long(bytes: &[u8]) -> Option<(i64, usize)> {
    let mut p = 0;
    while p < bytes.len() && matches!(bytes[p], b' ' | b'\t' | 0x0b | 0x0c) {
        p += 1;
    }
    let negative = match bytes.get(p) {
        Some(b'-') => {
            p += 1;
            true
        }
        Some(b'+') => {
            p += 1;
            false
        }
        _ => false,
    };
    let digits_start = p;
    let mut value: i64 = 0;
    while let Some(digit) = bytes.get(p).filter(|b| b.is_ascii_digit()) {
        value = value
            .saturating_mul(10)
            .saturating_add(i64::from(digit - b'0'));
        p += 1;
    }
    if p == digits_start {
        return None;
    }
    Some((if negative { -value } else { value }, p))
}

/// Renders one `ConfigValue` as the text a `[key]` placeholder substitutes to,
/// or `None` when the value has no single-value rendering.
///
/// `ConfigValue::List` resolves to its **first element**. Real 3MF input
/// supplies per-extruder settings as vectors — `nozzle_diameter` arrives as
/// `['0.4']`, a `List`, never a scalar — and canonical reads element 0 when a
/// placeholder needs a single value (`nozzle_temperature_initial_layer
/// .get_at(0)` in `GCode::_do_export`'s `; first_layer_temperature = %d`
/// preamble). Without this the module's headline placeholders are inert for
/// every real slice.
///
/// An **empty** list yields `None`, so the key stays out of the lookup and its
/// placeholder stays unresolved (passed through verbatim, and warned about).
/// Substituting an empty string instead would silently emit `M104 S`, which
/// `design.md` §Rejected alternatives rules out.
///
/// `Percent` and `FloatOrPercent` stay unrendered: they are meaningless without
/// the base they resolve against.
fn format_placeholder_value(value: &ConfigValue) -> Option<String> {
    match value {
        ConfigValue::String(s) => Some(s.clone()),
        ConfigValue::Int(i) => Some(i.to_string()),
        ConfigValue::Float(f) => Some(f.to_string()),
        ConfigValue::Bool(b) => Some(b.to_string()),
        ConfigValue::List(items) => items.first().and_then(format_placeholder_value),
        _ => None,
    }
}

/// Whether a rendered placeholder value is numerically zero.
fn placeholder_is_zero(value: &str) -> bool {
    value
        .trim()
        .parse::<f64>()
        .is_ok_and(|number| number == 0.0)
}

/// Single-pass left-to-right placeholder substitution.
///
/// Replaces `[snake_case_key]` with the corresponding value from `lookup`.
/// Returns the rendered text plus the sorted, deduplicated list of bracketed
/// keys that had no entry in `lookup`. The rendered text keeps the verbatim
/// `[key]` for an unresolved key; the unresolved list exists so the caller can
/// warn about them once, not so it can fail.
///
/// An unclosed `[` with no `]` before end-of-line is literal text and is *not*
/// a failure. No recursion; substituted values are not re-scanned.
///
/// The scan stays byte-oriented: `[`, `]` and `\n` are ASCII, and UTF-8 is
/// self-synchronising, so any byte equal to one of them is always at a char
/// boundary. Literal runs are therefore copied as whole `&str` slices, which
/// keeps multi-byte characters intact.
fn substitute_placeholders(
    template: &str,
    lookup: &HashMap<String, String>,
    vector_lookup: &HashMap<String, Vec<String>>,
) -> (String, Vec<String>) {
    let mut out = String::with_capacity(template.len());
    let mut unresolved: BTreeSet<String> = BTreeSet::new();
    let bytes = template.as_bytes();
    let mut i = 0;
    // Start of the literal run pending copy into `out`.
    let mut run_start = 0;
    while i < bytes.len() {
        if bytes[i] != b'[' {
            i += 1;
            continue;
        }
        // Flush the literal run that ends at this '['.
        out.push_str(&template[run_start..i]);

        // Found '['. Scan for its matching ']' on the same line, tracking
        // nesting so `[key[i]]` consumes both closing brackets.
        let mut j = i + 1;
        let mut depth = 1usize;
        let mut found = None;
        while j < bytes.len() && bytes[j] != b'\n' {
            if bytes[j] == b'[' {
                depth += 1;
            } else if bytes[j] == b']' {
                depth -= 1;
                if depth == 0 {
                    found = Some(j);
                    break;
                }
            }
            j += 1;
        }
        match found {
            Some(end) => {
                let key = &template[i + 1..end];
                if let Some(val) = lookup.get(key) {
                    out.push_str(val);
                } else if let Some((name, index)) = parse_vector_placeholder(key) {
                    match vector_lookup.get(name).and_then(|values| values.get(index)) {
                        Some(val) => out.push_str(val),
                        None => {
                            // Unknown vector or out-of-bounds index: keep the
                            // bracketed token verbatim and warn-and-pass.
                            unresolved.insert(key.to_string());
                            out.push_str(&template[i..=end]);
                        }
                    }
                } else {
                    // Unresolved key: keep it verbatim (brackets included) and
                    // report it so the caller can warn once.
                    unresolved.insert(key.to_string());
                    out.push_str(&template[i..=end]);
                }
                i = end + 1;
            }
            None => {
                // Unclosed '['. Treat remainder of this line as literal.
                let line_end = j; // position of '\n' or bytes.len()
                out.push_str(&template[i..line_end]);
                i = line_end;
            }
        }
        run_start = i;
    }
    // Flush the trailing literal run.
    out.push_str(&template[run_start..]);
    (out, unresolved.into_iter().collect())
}

/// Parses the inner content of a bracketed vector placeholder: `name[digits]`
/// (the outer brackets have already been stripped by the scanner).
fn parse_vector_placeholder(key: &str) -> Option<(&str, usize)> {
    let open = key.find('[')?;
    let name = &key[..open];
    let index_text = key[open + 1..].strip_suffix(']')?;
    if name.is_empty() || index_text.is_empty() {
        return None;
    }
    if !index_text.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    Some((name, index_text.parse::<usize>().ok()?))
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
