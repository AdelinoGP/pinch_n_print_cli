// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/PrintConfig.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Single-source-of-truth declaration of [`ResolvedConfig`].
//!
//! Every declared field is described exactly once via the
//! [`declare_resolved_config!`] DSL near the bottom of this file. The macro
//! expands a single declaration list into:
//!
//! - the `pub struct ResolvedConfig { ... }` definition with all fields,
//! - `impl Default for ResolvedConfig` with all initializers,
//! - `impl PartialEq` / `impl Eq` / `impl Hash` for `ResolvedConfig`, generated
//!   from the same list through [`ConfigFieldCompare`], plus the
//!   `ResolvedConfig::FIELD_NAMES` declared-field roster,
//! - `impl ResolvedConfig { pub fn apply_cli_key(...) -> Result<bool, _> }`
//!   that dispatches a `(ConfigKey, ConfigValue)` pair onto the matching field
//!   with strict per-variant type checking.
//!
//! Adding a new field requires editing one line in the macro invocation. The
//! host-side resolver in `slicer-runtime::config_resolution` is a thin loop over
//! `apply_cli_key`.

#[cfg(test)]
use std::collections::HashMap;

use crate::bed_temp::{BedTempFormula, BedType};
use crate::config_schema::VectorScope;

use crate::slice_ir::{
    ConfigValue, InfillType, SlicingMode, SupportType, WallGenerator, SLICING_MODE_VALUES,
};

/// A host-side `float_or_percent` value, retaining whether the literal is a
/// percentage until the consuming module supplies its base.
#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
pub struct ResolvedFloatOrPercent {
    /// Absolute value, or percentage magnitude when `is_percent` is true.
    pub value: f64,
    /// Whether `value` is a percentage of the consumer's base.
    pub is_percent: bool,
}

/// Resolve `support_line_width` to millimetres. A percentage is of the nozzle
/// diameter; the default `0` is auto and resolves to `line_width` (canonical
/// `Flow::support_material_flow`, `Flow.cpp`, which falls back to the object
/// line width when the value is not positive), and a non-positive
/// `line_width` (Orca's auto `0`) resolves on to the nozzle diameter.
pub fn resolve_support_line_width_mm(
    value: ResolvedFloatOrPercent,
    line_width_mm: f32,
    nozzle_diameter_mm: f32,
) -> f32 {
    if value.is_percent {
        value.value as f32 / 100.0 * nozzle_diameter_mm
    } else if value.value != 0.0 {
        value.value as f32
    } else if line_width_mm > 0.0 {
        line_width_mm
    } else {
        nozzle_diameter_mm
    }
}

/// Resolve `initial_layer_line_width` to millimetres. Percentages use the
/// nozzle diameter as their base; an absolute value, including the zero auto
/// sentinel, passes through unchanged for the role-width resolver to handle.
pub fn resolve_initial_layer_line_width_mm(
    value: ResolvedFloatOrPercent,
    nozzle_diameter_mm: f32,
) -> f32 {
    if value.is_percent {
        value.value as f32 / 100.0 * nozzle_diameter_mm
    } else {
        value.value as f32
    }
}

/// Effective spiral-vase parameters, read from [`ResolvedConfig::extensions`]
/// by [`ResolvedConfig::spiral_vase_config`].
///
/// Mirrors canonical `PrintConfig` `spiral_mode`, `spiral_mode_smooth`,
/// `spiral_mode_max_xy_smoothing`, `spiral_starting_flow_ratio`,
/// `spiral_finishing_flow_ratio`, and `use_relative_e_distances`
/// (`PrintConfig.cpp`) plus the nozzle diameter base used to resolve the
/// smoothing cap. `spiral_mode_max_xy_smoothing` is resolved to millimetres
/// against `nozzle_diameter` (canonical `GCode::process_layers`:
/// `get_abs_value("spiral_mode_max_xy_smoothing", nozzle_diameter)`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpiralVaseConfig {
    /// `spiral_mode`: run the SpiralVase post-stage.
    pub enabled: bool,
    /// `spiral_mode_smooth`: interpolate XY toward the previous layer.
    pub smooth: bool,
    /// `spiral_mode_max_xy_smoothing` resolved to millimetres.
    pub max_xy_smoothing_mm: f32,
    /// `spiral_starting_flow_ratio` (canonical `coFloat`, `0.0..=1.0`).
    pub starting_flow_ratio: f32,
    /// `spiral_finishing_flow_ratio` (canonical `coFloat`, `0.0..=1.0`).
    pub finishing_flow_ratio: f32,
    /// `use_relative_e_distances`: transition flow ramps require relative E.
    pub use_relative_e_distances: bool,
}

impl Default for SpiralVaseConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            smooth: false,
            max_xy_smoothing_mm: 0.8,
            starting_flow_ratio: 0.0,
            finishing_flow_ratio: 0.0,
            use_relative_e_distances: true,
        }
    }
}

impl Default for ResolvedFloatOrPercent {
    fn default() -> Self {
        Self {
            value: 0.0,
            is_percent: false,
        }
    }
}

impl PartialEq for ResolvedFloatOrPercent {
    fn eq(&self, other: &Self) -> bool {
        self.value.to_bits() == other.value.to_bits() && self.is_percent == other.is_percent
    }
}

impl Eq for ResolvedFloatOrPercent {}

impl std::hash::Hash for ResolvedFloatOrPercent {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.value.to_bits().hash(state);
        self.is_percent.hash(state);
    }
}

/// AC-13 oracle: the hand-written `to_config_map` as it stood before the
/// [`declare_resolved_config!`] macro generated the production map from the
/// `cli` / `cli_opt` / `plain` rows. The body below is kept verbatim — same
/// keys, same renderings, same comments — so the generated map can be
/// falsified against it.
#[cfg(test)]
impl ResolvedConfig {
    /// Flattens this config into a `HashMap<key, ConfigValue>` of effective
    /// slicer settings.
    ///
    /// Single source of truth for two consumers that previously kept divergent
    /// copies (gcode `CONFIG_BLOCK` emission and the per-region `ConfigView`
    /// handed to layer-tier modules). `Option`-typed fields that are `None` are
    /// omitted; enum fields are emitted as their `Debug` string; module-supplied
    /// `extensions` keys are merged through unchanged. Consumers that must
    /// restrict visibility (e.g. the per-module config view) filter this map to
    /// their declared keys.
    #[must_use]
    fn legacy_to_config_map(&self) -> HashMap<String, ConfigValue> {
        let mut m: HashMap<String, ConfigValue> = HashMap::new();
        m.insert("layer_height".into(), ConfigValue::Float(self.layer_height));
        m.insert("line_width".into(), ConfigValue::Float(self.line_width));
        m.insert(
            "initial_layer_print_height".into(),
            ConfigValue::Float(self.initial_layer_print_height),
        );
        m.insert(
            "initial_layer_line_width".into(),
            ConfigValue::FloatOrPercent {
                value: self.initial_layer_line_width.value,
                is_percent: self.initial_layer_line_width.is_percent,
            },
        );
        m.insert(
            "wall_loops".into(),
            ConfigValue::Int(i64::from(self.wall_loops)),
        );
        m.insert(
            "outer_wall_speed".into(),
            ConfigValue::Float(f64::from(self.outer_wall_speed)),
        );
        m.insert(
            "inner_wall_speed".into(),
            ConfigValue::Float(f64::from(self.inner_wall_speed)),
        );
        m.insert(
            "wall_generator".into(),
            ConfigValue::String(format!("{:?}", self.wall_generator)),
        );
        if let Some(v) = self.arachne_min_feature_size {
            m.insert(
                "arachne_min_feature_size".into(),
                ConfigValue::Float(f64::from(v)),
            );
        }
        m.insert(
            "infill_type".into(),
            ConfigValue::String(format!("{:?}", self.infill_type)),
        );
        m.insert(
            "sparse_infill_density".into(),
            ConfigValue::Float(f64::from(self.sparse_infill_density)),
        );
        m.insert(
            "infill_overlap".into(),
            ConfigValue::Float(f64::from(self.infill_overlap)),
        );
        m.insert(
            "infill_direction".into(),
            ConfigValue::Float(f64::from(self.infill_direction)),
        );
        m.insert(
            "sparse_infill_speed".into(),
            ConfigValue::Float(f64::from(self.sparse_infill_speed)),
        );
        m.insert(
            "solid_infill_speed".into(),
            ConfigValue::Float(f64::from(self.solid_infill_speed)),
        );
        m.insert(
            "top_shell_layers".into(),
            ConfigValue::Int(i64::from(self.top_shell_layers)),
        );
        m.insert(
            "bottom_shell_layers".into(),
            ConfigValue::Int(i64::from(self.bottom_shell_layers)),
        );
        m.insert(
            "top_fill_holder".into(),
            ConfigValue::String(self.top_fill_holder.clone()),
        );
        m.insert(
            "bottom_fill_holder".into(),
            ConfigValue::String(self.bottom_fill_holder.clone()),
        );
        m.insert(
            "bridge_fill_holder".into(),
            ConfigValue::String(self.bridge_fill_holder.clone()),
        );
        m.insert(
            "sparse_fill_holder".into(),
            ConfigValue::String(self.sparse_fill_holder.clone()),
        );
        m.insert(
            "enable_support".into(),
            ConfigValue::Bool(self.support_enabled),
        );
        m.insert(
            "support_type".into(),
            // Canonical spelling, not the Rust variant name: this map is read
            // back by `canonical_support_family`, whose alias table matches
            // `tree*` / `normal*` case-sensitively. `format!("{:?}")` emitted
            // `Tree`, which fell through to the traditional family.
            ConfigValue::String(self.support_type.as_canonical_str().to_string()),
        );
        m.insert(
            "support_threshold_angle".into(),
            ConfigValue::Float(f64::from(self.support_threshold_angle)),
        );
        m.insert(
            "support_expansion".into(),
            ConfigValue::Float(f64::from(self.support_expansion)),
        );
        m.insert(
            "support_top_z_distance".into(),
            ConfigValue::Float(f64::from(self.support_top_z_distance)),
        );
        m.insert(
            "support_bottom_z_distance".into(),
            ConfigValue::Float(f64::from(self.support_bottom_z_distance)),
        );
        m.insert(
            "support_threshold_overlap".into(),
            ConfigValue::FloatOrPercent {
                value: self.support_threshold_overlap.value,
                is_percent: self.support_threshold_overlap.is_percent,
            },
        );
        m.insert(
            "support_line_width".into(),
            ConfigValue::FloatOrPercent {
                value: self.support_line_width.value,
                is_percent: self.support_line_width.is_percent,
            },
        );
        m.insert(
            "bridge_no_support".into(),
            ConfigValue::Bool(self.bridge_no_support),
        );
        m.insert(
            "enforce_support_layers".into(),
            ConfigValue::Int(i64::from(self.enforce_support_layers)),
        );
        m.insert(
            "support_critical_regions_only".into(),
            ConfigValue::Bool(self.support_critical_regions_only),
        );
        m.insert(
            "support_remove_small_overhang".into(),
            ConfigValue::Bool(self.support_remove_small_overhang),
        );
        m.insert(
            "support_object_first_layer_gap".into(),
            ConfigValue::Float(f64::from(self.support_object_first_layer_gap)),
        );
        // Wayfinder ticket 50 (P43): `machine-gcode-emit` reads this through
        // its manifest-declared schema to skip the first `change_filament_gcode`
        // injection; the host serializer reads the field directly. Canonical
        // `coBool` default false.
        m.insert(
            "manual_filament_change".into(),
            ConfigValue::Bool(self.manual_filament_change),
        );
        if let Some(v) = self.nonplanar_max_angle_deg {
            m.insert(
                "nonplanar_max_angle_deg".into(),
                ConfigValue::Float(f64::from(v)),
            );
        }
        if let Some(v) = self.nonplanar_shell_count {
            m.insert(
                "nonplanar_shell_count".into(),
                ConfigValue::Int(i64::from(v)),
            );
        }
        if let Some(v) = self.nonplanar_amplitude {
            m.insert(
                "nonplanar_amplitude".into(),
                ConfigValue::Float(f64::from(v)),
            );
        }
        if let Some(v) = self.smoothificator_target_height {
            m.insert(
                "smoothificator_target_height".into(),
                ConfigValue::Float(f64::from(v)),
            );
        }
        if let Some(v) = self.smoothificator_adaptive {
            m.insert("smoothificator_adaptive".into(), ConfigValue::Bool(v));
        }
        // Machine kinematic limits + filament density (Option fields: absent → key omitted,
        // so unset configs leave CONFIG_BLOCK bytes unchanged). A pair whose
        // variants are equal (the scalar spelling, the common case) emits as
        // the bare normal value, keeping the historical single-value spelling
        // byte-stable; a pair with a distinct stealth variant emits as the
        // canonical comma-separated `coFloats` pair so the stealth value
        // round-trips. `silent_mode` is intentionally omitted — host-only
        // estimator control like `disable_m73` (P18 precedent).
        for (key, v) in [
            (
                "machine_max_acceleration_extruding",
                self.machine_max_acceleration_extruding,
            ),
            (
                "machine_max_acceleration_travel",
                self.machine_max_acceleration_travel,
            ),
            ("machine_max_speed_x", self.machine_max_speed_x),
            ("machine_max_speed_y", self.machine_max_speed_y),
            ("machine_max_speed_z", self.machine_max_speed_z),
            ("machine_max_speed_e", self.machine_max_speed_e),
            ("machine_max_jerk_x", self.machine_max_jerk_x),
            ("machine_max_jerk_y", self.machine_max_jerk_y),
            ("machine_max_jerk_z", self.machine_max_jerk_z),
            ("machine_max_jerk_e", self.machine_max_jerk_e),
        ] {
            if let Some(pair) = v {
                if pair.normal.to_bits() == pair.stealth.to_bits() {
                    m.insert(key.into(), ConfigValue::Float(f64::from(pair.normal)));
                } else {
                    m.insert(
                        key.into(),
                        ConfigValue::List(vec![
                            ConfigValue::Float(f64::from(pair.normal)),
                            ConfigValue::Float(f64::from(pair.stealth)),
                        ]),
                    );
                }
            }
        }
        // `silent_mode` is host-only estimator control; the generated map
        // carries it so generated-vs-legacy rendering stays byte-identical,
        // while `omit_from_config_block` keeps it out of the G-code block.
        m.insert("silent_mode".into(), ConfigValue::Bool(self.silent_mode));
        // `filament_density` is a print-wide scalar (ADR-0075): the authored
        // per-filament vector lives on the tool tier, so this map carries the
        // global value and an unconfigured density stays omitted — never a
        // fabricated `0` that would price every tool at zero grams.
        if let Some(density) = self.filament_density {
            m.insert("filament_density".into(), ConfigValue::Float(density));
        }
        // `printable_height` is emitted so the CONFIG_BLOCK reports the value
        // the slice actually validated against, rather than the frozen
        // `ORCA_CONFIG_PADDING` literal of the same name. The dedup in
        // `emit_config_kv` (`crates/slicer-gcode/src/serialize.rs`) makes this
        // real key shadow that literal; the padding table itself is untouched.
        m.insert(
            "printable_height".into(),
            ConfigValue::Float(f64::from(self.printable_height)),
        );
        // P40 (ticket 47): flush temp/speed ride the module placeholder seam
        // (`machine-gcode-emit` declares both keys; its generic sweep publishes
        // every declared int/float into `[key]` substitution), so unlike the
        // host-only P35 pair they must be present in this map.
        m.insert(
            "filament_flush_temp".into(),
            ConfigValue::Int(i64::from(self.filament_flush_temp)),
        );
        m.insert(
            "filament_flush_volumetric_speed".into(),
            ConfigValue::Float(f64::from(self.filament_flush_volumetric_speed)),
        );
        // mmu_segmented_region_{max_width,interlocking_depth} and interlocking_beam intentionally
        // omitted — P96 AC-8: emitting these keys would change g-code CONFIG_BLOCK bytes for all
        // prints, breaking byte-identicality vs baseline.
        // `enable_pressure_advance` / `pressure_advance` intentionally omitted —
        // host-only emission control like `disable_m73` (P18 precedent): the
        // emitter reads the typed fields directly, and emitting them would
        // change CONFIG_BLOCK bytes for every print while the adaptive
        // processor (ticket 42's returned keys) is still unimplemented.
        // Merge extension keys (module-contributed, already in ConfigValue form).
        for (k, v) in &self.extensions {
            m.insert(k.clone(), v.clone());
        }
        m
    }
}

impl ResolvedConfig {
    /// Slicing-time contour simplification in mm (OrcaSlicer `resolution`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a fixed typed
    /// field: `RegionMapIR` interns this struct, so a new typed field changes the
    /// Postcard layout and breaks the frozen 3.0.0 fixture (the same constraint
    /// that reverted the packet-10 fixed-field addition — see
    /// `crates/slicer-ir/tests/region_map_versioned_decode_tdd.rs`). An absent
    /// key reads as [`DEFAULT_RESOLUTION_MM`].
    ///
    /// The resolver applies canonical's [`RESOLUTION_FLOOR_MM`] clamp
    /// (`DynamicPrintConfig::normalize_fdm`) after the scope stack is assembled,
    /// so a caller never sees a value below the floor.
    #[must_use]
    pub fn resolution(&self) -> f32 {
        match self.extensions.get("resolution") {
            Some(ConfigValue::Float(value)) => *value as f32,
            Some(ConfigValue::Int(value)) => *value as f32,
            _ => DEFAULT_RESOLUTION_MM,
        }
    }

    /// Whether arc fitting (`enable_arc_fitting`, canonical `coBool`, default
    /// `false`) is enabled.
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. Consumed by
    /// the emitter's XY-plane `G2`/`G3` arc fitter and by both perimeter
    /// modules for the canonical `0.2 × resolution` surface-simplification
    /// tightening (`PerimeterGenerator::process_classic` /
    /// `process_arachne`). Absent or malformed values read as `false`;
    /// registry validation rejects non-bool authored values.
    #[must_use]
    pub fn enable_arc_fitting(&self) -> bool {
        match self.extensions.get("enable_arc_fitting") {
            Some(ConfigValue::Bool(value)) => *value,
            Some(ConfigValue::Int(0)) => false,
            Some(ConfigValue::Int(1)) => true,
            Some(ConfigValue::String(text)) => matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on" | "enabled"
            ),
            _ => false,
        }
    }

    /// Whether interface shells (`interface_shells`, canonical `coBool`,
    /// default `false`) are enabled.
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. Consumed by
    /// `PrePass::ShellClassification` Pass 1 (`compute_region_updates` in
    /// `crates/slicer-runtime/src/slice_postprocess_prepass.rs`): `false`
    /// subtracts the collective union of all regions/objects at the adjacent
    /// layer, `true` subtracts only the region's own same-timeline neighbour
    /// (canonical `PrintObject::detect_surfaces_type`; the canonical
    /// `!spiral_mode` conjunct is applied by the prepass resolver). Absent or
    /// malformed values read as `false`; registry validation rejects non-bool
    /// authored values.
    #[must_use]
    pub fn interface_shells(&self) -> bool {
        match self.extensions.get("interface_shells") {
            Some(ConfigValue::Bool(value)) => *value,
            Some(ConfigValue::Int(0)) => false,
            Some(ConfigValue::Int(1)) => true,
            Some(ConfigValue::String(text)) => matches!(
                text.trim().to_ascii_lowercase().as_str(),
                "true" | "1" | "yes" | "on" | "enabled"
            ),
            _ => false,
        }
    }

    /// Number of initial model layers over which canonical
    /// `GCode::_extrude` linearly ramps from the first-layer speeds to the
    /// per-role speed (`slow_down_layers`, `coInt`, default 0, min 0).
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. Absent or
    /// negative values read as `0`.
    #[must_use]
    pub fn slow_down_layers(&self) -> u32 {
        match self.extensions.get("slow_down_layers") {
            Some(ConfigValue::Int(value)) if *value >= 0 => *value as u32,
            _ => 0,
        }
    }

    /// Effective small-perimeter speed override (`small_perimeter_speed`,
    /// canonical `coFloatsOrPercents` over `outer_wall_speed`, default `50%`,
    /// min 0). A magnitude of `0` selects the canonical auto arm
    /// (`outer_wall_speed * 0.5`); a percent magnitude resolves against the
    /// live `outer_wall_speed` at emission.
    ///
    /// Carried in [`ResolvedConfig::extensions`] (a [`HOST_RUNTIME_KEYS`] row)
    /// rather than as a typed field so the frozen `RegionMapIR` Postcard layout
    /// is untouched. Absent or malformed values read as the canonical `50%`.
    #[must_use]
    pub fn small_perimeter_speed(&self) -> ResolvedFloatOrPercent {
        const DEFAULT: ResolvedFloatOrPercent = ResolvedFloatOrPercent {
            value: 50.0,
            is_percent: true,
        };
        match self.extensions.get("small_perimeter_speed") {
            Some(ConfigValue::Float(value)) if value.is_finite() => ResolvedFloatOrPercent {
                value: *value,
                is_percent: false,
            },
            Some(ConfigValue::Int(value)) => ResolvedFloatOrPercent {
                value: *value as f64,
                is_percent: false,
            },
            Some(ConfigValue::Percent(value)) if value.is_finite() => ResolvedFloatOrPercent {
                value: *value,
                is_percent: true,
            },
            Some(ConfigValue::FloatOrPercent { value, is_percent }) if value.is_finite() => {
                ResolvedFloatOrPercent {
                    value: *value,
                    is_percent: *is_percent,
                }
            }
            Some(ConfigValue::String(text)) => {
                let trimmed = text.trim();
                if let Some(percent) = trimmed.strip_suffix('%') {
                    percent
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .map_or(DEFAULT, |value| ResolvedFloatOrPercent {
                            value,
                            is_percent: true,
                        })
                } else {
                    trimmed
                        .parse::<f64>()
                        .ok()
                        .filter(|value| value.is_finite())
                        .map_or(DEFAULT, |value| ResolvedFloatOrPercent {
                            value,
                            is_percent: false,
                        })
                }
            }
            _ => DEFAULT,
        }
    }

    /// Effective small-perimeter threshold radius in millimetres
    /// (`small_perimeter_threshold`, canonical `coFloats`, default `0`, min 0).
    /// The emitter gates on its circumference (`threshold * 2 * PI`); `0`
    /// disables the small-perimeter override entirely.
    ///
    /// Carried in [`ResolvedConfig::extensions`] (a [`HOST_RUNTIME_KEYS`] row)
    /// rather than as a typed field so the frozen `RegionMapIR` Postcard layout
    /// is untouched. Absent, malformed, or non-positive values read as `0.0`.
    #[must_use]
    pub fn small_perimeter_threshold(&self) -> f32 {
        let value = match self.extensions.get("small_perimeter_threshold") {
            Some(ConfigValue::Float(value)) => Some(*value as f32),
            Some(ConfigValue::Int(value)) => Some(*value as f32),
            Some(ConfigValue::String(text)) => text.trim().parse::<f32>().ok(),
            _ => None,
        };
        match value {
            Some(value) if value.is_finite() && value > 0.0 => value,
            _ => 0.0,
        }
    }

    /// Effective mesh-slice fill rule (`slicing_mode`, canonical
    /// `PrintObjectConfig` coEnum `regular` / `even_odd` / `close_holes`,
    /// default `regular`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] (a [`HOST_RUNTIME_KEYS`] row)
    /// rather than as a typed field so the frozen `RegionMapIR` Postcard layout
    /// is untouched; per-object overrides ride the existing scope overlay.
    /// Absent reads as [`SlicingMode::Regular`]. A non-string or unknown value
    /// is rejected with a [`ConfigResolutionError::TypeMismatch`] naming
    /// `slicing_mode` (strict rejection; canonical only hints).
    ///
    /// # Errors
    ///
    /// Returns [`ConfigResolutionError::TypeMismatch`] when the carrier holds
    /// a value outside the canonical three-value enum domain.
    pub fn slicing_mode(&self) -> Result<SlicingMode, ConfigResolutionError> {
        match self.extensions.get("slicing_mode") {
            None => Ok(SlicingMode::Regular),
            Some(ConfigValue::String(raw)) => {
                SlicingMode::from_canonical_str(raw).ok_or_else(|| {
                    ConfigResolutionError::TypeMismatch {
                        key: "slicing_mode".to_owned(),
                        expected: "SlicingMode (regular | even_odd | close_holes)",
                        actual: format!("String({raw:?})"),
                    }
                })
            }
            Some(other) => Err(ConfigResolutionError::TypeMismatch {
                key: "slicing_mode".to_owned(),
                expected: "SlicingMode (regular | even_odd | close_holes)",
                actual: variant_name(other),
            }),
        }
    }

    /// Top shell thickness in millimetres (`top_shell_thickness`, canonical
    /// `coFloat`, default `0.6`, min `0`; `PrintConfig.cpp`
    /// `PrintConfigDef::init_fff_params`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. An absent,
    /// non-finite or malformed value reads as the canonical default; a
    /// negative value saturates to `0.0` (disabled) for direct fixtures.
    #[must_use]
    pub fn top_shell_thickness(&self) -> f32 {
        match self.extensions.get("top_shell_thickness") {
            Some(ConfigValue::Float(value)) if value.is_finite() => {
                if *value <= 0.0 {
                    0.0
                } else {
                    *value as f32
                }
            }
            Some(ConfigValue::Int(value)) => {
                if *value <= 0 {
                    0.0
                } else {
                    *value as f32
                }
            }
            _ => DEFAULT_TOP_SHELL_THICKNESS_MM,
        }
    }

    /// Bottom shell thickness in millimetres (`bottom_shell_thickness`,
    /// canonical `coFloat`, default `0.0`, min `0`; `PrintConfig.cpp`
    /// `PrintConfigDef::init_fff_params`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. An absent,
    /// non-finite or malformed value reads as the canonical default; a
    /// negative value saturates to `0.0` (disabled).
    #[must_use]
    pub fn bottom_shell_thickness(&self) -> f32 {
        match self.extensions.get("bottom_shell_thickness") {
            Some(ConfigValue::Float(value)) if value.is_finite() => {
                if *value <= 0.0 {
                    0.0
                } else {
                    *value as f32
                }
            }
            Some(ConfigValue::Int(value)) => {
                if *value <= 0 {
                    0.0
                } else {
                    *value as f32
                }
            }
            _ => DEFAULT_BOTTOM_SHELL_THICKNESS_MM,
        }
    }

    /// Parse a non-negative tool-index list carried in `extensions`
    /// (`first_layer_print_sequence` / `other_layers_print_sequence`).
    ///
    /// The keys are canonical `coInts` (default `{0}`) but ride this port's
    /// `float-list` wire shape with round-to-index conversion (DEV-261(a)).
    /// Absent reads the canonical `[0]` default; entries must be finite and
    /// non-negative, so a negative entry rejects with a `TypeMismatch` naming
    /// the key (DEV-261(d)).
    fn extension_tool_index_sequence(
        &self,
        key: &'static str,
    ) -> Result<Vec<u32>, ConfigResolutionError> {
        let Some(value) = self.extensions.get(key) else {
            return Ok(vec![0]);
        };
        let element_error = |actual: String| ConfigResolutionError::TypeMismatch {
            key: key.to_owned(),
            expected: "non-negative tool-index list",
            actual,
        };
        let elements: Vec<&ConfigValue> = match value {
            ConfigValue::List(items) => items.iter().collect(),
            // Mirror `extract_float_list`'s scalar tolerance for hand-written
            // configs: a bare number/list string is a one-element list.
            ConfigValue::Float(_) | ConfigValue::Int(_) | ConfigValue::String(_) => vec![value],
            other => return Err(element_error(variant_name(other))),
        };
        let mut out = Vec::with_capacity(elements.len());
        for element in elements {
            let numeric = match element {
                ConfigValue::Float(number) => *number,
                ConfigValue::Int(number) => *number as f64,
                ConfigValue::String(text) => text
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| element_error(format!("String({text:?})")))?,
                other => return Err(element_error(variant_name(other))),
            };
            if !numeric.is_finite() || numeric < 0.0 || numeric.round() > f64::from(u32::MAX) {
                return Err(element_error(format!("Float({numeric})")));
            }
            out.push(numeric.round() as u32);
        }
        Ok(out)
    }

    /// Ordered tool-index list for the first layer
    /// (`first_layer_print_sequence`, canonical `coInts`, default `{0}`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] (a [`HOST_RUNTIME_KEYS`] row)
    /// rather than as a typed field so the frozen `RegionMapIR` Postcard layout
    /// is untouched. The emitter stable-sorts layer-0 tools by this list's
    /// positions when it is at least as long as the layer's distinct tool set
    /// (canonical `apply_first_layer_order` ignore-condition). Absent reads
    /// `[0]`; a negative or non-finite entry rejects with a `TypeMismatch`
    /// naming the key.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigResolutionError::TypeMismatch`] when the carrier is not
    /// a numeric list or an entry is negative/non-finite/out of `u32` range.
    pub fn first_layer_print_sequence(&self) -> Result<Vec<u32>, ConfigResolutionError> {
        self.extension_tool_index_sequence("first_layer_print_sequence")
    }

    /// Ordered tool-index list for layers after the first
    /// (`other_layers_print_sequence`, canonical `coInts`, default `{0}`).
    ///
    /// Carried in [`ResolvedConfig::extensions`]; see
    /// [`Self::first_layer_print_sequence`] for the float-list/rounding shape
    /// and rejection contract.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigResolutionError::TypeMismatch`] when the carrier is not
    /// a numeric list or an entry is negative/non-finite/out of `u32` range.
    pub fn other_layers_print_sequence(&self) -> Result<Vec<u32>, ConfigResolutionError> {
        self.extension_tool_index_sequence("other_layers_print_sequence")
    }

    /// Repeat-cycle count for `other_layers_print_sequence`
    /// (`other_layers_print_sequence_nums`, canonical `coInt`, default `0`).
    ///
    /// Carried in [`ResolvedConfig::extensions`]. `0` disables the other-layer
    /// override; `N > 0` covers the first `N` full cycles of `len(seq)` layers
    /// after layer 0 (DEV-261(b)). Absent reads `0`.
    ///
    /// # Errors
    ///
    /// Returns [`ConfigResolutionError::TypeMismatch`] when the carrier is not
    /// a non-negative integer representable as `u32`.
    pub fn other_layers_print_sequence_nums(&self) -> Result<u32, ConfigResolutionError> {
        const KEY: &str = "other_layers_print_sequence_nums";
        let Some(value) = self.extensions.get(KEY) else {
            return Ok(0);
        };
        let error = |actual: String| ConfigResolutionError::TypeMismatch {
            key: KEY.to_owned(),
            expected: "non-negative u32",
            actual,
        };
        match value {
            ConfigValue::Int(number) => {
                u32::try_from(*number).map_err(|_| error(format!("Int({number})")))
            }
            ConfigValue::Float(number)
                if number.is_finite()
                    && number.fract() == 0.0
                    && *number >= 0.0
                    && *number <= f64::from(u32::MAX) =>
            {
                Ok(*number as u32)
            }
            ConfigValue::String(text) => text
                .trim()
                .parse::<u32>()
                .map_err(|_| error(format!("String({text:?})"))),
            other => Err(error(variant_name(other))),
        }
    }

    /// Whether canonical `GCode::_extrude` resonance avoidance applies to
    /// external-perimeter feedrates (`resonance_avoidance`, canonical `coBool`
    /// default `false`; `PrintConfig.cpp` `PrintConfigDef::init_fff_params`,
    /// print-global `MachineEnvelopeConfig` key).
    ///
    /// Carried in [`ResolvedConfig::extensions`] (a [`HOST_RUNTIME_KEYS`] row)
    /// rather than as a typed field so the frozen `RegionMapIR` Postcard layout
    /// is untouched. Absent reads as the canonical default; a malformed value
    /// is a configuration error naming the key.
    pub fn resonance_avoidance(&self) -> Result<bool, String> {
        self.extension_bool("resonance_avoidance", DEFAULT_RESONANCE_AVOIDANCE)
    }

    /// Validated `min_resonance_avoidance_speed` in mm/s (canonical `coFloat`
    /// default `70.0`, GUI min `0`; `PrintConfig.cpp`
    /// `PrintConfigDef::init_fff_params`). Carried in
    /// [`ResolvedConfig::extensions`] rather than as a typed field so the
    /// frozen `RegionMapIR` Postcard layout is untouched. Negative or
    /// non-finite values fail with an error naming the key (DEV-262(a)).
    pub fn min_resonance_avoidance_speed(&self) -> Result<f32, String> {
        self.resonance_speed_bound(
            "min_resonance_avoidance_speed",
            DEFAULT_MIN_RESONANCE_AVOIDANCE_SPEED_MM_S,
        )
    }

    /// Validated `max_resonance_avoidance_speed` in mm/s (canonical `coFloat`
    /// default `120.0`, GUI min `0`; `PrintConfig.cpp`
    /// `PrintConfigDef::init_fff_params`). See
    /// [`ResolvedConfig::min_resonance_avoidance_speed`].
    pub fn max_resonance_avoidance_speed(&self) -> Result<f32, String> {
        self.resonance_speed_bound(
            "max_resonance_avoidance_speed",
            DEFAULT_MAX_RESONANCE_AVOIDANCE_SPEED_MM_S,
        )
    }

    fn resonance_speed_bound(&self, key: &str, default: f32) -> Result<f32, String> {
        let value = self.extension_float(key, default)?;
        if value < 0.0 {
            return Err(format!(
                "config key '{key}': value {value} outside allowed range [0, +inf)"
            ));
        }
        Ok(value)
    }

    /// Validated `(min, max)` resonance-avoidance speed bounds in mm/s.
    ///
    /// Rejects negative values through the per-key accessors and an inverted
    /// range (`min > max`) with an error naming both keys. Canonical
    /// `PrintConfig.cpp` declares `min = 0` as a GUI hint and never enforces
    /// it; this port rejects the slice (DEV-262(a)).
    pub fn resonance_avoidance_speeds(&self) -> Result<(f32, f32), String> {
        let min = self.min_resonance_avoidance_speed()?;
        let max = self.max_resonance_avoidance_speed()?;
        if min > max {
            return Err(format!(
                "config keys 'min_resonance_avoidance_speed' ({min}) and \
                 'max_resonance_avoidance_speed' ({max}): min_resonance_avoidance_speed must not \
                 exceed max_resonance_avoidance_speed"
            ));
        }
        Ok((min, max))
    }

    /// Module ID holding `claim:internal-solid-fill` (ADR-0076).
    ///
    /// The internal-solid fill axis is an extension holder key declared as a
    /// [`HOST_RUNTIME_KEYS`] row (`internal_solid_fill_holder`, default
    /// [`DEFAULT_INTERNAL_SOLID_FILL_HOLDER`]). It is carried in
    /// [`ResolvedConfig::extensions`] rather than as a typed field so the
    /// frozen `RegionMapIR` Postcard layout is untouched. An absent or
    /// non-string value falls back to the default holder.
    #[must_use]
    pub fn internal_solid_fill_holder(&self) -> &str {
        match self.extensions.get("internal_solid_fill_holder") {
            Some(ConfigValue::String(holder)) => holder.as_str(),
            _ => DEFAULT_INTERNAL_SOLID_FILL_HOLDER,
        }
    }

    /// Effective `support_base_fill_holder` module ID, read from the
    /// [`ResolvedConfig::extensions`] carrier (ADR-0076, packet
    /// orca-feature-gaps_61). An absent key reads as the registry default
    /// `"traditional-support-body"`. Carried in `extensions` rather than as a
    /// fixed typed field to preserve the frozen `RegionMapIR` 3.0.0 Postcard
    /// layout.
    #[must_use]
    pub fn support_base_fill_holder(&self) -> &str {
        match self.extensions.get("support_base_fill_holder") {
            Some(ConfigValue::String(value)) if !value.is_empty() => value.as_str(),
            _ => "traditional-support-body",
        }
    }

    /// Explicit generic claim-holder entries carried by `pnp_claim_holders`.
    ///
    /// The persisted wire form is a string list whose entries are
    /// `claim_id=module_id`. A scalar string is accepted as a one-entry list
    /// (or a comma-separated list) for 3MF/profile compatibility. Returned
    /// string slices borrow this config, so scoped resolution needs no side
    /// table and the frozen Postcard layout remains unchanged.
    #[must_use]
    pub fn claim_holder_overrides(&self) -> Vec<(&str, &str)> {
        fn parse_entries<'a>(text: &'a str, entries: &mut Vec<(&'a str, &'a str)>) {
            for item in text.split(',') {
                let item = item.trim();
                if item.is_empty() {
                    continue;
                }
                if let Some((claim, holder)) = item.split_once('=') {
                    let claim = claim.trim();
                    let holder = holder.trim();
                    if !claim.is_empty() && !holder.is_empty() {
                        entries.push((claim, holder));
                    }
                }
            }
        }

        let mut entries = Vec::new();
        match self.extensions.get(CLAIM_HOLDERS_CONFIG_KEY) {
            Some(ConfigValue::List(items)) => {
                for item in items {
                    if let ConfigValue::String(text) = item {
                        parse_entries(text, &mut entries);
                    }
                }
            }
            Some(ConfigValue::String(text)) => parse_entries(text, &mut entries),
            _ => {}
        }
        entries
    }

    /// Return the explicit generic holder for `claim`, when one is configured.
    #[must_use]
    pub fn claim_holder_override(&self, claim: &str) -> Option<&str> {
        self.claim_holder_overrides()
            .into_iter()
            .find_map(|(candidate, holder)| (candidate == claim).then_some(holder))
    }

    /// Whether infill directions are rotated by the model rotation
    /// (`align_infill_direction_to_model`, canonical `PrintRegionConfig`).
    ///
    /// Carried in [`ResolvedConfig::extensions`] rather than as a typed field
    /// so the frozen `RegionMapIR` Postcard layout is untouched. Absent or
    /// non-bool values read as `false`.
    #[must_use]
    pub fn align_infill_direction_to_model(&self) -> bool {
        match self.extensions.get("align_infill_direction_to_model") {
            Some(ConfigValue::Bool(value)) => *value,
            Some(ConfigValue::Int(value)) => *value != 0,
            _ => false,
        }
    }

    /// Host-published per-object model rotation in degrees
    /// (`model_rotation_deg`), added to a fill angle under
    /// [`ResolvedConfig::align_infill_direction_to_model`].
    ///
    /// Carried in [`ResolvedConfig::extensions`]; absent or non-numeric values
    /// read as [`DEFAULT_MODEL_ROTATION_DEG`] (`0.0`).
    #[must_use]
    pub fn model_rotation_deg(&self) -> f64 {
        match self.extensions.get("model_rotation_deg") {
            Some(ConfigValue::Float(value)) => *value,
            Some(ConfigValue::Int(value)) => *value as f64,
            _ => DEFAULT_MODEL_ROTATION_DEG,
        }
    }

    /// Effective `support_interface_fill_holder` module ID, read from the
    /// [`ResolvedConfig::extensions`] carrier (ADR-0076, packet
    /// orca-feature-gaps_16). An absent key reads as the registry default
    /// `"traditional-support"`. Carried in `extensions` rather than as a fixed
    /// typed field to preserve the frozen `RegionMapIR` 3.0.0 Postcard layout.
    #[must_use]
    pub fn support_interface_fill_holder(&self) -> &str {
        match self.extensions.get("support_interface_fill_holder") {
            Some(ConfigValue::String(value)) if !value.is_empty() => value.as_str(),
            _ => "traditional-support",
        }
    }

    /// Effective `filament_max_volumetric_speed` in mm³/s for the selected
    /// tool, read from the [`ResolvedConfig::extensions`] carrier.
    ///
    /// Mirrors canonical `Extruder::max_volumetric_speed` / `GCode::_extrude`,
    /// which reads the filament setting for the active extruder. `0.0` means no
    /// explicit maximum is available; an absent key is the same "unavailable"
    /// state and also reads as `0.0`. If a zero role speed requests automatic
    /// derivation without a positive maximum, the emitter returns an error.
    ///
    /// Accepted shapes, matching [`extract_float_or_first`]'s documented
    /// envelope leniency (canonical `coFloats` wire): a `Float`, an `Int`, a
    /// numeric `String`, or a non-empty `List` whose first element is one of
    /// those; the magnitude is the entry the envelope carries, so a per-filament
    /// list is read at its first element and never indexed by tool. Empty lists,
    /// non-numeric first elements, non-numeric variants, NaN/±Inf, and negative
    /// values are rejected with a named error. Percent magnitudes and the
    /// nullable `nil` sentinel are deliberately not accepted as an absolute
    /// limit.
    pub fn filament_max_volumetric_speed(&self) -> Result<f64, String> {
        const KEY: &str = "filament_max_volumetric_speed";
        fn scalar(value: &ConfigValue) -> Result<f64, String> {
            match value {
                ConfigValue::Float(f) => Ok(*f),
                ConfigValue::Int(i) => Ok(*i as f64),
                ConfigValue::String(s) => s.trim().parse::<f64>().map_err(|_| {
                    format!("config key '{KEY}': expected a numeric value, got {s:?}")
                }),
                other => Err(format!(
                    "config key '{KEY}': expected Float, Int, a numeric String, or a non-empty \
                     List whose first element is numeric, got {}",
                    variant_name(other)
                )),
            }
        }

        let value = match self.extensions.get(KEY) {
            None => return Ok(0.0),
            Some(ConfigValue::List(items)) => match items.first() {
                Some(first) => scalar(first)?,
                None => {
                    return Err(format!(
                        "config key '{KEY}': expected a non-empty List, got an empty List"
                    ))
                }
            },
            Some(other) => scalar(other)?,
        };

        if !value.is_finite() {
            return Err(format!(
                "config key '{KEY}': value {value} must be finite (NaN and ±Inf are not a maximum)"
            ));
        }
        if value < 0.0 {
            return Err(format!(
                "config key '{KEY}': value {value} must be non-negative (0 = unavailable)"
            ));
        }
        Ok(value)
    }

    /// Effective belt-printer configuration, read from the
    /// [`ResolvedConfig::extensions`] carrier (ticket 10, P2.1).
    ///
    /// The ten P2.1 keys are declared as [`HOST_RUNTIME_KEYS`] rows rather
    /// than `cli` DSL rows, because `RegionMapIR` interns `ResolvedConfig`
    /// and a new typed field would change the Postcard layout (the frozen
    /// 3.0.0 constraint). Registry defaults are seeded into `extensions` at
    /// resolution time, so an absent key here means the caller bypassed the
    /// resolver; the defaults below still apply.
    ///
    /// A non-zero `build_plate_tilt_x` differing from the effective tilt by
    /// more than 0.01° is returned as an error naming both keys (P2.4):
    /// silently picking one would tilt the wrong frame.
    pub fn belt_config(&self) -> Result<BeltConfig, BeltConfigError> {
        let mut cfg = parse_belt_config(&|key| self.extensions.get(key))?;
        if !self.extensions.contains_key("printable_height") {
            cfg.printable_height = self.printable_height;
        }
        Ok(cfg)
    }

    /// Build a [`BeltConfig`] from a pre-resolution config source map (ticket 10).
    ///
    /// Same keys, same defaults and same written defaults as
    /// [`ResolvedConfig::belt_config`], but for callers that need the belt
    /// configuration before the resolver has run — notably the forward
    /// rotation (P2.2), which must be composed into the mesh before
    /// `resolve_runtime_scopes` bakes per-object heights. Absent keys read as
    /// the Orca defaults; malformed values are `TypeMismatch` errors naming
    /// the key, never silently defaulted.
    pub fn belt_config_from_source(
        source: &std::collections::HashMap<String, ConfigValue>,
    ) -> Result<BeltConfig, BeltConfigError> {
        parse_belt_config(&|key| source.get(key))
    }

    /// Build a [`BeltConfig`] from any key lookup — for guest modules, whose
    /// config view is the only carrier they see (`slicer_sdk::belt_floor`).
    /// Same defaults and validation as [`ResolvedConfig::belt_config`].
    pub fn belt_config_from_lookup<'a>(
        get: &dyn Fn(&str) -> Option<&'a ConfigValue>,
    ) -> Result<BeltConfig, BeltConfigError> {
        parse_belt_config(get)
    }

    /// Effective spiral-vase configuration (`spiral_mode`, `spiral_mode_smooth`,
    /// `spiral_mode_max_xy_smoothing`, `spiral_starting_flow_ratio`,
    /// `spiral_finishing_flow_ratio`, `use_relative_e_distances`), read from
    /// the [`ResolvedConfig::extensions`] carrier (packet
    /// orca-feature-gaps_25). Every error names the offending key.
    pub fn spiral_vase_config(&self) -> Result<SpiralVaseConfig, String> {
        let key = "spiral_mode_max_xy_smoothing";
        let max_xy_smoothing = match self.extensions.get(key) {
            None => ResolvedFloatOrPercent {
                value: 200.0,
                is_percent: true,
            },
            Some(ConfigValue::Float(value)) => ResolvedFloatOrPercent {
                value: *value,
                is_percent: false,
            },
            Some(ConfigValue::Int(value)) => ResolvedFloatOrPercent {
                value: *value as f64,
                is_percent: false,
            },
            Some(ConfigValue::Percent(value)) => ResolvedFloatOrPercent {
                value: *value,
                is_percent: true,
            },
            Some(ConfigValue::FloatOrPercent { value, is_percent }) => ResolvedFloatOrPercent {
                value: *value,
                is_percent: *is_percent,
            },
            Some(ConfigValue::String(text)) => {
                let trimmed = text.trim();
                let (magnitude_text, is_percent) = match trimmed.strip_suffix('%') {
                    Some(percent) => (percent.trim(), true),
                    None => (trimmed, false),
                };
                let value = magnitude_text.parse::<f64>().map_err(|_| {
                    format!(
                        "config key '{key}': expected FloatOrPercent value, got String {text:?}"
                    )
                })?;
                ResolvedFloatOrPercent { value, is_percent }
            }
            Some(other) => {
                return Err(format!(
                    "config key '{key}': expected FloatOrPercent value, got {}",
                    variant_name(other)
                ))
            }
        };
        if !max_xy_smoothing.value.is_finite() || max_xy_smoothing.value < 0.0 {
            return Err(format!(
                "config key '{key}': value {} outside allowed range [0, +inf)",
                max_xy_smoothing.value
            ));
        }
        let nozzle_diameter_mm = self.extension_float("nozzle_diameter", 0.4)?;
        let max_xy_smoothing_mm = if max_xy_smoothing.is_percent {
            max_xy_smoothing.value as f32 / 100.0 * nozzle_diameter_mm
        } else {
            max_xy_smoothing.value as f32
        };
        if !max_xy_smoothing_mm.is_finite() || !(0.0..=1000.0).contains(&max_xy_smoothing_mm) {
            return Err(format!(
                "config key '{key}': value {max_xy_smoothing_mm} outside allowed range [0, 1000]"
            ));
        }
        Ok(SpiralVaseConfig {
            enabled: self.extension_bool("spiral_mode", false)?,
            smooth: self.extension_bool("spiral_mode_smooth", false)?,
            max_xy_smoothing_mm,
            starting_flow_ratio: self.extension_float_bounded(
                "spiral_starting_flow_ratio",
                0.0,
                0.0,
                1.0,
            )?,
            finishing_flow_ratio: self.extension_float_bounded(
                "spiral_finishing_flow_ratio",
                0.0,
                0.0,
                1.0,
            )?,
            use_relative_e_distances: self.extension_bool("use_relative_e_distances", true)?,
        })
    }

    /// Build an [`crate::ImexConfig`] from this resolved config's extension carrier (ticket 09).
    pub fn imex_config(&self) -> Result<crate::ImexConfig, crate::ImexError> {
        crate::imex::parse_imex_config(|key| self.extensions.get(key))
    }

    /// Build an [`crate::ImexConfig`] from a pre-resolution config source map (ticket 09).
    pub fn imex_config_from_source(
        source: &std::collections::HashMap<String, ConfigValue>,
    ) -> Result<crate::ImexConfig, crate::ImexError> {
        crate::imex::parse_imex_config(|key| source.get(key))
    }

    /// Read a boolean host-runtime key from the `extensions` carrier.
    fn extension_bool(&self, key: &str, default: bool) -> Result<bool, String> {
        match self.extensions.get(key) {
            None => Ok(default),
            Some(ConfigValue::Bool(value)) => Ok(*value),
            Some(ConfigValue::Int(0)) => Ok(false),
            Some(ConfigValue::Int(1)) => Ok(true),
            Some(ConfigValue::String(text)) => {
                let trimmed = text.trim();
                if trimmed.eq_ignore_ascii_case("true") || trimmed == "1" {
                    Ok(true)
                } else if trimmed.eq_ignore_ascii_case("false") || trimmed == "0" {
                    Ok(false)
                } else {
                    Err(format!(
                        "config key '{key}': expected Bool value, got String {text:?}"
                    ))
                }
            }
            Some(other) => Err(format!(
                "config key '{key}': expected Bool value, got {}",
                variant_name(other)
            )),
        }
    }

    /// Read a string host-runtime key from the `extensions` carrier.
    fn extension_string(&self, key: &str, default: &str) -> Result<String, String> {
        match self.extensions.get(key) {
            None => Ok(default.to_string()),
            Some(ConfigValue::String(value)) => Ok(value.clone()),
            Some(other) => Err(format!(
                "config key '{key}': expected String value, got {}",
                variant_name(other)
            )),
        }
    }

    /// Read a finite float host-runtime key from the `extensions` carrier.
    fn extension_float(&self, key: &str, default: f32) -> Result<f32, String> {
        let Some(value) = self.extensions.get(key) else {
            return Ok(default);
        };
        let parsed = extract_float_or_first(key, value).map_err(|error| error.to_string())?;
        if !parsed.is_finite() {
            return Err(format!("config key '{key}': value {parsed} must be finite"));
        }
        Ok(parsed)
    }

    /// Read and range-check a float host-runtime key from `extensions`.
    fn extension_float_bounded(
        &self,
        key: &str,
        default: f32,
        min: f32,
        max: f32,
    ) -> Result<f32, String> {
        let value = self.extension_float(key, default)?;
        if value < min || value > max {
            return Err(format!(
                "config key '{key}': value {value} outside allowed range [{min}, {max}]"
            ));
        }
        Ok(value)
    }

    /// Read a `MachineLimitPair` host-runtime key from the `extensions` carrier.
    fn extension_machine_limit_pair(&self, key: &str) -> Result<Option<MachineLimitPair>, String> {
        let Some(value) = self.extensions.get(key) else {
            return Ok(None);
        };
        let pair = extract_machine_limit_pair(key, value).map_err(|error| error.to_string())?;
        if !pair.normal.is_finite() || !pair.stealth.is_finite() {
            return Err(format!(
                "config key '{key}': machine limit values must be finite"
            ));
        }
        Ok(Some(pair))
    }

    /// Read a `MachineLimitPair` host-runtime key and require both entries
    /// to be non-negative.
    fn non_negative_machine_limit_pair(
        &self,
        key: &str,
    ) -> Result<Option<MachineLimitPair>, String> {
        let Some(pair) = self.extension_machine_limit_pair(key)? else {
            return Ok(None);
        };
        for (index, value) in [pair.normal, pair.stealth].into_iter().enumerate() {
            if value < 0.0 {
                return Err(format!(
                    "config key '{key}'[{index}]: value {value} outside allowed range [0, +inf)"
                ));
            }
        }
        Ok(Some(pair))
    }

    /// Whether `GCode::print_machine_envelope` should emit the machine
    /// envelope (`emit_machine_limits_to_gcode`, canonical `coBool` default
    /// `true`). Host-runtime carrier: read from `extensions`; absent reads as
    /// the canonical default.
    pub fn emit_machine_limits_to_gcode(&self) -> Result<bool, String> {
        self.extension_bool("emit_machine_limits_to_gcode", true)
    }

    /// Whether the emitter should bracket object runs with firmware
    /// object-exclusion commands (`exclude_object`, canonical `coBool` default
    /// `false`, `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`).
    /// Host-runtime carrier: read from `extensions`; absent reads as the
    /// canonical default.
    pub fn exclude_object(&self) -> Result<bool, String> {
        self.extension_bool("exclude_object", false)
    }

    /// Whether the emitter should bracket object runs with
    /// `; OBJECT_START id=...` / `; OBJECT_END id=...` comments
    /// (`gcode_label_objects`, canonical `coBool` default `true`,
    /// `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`).
    pub fn gcode_label_objects(&self) -> Result<bool, String> {
        self.extension_bool("gcode_label_objects", true)
    }

    /// Whether the emitter should add per-entity verbose extrusion
    /// diagnostics (`gcode_comments`, canonical `coBool` default `false`,
    /// `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`).
    pub fn gcode_comments(&self) -> Result<bool, String> {
        self.extension_bool("gcode_comments", false)
    }

    /// Whether `ThumbnailAwareSerializer::serialize_gcode` should omit the
    /// `; CONFIG_BLOCK_START .. ; CONFIG_BLOCK_END` block
    /// (`gcode_skip_config_block`, canonical `coBool` default `false`,
    /// `GCode::_do_export` in `GCode.cpp`).
    pub fn gcode_skip_config_block(&self) -> Result<bool, String> {
        self.extension_bool("gcode_skip_config_block", false)
    }

    /// Power-loss recovery mode (`enable_power_loss_recovery`, canonical
    /// `coEnum` default `printer_configuration`). Legacy `"1"`/`"true"`
    /// normalize to [`PowerLossRecoveryMode::Enable`] and `"0"`/`"false"` to
    /// [`PowerLossRecoveryMode::Disable`], matching `PrintConfig.cpp`
    /// `handle_legacy`. Unknown values return an error naming the key.
    pub fn enable_power_loss_recovery(&self) -> Result<PowerLossRecoveryMode, String> {
        let key = "enable_power_loss_recovery";
        let raw = self.extension_string(key, "printer_configuration")?;
        match raw.trim().to_ascii_lowercase().as_str() {
            "printer_configuration" => Ok(PowerLossRecoveryMode::PrinterConfiguration),
            "enable" | "1" | "true" => Ok(PowerLossRecoveryMode::Enable),
            "disable" | "0" | "false" => Ok(PowerLossRecoveryMode::Disable),
            _ => Err(format!(
                "config key '{key}': unknown value '{raw}' (expected one of: {})",
                POWER_LOSS_RECOVERY_MODE_VALUES.join(", ")
            )),
        }
    }

    /// Input-shaping settings (`input_shaping_*`, ticket 167). Validates the
    /// shaper-type domain and the canonical frequency `[0, 1000]` and damping
    /// `[0, 1]` bounds per element; every error names the offending key.
    pub fn input_shaping_config(&self) -> Result<InputShapingConfig, String> {
        let emit = self.extension_bool("input_shaping_emit", false)?;
        let shaper_type = self.extension_string("input_shaping_type", "Default")?;
        if !INPUT_SHAPER_TYPE_VALUES.contains(&shaper_type.as_str()) {
            return Err(format!(
                "config key 'input_shaping_type': unknown value '{shaper_type}' (expected one of: {})",
                INPUT_SHAPER_TYPE_VALUES.join(", ")
            ));
        }
        let freq_x = self.extension_float_bounded("input_shaping_freq_x", 0.0, 0.0, 1000.0)?;
        let freq_y = self.extension_float_bounded("input_shaping_freq_y", 0.0, 0.0, 1000.0)?;
        let damp_x = self.extension_float_bounded("input_shaping_damp_x", 0.1, 0.0, 1.0)?;
        let damp_y = self.extension_float_bounded("input_shaping_damp_y", 0.1, 0.0, 1.0)?;
        Ok(InputShapingConfig {
            emit,
            shaper_type,
            freq_x,
            freq_y,
            damp_x,
            damp_y,
        })
    }

    /// Read a `float_or_percent` host-runtime key as an absolute value,
    /// expanding a percent magnitude against `base` when the caller bypassed
    /// `expand_automatic_values` (direct `ResolvedConfig` fixtures).
    fn extension_float_or_percent(&self, key: &str, base: f32, min: f32) -> Result<f32, String> {
        let Some(raw) = self.extensions.get(key) else {
            return Ok(base);
        };
        let (magnitude, is_percent) = match raw {
            ConfigValue::Float(value) => (*value as f32, false),
            ConfigValue::Int(value) => (*value as f32, false),
            ConfigValue::Percent(value) => (*value as f32, true),
            ConfigValue::FloatOrPercent { value, is_percent } => (*value as f32, *is_percent),
            ConfigValue::String(text) => {
                let trimmed = text.trim();
                let (magnitude_text, is_percent) = match trimmed.strip_suffix('%') {
                    Some(percent) => (percent.trim(), true),
                    None => (trimmed, false),
                };
                let magnitude = magnitude_text.parse::<f32>().map_err(|_| {
                    format!(
                        "config key '{key}': expected FloatOrPercent value, got String {text:?}"
                    )
                })?;
                (magnitude, is_percent)
            }
            other => {
                return Err(format!(
                    "config key '{key}': expected FloatOrPercent value, got {}",
                    variant_name(other)
                ))
            }
        };
        if !magnitude.is_finite() {
            return Err(format!(
                "config key '{key}': value {magnitude} must be finite"
            ));
        }
        let absolute = if is_percent {
            magnitude / 100.0 * base
        } else {
            magnitude
        };
        if !absolute.is_finite() || absolute < min {
            return Err(format!(
                "config key '{key}': value {absolute} outside allowed range [{min}, +inf)"
            ));
        }
        Ok(absolute)
    }

    /// Effective XY jerk and junction-deviation settings (`default_jerk`,
    /// `*_jerk`, `initial_layer_travel_jerk`, `default_junction_deviation`).
    /// Every error names the offending key; numeric values are finite and
    /// bounded by the canonical `PrintConfig.cpp` ranges (`min 0`, junction
    /// deviation `max 0.3`).
    pub fn jerk_config(&self) -> Result<JerkConfig, String> {
        let default_jerk = self.extension_float_bounded("default_jerk", 0.0, 0.0, f32::INFINITY)?;
        let default_junction_deviation =
            self.extension_float_bounded("default_junction_deviation", 0.0, 0.0, 0.3)?;
        let outer_wall_jerk =
            self.extension_float_bounded("outer_wall_jerk", 9.0, 0.0, f32::INFINITY)?;
        let inner_wall_jerk =
            self.extension_float_bounded("inner_wall_jerk", 9.0, 0.0, f32::INFINITY)?;
        let top_surface_jerk =
            self.extension_float_bounded("top_surface_jerk", 9.0, 0.0, f32::INFINITY)?;
        let infill_jerk = self.extension_float_bounded("infill_jerk", 9.0, 0.0, f32::INFINITY)?;
        let initial_layer_jerk =
            self.extension_float_bounded("initial_layer_jerk", 9.0, 0.0, f32::INFINITY)?;
        let travel_jerk = self.extension_float_bounded("travel_jerk", 12.0, 0.0, f32::INFINITY)?;
        let initial_layer_travel_jerk =
            self.extension_float_or_percent("initial_layer_travel_jerk", travel_jerk, 0.0)?;
        Ok(JerkConfig {
            default_jerk,
            default_junction_deviation,
            outer_wall_jerk,
            inner_wall_jerk,
            top_surface_jerk,
            infill_jerk,
            initial_layer_jerk,
            travel_jerk,
            initial_layer_travel_jerk,
        })
    }

    /// Maximum X-axis acceleration in mm/s² (`machine_max_acceleration_x`,
    /// canonical `coFloats` pair). `None` when absent; errors name the key.
    pub fn machine_max_acceleration_x(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_max_acceleration_x")
    }

    /// Maximum Y-axis acceleration in mm/s² (`machine_max_acceleration_y`).
    pub fn machine_max_acceleration_y(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_max_acceleration_y")
    }

    /// Maximum Z-axis acceleration in mm/s² (`machine_max_acceleration_z`).
    pub fn machine_max_acceleration_z(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_max_acceleration_z")
    }

    /// Maximum E-axis acceleration in mm/s² (`machine_max_acceleration_e`).
    pub fn machine_max_acceleration_e(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_max_acceleration_e")
    }

    /// Maximum retract acceleration in mm/s² (`machine_max_acceleration_retracting`,
    /// canonical `coFloats`). `None` when absent; elements must be `>= 0`.
    pub fn machine_max_acceleration_retracting(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_max_acceleration_retracting")
    }

    /// Maximum junction deviation in mm (`machine_max_junction_deviation`,
    /// canonical `coFloats` min 0 max 0.3). Both pair entries are validated
    /// against `[0, 0.3]`.
    pub fn machine_max_junction_deviation(&self) -> Result<Option<MachineLimitPair>, String> {
        let key = "machine_max_junction_deviation";
        let Some(pair) = self.extension_machine_limit_pair(key)? else {
            return Ok(None);
        };
        for (index, value) in [pair.normal, pair.stealth].into_iter().enumerate() {
            if !(0.0..=0.3).contains(&value) {
                return Err(format!(
                    "config key '{key}'[{index}]: value {value} outside allowed range [0, 0.3]"
                ));
            }
        }
        Ok(Some(pair))
    }

    /// Minimum extruding speed in mm/s (`machine_min_extruding_rate`, canonical
    /// `coFloats` default `{0, 0}`, min 0).
    pub fn machine_min_extruding_rate(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_min_extruding_rate")
    }

    /// Minimum travel speed in mm/s (`machine_min_travel_rate`, canonical
    /// `coFloats` default `{0, 0}`, min 0).
    pub fn machine_min_travel_rate(&self) -> Result<Option<MachineLimitPair>, String> {
        self.non_negative_machine_limit_pair("machine_min_travel_rate")
    }
}

/// Parse the ten P2.1 belt keys from a key lookup (ticket 10).
///
/// Shared by [`ResolvedConfig::belt_config`] (post-resolution extensions) and
/// [`ResolvedConfig::belt_config_from_source`] (pre-resolution source map) so
/// the two paths cannot disagree on defaults or validation.
fn parse_belt_config<'a>(
    get: &dyn Fn(&str) -> Option<&'a ConfigValue>,
) -> Result<BeltConfig, BeltConfigError> {
    fn carrier(value: &ConfigValue) -> Option<ConfigValue> {
        match value {
            ConfigValue::List(items) => items.first().cloned(),
            _ => Some(value.clone()),
        }
    }
    let bool_of = |key: &str, default: bool| -> Result<bool, BeltConfigError> {
        match get(key).and_then(carrier) {
            None => Ok(default),
            Some(value) => match &value {
                ConfigValue::Bool(b) => Ok(*b),
                ConfigValue::Int(0) => Ok(false),
                ConfigValue::Int(1) => Ok(true),
                other => Err(BeltConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "Bool",
                    actual: variant_name(other).to_string(),
                }),
            },
        }
    };
    let float_of = |key: &str, default: f32| -> Result<f32, BeltConfigError> {
        match get(key).and_then(carrier) {
            None => Ok(default),
            Some(value) => match &value {
                ConfigValue::Float(f) => Ok(*f as f32),
                ConfigValue::Int(i) => Ok(*i as f32),
                ConfigValue::String(s) => {
                    s.trim()
                        .parse::<f32>()
                        .map_err(|_| BeltConfigError::TypeMismatch {
                            key: key.to_string(),
                            expected: "Float",
                            actual: "String".to_string(),
                        })
                }
                other => Err(BeltConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "Float",
                    actual: variant_name(other).to_string(),
                }),
            },
        }
    };
    let string_of = |key: &str, default: &str| -> Result<String, BeltConfigError> {
        match get(key).and_then(carrier) {
            None => Ok(default.to_string()),
            Some(value) => match &value {
                ConfigValue::String(s) => Ok(s.clone()),
                other => Err(BeltConfigError::TypeMismatch {
                    key: key.to_string(),
                    expected: "String",
                    actual: variant_name(other).to_string(),
                }),
            },
        }
    };

    let belt_printer = bool_of("belt_printer", false)?;
    let infinite_y = bool_of("belt_printer_infinite_y", true)?;
    let rotation_axis = string_of("belt_slice_rotation", "x")?;
    let rotation_angle = float_of("belt_slice_rotation_angle", 45.0)?;
    let tilt = float_of("build_plate_tilt_x", 0.0)?;
    let tilt_y = float_of("build_plate_tilt_y", 0.0)?;
    let frame_tilt_decouple = bool_of("belt_frame_tilt_decouple", false)?;
    let frame_tilt_angle = float_of("belt_frame_tilt_angle", 45.0)?;
    let support_floor_offset = float_of("belt_support_floor_offset", 0.0)?;
    let purge_tower_enabled = bool_of("belt_purge_tower_enabled", false)?;
    let purge_tower_width = float_of("belt_purge_tower_width", 35.0)?;
    let remap_x = string_of("gcode_remap_x", "pos_x")?;
    let remap_y = string_of("gcode_remap_y", "pos_y")?;
    let remap_z = string_of("gcode_remap_z", "pos_z")?;
    let printable_height = float_of("printable_height", 250.0)?;
    let z_shift = float_of("belt_z_shift", 0.0)?;
    let extruder_ids = match get("printer_extruder_id") {
        None => vec![1],
        Some(ConfigValue::List(items)) => items
            .iter()
            .map(|v| match v {
                ConfigValue::Int(i) => Ok(*i),
                ConfigValue::String(s) => {
                    s.trim()
                        .parse::<i64>()
                        .map_err(|_| BeltConfigError::TypeMismatch {
                            key: "printer_extruder_id".to_string(),
                            expected: "Int",
                            actual: "String".to_string(),
                        })
                }
                other => Err(BeltConfigError::TypeMismatch {
                    key: "printer_extruder_id".to_string(),
                    expected: "Int",
                    actual: variant_name(other).to_string(),
                }),
            })
            .collect::<Result<Vec<i64>, BeltConfigError>>()?,
        Some(other) => match other {
            ConfigValue::Int(i) => vec![*i],
            ConfigValue::String(s) => {
                vec![s
                    .trim()
                    .parse::<i64>()
                    .map_err(|_| BeltConfigError::TypeMismatch {
                        key: "printer_extruder_id".to_string(),
                        expected: "Int",
                        actual: "String".to_string(),
                    })?]
            }
            _ => {
                return Err(BeltConfigError::TypeMismatch {
                    key: "printer_extruder_id".to_string(),
                    expected: "Int-list",
                    actual: variant_name(other).to_string(),
                })
            }
        },
    };

    validate_belt_config(&BeltConfig {
        belt_printer,
        infinite_y,
        rotation_axis,
        rotation_angle,
        tilt,
        remap_x,
        remap_y,
        remap_z,
        printable_height,
        extruder_ids,
        z_shift,
        tilt_y,
        frame_tilt_decouple,
        frame_tilt_angle,
        support_floor_offset,
        purge_tower_enabled,
        purge_tower_width,
    })
}

/// Belt-printer configuration resolved for one slice (ticket 10, P2.1/P2.4).
#[derive(Debug, Clone, PartialEq)]
pub struct BeltConfig {
    /// `belt_printer`: conveyor-belt build surface.
    pub belt_printer: bool,
    /// `belt_printer_infinite_y`: unbounded belt axis.
    pub infinite_y: bool,
    /// `belt_slice_rotation`: `none`/`x`/`y`/`z`.
    pub rotation_axis: String,
    /// `belt_slice_rotation_angle`: degrees, −180..180.
    pub rotation_angle: f32,
    /// `build_plate_tilt_x`: degrees, −89..89; 0 = unset.
    pub tilt: f32,
    /// `gcode_remap_x`.
    pub remap_x: String,
    /// `gcode_remap_y`.
    pub remap_y: String,
    /// `gcode_remap_z`.
    pub remap_z: String,
    /// `printable_height`: usable Z in mm (the `rev_*` offset base).
    pub printable_height: f32,
    /// `printer_extruder_id`: physical tool id per nozzle.
    pub extruder_ids: Vec<i64>,
    /// `belt_z_shift`: host-computed plate-wide slicing-frame lift (mm),
    /// added after the forward rotation and removed first by `to_machine`.
    pub z_shift: f32,
    /// `build_plate_tilt_y`: degrees; 0 = unset.
    pub tilt_y: f32,
    /// `belt_frame_tilt_decouple`: drive the machine frame from
    /// `belt_frame_tilt_angle` instead of the belt angle (expert override).
    pub frame_tilt_decouple: bool,
    /// `belt_frame_tilt_angle`: the decoupled machine-frame tilt, degrees.
    pub frame_tilt_angle: f32,
    /// `belt_support_floor_offset`: shifts the belt floor the support
    /// generators trim against, in mm (negative lowers it).
    pub support_floor_offset: f32,
    /// `belt_purge_tower_enabled`: generate a belt purge prism beside the parts.
    pub purge_tower_enabled: bool,
    /// `belt_purge_tower_width`: width (bed X, mm) of the belt purge prism.
    pub purge_tower_width: f32,
}

impl BeltConfig {
    /// Whether the belt is tilted at all: an X or Y rotation by a non-zero angle.
    #[must_use]
    pub fn has_rotation(&self) -> bool {
        self.rotation_axis != "none" && self.rotation_angle.abs() > 1e-9
    }

    /// Physical plate tilt `(about X, about Y)` in degrees implied by the
    /// rotation — upstream `BeltTransformPipeline::physical_tilt`, and exactly
    /// what the GUI syncs `build_plate_tilt_{x,y}` to. `|angle|` on the rotation
    /// axis; a Z or no rotation does not tilt the belt.
    #[must_use]
    pub fn physical_tilt(&self) -> (f32, f32) {
        let mag = self.rotation_angle.abs();
        match self.rotation_axis.as_str() {
            "x" => (mag, 0.0),
            "y" => (0.0, mag),
            _ => (0.0, 0.0),
        }
    }

    /// The tilt the machine-frame shear/scale is derived from: the belt angle,
    /// or `belt_frame_tilt_angle` when decoupled (upstream
    /// `MachineFrameTransform::init_from_config`).
    #[must_use]
    pub fn frame_tilt(&self) -> f32 {
        if self.frame_tilt_decouple {
            self.frame_tilt_angle
        } else {
            self.rotation_angle
        }
    }
}

/// Belt configuration errors naming the offending key.
#[derive(Debug, Clone, PartialEq)]
pub enum BeltConfigError {
    /// A value arrived in the wrong variant.
    TypeMismatch {
        /// The config key.
        key: String,
        /// Expected variant name.
        expected: &'static str,
        /// Supplied variant name.
        actual: String,
    },
    /// An enum-valued key carries a value outside its accepted set. Without
    /// this, an unknown remap would silently read as the identity axis and
    /// print the part in the wrong machine frame.
    UnknownValue {
        /// The config key.
        key: String,
        /// The rejected value.
        value: String,
    },
    /// A non-zero `build_plate_tilt_x`/`_y` disagrees with the tilt the belt
    /// rotation implies.
    TiltMismatch {
        /// `build_plate_tilt_x` or `build_plate_tilt_y`.
        key: &'static str,
        /// The configured value.
        tilt: f32,
        /// The belt angle it must match.
        angle: f32,
        /// The physical tilt the angle implies on that axis.
        expected: f32,
    },
}

impl std::fmt::Display for BeltConfigError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TypeMismatch { key, expected, actual } => {
                write!(f, "config key '{key}': expected {expected}, got {actual}")
            }
            Self::UnknownValue { key, value } => {
                write!(f, "config key '{key}': unknown value '{value}'")
            }
            Self::TiltMismatch {
                key,
                tilt,
                angle,
                expected,
            } => write!(
                f,
                "{key}={tilt} disagrees with belt_slice_rotation_angle={angle} (expected {expected}): \
                 in belt mode the plate tilt is synced to the belt angle"
            ),
        }
    }
}

impl std::error::Error for BeltConfigError {}

/// P2.4 tilt check. In belt mode the GUI syncs `build_plate_tilt_{x,y}` to the
/// physical tilt the rotation implies (`|angle|` on the rotation axis, upstream
/// `physical_tilt`); a non-zero value that disagrees with it by more than 0.01°
/// is an error naming both keys, never a silent pick. Zero means "unset". The
/// machine frame follows `frame_tilt()`, which the expert decouple may set
/// apart from the rotation, so the plate tilt is checked against the rotation,
/// not the frame (the asset's P2.4.1 wording predates the decouple port).
fn validate_belt_config(config: &BeltConfig) -> Result<BeltConfig, BeltConfigError> {
    let enum_checks: [(&str, &str, &[&str]); 4] = [
        (
            "belt_slice_rotation",
            &config.rotation_axis,
            BELT_ROTATION_AXIS_VALUES,
        ),
        ("gcode_remap_x", &config.remap_x, BELT_REMAP_VALUES),
        ("gcode_remap_y", &config.remap_y, BELT_REMAP_VALUES),
        ("gcode_remap_z", &config.remap_z, BELT_REMAP_VALUES),
    ];
    for (key, value, accepted) in enum_checks {
        if !accepted.contains(&value) {
            return Err(BeltConfigError::UnknownValue {
                key: key.to_string(),
                value: value.to_string(),
            });
        }
    }
    if config.belt_printer {
        let (expect_x, expect_y) = config.physical_tilt();
        for (key, tilt, expected) in [
            ("build_plate_tilt_x", config.tilt, expect_x),
            ("build_plate_tilt_y", config.tilt_y, expect_y),
        ] {
            if tilt.abs() > f32::EPSILON && (tilt - expected).abs() > 0.01 {
                return Err(BeltConfigError::TiltMismatch {
                    key,
                    tilt,
                    angle: config.rotation_angle,
                    expected,
                });
            }
        }
    }
    Ok(config.clone())
}

// ── Error and extractor primitives ─────────────────────────────────────────

/// Errors produced during config resolution.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigResolutionError {
    /// A declared `ResolvedConfig` field received a value of the wrong variant.
    TypeMismatch {
        /// The config key that had the wrong type.
        key: String,
        /// The variant name expected (e.g. `"Int"`, `"Float"`, `"Bool"`).
        expected: &'static str,
        /// The variant name that was actually supplied.
        actual: String,
    },
    /// A numeric value fell outside the `[min, max]` range declared in the
    /// module manifest schema. Also raised for NaN/Inf in numeric fields.
    OutOfRange {
        /// The config key that received the offending value.
        key: String,
        /// The numeric value (coerced to `f64` for reporting).
        value: f64,
        /// Inclusive minimum from the manifest, if declared.
        min: Option<f64>,
        /// Inclusive maximum from the manifest, if declared.
        max: Option<f64>,
        /// Index of the offending element when `value` is a list element.
        index: Option<usize>,
    },
    /// Per-object `support_layer_height_mm` is non-zero but less than the
    /// object's effective layer height. The printer cannot extrude a
    /// support layer thinner than the nominal model layer.
    SupportLayerHeightTooFine {
        /// The object whose support config is invalid.
        object_id: String,
        /// The configured support_layer_height_mm (mm).
        support_layer_height_mm: f32,
        /// The object's effective layer height in mm (its
        /// `layer_height` field after per-object override resolution).
        effective_layer_height_mm: f32,
    },
}

impl std::fmt::Display for ConfigResolutionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TypeMismatch {
                key,
                expected,
                actual,
            } => write!(
                f,
                "config key '{key}': expected {expected} value, got {actual}"
            ),
            Self::OutOfRange {
                key,
                value,
                min,
                max,
                index,
            } => {
                let range = match (min, max) {
                    (Some(lo), Some(hi)) => format!("[{lo}, {hi}]"),
                    (Some(lo), None) => format!("[{lo}, +inf)"),
                    (None, Some(hi)) => format!("(-inf, {hi}]"),
                    (None, None) => "(finite)".to_string(),
                };
                match index {
                    Some(i) => write!(
                        f,
                        "config key '{key}'[{i}]: value {value} outside allowed range {range}"
                    ),
                    None => write!(
                        f,
                        "config key '{key}': value {value} outside allowed range {range}"
                    ),
                }
            }
            Self::SupportLayerHeightTooFine {
                object_id,
                support_layer_height_mm,
                effective_layer_height_mm,
            } => write!(
                f,
                "object '{object_id}': support_layer_height_mm = {support_layer_height_mm} mm \
                 is below the object's effective layer height ({effective_layer_height_mm} mm); \
                 the printer cannot extrude a support layer thinner than the model layer"
            ),
        }
    }
}

impl std::error::Error for ConfigResolutionError {}

/// Return a short variant-name string for a [`ConfigValue`] (used in error
/// messages).
pub(crate) fn variant_name(v: &ConfigValue) -> String {
    match v {
        ConfigValue::Bool(_) => "Bool".to_string(),
        ConfigValue::Int(_) => "Int".to_string(),
        ConfigValue::Float(_) => "Float".to_string(),
        ConfigValue::String(_) => "String".to_string(),
        ConfigValue::List(_) => "List".to_string(),
        ConfigValue::Percent(_) => "Percent".to_string(),
        ConfigValue::FloatOrPercent { .. } => "FloatOrPercent".to_string(),
    }
}

/// How [`ResolvedConfig`]'s declaration list types a config key.
///
/// Used to break the `"0"`/`"1"` ambiguity in OrcaSlicer 3MFs — see
/// [`classify_declared_key`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeclaredKeyKind {
    /// The key names a declared field whose type is `bool`.
    Boolean,
    /// The key names a declared field of some non-boolean type.
    NonBoolean,
    /// The key is not declared by [`ResolvedConfig`]; it routes to
    /// [`ResolvedConfig::extensions`] untyped.
    Undeclared,
}

/// Classify `key` against the declared config schema.
///
/// OrcaSlicer serialises *every* `project_settings.config` value as a string,
/// so `"1"` is ambiguous between `enable_support` (a flag) and `wall_loops`
/// (a count). This is the schema the 3MF loader consults to break that tie
/// while the value is still a string — see `coerce_string_to_config_value` in
/// `crates/slicer-model-io/src/loader.rs`.
///
/// Resolving it there rather than at consumption is what lets the numeric
/// extractors stay strict: a `Bool` reaching [`extract_float`] remains a
/// genuine `TypeMismatch`, so `layer_height = true` cannot silently slice at
/// 1 mm.
///
/// The classification probes [`ResolvedConfig::apply_cli_key`] rather than
/// duplicating the field list, so it cannot drift from the declaration:
/// `Ok(true)` for a `Bool` means the field accepted one and is therefore
/// boolean, `Err` means it rejected one, and `Ok(false)` means the key is not
/// declared at all. The probe is one-directional on purpose — probing with an
/// `Int` would not separate the cases, because [`extract_bool`] deliberately
/// accepts `Int` 0/1.
#[must_use]
pub fn classify_declared_key(key: &str) -> DeclaredKeyKind {
    let mut probe = ResolvedConfig::default();
    match probe.apply_cli_key(key, &ConfigValue::Bool(true)) {
        Ok(true) => DeclaredKeyKind::Boolean,
        Ok(false) => DeclaredKeyKind::Undeclared,
        Err(_) => DeclaredKeyKind::NonBoolean,
    }
}

/// True when `key` is declared as a float-or-percent field on
/// [`ResolvedConfig`] (extracted via [`extract_float_or_percent`]).
///
/// Same probe pattern as [`classify_declared_key`], so it cannot drift from
/// the declaration: only `extract_float_or_percent` accepts a
/// `FloatOrPercent` probe value; every other extractor rejects it (`Err`) and
/// an undeclared key returns `Ok(false)`. Loaders use this to decide whether
/// a percent-suffixed string like `"50%"` may coerce to
/// [`ConfigValue::FloatOrPercent`] — for a plain-float key the string form
/// must survive untouched so the typed extractor rejects it (or the module
/// falls back) instead of a percent magnitude tripping millimeter bounds.
#[must_use]
pub fn is_declared_float_or_percent_key(key: &str) -> bool {
    let mut probe = ResolvedConfig::default();
    matches!(
        probe.apply_cli_key(
            key,
            &ConfigValue::FloatOrPercent {
                value: 0.0,
                is_percent: true,
            },
        ),
        Ok(true)
    )
}

/// Extract an `f32` from a `Float`/`Int` `ConfigValue`. Used by the
/// [`declare_resolved_config!`] macro expansion.
///
/// A `Bool` is rejected: the `"0"`/`"1"` ambiguity in OrcaSlicer 3MFs is
/// resolved at load time via [`is_declared_bool_key`], so a `Bool` arriving
/// here means the value really was boolean.
#[doc(hidden)]
pub fn extract_float(key: &str, value: &ConfigValue) -> Result<f32, ConfigResolutionError> {
    match value {
        ConfigValue::Float(f) => Ok(*f as f32),
        ConfigValue::Int(i) => Ok(*i as f32),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "Float",
            actual: variant_name(other),
        }),
    }
}

/// Extract a value that may be absolute or a percentage.
#[doc(hidden)]
pub fn extract_float_or_percent(
    key: &str,
    value: &ConfigValue,
) -> Result<ResolvedFloatOrPercent, ConfigResolutionError> {
    match value {
        ConfigValue::Float(f) => Ok(ResolvedFloatOrPercent {
            value: *f,
            is_percent: false,
        }),
        ConfigValue::Int(i) => Ok(ResolvedFloatOrPercent {
            value: *i as f64,
            is_percent: false,
        }),
        ConfigValue::FloatOrPercent { value, is_percent } => Ok(ResolvedFloatOrPercent {
            value: *value,
            is_percent: *is_percent,
        }),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "FloatOrPercent",
            actual: variant_name(other),
        }),
    }
}

/// Extract a canonical-percent float from a `Float`, `Int`, or percent-wire
/// `String` (`"15%"` or bare `"15"`).
///
/// Used by `sparse_infill_density` (wayfinder ticket 107): the key is
/// canonical-percent everywhere, and Orca-authored 3MF metadata preserves the
/// percent form as a raw string. Canonical `ConfigOptionPercent::deserialize`
/// (`Config.hpp`) parses the trailing `%` as optional, so a bare numeric string
/// is the same percent magnitude. The typed field must accept both forms
/// (ticket-100 input-adapter precedent, ticket 184) and store the literal
/// percent (15.0); the infill modules divide by 100 at the read site. A
/// non-numeric string is rejected.
#[doc(hidden)]
pub fn extract_percent_float(key: &str, value: &ConfigValue) -> Result<f32, ConfigResolutionError> {
    match value {
        ConfigValue::Float(f) => Ok(*f as f32),
        ConfigValue::Int(i) => Ok(*i as f32),
        ConfigValue::String(s) => {
            let trimmed = s.trim();
            let number = trimmed.strip_suffix('%').unwrap_or(trimmed);
            number
                .trim()
                .parse::<f32>()
                .map_err(|_| ConfigResolutionError::TypeMismatch {
                    key: key.to_string(),
                    expected: "Float (percent magnitude)",
                    actual: variant_name(value),
                })
        }
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "Float (percent magnitude)",
            actual: variant_name(other),
        }),
    }
}

/// Extract an `f64` from a `Float` or `Int` `ConfigValue`.
///
/// Used by config fields whose value feeds the layer-Z formula
/// (`layer_height`, `initial_layer_print_height`). These must round-trip through
/// the WIT boundary as `ConfigValue::Float(f64)` *without* an intermediate
/// `f32` narrowing: the f32 bit pattern of `0.2` is `0.20000000298...`,
/// which — when multiplied by `n` in f64 — drifts onto an adjacent f32 at
/// ~every 10th layer (e.g. n=93 yields `f32(18.80000028) = 18.80000114`
/// instead of the STL's `f32(18.8) = 18.79999924`). Keeping the value in
/// `f64` end-to-end mirrors OrcaSlicer's `coordf_t` (`double`) layer-Z
/// computation in `Slicing.cpp:807-867` (`generate_object_layers`); the
/// only `f32` cast happens at the WIT `layer-proposal.z: f32` boundary,
/// equivalent to OrcaSlicer's `float(print_z)` at `slice_facet`'s
/// `slice_z` parameter (`TriangleMeshSlicer.cpp:158`).
/// A `Bool` is rejected — see [`extract_float`].
pub fn extract_f64(key: &str, value: &ConfigValue) -> Result<f64, ConfigResolutionError> {
    match value {
        ConfigValue::Float(f) => Ok(*f),
        ConfigValue::Int(i) => Ok(*i as f64),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "Float",
            actual: variant_name(other),
        }),
    }
}

/// Extract a `u32` from an `Int` `ConfigValue`.
///
/// A `Bool` is rejected — see [`extract_float`].
#[doc(hidden)]
pub fn extract_int_as_u32(key: &str, value: &ConfigValue) -> Result<u32, ConfigResolutionError> {
    match value {
        ConfigValue::Int(i) => u32::try_from(*i).map_err(|_| ConfigResolutionError::OutOfRange {
            key: key.to_owned(),
            value: *i as f64,
            min: Some(0.0),
            max: Some(f64::from(u32::MAX)),
            index: None,
        }),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "Int",
            actual: variant_name(other),
        }),
    }
}

/// Extract a `bool` from a `Bool` `ConfigValue`.
///
/// An `Int` 0/1 is accepted as a boolean. This is the backstop for boolean
/// keys the loader could not classify (anything not in [`is_declared_bool_key`])
/// and for hand-written JSON configs that spell a flag numerically. The
/// tolerance is one-directional on purpose: a number standing in for a flag is
/// unambiguous, whereas a flag standing in for a number is not.
#[doc(hidden)]
pub fn extract_bool(key: &str, value: &ConfigValue) -> Result<bool, ConfigResolutionError> {
    match value {
        ConfigValue::Bool(b) => Ok(*b),
        ConfigValue::Int(0) => Ok(false),
        ConfigValue::Int(1) => Ok(true),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "Bool",
            actual: variant_name(other),
        }),
    }
}

/// Extract a `String` from a `String` `ConfigValue`.
#[doc(hidden)]
pub fn extract_string(key: &str, value: &ConfigValue) -> Result<String, ConfigResolutionError> {
    match value {
        ConfigValue::String(s) => Ok(s.clone()),
        other => Err(ConfigResolutionError::TypeMismatch {
            key: key.to_string(),
            expected: "String",
            actual: variant_name(other),
        }),
    }
}

/// Extract a `Vec<String>` from a `List` of `ConfigValue::String` entries.
///
/// A bare `String` is accepted as a one-element list, matching
/// `extract_float_list`'s scalar tolerance for hand-written CLI/JSON configs.
#[doc(hidden)]
pub fn extract_string_list(
    key: &str,
    value: &ConfigValue,
) -> Result<Vec<String>, ConfigResolutionError> {
    fn element(key: &str, v: &ConfigValue) -> Result<String, ConfigResolutionError> {
        match v {
            ConfigValue::String(s) => Ok(s.clone()),
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "String",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        ConfigValue::List(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| element(&format!("{key}[{i}]"), v))
            .collect(),
        other => element(key, other).map(|v| vec![v]),
    }
}

/// Parse an OrcaSlicer polygon point string (`"250x210"`) into `(x, y)`.
///
/// OrcaSlicer serialises `printable_area` (and its sibling polygon keys) as a
/// list of `"<x>x<y>"` strings rather than interleaved numbers — a 3MF plate
/// carries `["0x0", "250x0", "250x210", "0x210"]`. This port models the bed as
/// an interleaved `[x0, y0, x1, y1, ...]` float list, so the two coordinates a
/// point string carries expand into two list entries.
///
/// Returns `None` for anything that is not exactly two `x`-separated finite
/// floats, so a plain numeric string (`"1.24"`) still falls through to the
/// ordinary scalar path.
pub fn parse_orca_point_string(s: &str) -> Option<(f64, f64)> {
    let (x, y) = s.trim().split_once('x')?;
    let x = x.trim().parse::<f64>().ok()?;
    let y = y.trim().parse::<f64>().ok()?;
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

/// Extract a `Vec<f64>` from a `List(Vec<ConfigValue::Float>)` `ConfigValue`.
///
/// Each element must be a `Float` (or `Int`, coerced to `f64`), a numeric
/// `String` (Orca's `coFloats` serialisation), or an Orca polygon point string
/// (`"250x210"`, which contributes *two* entries — see
/// [`parse_orca_point_string`]). Returns `TypeMismatch` if any element is none
/// of those.
#[doc(hidden)]
pub fn extract_float_list(
    key: &str,
    value: &ConfigValue,
) -> Result<Vec<f64>, ConfigResolutionError> {
    fn element(key: &str, v: &ConfigValue) -> Result<f64, ConfigResolutionError> {
        match v {
            ConfigValue::Float(f) => Ok(*f),
            ConfigValue::Int(n) => Ok(*n as f64),
            // Orca serialises list entries as strings (`["1.24","1.24"]`).
            ConfigValue::String(s) => {
                s.trim()
                    .parse::<f64>()
                    .map_err(|_| ConfigResolutionError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Float",
                        actual: "String".to_string(),
                    })
            }
            // Unlike the scalar extractors, a `Bool` element is accepted as
            // 0/1. `is_declared_bool_key` disambiguates whole keys, not list
            // *elements*: a `"0"` inside `retract_length = ["0","2.0"]`
            // still reaches the loader with no per-element schema to consult,
            // and no config key in this port is a list of booleans.
            ConfigValue::Bool(b) => Ok(f64::from(i64::from(*b) as i32)),
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Float",
                actual: variant_name(other),
            }),
        }
    }

    // An Orca polygon point string (`"250x210"`) carries *two* coordinates, so
    // it expands into two entries rather than one. See
    // [`parse_orca_point_string`].
    fn push_element(
        key: &str,
        v: &ConfigValue,
        out: &mut Vec<f64>,
    ) -> Result<(), ConfigResolutionError> {
        if let ConfigValue::String(s) = v {
            if let Some((x, y)) = parse_orca_point_string(s) {
                out.push(x);
                out.push(y);
                return Ok(());
            }
        }
        out.push(element(key, v)?);
        Ok(())
    }

    match value {
        ConfigValue::List(items) => {
            let mut out = Vec::with_capacity(items.len());
            for (i, v) in items.iter().enumerate() {
                push_element(&format!("{key}[{i}]"), v, &mut out)?;
            }
            Ok(out)
        }
        // A bare scalar is accepted as a one-element list so hand-written
        // CLI/JSON configs (and single-filament setups) keep working.
        other => {
            let mut out = Vec::with_capacity(1);
            push_element(key, other, &mut out)?;
            Ok(out)
        }
    }
}

/// Parse a declared `extruder_offset` value (`"XxY"` per-extruder string).
///
/// Mirrors canonical `extruder_offset` (`coPoints`) wire entries such as
/// `"0x0"` and `"18x-2.5"`. Only `ConfigValue::String` is accepted; malformed
/// or non-finite coordinates return `None`.
pub fn parse_extruder_offset_xy(value: &ConfigValue) -> Option<(f64, f64)> {
    match value {
        ConfigValue::String(text) => parse_orca_point_string(text),
        _ => None,
    }
}

/// Parse a declared `physical_extruder_map` value (canonical 0-based `coInts`).
///
/// Accepts a `ConfigValue::List` whose elements are `Int`, integral `Float`,
/// or numeric `String` entries. Negative entries, non-integers, and entries
/// above `u32::MAX` are rejected instead of wrapping or saturating.
pub fn parse_physical_extruder_map(value: &ConfigValue) -> Result<Vec<u32>, ConfigResolutionError> {
    let ConfigValue::List(items) = value else {
        return Err(ConfigResolutionError::TypeMismatch {
            key: "physical_extruder_map".to_string(),
            expected: "List<Int>",
            actual: variant_name(value),
        });
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let integer = match item {
            ConfigValue::Int(number) => *number,
            ConfigValue::Float(number)
                if number.is_finite()
                    && number.fract() == 0.0
                    && *number >= -(2f64.powi(63))
                    && *number < 2f64.powi(63) =>
            {
                *number as i64
            }
            ConfigValue::String(text) => {
                text.trim()
                    .parse::<i64>()
                    .map_err(|_| ConfigResolutionError::TypeMismatch {
                        key: format!("physical_extruder_map[{index}]"),
                        expected: "Int",
                        actual: "String".to_string(),
                    })?
            }
            other => {
                return Err(ConfigResolutionError::TypeMismatch {
                    key: format!("physical_extruder_map[{index}]"),
                    expected: "Int",
                    actual: variant_name(other),
                })
            }
        };
        if integer < 0 || integer > i64::from(u32::MAX) {
            return Err(ConfigResolutionError::OutOfRange {
                key: "physical_extruder_map".to_string(),
                value: integer as f64,
                min: Some(0.0),
                max: Some(f64::from(u32::MAX)),
                index: Some(index),
            });
        }
        // Checked above: `0 <= integer <= u32::MAX`.
        out.push(integer as u32);
    }
    Ok(out)
}

/// Extract a `Vec<i64>` from a `List` of `ConfigValue` entries.
///
/// Needed by `printer_extruder_id` (Orca `coInts`): one physical tool id per
/// nozzle. Each element must be an `Int` (a numeric `String` is coerced, as
/// Orca serialises list entries as strings). A bare scalar is accepted as a
/// one-element list, matching `extract_string_list`'s tolerance.
#[doc(hidden)]
pub fn extract_int_list(key: &str, value: &ConfigValue) -> Result<Vec<i64>, ConfigResolutionError> {
    fn element(key: &str, v: &ConfigValue) -> Result<i64, ConfigResolutionError> {
        match v {
            ConfigValue::Int(i) => Ok(*i),
            ConfigValue::String(s) => {
                s.trim()
                    .parse::<i64>()
                    .map_err(|_| ConfigResolutionError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Int",
                        actual: "String".to_string(),
                    })
            }
            ConfigValue::Bool(b) => Ok(i64::from(*b)),
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Int",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        ConfigValue::List(items) => items
            .iter()
            .enumerate()
            .map(|(i, v)| element(&format!("{key}[{i}]"), v))
            .collect(),
        other => element(key, other).map(|v| vec![v]),
    }
}

/// Extract a single `f32` from a scalar, or from the first entry of an Orca
/// `coFloats` list.
///
/// Used by keys OrcaSlicer declares as `coFloats` but this port models as one
/// scalar, in one shape:
///
/// - per-filament / per-extruder vectors modelled as a scalar-global subset
///   (`filament_diameter`, `pressure_advance`,
///   `filament_flush_volumetric_speed`): canonical reads per filament via
///   `get_at`, but this port holds one scalar (per-tool values ride the
///   existing `tool_config:<idx>:` axis; full Orca vector ingest rides ticket
///   125). Index 0 — the first filament — is taken and trailing entries
///   discarded, matching the `filament_diameter` precedent. This is a
///   documented scalar-subset divergence (DEV-169 (c) / DEV-170 (a) /
///   DEV-171 (a) precedent), not a canonical-equivalent read.
///
/// (The machine *time modes* — the `machine_max_*` kinematic limits, a
/// `[normal, stealth]` pair per printer variant per canonical
/// `printer_options_with_variant_2` — used to be a second shape here.
/// Wayfinder ticket 117 moved them to [`extract_machine_limit_pair`], which
/// keeps both entries; this extractor no longer serves them.)
///
/// Values reach us as `List` because a real project's `project_settings.config`
/// stores them as JSON arrays of *strings* (e.g. `["9","9"]`), so list elements
/// are coerced from `Float`, `Int`, or a numeric `String`. A scalar is accepted
/// unchanged so hand-written CLI/JSON configs keep working.
///
/// Unlike canonical — which silently substitutes `0.0` and then falls back to a
/// built-in default — an unparseable or empty value is still a hard error here.
/// The permissiveness is only about accepting the shape Orca actually writes,
/// not about tolerating malformed input.
#[doc(hidden)]
pub fn extract_float_or_first(
    key: &str,
    value: &ConfigValue,
) -> Result<f32, ConfigResolutionError> {
    fn scalar(key: &str, value: &ConfigValue) -> Result<f32, ConfigResolutionError> {
        match value {
            ConfigValue::Float(f) => Ok(*f as f32),
            ConfigValue::Int(i) => Ok(*i as f32),
            ConfigValue::String(s) => {
                s.trim()
                    .parse::<f32>()
                    .map_err(|_| ConfigResolutionError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Float",
                        actual: "String".to_string(),
                    })
            }
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Float",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        // Index 0 is the first filament for the per-filament scalar-subset
        // keys (see the doc comment above); trailing entries are variants
        // this port does not model. (Machine-limit keys keep both modes via
        // `extract_machine_limit_pair` and never reach this arm.)
        ConfigValue::List(items) => match items.first() {
            Some(first) => scalar(&format!("{key}[0]"), first),
            None => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "non-empty List",
                actual: "empty List".to_string(),
            }),
        },
        other => scalar(key, other),
    }
}

/// Extract a stride-2 `(normal, stealth)` [`MachineLimitPair`] from an Orca
/// `coFloats` machine-limit value.
///
/// Used by the ten `machine_max_*` keys canonical declares in
/// `printer_options_with_variant_2` (`PrintConfig.cpp`). Element coercion
/// mirrors [`extract_float_or_first`]'s scalar (`Float`, `Int`, or a numeric
/// `String`, as a real project's `project_settings.config` stores them — e.g.
/// `resources/cube_4color.3mf` carries `"machine_max_jerk_x": ["9","9"]`):
///
/// - scalar → both entries (hand-written configs keep working);
/// - one-element list → both entries;
/// - two-or-more-element list → the first pair; trailing entries are further
///   printer variants this port does not model (single-extruder scalar-subset,
///   DEV-169 (c) precedent).
///
/// An unparseable element or an empty list is a hard error, as with
/// [`extract_float_or_first`]. A `Bool` is rejected — see [`extract_float`].
#[doc(hidden)]
pub fn extract_machine_limit_pair(
    key: &str,
    value: &ConfigValue,
) -> Result<MachineLimitPair, ConfigResolutionError> {
    fn scalar(key: &str, value: &ConfigValue) -> Result<f32, ConfigResolutionError> {
        match value {
            ConfigValue::Float(f) => Ok(*f as f32),
            ConfigValue::Int(i) => Ok(*i as f32),
            ConfigValue::String(s) => {
                s.trim()
                    .parse::<f32>()
                    .map_err(|_| ConfigResolutionError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Float",
                        actual: "String".to_string(),
                    })
            }
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Float",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        ConfigValue::List(items) => match items.as_slice() {
            [] => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "non-empty List",
                actual: "empty List".to_string(),
            }),
            [single] => {
                let v = scalar(&format!("{key}[0]"), single)?;
                Ok(MachineLimitPair {
                    normal: v,
                    stealth: v,
                })
            }
            [first, second, ..] => Ok(MachineLimitPair {
                normal: scalar(&format!("{key}[0]"), first)?,
                stealth: scalar(&format!("{key}[1]"), second)?,
            }),
        },
        other => {
            let v = scalar(key, other)?;
            Ok(MachineLimitPair {
                normal: v,
                stealth: v,
            })
        }
    }
}

/// Extract a single `u32` from a scalar, or from the first entry of an Orca
/// `coInts` list.
///
/// Per-filament scalar-subset companion to [`extract_float_or_first`]: used by
/// keys OrcaSlicer declares as `coInts` per-filament vectors but this port
/// models as one scalar (`filament_flush_temp`). Canonical reads per filament
/// via `get_at`; this port holds one scalar (per-tool values ride the existing
/// `tool_config:<idx>:` axis; full Orca vector ingest rides ticket 125).
/// Index 0 — the first filament — is taken and trailing entries discarded
/// (DEV-171 (a) precedent). A bare scalar is accepted unchanged so
/// hand-written CLI/JSON configs keep working.
///
/// An unparseable or empty value is a hard error, as with
/// [`extract_float_or_first`]. A `Bool` is rejected — see [`extract_float`].
#[doc(hidden)]
pub fn extract_u32_or_first(key: &str, value: &ConfigValue) -> Result<u32, ConfigResolutionError> {
    fn scalar(key: &str, value: &ConfigValue) -> Result<u32, ConfigResolutionError> {
        match value {
            ConfigValue::Int(i) => Ok(*i as u32),
            ConfigValue::Float(f) => Ok(*f as u32),
            ConfigValue::String(s) => {
                let t = s.trim();
                if let Ok(i) = t.parse::<i64>() {
                    Ok(i as u32)
                } else {
                    t.parse::<f64>().map(|f| f as u32).map_err(|_| {
                        ConfigResolutionError::TypeMismatch {
                            key: key.to_string(),
                            expected: "Int",
                            actual: "String".to_string(),
                        }
                    })
                }
            }
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Int",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        ConfigValue::List(items) => match items.first() {
            Some(first) => scalar(&format!("{key}[0]"), first),
            None => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "non-empty List",
                actual: "empty List".to_string(),
            }),
        },
        other => scalar(key, other),
    }
}

/// Extract a single `bool` from a scalar, or from the first entry of an Orca
/// `coBools` list.
///
/// Per-extruder scalar-subset companion to [`extract_float_or_first`]: used by
/// keys OrcaSlicer declares as `coBools` per-extruder vectors but this port
/// models as one scalar (`enable_pressure_advance`). Canonical reads per tool
/// via `get_at`; this port holds one scalar (per-tool values ride the existing
/// `tool_config:<idx>:` axis; full Orca vector ingest rides ticket 125).
/// Index 0 — the first extruder — is taken and trailing entries discarded.
/// A bare scalar is accepted unchanged so hand-written CLI/JSON configs keep
/// working.
///
/// Scalar tolerance mirrors [`extract_bool`]: `Bool` plus `Int` 0/1. A
/// `String` `"true"` / `"false"` / `"0"` / `"1"` is additionally accepted so
/// hand-written CLI JSON (which, unlike the 3MF loader, does not coerce
/// strings) can spell a flag textually. Anything else — including a `Float`,
/// an unparseable string, or an empty list — is a hard error.
#[doc(hidden)]
pub fn extract_bool_or_first(
    key: &str,
    value: &ConfigValue,
) -> Result<bool, ConfigResolutionError> {
    fn scalar(key: &str, value: &ConfigValue) -> Result<bool, ConfigResolutionError> {
        match value {
            ConfigValue::Bool(b) => Ok(*b),
            ConfigValue::Int(0) => Ok(false),
            ConfigValue::Int(1) => Ok(true),
            ConfigValue::String(s) => {
                let t = s.trim();
                if t.eq_ignore_ascii_case("true") || t == "1" {
                    Ok(true)
                } else if t.eq_ignore_ascii_case("false") || t == "0" {
                    Ok(false)
                } else {
                    Err(ConfigResolutionError::TypeMismatch {
                        key: key.to_string(),
                        expected: "Bool",
                        actual: "String".to_string(),
                    })
                }
            }
            other => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "Bool",
                actual: variant_name(other),
            }),
        }
    }

    match value {
        ConfigValue::List(items) => match items.first() {
            Some(first) => scalar(&format!("{key}[0]"), first),
            None => Err(ConfigResolutionError::TypeMismatch {
                key: key.to_string(),
                expected: "non-empty List",
                actual: "empty List".to_string(),
            }),
        },
        other => scalar(key, other),
    }
}

// ── Declarative DSL ────────────────────────────────────────────────────────

// ── Host-key wire contract (ticket 02) ─────────────────────────────────────
//
// `module config-schema` historically reported only module-manifest keys, so
// the 62 keys declared here and in `feedrate.rs` were invisible to the GUI —
// no type, no default, no scope, and therefore no `ConfigOptionDef` on the
// OrcaSlicer side. The declarations below let the same DSL that owns the
// fields also own their wire description, so the probe reports the whole key
// universe and the GUI needs no hand-maintained mirror.

/// Preset scope a config key belongs to on the GUI side. The GUI appends the
/// key to the matching preset option list, so a mis-scoped key round-trips
/// into the wrong preset file.
pub const SCOPE_PRINT: &str = "print";
/// Filament-scoped key (per-filament preset).
pub const SCOPE_FILAMENT: &str = "filament";
/// Printer-scoped key (per-printer preset).
pub const SCOPE_PRINTER: &str = "printer";

/// One host-declared config key as reported by `module config-schema`'s
/// `host` array.
///
/// Historically narrower than a module manifest's `ConfigFieldEntry`: host
/// keys were declared in Rust with no display name, group or range. Wire 1.2.0
/// (SchemaBridgeMap ticket 10) added the optional [`HostKeyMeta`] carried on
/// each entry, so a host key that reaches a generated settings page can
/// declare its own label, group, unit, range and enum domain — and an
/// un-annotated key falls back to key-name-as-label rather than failing.
/// `key`/`field_type`/`default`/`scope` stay exactly what every consumer
/// needs to synthesise a config-option definition and persist the key.
#[derive(Debug, Clone, PartialEq)]
pub struct HostConfigKey {
    /// Config key name as it appears in the CLI/JSON config source.
    pub key: &'static str,
    /// Wire type string, matching the module-manifest vocabulary
    /// (`bool`/`int`/`float`/`string`/`float-list`/`string-list`/
    /// `float_or_percent`).
    pub field_type: &'static str,
    /// Preset scope: one of [`SCOPE_PRINT`], [`SCOPE_FILAMENT`],
    /// [`SCOPE_PRINTER`].
    pub scope: &'static str,
    /// Default rendered as a string, read from the live `Default` impl rather
    /// than restated, so it cannot drift from the value the slicer uses.
    pub default: Option<String>,
    /// Display metadata, [`HostKeyMeta::NONE`] when the declaration carries
    /// none.
    pub meta: HostKeyMeta,
    /// Scopes in which the key may not be stated, in canonical order.
    ///
    /// Empty means statable at every scope (ADR-0069: permissive by default).
    /// Two authored sets are canonical: [`WHOLE_PRINT_ONLY_SCOPES`] for
    /// machine/emitter keys whose value cannot mean anything below whole-print
    /// scope, and [`TOOL_CAPABLE_SCOPES`] for keys a per-tool statement can
    /// narrow ([`EXTRUDER_CAPABLE_SCOPES`] is its per-extruder hardware
    /// counterpart). A key declared by several channels gets the **union** of their
    /// denials at registry assembly, so a scope denied by any declarer is
    /// denied.
    pub denied_scopes: &'static [&'static str],
    /// Array explosion axis (ADR-0075).
    pub vector_scope: VectorScope,
}

/// One static host-runtime config key declaration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostRuntimeKey {
    /// Config key name as it appears in the CLI/JSON config source.
    pub key: &'static str,
    /// Wire type string, matching the module-manifest vocabulary.
    pub field_type: &'static str,
    /// Preset scope for the key.
    pub scope: &'static str,
    /// Default rendered as a static string, or `None` when the key has no
    /// default.
    ///
    /// A key registered without a default is not seeded, stays absent unless
    /// authored, and renders `"default": null` on the `module config-schema`
    /// wire. Keys the serializer synthesizes when absent (e.g.
    /// `printer_model`) and `extruder` (a seeded value would change per-region
    /// tool assignment) deliberately carry none.
    pub default: Option<&'static str>,
    /// Display metadata for the key.
    pub meta: HostKeyMeta,
    /// Whether the key selects a host runtime implementation.
    pub selector: bool,
    /// Scopes in which the key may not be overridden.
    pub denied_scopes: &'static [&'static str],
    /// Array explosion axis (ADR-0075).
    pub vector_scope: VectorScope,
}

/// Optional GUI display metadata for one host config key, mirroring the
/// module-manifest field vocabulary (`display`/`group`/`unit`/`description`/
/// `min`/`max`/`values`). Declared inline on the `cli`/`cli_opt` DSL rows via
/// `@ { field: value, ... }`, spliced verbatim into a struct literal over
/// [`HostKeyMeta::NONE`], so a misspelled field or a type mismatch is a
/// compile error at the declaration site and an un-annotated key is
/// `HostKeyMeta::NONE`.
///
/// Every field is optional. An entry that is [`HostKeyMeta::NONE`] is
/// reported all-`null` on the wire; the GUI renders the raw key name in that
/// case. Orca-identity keys (the key string already exists in
/// `print_config_def`) never reach the generated page — the identity routing
/// excludes them before display metadata could be seen — so only keys that
/// are new to PNP carry metadata. Keys the curated table routes by rename are
/// likewise invisible on the fork's page; they are deliberately un-annotated
/// so the strings do not go dead.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostKeyMeta {
    /// Control label. Empty falls back to the key name on the GUI side.
    pub display: Option<&'static str>,
    /// Optgroup bucket. Should reuse the module manifests' group strings
    /// verbatim (`Support`, `Infill`, `Walls`, `Speed`, `Quality`, ...) so
    /// both halves of the reply bucket into the same optgroups.
    pub group: Option<&'static str>,
    /// Unit rendered as the control's sidetext (`mm`, `mm/s`, `deg`, `%`).
    pub unit: Option<&'static str>,
    /// Help text rendered as the control's tooltip.
    pub description: Option<&'static str>,
    /// Inclusive lower bound. Prose ranges in `docs/config/host-keys.toml`
    /// (`"> 0"`) deliberately stay prose: a clamp that would forbid zero is a
    /// different predicate than the written range, and the GUI clamps at
    /// `min` rather than rejecting.
    pub min: Option<f64>,
    /// Inclusive upper bound.
    pub max: Option<f64>,
    /// Enum domain. Declaring values with [`Self::wire_type`] set to `"enum"`
    /// promotes a string-typed field to a wire enum with a known domain.
    pub values: &'static [&'static str],
    /// Wire-type override, used to emit `enum` for a field declared
    /// `String` in Rust (whose Rust type is a validated-domain string, not a
    /// free-text string).
    pub wire_type: Option<&'static str>,
    /// Whether the control lands in expert mode on the GUI (`true`) or
    /// advanced mode (`false`).
    pub advanced: bool,
    /// Whether this key is excluded from the G-code `CONFIG_BLOCK`.
    ///
    /// Polarity-safe: `false` (the [`HostKeyMeta::NONE`] default) means the key
    /// is emitted. Marked on the two `mmu_segmented_region_*` rows and
    /// `interlocking_beam`, whose emission would change `CONFIG_BLOCK` bytes
    /// for every print (P96 AC-8),
    /// and on the fork-only `thumbnail_path` runtime row.
    pub omit_from_config_block: bool,
    /// Key supplying the absolute base for relative (`%`) values.
    ///
    /// Mirrors `ConfigFieldEntry::base_key` for host declarations so the
    /// reconciled registry carries it (`selected_base_key`) and
    /// `expand_automatic_values` can expand a host-owned `float_or_percent`
    /// value against its declared base.
    pub base_key: Option<&'static str>,
}

impl HostKeyMeta {
    /// Metadata for a key with no GUI annotation: every field absent, so the
    /// wire reports `null` and the GUI falls back to the key name.
    pub const NONE: Self = Self {
        display: None,
        group: None,
        unit: None,
        description: None,
        min: None,
        max: None,
        values: &[],
        wire_type: None,
        advanced: false,
        omit_from_config_block: false,
        base_key: None,
    };
}

/// Default `wall_generator` value used when the config key is absent.
pub const DEFAULT_WALL_GENERATOR: &str = "classic";

/// Default `fuzzy_skin_noise_type` value used when the config key is absent
/// (canonical `NoiseType::Classic`).
pub const DEFAULT_FUZZY_SKIN_NOISE_TYPE: &str = "classic";

/// Canonical `fuzzy_skin_noise_type` enum domain (`PrintConfig.cpp`
/// `s_keys_map_NoiseType` / `init_fff_params`), in declaration order.
pub const FUZZY_SKIN_NOISE_TYPE_VALUES: &[&str] = &[
    "classic",
    "perlin",
    "billow",
    "ridgedmulti",
    "voronoi",
    "ripple",
];

/// Reserved config key carrying the complete disabled-module set.
pub const DISABLED_MODULES_CONFIG_KEY: &str = "pnp_disabled_modules";
/// Reserved config key carrying explicit `claim_id=module_id` holder entries.
pub const CLAIM_HOLDERS_CONFIG_KEY: &str = "pnp_claim_holders";

/// Default `internal_solid_fill_holder` value used when the config key is
/// absent. Every shipped holder of `claim:internal-solid-fill` defaults to
/// `rectilinear-infill`, so the default print is unchanged (ADR-0076).
pub const DEFAULT_INTERNAL_SOLID_FILL_HOLDER: &str = "rectilinear-infill";

/// Effective fallback for `model_rotation_deg` when the host-published key is
/// absent. The registry row is unseeded; readers fall back to `0.0`.
pub const DEFAULT_MODEL_ROTATION_DEG: f64 = 0.0;

/// Canonical ten-pair default for `small_area_infill_flow_compensation_model`
/// (`PrintConfig.cpp` `PrintConfigDef::init_fff_params`, rendered as the
/// newline-joined string the host config surface carries).
pub const DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL: &str =
    "0,0\n0.2,0.4444\n0.4,0.6145\n0.6,0.7059\n0.8,0.7619\n1.5,0.8571\n2,0.8889\n3,0.9231\n5,0.9520\n10,1";

/// Denied scopes for a key that can only be stated once per whole print.
///
/// Every sub-print scope is denied. Canonical order, low scope first; the
/// `denied_scopes` field is compared positionally by the drift test, so this
/// order is normative (ADR-0069).
pub const WHOLE_PRINT_ONLY_SCOPES: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

/// Denied scopes for a key a per-tool statement can meaningfully narrow.
///
/// Identical to [`WHOLE_PRINT_ONLY_SCOPES`] minus `extruder` and `tool`: both
/// stay statable, so the key can be per-tool while remaining print-wide everywhere
/// else below object scope.
pub const TOOL_CAPABLE_SCOPES: &[&str] = &["object", "layer_range", "modifier", "paint_semantic"];

/// Denied scopes for a per-extruder hardware key (ADR-0075).
///
/// `extruder` stays statable, and so does `tool` (`Extruder(e) < Tool(f)`), so
/// existing per-tool statements of such a key keep resolving.
pub const EXTRUDER_CAPABLE_SCOPES: &[&str] =
    &["object", "layer_range", "modifier", "paint_semantic"];

/// Denied scopes for `model_rotation_deg`, the host-published per-object
/// build-item rotation (packet 11, ADR-0069).
///
/// The object scope must stay statable because the host publishes the value
/// into every object's `ConfigScope::Object` delta. Every narrower scope and
/// `tool` is denied; canonical order, low scope first.
pub const MODEL_ROTATION_DENIED_SCOPES: &[&str] =
    &["layer_range", "modifier", "paint_semantic", "tool"];

/// Accepted `gcode_remap_*` values (Orca's `RemapAxis` enum spelling).
pub const BELT_REMAP_VALUES: &[&str] = &[
    "pos_x", "pos_y", "pos_z", "neg_x", "neg_y", "neg_z", "rev_x", "rev_y", "rev_z",
];

/// Accepted `belt_slice_rotation` values (Orca's `BeltRotationAxis` spelling).
pub const BELT_ROTATION_AXIS_VALUES: &[&str] = &["none", "x", "y", "z"];

/// Accepted `ensure_vertical_shell_thickness` values (canonical
/// `PrintConfig.cpp` `PrintConfigDef::init_fff_params`, declaration order).
pub const ENSURE_VERTICAL_SHELL_THICKNESS_VALUES: &[&str] = &[
    "none",
    "ensure_critical_only",
    "ensure_moderate",
    "ensure_all",
];

/// Accepted `nozzle_type` values (canonical `PrintConfig.cpp`
/// `s_keys_map_NozzleType` / `init_fff_params`).
///
/// `"E3D"` is deliberately absent: canonical `CommonDefs.hpp` / `nozzle_info.json`
/// name it, but `PrintConfig.cpp` omits it from the registered enum domain.
pub const NOZZLE_TYPE_VALUES: &[&str] = &[
    "undefine",
    "hardened_steel",
    "stainless_steel",
    "tungsten_carbide",
    "brass",
];

/// Inclusive lower bound for `nozzle_hrc` and `required_nozzle_HRC`
/// (canonical `PrintConfig.cpp` `init_fff_params`).
pub const NOZZLE_HRC_MIN: i64 = 0;

/// Inclusive upper bound for `nozzle_hrc` and `required_nozzle_HRC`
/// (canonical `PrintConfig.cpp` `init_fff_params`).
pub const NOZZLE_HRC_MAX: i64 = 500;

/// Hardness (HRC) of one `nozzle_type`, matching canonical
/// `Print::get_hrc_by_nozzle_type` (`Print.cpp`) and
/// `resources/info/nozzle_info.json`.
pub fn hrc_for_nozzle_type(nozzle_type: &str) -> i64 {
    match nozzle_type {
        "brass" => 2,
        "stainless_steel" => 20,
        "hardened_steel" => 55,
        "tungsten_carbide" => 85,
        _ => 0,
    }
}

/// Accepted `input_shaping_type` values (canonical `PrintConfig.cpp`
/// `PrintConfigDef::init_fff_params` `coEnum` domain, in declaration order).
pub const INPUT_SHAPER_TYPE_VALUES: &[&str] = &[
    "Default", "MZV", "ZV", "ZVD", "ZVDD", "ZVDDD", "EI", "EI2", "2HUMP_EI", "EI3", "3HUMP_EI",
    "DAA", "Disable",
];

/// Accepted `enable_power_loss_recovery` values (canonical `PrintConfig.cpp`
/// `PrintConfigDef::init_fff_params` `coEnum` domain). Legacy `1`/`true` and
/// `0`/`false` spellings normalize to `enable`/`disable` in the accessor
/// (`PrintConfig.cpp::handle_legacy`).
pub const POWER_LOSS_RECOVERY_MODE_VALUES: &[&str] =
    &["printer_configuration", "enable", "disable"];

/// Canonical `enable_power_loss_recovery` enum (`PrintConfig.hpp`
/// `PowerLossRecoveryMode`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PowerLossRecoveryMode {
    /// Leave the printer's own configuration untouched (emit nothing).
    PrinterConfiguration,
    /// Emit `M413 S1` / enable power-loss recovery at layer 2.
    Enable,
    /// Emit `M413 S0` / disable power-loss recovery at layer 2.
    Disable,
}

impl PowerLossRecoveryMode {
    /// Canonical config-file spelling of this mode.
    #[must_use]
    pub fn as_config_str(&self) -> &'static str {
        match self {
            Self::PrinterConfiguration => "printer_configuration",
            Self::Enable => "enable",
            Self::Disable => "disable",
        }
    }
}

/// Effective input-shaping settings read by the G-code emitter
/// (`GCode::print_machine_envelope` / `GCodeWriter::set_input_shaping`).
#[derive(Debug, Clone, PartialEq)]
pub struct InputShapingConfig {
    /// Whether the emitter should emit input-shaping commands (`input_shaping_emit`).
    pub emit: bool,
    /// Shaper type string from [`INPUT_SHAPER_TYPE_VALUES`].
    pub shaper_type: String,
    /// X-axis resonant frequency in Hz.
    pub freq_x: f32,
    /// Y-axis resonant frequency in Hz.
    pub freq_y: f32,
    /// X-axis damping ratio.
    pub damp_x: f32,
    /// Y-axis damping ratio.
    pub damp_y: f32,
}

/// Effective XY jerk and junction-deviation settings read by the G-code
/// emitter (`GCode::_extrude`, `GCode::travel_to`, `GCode::process_layer`).
#[derive(Debug, Clone, PartialEq)]
pub struct JerkConfig {
    /// Master gate and fallback print/travel jerk (`default_jerk`).
    pub default_jerk: f32,
    /// First-layer junction deviation (`default_junction_deviation`).
    pub default_junction_deviation: f32,
    /// Outer-wall print jerk (`outer_wall_jerk`).
    pub outer_wall_jerk: f32,
    /// Inner-wall / thin-wall print jerk (`inner_wall_jerk`).
    pub inner_wall_jerk: f32,
    /// Top-surface print jerk (`top_surface_jerk`).
    pub top_surface_jerk: f32,
    /// Infill-role print jerk (`infill_jerk`).
    pub infill_jerk: f32,
    /// First-layer print jerk (`initial_layer_jerk`).
    pub initial_layer_jerk: f32,
    /// Layer-1+ travel jerk (`travel_jerk`).
    pub travel_jerk: f32,
    /// First-layer travel jerk (`initial_layer_travel_jerk`), absolute after
    /// percent expansion (default 100% of `travel_jerk`).
    pub initial_layer_travel_jerk: f32,
}
/// Static config keys read directly by host runtime code.
///
/// The first three rows predate packet 06; the remaining rows are the
/// host-consumed keys whose absence the host previously tolerated only because
/// ingestion was warn-and-keep and the raw overlay re-injected them. Keys the
/// serializer synthesizes when absent (`gcode_flavor`, `printer_model`,
/// `filament_colour`, `extruder_colour`) and `extruder` carry no default so
/// registration never seeds them.
///
/// `filament_max_volumetric_speed` is the one row among the post-packet-06
/// additions that carries a real value default rather than `None`: it is a
/// declared config key (not a synthesized wire key), so the registry seed rule
/// materializes its `0.0` into [`ResolvedConfig::extensions`], where the
/// accessor reads it. Its [`HostKeyMeta::min`] and
/// [`HostRuntimeKey::denied_scopes`] carry the same `>= 0` bound and
/// tool-capable policy its removed typed declaration had.
pub const HOST_RUNTIME_KEYS: &[HostRuntimeKey] = &[
    HostRuntimeKey {
        key: "use_relative_e_distances",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "thumbnail_path",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some(""),
        meta: HostKeyMeta {
            display: Some("Thumbnail path"),
            description: Some(
                "File path the slicer writes its thumbnail plate into; empty disables thumbnails.",
            ),
            group: Some("Output"),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "wall_generator",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some(DEFAULT_WALL_GENERATOR),
        meta: HostKeyMeta::NONE,
        selector: true,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Host-consumed keys registered by packet 06 Step 2a. Defaults are `None`
    // by design: these keys are synthesized, defaulted at the consuming site,
    // or seeded elsewhere.
    HostRuntimeKey {
        key: "gcode_flavor",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "printer_model",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "filament_colour",
        field_type: "string-list",
        scope: SCOPE_FILAMENT,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extruder_colour",
        field_type: "string-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "filament_cost",
        // Canonical `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`)
        // declares `filament_cost` as `coFloats` (money/kg), so the numeric
        // list is canonical spelling. `float-list` ingestion also accepts the
        // 3MF `project_settings.config` string wire (`["25"]`) by parsing each
        // numeric string, so both spellings resolve (wayfinder ticket 184).
        field_type: "float-list",
        scope: SCOPE_FILAMENT,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "printable_area",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // `support_type` is intentionally NOT listed here: it is a typed
    // `plain support_type: SupportType` field on `ResolvedConfig`, and
    // `ResolvedConfig::host_config_keys()` emits its host declaration derived
    // from that typed default. Keeping a second row here shadowed the typed
    // field (audit 01, ticket 04).
    HostRuntimeKey {
        key: "support_family",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "thumbnails",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_acceleration_retracting",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extruder",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "filament_max_volumetric_speed",
        field_type: "float",
        scope: SCOPE_FILAMENT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Support path routing is host-owned, not a support module config read.
    // Keep absence unseeded: the consumer handles absent/zero selections.
    // Canonical PrintConfig.cpp::PrintConfigDef::init_fff_params declares both as coInt >= 0.
    HostRuntimeKey {
        key: "support_filament",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "support_interface_filament",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Six canonical feature-filament selectors (`*_filament_id`, coInt by
    // `PrintConfig.cpp::PrintConfigDef::init_fff_params`, default 0 =
    // Default/inherit). They route by extrusion role at the layer executor;
    // without these declarations the ingestor warn-drops every authored value
    // and the feature cannot fire in production (ticket 152, A-2d8d71c1).
    HostRuntimeKey {
        key: "sparse_infill_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "internal_solid_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "top_surface_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "bottom_surface_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "inner_wall_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "outer_wall_filament_id",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Canonical `nozzle_temperature_range_high` (coInts, default 240): the
    // fallback for a zero `filament_flush_temp` (`PrintConfig.cpp` tooltip:
    // "0 indicates the upper bound of the recommended nozzle temperature
    // range"). Scalar-subset: the first entry, like the flush keys (ticket 125
    // owns the vector ingest).
    HostRuntimeKey {
        key: "nozzle_temperature_range_high",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("240"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1500.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::Tool,
    },
    // Export-seam keys with no `ResolvedConfig` field (wayfinder tickets
    // 91/92). Both act on the finished G-code, so a narrower-than-print
    // statement has no consumer to honour it.
    HostRuntimeKey {
        key: "gcode_add_line_number",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Add line number"),
            description: Some(
                "Prefix every exported G-code line with its 1-based line number (`N<line> `), matching OrcaSlicer's G-code output post-processor.",
            ),
            group: Some("Others"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "post_process",
        field_type: "string-list",
        scope: SCOPE_PRINT,
        // `Vec<String>::wire_default` joins with `,`; the empty list is `""`.
        default: Some(""),
        meta: HostKeyMeta {
            display: Some("Post-processing scripts"),
            description: Some(
                "Commands run against the exported G-code in order, after slicing; each is passed the working-copy file path as its final argument and may rewrite it in place.",
            ),
            group: Some("Others"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Belt-printer keys (ticket 10, P2.1).  Carried in `extensions` rather than
    // as typed fields for the same frozen-fixture reason as `resolution` and
    // `filament_max_volumetric_speed`: `RegionMapIR` interns `ResolvedConfig`,
    // so a new typed field would change the Postcard layout. All are
    // machine-frame keys, hence WHOLE_PRINT_ONLY_SCOPES.
    HostRuntimeKey {
        key: "belt_printer",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_printer_infinite_y",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_slice_rotation",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("x"),
        meta: HostKeyMeta {
            values: BELT_ROTATION_AXIS_VALUES,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_slice_rotation_angle",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("45"),
        meta: HostKeyMeta {
            max: Some(180.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "build_plate_tilt_x",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0"),
        meta: HostKeyMeta {
            max: Some(89.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_remap_x",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("pos_x"),
        meta: HostKeyMeta {
            values: BELT_REMAP_VALUES,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_remap_y",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("pos_y"),
        meta: HostKeyMeta {
            values: BELT_REMAP_VALUES,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_remap_z",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("pos_z"),
        meta: HostKeyMeta {
            values: BELT_REMAP_VALUES,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "printer_extruder_id",
        field_type: "int-list",
        scope: SCOPE_PRINTER,
        default: Some("1"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Ticket 10 reopen: the belt keys upstream defines beyond the P2.1 table.
    HostRuntimeKey {
        key: "build_plate_tilt_y",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0"),
        meta: HostKeyMeta {
            max: Some(89.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_frame_tilt_decouple",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_purge_tower_enabled",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_purge_tower_width",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("35"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_purge_tower_object",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_support_floor_offset",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "belt_frame_tilt_angle",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("45"),
        meta: HostKeyMeta {
            max: Some(89.9),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Host-computed, never user-set: the plate-wide lift that puts the lowest
    // belt-floor point under the rotated scene at slicing Z = 0 (ticket 10).
    // `run_slice_shared` writes it into the config source after the forward
    // rotation so every consumer — the emitter's back-transform and the
    // belt-floor-aware modules — reads the one value. Omitted from the
    // CONFIG_BLOCK like `thumbnail_path`: it describes this slice, not a setting.
    HostRuntimeKey {
        key: "belt_z_shift",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0"),
        meta: HostKeyMeta {
            description: Some(
                "Host-computed slicing-frame lift for belt printers; not a user setting.",
            ),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // IMEX / iXex multi-gantry printer keys (ticket 09, P1.1). Carried in
    // `extensions` for the same frozen-fixture reason as the belt keys; all
    // are printer-scoped machine-frame keys. `printer_extruder_id` is shared
    // with belt and declared above.
    HostRuntimeKey {
        key: "is_imex",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_gantry_count",
        field_type: "int",
        scope: SCOPE_PRINTER,
        default: Some("1"),
        meta: HostKeyMeta {
            min: Some(1.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_tools_per_gantry",
        field_type: "int",
        scope: SCOPE_PRINTER,
        default: Some("2"),
        meta: HostKeyMeta {
            min: Some(1.0),
            max: Some(4.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_tool_layout",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("front-left"),
        meta: HostKeyMeta {
            values: crate::imex::IMEX_TOOL_LAYOUT_VALUES,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_nozzle_clearance_x",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("30.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_mode_names",
        field_type: "string-list",
        scope: SCOPE_PRINTER,
        default: Some(""),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_mode_active_tools",
        field_type: "string-list",
        scope: SCOPE_PRINTER,
        default: Some(""),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "imex_mode_gcodes",
        field_type: "string-list",
        scope: SCOPE_PRINTER,
        default: Some(""),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet 57: sequential-print clearance validation. `print_sequence` is
    // canonical `coEnum` and the four hardware keys are canonical `coFloat`
    // with `min = 0`; all five ride `extensions` (the frozen Postcard layout
    // forbids a typed field) and are read by
    // `ResolvedConfig::sequential_print_config`.
    HostRuntimeKey {
        key: "print_sequence",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("by layer"),
        meta: HostKeyMeta {
            display: Some("Print Sequence"),
            group: Some("Others"),
            values: &["by layer", "by object"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "nozzle_height",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("2.5"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extruder_clearance_radius",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("40"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extruder_clearance_height_to_rod",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("40"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extruder_clearance_height_to_lid",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("120"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // ADR-0075: host authority for the per-extruder nozzle. Carried in
    // `ResolvedConfig::extensions`.
    HostRuntimeKey {
        key: "nozzle_diameter",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.4"),
        meta: HostKeyMeta {
            min: Some(0.01),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    // ADR-0075: Orca 1-based filament slot -> extruder map. No default, so
    // absence stays distinguishable from an authored map.
    HostRuntimeKey {
        key: "filament_map",
        field_type: "int-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet 68: canonical `extruder_offset` (`coPoints`, default `{0,0}`),
    // serialized as per-extruder `"XxY"` strings. Declared `"string"` with
    // `VectorScope::Extruder` so tolerant ingestion explodes
    // `["0x0", "18x0"]` into Global + Extruder(1) deltas.
    HostRuntimeKey {
        key: "extruder_offset",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("0x0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    // Packet 68: canonical 0-based `physical_extruder_map` (`coInts`, default
    // `{0}`) maps logical extruder ids to physical wire tool numbers. No
    // default, so absence stays distinguishable from an authored map.
    HostRuntimeKey {
        key: "physical_extruder_map",
        field_type: "int-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // ADR-0076: the holder-only internal-solid fill axis. Canonical
    // `group_fills` (`Fill/Fill.cpp`) picks the pattern for every
    // `stInternalSolid` surface from `internal_solid_infill_pattern`
    // independently of the top and bottom surface patterns. PnP selects the
    // module holding `claim:internal-solid-fill` through this extension key.
    // It is emitted to the CONFIG_BLOCK like the four typed `*_fill_holder`
    // fields (`omit_from_config_block` stays false) and classified as
    // Orca-rejected in `crates/slicer-gcode/src/serialize.rs`.
    HostRuntimeKey {
        key: "internal_solid_fill_holder",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some(DEFAULT_INTERNAL_SOLID_FILL_HOLDER),
        meta: HostKeyMeta {
            display: Some("Internal solid fill holder"),
            group: Some("Infill"),
            description: Some(
                "Module holding claim:internal-solid-fill; canonical group_fills selects every stInternalSolid surface from internal_solid_infill_pattern.",
            ),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // ADR-0076 (packet orca-feature-gaps_61): holder-only support base-fill
    // selection. Carried in `extensions` (frozen Postcard layout); the
    // accessor reads it with the default below. `omit_from_config_block` keeps
    // it out of the emitted config block — it is a host routing key, not a
    // slicer-visible parameter.
    HostRuntimeKey {
        key: "support_base_fill_holder",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("traditional-support-body"),
        meta: HostKeyMeta {
            omit_from_config_block: true,
            display: Some("Support Base Fill Holder"),
            group: Some("Support"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet 11: canonical `PrintRegionConfig::align_infill_direction_to_model`
    // (PrintConfig.cpp `PrintConfigDef::init_fff_params`, coBool false). Each
    // angle-computing module reads it per region and adds the model rotation to
    // its fill angle (canonical `Layer::make_fills` `params.angle += align_offset`).
    HostRuntimeKey {
        key: "align_infill_direction_to_model",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Align directions to model"),
            group: Some("Infill"),
            description: Some(
                "Rotate infill directions, and an absolute internal bridge angle, by the object's model rotation (canonical Layer::make_fills).",
            ),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet 11: host-published per-object build-item Z rotation in degrees.
    // Canonical `Layer::make_fills` reads `PrintObject::trafo()` as
    // `atan2(m(1,0), m(0,0))`. PnP-invented carrier, unseeded so an authored
    // value is never offered as a prefilled setting; the host overwrites it in
    // every object's `ConfigScope::Object` delta.
    HostRuntimeKey {
        key: "model_rotation_deg",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            display: Some("Model rotation (deg)"),
            group: Some("Infill"),
            description: Some(
                "Host-published per-object build-item Z rotation in degrees; an authored value is overwritten by the host.",
            ),
            advanced: true,
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: MODEL_ROTATION_DENIED_SCOPES,
        vector_scope: VectorScope::None,
    },
    // ADR-0076 (packet orca-feature-gaps_16): holder-only support
    // interface-fill selection. Mirrors `support_base_fill_holder` field for
    // field; carried in `extensions` (frozen Postcard layout) with the
    // accessor defaulting to `traditional-support`. `omit_from_config_block`
    // keeps the host routing module ID out of the emitted config block.
    HostRuntimeKey {
        key: "support_interface_fill_holder",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("traditional-support"),
        meta: HostKeyMeta {
            omit_from_config_block: true,
            display: Some("Support Interface Fill Holder"),
            group: Some("Support"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // PnpModularFrontendMap ticket 05: generic module lifecycle and claim
    // routing. Both stay out of CONFIG_BLOCK so existing default G-code is
    // byte-identical. Claim holders deliberately allow every scope: object,
    // modifier, layer-range and paint-semantic deltas become per-region
    // overrides through the normal resolver.
    HostRuntimeKey {
        key: DISABLED_MODULES_CONFIG_KEY,
        field_type: "string-list",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            display: Some("Disabled modules"),
            group: Some("Modules"),
            description: Some(
                "Module IDs disabled for this slice; active claim or IR dependents fail closed.",
            ),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: CLAIM_HOLDERS_CONFIG_KEY,
        field_type: "string-list",
        scope: SCOPE_PRINT,
        default: None,
        meta: HostKeyMeta {
            display: Some("Claim holders"),
            group: Some("Modules"),
            description: Some(
                "Explicit claim_id=module_id winners; overrides legacy selectors globally and per region.",
            ),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // P38 + P78 (packet orca-feature-gaps_70): canonical bed-plate type,
    // formula selector, multi-bed compatibility gate, and the 12 per-filament
    // plate-temperature vectors. All canonical `init_fff_params`
    // (`PrintConfig.cpp`) declarations; read by `Print::validate`
    // (`Print.cpp`), `GCode.cpp` (`get_bed_temperature`,
    // `get_highest_bed_temperature`, `_print_first_layer_bed_temperature`,
    // `process_layer`, `_do_export`) and `machine-gcode-emit`.
    HostRuntimeKey {
        key: "curr_bed_type",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("Cool Plate"),
        meta: HostKeyMeta {
            display: Some("Bed Type"),
            group: Some("Machine G-code"),
            values: BedType::CONFIG_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "bed_temperature_formula",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("by_highest_temp"),
        meta: HostKeyMeta {
            display: Some("Bed Temperature Formula"),
            group: Some("Machine G-code"),
            values: BedTempFormula::CONFIG_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "support_multi_bed_types",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Support Multi Bed Types"),
            group: Some("Machine G-code"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "cool_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("35"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "cool_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("35"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(120.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "eng_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "eng_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "hot_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "hot_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "textured_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "textured_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("45"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "textured_cool_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("40"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(300.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "textured_cool_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("40"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(120.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "supertack_plate_temp",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("35"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(120.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "supertack_plate_temp_initial_layer",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("35"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(120.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Packet orca-feature-gaps_69: nozzle hardness compatibility trio
    // (canonical `GCodeProcessor::apply_config` and `update_slice_warnings`).
    HostRuntimeKey {
        key: "nozzle_hrc",
        field_type: "int",
        scope: SCOPE_PRINTER,
        default: Some("0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(500.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "nozzle_type",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("undefine"),
        meta: HostKeyMeta {
            values: NOZZLE_TYPE_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "required_nozzle_HRC",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(500.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Packet 27: machine envelope, input shaping, and power-loss recovery.
    // Canonical `PrintConfig.cpp` `init_fff_params` declarations; read through
    // `ResolvedConfig` typed accessors (zero new typed fields).
    HostRuntimeKey {
        key: "emit_machine_limits_to_gcode",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "enable_power_loss_recovery",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("printer_configuration"),
        meta: HostKeyMeta {
            values: POWER_LOSS_RECOVERY_MODE_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_emit",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_type",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("Default"),
        meta: HostKeyMeta {
            values: INPUT_SHAPER_TYPE_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_freq_x",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1000.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_freq_y",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1000.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_damp_x",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.1"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "input_shaping_damp_y",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.1"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_acceleration_x",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_acceleration_y",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_acceleration_z",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_acceleration_e",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_max_junction_deviation",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(0.3),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_min_extruding_rate",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "machine_min_travel_rate",
        field_type: "float-list",
        scope: SCOPE_PRINTER,
        default: None,
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // P94 (packet orca-feature-gaps_73): canonical top-surface expansion
    // (`PrintRegionConfig` / `SCOPE_PRINT`, all three declared by
    // `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`). Carried in
    // `ResolvedConfig::extensions` so `RegionMapIR`'s postcard layout stays
    // unchanged.
    HostRuntimeKey {
        key: "top_surface_expansion",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            display: Some("Top surface expansion"),
            group: Some("Strength"),
            unit: Some("mm"),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "top_surface_expansion_margin",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            display: Some("Top expansion wall margin"),
            group: Some("Strength"),
            unit: Some("mm"),
            min: Some(0.0),
            max: Some(10.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "top_surface_expansion_direction",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("inward_and_outward"),
        meta: HostKeyMeta {
            display: Some("Top expansion direction"),
            group: Some("Strength"),
            values: &["inward_and_outward", "inward", "outward"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // P42 (packet orca-feature-gaps_71): multimaterial ooze prevention and the
    // advance-preheat backtrace. Canonical `PrintConfig.cpp` `init_fff_params`
    // declares all five keys (`max_temp = 1500`); `idle_temperature` is the
    // per-filament absolute standby with `VectorScope::Tool`.
    HostRuntimeKey {
        key: "ooze_prevention",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "standby_temperature_delta",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("-5"),
        meta: HostKeyMeta {
            min: Some(-1500.0),
            max: Some(1500.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "preheat_time",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("30.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(120.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "preheat_steps",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("1"),
        meta: HostKeyMeta {
            min: Some(1.0),
            max: Some(10.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "idle_temperature",
        field_type: "int",
        scope: SCOPE_FILAMENT,
        default: Some("0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1500.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Packet orca-feature-gaps_33: extrusion flow ratios and small-area infill
    // flow compensation (canonical `GCode.cpp` `GCode::_extrude` and
    // `SmallAreaInfillFlowCompensator`). Carried in `extensions` (frozen
    // RegionMapIR layout) except per-tool `filament_flow_ratio`, which rides
    // `VectorScope::Tool` (ADR-0075).
    HostRuntimeKey {
        key: "print_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.01),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "filament_flow_ratio",
        field_type: "float",
        scope: SCOPE_FILAMENT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "top_solid_infill_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "bottom_solid_infill_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "brim_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "set_other_flow_ratios",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "outer_wall_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "inner_wall_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "overhang_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "sparse_infill_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "internal_solid_infill_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gap_fill_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "support_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "support_interface_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "first_layer_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "small_area_infill_flow_compensation",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "small_area_infill_flow_compensation_model",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some(DEFAULT_SMALL_AREA_INFILL_FLOW_COMPENSATION_MODEL),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_35: per-role and travel acceleration emission
    // (`GCode::_extrude`, `GCode::travel_to`, `GCodeWriter::set_acceleration_internal`,
    // `GCodeWriter::set_accel_and_jerk`; canonical `PrintConfig.cpp`
    // `PrintConfigDef::init_fff_params`). All twelve ride the `extensions`
    // carrier (frozen `RegionMapIR` Postcard layout) and stay emitted to the
    // G-code CONFIG_BLOCK (`omit_from_config_block: false`).
    HostRuntimeKey {
        key: "accel_to_decel_enable",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "accel_to_decel_factor",
        field_type: "percent",
        scope: SCOPE_PRINT,
        default: Some("50"),
        meta: HostKeyMeta {
            min: Some(1.0),
            max: Some(100.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "default_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("500"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "initial_layer_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("300"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "inner_wall_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("10000"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "outer_wall_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("500"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "top_surface_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("500"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "travel_acceleration",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("10000"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "bridge_acceleration",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("50%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("outer_wall_acceleration"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "sparse_infill_acceleration",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("default_acceleration"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "internal_solid_infill_acceleration",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("default_acceleration"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "initial_layer_travel_acceleration",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("travel_acceleration"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    // Packet 38: per-role and travel XY jerk plus first-layer junction
    // deviation. Canonical `PrintConfig.cpp` `init_fff_params` declarations;
    // `coFloats` / `coFloatsOrPercents` per nozzle (ADR-0075
    // `VectorScope::Extruder`), read through `ResolvedConfig::jerk_config`.
    HostRuntimeKey {
        key: "default_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "default_junction_deviation",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(0.3),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "infill_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("9.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "initial_layer_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("9.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "inner_wall_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("9.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "outer_wall_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("9.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "top_surface_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("9.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "travel_jerk",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("12.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "initial_layer_travel_jerk",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("travel_jerk"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: EXTRUDER_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    // P93 (packet orca-feature-gaps_74): Z Anti-Aliasing (ZAA). Canonical
    // `PrintConfig.cpp` `init_fff_params` declares all four keys;
    // `zaa_min_z` is `coFloat` mm [0, 100] default 0.05, and
    // `zaa_minimize_perimeter_height` is `coFloat` deg [0, 90] default 35.
    // All four are print-scoped and statable at every scope.
    HostRuntimeKey {
        key: "zaa_enabled",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Z contouring enabled"),
            group: Some("Quality"),
            description: Some("Enable Z-layer contouring (aka Z-layer anti-aliasing)."),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "zaa_min_z",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.05"),
        meta: HostKeyMeta {
            display: Some("Minimum Z height"),
            group: Some("Quality"),
            unit: Some("mm"),
            description: Some("Minimum Z-layer height. Also controls the slicing plane."),
            min: Some(0.0),
            max: Some(100.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "zaa_minimize_perimeter_height",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("35.0"),
        meta: HostKeyMeta {
            display: Some("Minimize wall height angle"),
            group: Some("Quality"),
            unit: Some("deg"),
            description: Some("Reduce the height of top-surface perimeters to match the model edge height. Set to 0 to disable."),
            min: Some(0.0),
            max: Some(90.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "zaa_dont_alternate_fill_direction",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Don't alternate fill direction"),
            group: Some("Quality"),
            description: Some("Disable alternating fill direction when using Z contouring."),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_22: retraction toolchange length, restart extra,
    // deretraction speed, Z-lift gating, and cut placeholder keys. Canonical
    // `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declarations:
    // first seven are per-extruder (`coFloats`/`coEnums`, `VectorScope::Extruder`,
    // `TOOL_CAPABLE_SCOPES`); `long_retractions_when_cut` is per-filament
    // (`coBools`, `VectorScope::Tool`).
    HostRuntimeKey {
        key: "retract_length_toolchange",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("10.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_restart_extra",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_restart_extra_toolchange",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "deretraction_speed",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_lift_above",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_lift_below",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_lift_enforce",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("all_surfaces"),
        meta: HostKeyMeta {
            values: &["all_surfaces", "top_only", "bottom_only", "top_and_bottom"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "long_retractions_when_cut",
        field_type: "bool",
        scope: SCOPE_FILAMENT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Packet orca-feature-gaps_25: spiral vase mode and its SpiralVase
    // post-stage parameters (canonical `PrintConfigDef::init_fff_params`,
    // `PrintConfig.cpp`). `spiral_mode` is a selector because it forces the
    // classic perimeter generator in `execution_plan_live.rs`; the four
    // parameter rows are read by `ResolvedConfig::spiral_vase_config`.
    HostRuntimeKey {
        key: "spiral_mode",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Spiral vase"),
            group: Some("Walls"),
            description: Some(
                "Enable spiral vase mode: continuous Z-ramp on a single perimeter wall with no top layers.",
            ),
            ..HostKeyMeta::NONE
        },
        selector: true,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "spiral_mode_smooth",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Smooth spiral"),
            group: Some("Walls"),
            advanced: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "spiral_mode_max_xy_smoothing",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("200%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1000.0),
            base_key: Some("nozzle_diameter"),
            display: Some("Max XY smoothing"),
            group: Some("Walls"),
            advanced: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "spiral_starting_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1.0),
            display: Some("Spiral starting flow ratio"),
            group: Some("Walls"),
            advanced: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "spiral_finishing_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(1.0),
            display: Some("Spiral finishing flow ratio"),
            group: Some("Walls"),
            advanced: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_24: G-code output modes. Canonical
    // `PrintConfig.cpp` `PrintConfigDef::init_fff_params` declarations, read
    // by `DefaultGCodeEmitter` and `ThumbnailAwareSerializer` through the
    // extension accessors (frozen `RegionMapIR` layout).
    HostRuntimeKey {
        key: "exclude_object",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_label_objects",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_comments",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "gcode_skip_config_block",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_48 (`_48(b)`): counterbore hole bridging
    // (`PrintConfigDef::init_fff_params`, canonical coEnum default
    // `chbNone`). Carried in `ResolvedConfig::extensions` so `RegionMapIR`'s
    // postcard layout stays unchanged; consumed by `PrePass::ShellClassification`.
    HostRuntimeKey {
        key: "counterbore_hole_bridging",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("none"),
        meta: HostKeyMeta {
            display: Some("Bridge counterbore holes"),
            group: Some("Quality"),
            values: &["none", "partiallybridge", "sacrificiallayer"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_23: retraction minimum travel, layer-change
    // retract, wipe split, firmware retraction, Z-hop style/slope, Z offset,
    // and cut/EC distance placeholders. Canonical
    // `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`) declarations; all
    // ride the `extensions` carrier (zero new typed fields).
    HostRuntimeKey {
        key: "retraction_minimum_travel",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("2.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_when_changing_layer",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "wipe",
        field_type: "bool",
        scope: SCOPE_PRINTER,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "wipe_distance",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_before_wipe",
        field_type: "percent",
        scope: SCOPE_PRINTER,
        default: Some("100"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "retract_after_wipe",
        field_type: "percent",
        scope: SCOPE_FILAMENT,
        default: Some("0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "use_firmware_retraction",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "z_hop_types",
        field_type: "string",
        scope: SCOPE_PRINTER,
        default: Some("slope"),
        meta: HostKeyMeta {
            values: &["auto", "normal", "slope", "spiral"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "travel_slope",
        field_type: "float",
        scope: SCOPE_PRINTER,
        default: Some("3.0"),
        meta: HostKeyMeta {
            min: Some(1.0),
            max: Some(90.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Extruder,
    },
    HostRuntimeKey {
        key: "z_offset",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "retraction_distances_when_cut",
        field_type: "float",
        scope: SCOPE_FILAMENT,
        default: Some("18.0"),
        meta: HostKeyMeta {
            min: Some(10.0),
            max: Some(18.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    HostRuntimeKey {
        key: "retraction_distances_when_ec",
        field_type: "float",
        scope: SCOPE_FILAMENT,
        default: Some("10.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(10.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: TOOL_CAPABLE_SCOPES,
        vector_scope: VectorScope::Tool,
    },
    // Packet orca-feature-gaps_37: canonical `slow_down_layers` (`coInt`,
    // default 0, min 0; `PrintConfig.cpp::PrintConfigDef::init_fff_params`).
    // Linear ramp from the first-layer speeds to the role speed over the first
    // N model layers (`GCode.cpp::_extrude`). Carried in `extensions` to keep
    // the frozen `RegionMapIR` Postcard layout untouched.
    HostRuntimeKey {
        key: "slow_down_layers",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_31: canonical scarf/slope seam emission,
    // seam-gap loop clipping, loop/inward wipes, and role-based wipe speed.
    // All seventeen are PrintRegionConfig declarations in canonical
    // `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`), carried in
    // `ResolvedConfig::extensions` with zero new typed fields and
    // `VectorScope::None`. `has_scarf_joint_seam` is viewer-only
    // (`GCodeProcessor::apply_config`) and deliberately stays undeclared.
    HostRuntimeKey {
        key: "seam_slope_type",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("none"),
        meta: HostKeyMeta {
            display: Some("Scarf joint seam"),
            group: Some("Quality"),
            values: &["none", "external", "all"],
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_conditional",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "scarf_angle_threshold",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("155"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(180.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "scarf_overhang_threshold",
        field_type: "percent",
        scope: SCOPE_PRINT,
        default: Some("40"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "scarf_joint_speed",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            min: Some(1.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "scarf_joint_flow_ratio",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("1.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(2.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_start_height",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("layer_height"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_entire_loop",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_min_length",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("20.0"),
        meta: HostKeyMeta {
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_steps",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("10"),
        meta: HostKeyMeta {
            min: Some(1.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_slope_inner_walls",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "seam_gap",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("10%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            base_key: Some("nozzle_diameter"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &["extruder", "tool"],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "role_based_wipe_speed",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("true"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "wipe_on_loops",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "wipe_before_external_loop",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "wipe_inward",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta::NONE,
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "wipe_inward_distance",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("50%"),
        meta: HostKeyMeta {
            min: Some(0.0),
            max: Some(100.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_30: canonical `enable_arc_fitting` (`coBool`,
    // default false; `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`).
    // Read by the emitter's ArcFitter (`GCode::_extrude` in `GCode.cpp`) and
    // by both perimeter modules for the canonical `0.2 × resolution`
    // tightening (`PerimeterGenerator::process_classic` /
    // `process_arachne`). Carried in `extensions` to keep the frozen
    // `RegionMapIR` Postcard layout untouched.
    HostRuntimeKey {
        key: "enable_arc_fitting",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Arc fitting"),
            group: Some("Quality"),
            description: Some(
                "Enable G2/G3 arc moves in G-code by fitting circular arcs to extrusion paths.",
            ),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_45: object-level shell and infill-combination
    // planning (`PrintConfigDef::init_fff_params`). All four ride
    // `ResolvedConfig::extensions` so `RegionMapIR`'s postcard layout stays
    // unchanged; every key is object/region capable.
    HostRuntimeKey {
        key: "ensure_vertical_shell_thickness",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("ensure_all"),
        meta: HostKeyMeta {
            display: Some("Ensure vertical shell thickness"),
            group: Some("Strength"),
            values: ENSURE_VERTICAL_SHELL_THICKNESS_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "extra_solid_infills",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some(""),
        meta: HostKeyMeta {
            display: Some("Insert solid layers"),
            group: Some("Strength"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "infill_combination",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Infill combination"),
            group: Some("Strength"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "infill_combination_max_layer_height",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("100%"),
        meta: HostKeyMeta {
            display: Some("Infill combination - Max layer height"),
            group: Some("Strength"),
            unit: Some("mm or %"),
            min: Some(0.0),
            base_key: Some("nozzle_diameter"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_42: canonical `slicing_mode` (`PrintObjectConfig`
    // coEnum regular | even_odd | close_holes, default regular;
    // `PrintConfigDef::init_fff_params` in `PrintConfig.cpp`). Consumed by the
    // host `PrePass::Slice` mesh-slicer fill rule (`PrintObjectSlice.cpp` maps
    // CloseHoles to `MeshSlicingParams::SlicingMode::Positive`). Carried in
    // `extensions` to keep the frozen `RegionMapIR` Postcard layout untouched;
    // per-object overrides ride the existing scope overlay. Denied at extruder
    // and tool scopes (not a ticket-125 axis).
    HostRuntimeKey {
        key: "slicing_mode",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some("regular"),
        meta: HostKeyMeta {
            display: Some("Slicing mode"),
            group: Some("Others"),
            description: Some(
                "Mesh-slice fill rule: regular, even_odd, or close_holes (fill all holes).",
            ),
            values: SLICING_MODE_VALUES,
            wire_type: Some("enum"),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &["extruder", "tool"],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_47 (P76): canonical `interface_shells`
    // (`PrintObjectConfig`, `coBool`, default `false`). A per-object scalar
    // key: denied at extruder/tool scopes, carried in
    // `ResolvedConfig::extensions` so `RegionMapIR`'s postcard layout stays
    // unchanged; consumed by `PrePass::ShellClassification` Pass 1.
    HostRuntimeKey {
        key: "interface_shells",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Interface shells"),
            group: Some("Multimaterial"),
            description: Some("Solid shells between adjacent materials/volumes."),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &["extruder", "tool"],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_46: top/bottom shell thickness (`coFloat`,
    // default top 0.6 / bottom 0.0, min 0; `PrintConfig.cpp`
    // `PrintConfigDef::init_fff_params`). Object/region-level scalars carried
    // in `ResolvedConfig::extensions` so `RegionMapIR`'s postcard layout stays
    // unchanged; extruder/tool scopes are denied (explicitly not ticket 125's
    // per-tool axis).
    HostRuntimeKey {
        key: "top_shell_thickness",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.6"),
        meta: HostKeyMeta {
            display: Some("Top shell thickness"),
            group: Some("Strength"),
            unit: Some("mm"),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &["extruder", "tool"],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "bottom_shell_thickness",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            display: Some("Bottom shell thickness"),
            group: Some("Strength"),
            unit: Some("mm"),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &["extruder", "tool"],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_39 (P60): canonical small-perimeter speed gate
    // (`PrintConfigDef::init_fff_params` in `PrintConfig.cpp`; consumed by
    // `GCode::extrude_loop` in `GCode.cpp`). Carried in
    // `ResolvedConfig::extensions` so the frozen `RegionMapIR` Postcard layout
    // is untouched; both rows are host-only emission controls and therefore
    // `omit_from_config_block` (ticket-42 precedent). The percent form
    // resolves against the live `FeedrateConfig::outer_wall_speed` at emission
    // (no Phase-B `base_key`, so the ADR-0072 `outer_wall_speed = 0` AUTO
    // sentinel is never rejected as a non-positive expansion base).
    HostRuntimeKey {
        key: "small_perimeter_speed",
        field_type: "float_or_percent",
        scope: SCOPE_PRINT,
        default: Some("50%"),
        meta: HostKeyMeta {
            display: Some("Small perimeter speed"),
            description: Some(
                "Speed for closed wall loops at or under the small-perimeter threshold (% of outer wall speed; 0 selects half outer wall speed).",
            ),
            group: Some("Speed"),
            unit: Some("mm/s"),
            min: Some(0.0),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "small_perimeter_threshold",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("0.0"),
        meta: HostKeyMeta {
            display: Some("Small perimeter threshold"),
            description: Some(
                "Radius threshold (mm) for the small-perimeter speed override; a loop qualifies when its length is at most threshold * 2 * PI. 0 disables.",
            ),
            group: Some("Speed"),
            unit: Some("mm"),
            min: Some(0.0),
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: &[],
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_41 (P66): canonical `first_layer_print_sequence`
    // (`coInts`, default `{0}`), `other_layers_print_sequence` (`coInts`,
    // default `{0}`), and `other_layers_print_sequence_nums` (`coInt`, default
    // `0`) from `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`). These
    // are print-wide ordered global tool-index lists consumed by the host
    // emitter's sequence-driven stable re-sort (`DefaultGCodeEmitter`), so
    // they omit the extruder/tool scopes. Carried in `extensions` to keep the
    // frozen `RegionMapIR` Postcard layout untouched; the float-list spelling
    // plus round-to-index is DEV-261(a).
    HostRuntimeKey {
        key: "first_layer_print_sequence",
        field_type: "float-list",
        scope: SCOPE_PRINT,
        default: Some("0"),
        meta: HostKeyMeta {
            display: Some("First layer print sequence"),
            group: Some("Quality"),
            description: Some(
                "Ordered tool indices for the first layer; ignored when shorter than the layer's distinct tool set.",
            ),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "other_layers_print_sequence",
        field_type: "float-list",
        scope: SCOPE_PRINT,
        default: Some("0"),
        meta: HostKeyMeta {
            display: Some("Other layers print sequence"),
            group: Some("Quality"),
            description: Some(
                "Ordered tool indices for layers after the first; cycles over len(list) layers per repeat.",
            ),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "other_layers_print_sequence_nums",
        field_type: "int",
        scope: SCOPE_PRINT,
        default: Some("0"),
        meta: HostKeyMeta {
            display: Some("Other layers print sequence repeat count"),
            group: Some("Quality"),
            description: Some("Number of repeat cycles for other_layers_print_sequence; 0 disables it."),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_28 (P48): resonance avoidance (`coBool` false,
    // `coFloat` 70/120 mm/s, min 0; `PrintConfig.cpp`
    // `PrintConfigDef::init_fff_params`). Print-global `MachineEnvelopeConfig`
    // keys (not PrintObjectConfig/PrintRegionConfig), carried in
    // `ResolvedConfig::extensions` so `RegionMapIR`'s frozen Postcard layout
    // stays untouched; scalar-global, no per-tool vector model.
    HostRuntimeKey {
        key: "resonance_avoidance",
        field_type: "bool",
        scope: SCOPE_PRINT,
        default: Some("false"),
        meta: HostKeyMeta {
            display: Some("Resonance avoidance"),
            group: Some("Speed"),
            description: Some(
                "Adjust external-perimeter feedrates away from resonant speed bands.",
            ),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "min_resonance_avoidance_speed",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("70.0"),
        meta: HostKeyMeta {
            display: Some("Min resonance avoidance speed"),
            group: Some("Speed"),
            unit: Some("mm/s"),
            description: Some(
                "Lower bound of the resonant speed band (external perimeters at or below the midpoint clamp to this).",
            ),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    HostRuntimeKey {
        key: "max_resonance_avoidance_speed",
        field_type: "float",
        scope: SCOPE_PRINT,
        default: Some("120.0"),
        meta: HostKeyMeta {
            display: Some("Max resonance avoidance speed"),
            group: Some("Speed"),
            unit: Some("mm/s"),
            description: Some(
                "Upper bound of the resonant speed band (external perimeters above the midpoint boost to this; above this speed avoidance is disabled).",
            ),
            min: Some(0.0),
            ..HostKeyMeta::NONE
        },
        selector: false,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
    // Packet orca-feature-gaps_10: canonical `fuzzy_skin_noise_type`
    // (`PrintConfig.cpp` `s_keys_map_NoiseType`: six values, default Classic).
    // A whole-print selector read by the host at module-load dedup time to pick
    // the `claim:fuzzy-skin-generator` holder (`com.core.fuzzy-skin` for
    // `classic`, one module per remaining value). `selector = true` keeps it
    // out of `ResolvedConfig.extensions` seeding, so an absent key adds no
    // CONFIG_BLOCK line (AC-N1).
    HostRuntimeKey {
        key: "fuzzy_skin_noise_type",
        field_type: "string",
        scope: SCOPE_PRINT,
        default: Some(DEFAULT_FUZZY_SKIN_NOISE_TYPE),
        meta: HostKeyMeta {
            display: Some("Fuzzy skin noise type"),
            group: Some("Fuzzy Skin"),
            description: Some(
                "Noise generator for fuzzy skin; selects the claim:fuzzy-skin-generator holder at module-load dedup time (canonical get_noise_module).",
            ),
            values: FUZZY_SKIN_NOISE_TYPE_VALUES,
            wire_type: Some("enum"),
            // Selection-only host key: absent from `CONFIG_BLOCK` (like
            // `thumbnail_path`), so an absent/default selector never changes
            // default G-code bytes (AC-N1) and an explicit selection is not
            // echoed as a config line.
            omit_from_config_block: true,
            ..HostKeyMeta::NONE
        },
        selector: true,
        denied_scopes: WHOLE_PRINT_ONLY_SCOPES,
        vector_scope: VectorScope::None,
    },
];

/// Maps a declared Rust field type onto the config-schema wire vocabulary and
/// renders its default.
///
/// Implemented for exactly the types the `declare_resolved_config!` invocation
/// uses; a new field type is a compile error until it is mapped here, which is
/// the point — an unmapped type must not silently reach the GUI.
pub trait HostWireField {
    /// Wire type string for this Rust type.
    const WIRE_TYPE: &'static str;
    /// This value rendered as the wire `default` string.
    fn wire_default(&self) -> Option<String>;
}

macro_rules! impl_host_wire_scalar {
    ($ty:ty, $wire:literal) => {
        impl HostWireField for $ty {
            const WIRE_TYPE: &'static str = $wire;
            fn wire_default(&self) -> Option<String> {
                Some(self.to_string())
            }
        }
    };
}

impl_host_wire_scalar!(f32, "float");
impl_host_wire_scalar!(f64, "float");
impl_host_wire_scalar!(u32, "int");
impl_host_wire_scalar!(bool, "bool");
impl_host_wire_scalar!(String, "string");

impl HostWireField for Vec<f64> {
    const WIRE_TYPE: &'static str = "float-list";
    fn wire_default(&self) -> Option<String> {
        Some(
            self.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}

impl HostWireField for Vec<String> {
    const WIRE_TYPE: &'static str = "string-list";
    fn wire_default(&self) -> Option<String> {
        Some(self.join(","))
    }
}

impl HostWireField for Vec<i64> {
    const WIRE_TYPE: &'static str = "int-list";
    fn wire_default(&self) -> Option<String> {
        Some(
            self.iter()
                .map(|v| v.to_string())
                .collect::<Vec<_>>()
                .join(","),
        )
    }
}

impl HostWireField for ResolvedFloatOrPercent {
    const WIRE_TYPE: &'static str = "float_or_percent";
    fn wire_default(&self) -> Option<String> {
        Some(if self.is_percent {
            format!("{}%", self.value)
        } else {
            self.value.to_string()
        })
    }
}

/// An optional field keeps its inner type on the wire; `None` means "no
/// default", which is distinct from a default of zero.
impl<T: HostWireField> HostWireField for Option<T> {
    const WIRE_TYPE: &'static str = T::WIRE_TYPE;
    fn wire_default(&self) -> Option<String> {
        self.as_ref().and_then(HostWireField::wire_default)
    }
}

/// A stride-2 `(normal, stealth)` machine-limit pair (wayfinder ticket 117).
///
/// Canonical declares every `machine_max_*` key as `coFloats` in
/// `printer_options_with_variant_2` (`PrintConfig.cpp`): one
/// `(normal, silent)` pair per printer variant, indexed by
/// `PrintEstimatedStatistics::ETimeMode` (`GCodeProcessor.cpp`
/// `get_option_value`). This port is single-extruder scalar-subset (the
/// `flush_multiplier` DEV-169 (c) precedent), so it keeps the first pair only
/// and drops trailing extruders' pairs. A scalar spelling (`500`, `"500"`)
/// means "both modes" and duplicates into both entries, so hand-written
/// CLI/JSON configs keep working unchanged.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MachineLimitPair {
    /// Normal-mode value (canonical index 0): the emitted envelope and the
    /// default estimate.
    pub normal: f32,
    /// Stealth-mode value (canonical index 1): selected by `silent_mode`.
    pub stealth: f32,
}

impl MachineLimitPair {
    /// Select the active variant: `stealth` when `silent_mode` is set, else
    /// `normal`.
    #[must_use]
    pub fn select(&self, silent_mode: bool) -> f32 {
        if silent_mode {
            self.stealth
        } else {
            self.normal
        }
    }
}

impl HostWireField for MachineLimitPair {
    const WIRE_TYPE: &'static str = "float-list";
    fn wire_default(&self) -> Option<String> {
        Some(format!("{},{}", self.normal, self.stealth))
    }
}

impl HostMapField for MachineLimitPair {
    /// Byte-stable with the pre-generation map: an equal `(normal, stealth)`
    /// pair (the scalar spelling) renders as the bare normal value, and only a
    /// distinct stealth variant renders as the canonical `coFloats` pair.
    fn to_config_value(&self) -> Option<ConfigValue> {
        if self.normal.to_bits() == self.stealth.to_bits() {
            Some(ConfigValue::Float(f64::from(self.normal)))
        } else {
            Some(ConfigValue::List(vec![
                ConfigValue::Float(f64::from(self.normal)),
                ConfigValue::Float(f64::from(self.stealth)),
            ]))
        }
    }
}

/// Maps a declared Rust field type onto the [`ConfigValue`] variant the
/// macro-generated [`ResolvedConfig::to_config_map`] emits for it.
///
/// Sibling of [`HostWireField`] and used for the same reason: the generated map
/// must render every `cli` / `cli_opt` / `plain` row by the field's own type,
/// so a new field type is a compile error until it is mapped here.
///
/// `None` means "this value has no config-map representation": an unset
/// optional (`nonplanar_max_angle_deg`, or a `None` `filament_density`) is
/// omitted rather than emitted as a placeholder, preserving the
/// pre-generation map's bytes for unconfigured keys.
#[doc(hidden)]
pub trait HostMapField {
    /// The [`ConfigValue`] for this field's effective value, or `None` when the
    /// value must not appear in the map.
    fn to_config_value(&self) -> Option<ConfigValue>;
}

impl HostMapField for f32 {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::Float(f64::from(*self)))
    }
}

impl HostMapField for f64 {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::Float(*self))
    }
}

impl HostMapField for u32 {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::Int(i64::from(*self)))
    }
}

impl HostMapField for bool {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::Bool(*self))
    }
}

impl HostMapField for String {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::String(self.clone()))
    }
}

impl HostMapField for Vec<f64> {
    fn to_config_value(&self) -> Option<ConfigValue> {
        if self.is_empty() {
            return None;
        }
        Some(ConfigValue::List(
            self.iter()
                .map(|value| ConfigValue::Float(*value))
                .collect(),
        ))
    }
}

impl HostMapField for Vec<String> {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::List(
            self.iter()
                .map(|value| ConfigValue::String(value.clone()))
                .collect(),
        ))
    }
}

impl HostMapField for Vec<i64> {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::List(
            self.iter().map(|value| ConfigValue::Int(*value)).collect(),
        ))
    }
}

impl HostMapField for ResolvedFloatOrPercent {
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::FloatOrPercent {
            value: self.value,
            is_percent: self.is_percent,
        })
    }
}

impl HostMapField for WallGenerator {
    /// Rendered through `Debug`, matching the pre-generation map's rendering of
    /// this `plain` field.
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::String(format!("{self:?}")))
    }
}

impl HostMapField for InfillType {
    /// Rendered through `Debug`, matching the pre-generation map's rendering of
    /// this `plain` field.
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::String(format!("{self:?}")))
    }
}

impl HostMapField for SupportType {
    /// Rendered through [`SupportType::as_canonical_str`], not `Debug`: the map
    /// is read back by `canonical_support_family`, whose alias table matches
    /// `tree*` / `normal*` case-sensitively.
    fn to_config_value(&self) -> Option<ConfigValue> {
        Some(ConfigValue::String(self.as_canonical_str().to_string()))
    }
}

// ── Generated config identity (packet 18, BUG-02) ──────────────────────────

/// Per-field comparison and hashing behind [`ResolvedConfig`]'s generated
/// `PartialEq` / `Eq` / `Hash` impls.
///
/// `declare_resolved_config!` emits a `config_eq` / `config_hash` call for
/// **every** declared field, so a declared field whose type has no
/// [`ConfigFieldCompare`] impl is a compile error (E0277) at the expansion
/// site. That fail-closed behaviour is intended: a field type that cannot be
/// compared cannot be declared without a deliberate impl here, which is what
/// keeps a hand-maintained parallel field list from growing back.
///
/// Float-bearing types compare and hash via `to_bits()`, exactly as the former
/// hand-written impls did, so `Eq`/`Hash` stay consistent, `-0.0` and `0.0`
/// stay distinct, and NaN payloads remain distinct (the portability caveat in
/// docs/02_ir_schemas.md §H-CONFIG-INTERN depends on the bitwise rule).
///
/// A blanket `impl<T: Eq + Hash> ConfigFieldCompare for T` cannot coexist with
/// the float impls (rustc E0119: upstream crates could add `Eq`/`Hash` for
/// `f32`), so the `Eq + Hash` field types get explicit delegating impls below
/// and `Option` / `Vec` get generic impls over this local trait.
pub trait ConfigFieldCompare {
    /// This field's contribution to config identity equality.
    fn config_eq(&self, other: &Self) -> bool;
    /// This field's contribution to config identity hashing; consistent with
    /// [`ConfigFieldCompare::config_eq`] (`config_eq(a, b)` implies equal
    /// hashes).
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H);
}

/// Delegating impl for a field type whose own `PartialEq`/`Hash` already carry
/// the required semantics: the `Eq + Hash` scalar types, the bitwise-manual
/// [`ResolvedFloatOrPercent`], and the three `plain` enums.
macro_rules! impl_config_field_compare_delegating {
    ($($ty:ty),* $(,)?) => {
        $(impl ConfigFieldCompare for $ty {
            fn config_eq(&self, other: &Self) -> bool {
                self == other
            }
            fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
                std::hash::Hash::hash(self, state)
            }
        })*
    };
}

impl_config_field_compare_delegating!(
    u32,
    bool,
    String,
    ResolvedFloatOrPercent,
    WallGenerator,
    InfillType,
    SupportType,
);

impl ConfigFieldCompare for f32 {
    fn config_eq(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.to_bits(), state)
    }
}

impl ConfigFieldCompare for f64 {
    fn config_eq(&self, other: &Self) -> bool {
        self.to_bits() == other.to_bits()
    }
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.to_bits(), state)
    }
}

impl ConfigFieldCompare for MachineLimitPair {
    fn config_eq(&self, other: &Self) -> bool {
        (self.normal.to_bits(), self.stealth.to_bits())
            == (other.normal.to_bits(), other.stealth.to_bits())
    }
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&(self.normal.to_bits(), self.stealth.to_bits()), state)
    }
}

/// Generic `Option` impl: the `None`/`Some` discriminant plus the element's own
/// contribution, so `Option<f32>` / `Option<f64>` compare via `to_bits()`,
/// `Option<MachineLimitPair>` via the pair's bits, and `Option<u32>` /
/// `Option<bool>` via the derived equality — the same relations the former
/// hand-written impls used.
impl<T: ConfigFieldCompare> ConfigFieldCompare for Option<T> {
    fn config_eq(&self, other: &Self) -> bool {
        match (self, other) {
            (None, None) => true,
            (Some(a), Some(b)) => a.config_eq(b),
            _ => false,
        }
    }
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.is_some(), state);
        if let Some(v) = self {
            v.config_hash(state);
        }
    }
}

/// Generic `Vec` impl: length plus the elementwise contribution — the current
/// `printable_area` rule (`Vec<f64>`, bitwise elements) generalized; for
/// `Vec<String>` it is the derived relation.
impl<T: ConfigFieldCompare> ConfigFieldCompare for Vec<T> {
    fn config_eq(&self, other: &Self) -> bool {
        self.len() == other.len() && self.iter().zip(other.iter()).all(|(a, b)| a.config_eq(b))
    }
    fn config_hash<H: std::hash::Hasher>(&self, state: &mut H) {
        std::hash::Hash::hash(&self.len(), state);
        for v in self {
            v.config_hash(state);
        }
    }
}

/// Declare every `ResolvedConfig` field in one place. Each line is one of:
///
/// - `plain <field>: <Ty> = <default>;` — struct field + Default only; the
///   field is NOT bound to any CLI key (current behavior preserved for
///   enums and per-region override targets).
/// - `cli "<cli_key>" <field>: <Ty> = <default> => <extractor>;` — struct
///   field + Default + an `apply_cli_key` match arm that calls
///   `<extractor>(key, value)?` and assigns the result to the field.
/// - `cli_opt "<cli_key>" <field>: Option<T> = <default> => <extractor>;` —
///   same as `cli`, except the extracted `T` is wrapped in `Some(...)` before
///   assignment. Default is typically `None`.
///
/// A `cli` or `cli_opt` line may carry an optional display-metadata suffix,
/// `@ { <field>: <value>, ... }` (SchemaBridgeMap ticket 10); the braces are
/// spliced as trailing struct-literal fields over `HostKeyMeta::NONE`, so an
/// un-annotated key has no metadata and a misspelled metadata field is a
/// compile error. See [`HostKeyMeta`].
///
/// The macro always appends an `extensions: HashMap<String, ConfigValue>`
/// field initialised to `HashMap::new()`. The catch-all `_ => Ok(false)` arm
/// in `apply_cli_key` signals "unknown key, route to extensions" to the
/// host-side resolver.
#[macro_export]
macro_rules! declare_resolved_config {
    ( $($t:tt)* ) => {
        // The trailing idents are the parameter names threaded through
        // the recursion. They become metavariables in every `__drc!` arm,
        // giving the per-field match arms a shared hygiene context with the
        // bodies emitted by the terminal arm. (We cannot reference `self`
        // directly across separate macro arms — see the `let __drc_cfg = ...`
        // binding in the terminal arm. `cmp_self` / `cmp_other` / `cmp_state`
        // serve the generated `PartialEq` / `Hash` bodies the same way.)
        $crate::__drc!(@parse
            fields:    { }
            defaults:  { }
            cli_arms:  { }
            host_keys: { }
            map_arms:  { }
            typed_keys: { }
            cmp_eq:    { }
            cmp_hash:  { }
            roster:    { }
            cfg:       __drc_cfg
            key:       __drc_key
            value:     __drc_value
            dflt:      __drc_dflt
            map:       __drc_map
            mapval:    __drc_mapval
            mapped:    __drc_mapped
            cmp_self:  __drc_cmp_self
            cmp_other: __drc_cmp_other
            cmp_state: __drc_cmp_state
            input:     { $($t)* }
        );
    };
}

#[doc(hidden)]
#[macro_export]
macro_rules! __drc {
    // Done parsing — emit struct, Default, the generated identity
    // (PartialEq / Eq / Hash + FIELD_NAMES), and apply_cli_key.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input:     { }
    ) => {
        /// Fully merged config produced by the host resolver and consumed by
        /// every per-region/per-object planning stage.
        ///
        /// Field set is declared via [`declare_resolved_config!`]; see that
        /// macro and the invocation in `crates/slicer-ir/src/resolved_config.rs`
        /// for the single source of truth.
        #[derive(Debug, Clone, ::serde::Serialize, ::serde::Deserialize)]
        pub struct ResolvedConfig {
            $($sf)*
            /// Overflow bucket for unknown module configs.
            pub extensions: ::std::collections::BTreeMap<String, $crate::ConfigValue>,
        }

        impl ::core::default::Default for ResolvedConfig {
            fn default() -> Self {
                Self {
                    $($df)*
                    extensions: ::std::collections::BTreeMap::new(),
                }
            }
        }

        // Generated config identity (packet 18, BUG-02): every declared field
        // participates in `==` and `Hash` through `ConfigFieldCompare`, so a
        // field cannot be declared without joining the identity. `extensions`
        // is named explicitly in all three emissions — it has no declaration
        // arm of its own and stays part of the identity (it is what keeps
        // `configs[0]` a pure placeholder; docs/02_ir_schemas.md §IR 4).
        impl ::core::cmp::PartialEq for ResolvedConfig {
            fn eq(&self, other: &Self) -> bool {
                let $cs: &ResolvedConfig = self;
                let $co: &ResolvedConfig = other;
                $($ce)*
                $cs.extensions == $co.extensions
            }
        }

        impl ::core::cmp::Eq for ResolvedConfig {}

        /// # Hash consistency note
        ///
        /// Hash is consistent within one process; not portable across architectures
        /// with differing NaN bit patterns. Float-bearing fields are hashed via
        /// `to_bits()` (through [`ConfigFieldCompare`]) so that
        /// `a == b → hash(a) == hash(b)` holds.
        impl ::core::hash::Hash for ResolvedConfig {
            fn hash<H: ::core::hash::Hasher>(&self, state: &mut H) {
                let $cs: &ResolvedConfig = self;
                let $cst: &mut H = state;
                $($ch)*
                ::core::hash::Hash::hash(&$cs.extensions, $cst);
            }
        }

        impl ResolvedConfig {
            /// The declared-field roster: every typed field declared via
            /// [`declare_resolved_config!`], by field ident (never by CLI
            /// spelling — they differ for `support_enabled`), plus
            /// `extensions`.
            ///
            /// Generated from the same declaration list as the struct itself,
            /// so a newly declared field appears here automatically; tests
            /// iterate this roster instead of a hand-maintained list.
            pub const FIELD_NAMES: &'static [&'static str] = &[ $($ro)* "extensions" ];
        }

        impl ResolvedConfig {
            /// Apply a single CLI-source `(key, value)` pair to the matching
            /// declared field.
            ///
            /// Returns:
            /// - `Ok(true)` if `key` matched a CLI-bound declared field and
            ///   the field was updated.
            /// - `Ok(false)` if `key` does not name a CLI-bound declared
            ///   field; the caller is expected to route the value to
            ///   [`ResolvedConfig::extensions`].
            /// - `Err(ConfigResolutionError::TypeMismatch { .. })` if the
            ///   value's `ConfigValue` variant did not match the declared
            ///   field type.
            pub fn apply_cli_key(
                &mut self,
                key: &str,
                value: &$crate::ConfigValue,
            ) -> ::core::result::Result<bool, $crate::ConfigResolutionError> {
                // Hygiene-safe re-binds: each per-field arm emitted by a
                // separate `__drc!` arm references these via metavariables
                // ($cfg, $key, $value), so they share a single binding site.
                let $cfg: &mut ResolvedConfig = self;
                let $key: &str = key;
                let $value: &$crate::ConfigValue = value;
                match $key {
                    $($arm)*
                    _ => ::core::result::Result::Ok(false),
                }
            }

            /// Every CLI-bound declared field, as a config-schema `host`
            /// entry.
            ///
            /// Defaults are read off [`ResolvedConfig::default`] rather than
            /// restated, so the wire cannot disagree with the value the
            /// slicer actually uses. `plain` rows are absent by default: they
            /// bind to no CLI key. `support_type` is the one `plain` row that
            /// is a real config key; its host declaration is derived from the
            /// typed field below so the typed value is the single source of
            /// truth (no duplicate `HOST_RUNTIME_KEYS` row).
            pub fn host_config_keys() -> ::std::vec::Vec<$crate::resolved_config::HostConfigKey> {
                let $dflt = ResolvedConfig::default();
                let mut keys = ::std::vec![ $($hk)* ];
                keys.push($crate::resolved_config::HostConfigKey {
                    key: "wall_loops",
                    field_type: "int",
                    scope: $crate::resolved_config::SCOPE_PRINT,
                    default: None,
                    meta: $crate::resolved_config::HostKeyMeta::NONE,
                    denied_scopes: &[],
                    vector_scope: $crate::config_schema::VectorScope::None,
                });
                keys.push($crate::resolved_config::HostConfigKey {
                    key: "support_type",
                    field_type: "string",
                    scope: $crate::resolved_config::SCOPE_PRINT,
                    default: ::core::option::Option::Some(
                        $dflt.support_type.as_canonical_str().to_owned(),
                    ),
                    meta: $crate::resolved_config::HostKeyMeta::NONE,
                    denied_scopes: &[],
                    vector_scope: $crate::config_schema::VectorScope::None,
                });
                keys
            }

            /// Every declared field, as its effective `key -> ConfigValue`
            /// map.
            ///
            /// Flattens the whole config into the map consumed by G-code
            /// `CONFIG_BLOCK` emission and the per-region `ConfigView`.
            /// Generated from the `cli` / `cli_opt` / `plain` rows, so a field
            /// cannot be declared without appearing here: `cli` and `plain`
            /// rows always emit; a `cli_opt` row emits only while `Some`; the
            /// per-type rendering lives in [`HostMapField`]. Module-supplied
            /// `extensions` keys are merged last and unchanged, so an
            /// extension can shadow a declared key. Consumers that must
            /// restrict visibility (e.g. the per-module config view) filter
            /// this map to their declared keys.
            #[must_use]
            pub fn to_config_map(
                &self,
            ) -> ::std::collections::HashMap<String, $crate::ConfigValue> {
                let $cfg: &ResolvedConfig = self;
                let mut $map: ::std::collections::HashMap<String, $crate::ConfigValue> =
                    ::std::collections::HashMap::new();
                $($ma)*
                // Merge extension keys (module-contributed, already in ConfigValue form).
                for (k, v) in &$cfg.extensions {
                    $map.insert(k.clone(), v.clone());
                }
                $map
            }

            /// Every `cli` / `cli_opt` / `plain` declared field key.
            ///
            /// Exists because a `plain` row also returns `Ok(false)` from
            /// [`ResolvedConfig::apply_cli_key`], so probing that method cannot
            /// separate "typed field" from "undeclared". The registry
            /// seed-set rule uses membership here to avoid shadowing a typed
            /// value with a seeded `extensions` default.
            #[must_use]
            pub fn typed_field_keys() -> &'static [&'static str] {
                &[ $($tk)* "wall_loops", ]
            }
        }
    };

    // `carrier <field>: <ty> = <default>;` — struct + default only.
    //
    // Unlike `plain`, a carrier row is *serialization-only*: it appears in the
    // struct (so the Postcard field order is preserved) and in `Default`, but not
    // in `to_config_map`, not in `typed_field_keys`, and not in CLI dispatch.
    // This exists for deprecated fields that must keep the wire layout without
    // resurrecting an output key (`flat_bridge_closing_join`).
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            carrier $field:ident : $ty:ty = $default:expr ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms:  { $($ma)* }
            typed_keys: { $($tk)* }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };

    // `plain <field>: <ty> = <default>;` — struct + default, no CLI dispatch.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            plain $field:ident : $ty:ty = $default:expr ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms: {
                $($ma)*
                if let ::core::option::Option::Some($mapped) =
                    $crate::resolved_config::HostMapField::to_config_value(&$cfg.$field)
                {
                    $map.insert(::core::stringify!($field).to_string(), $mapped);
                }
            }
            typed_keys: { $($tk)* ::core::stringify!($field), }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };

    // `cli @<scope> "<key>" <field>: <ty> = <default> => <extractor>;`
    // — as `cli`, but declares a non-print preset scope (`filament` /
    //   `printer`) for the config-schema `host` entry.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli @ $scope:ident $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident ;
            $($rest:tt)*
        }
    ) => {
        // Un-annotated line: re-enter as the annotated form with no metadata,
        // so the single emit site below stays the only one.
        $crate::__drc!(@parse
            fields:    { $($sf)* }
            defaults:  { $($df)* }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms:  { $($ma)* }
            typed_keys: { $($tk)* }
            cmp_eq:    { $($ce)* }
            cmp_hash:  { $($ch)* }
            roster:    { $($ro)* }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input: {
                $(#[$m])*
                cli @ $scope $cli_key $field : $ty = $default => $extractor @ { } ;
                $($rest)*
            }
        );
    };

    // `cli_opt @<scope> "<key>" <field>: Option<T> = ... => <extractor>;`
    // — as `cli_opt`, but declares a non-print preset scope.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli_opt @ $scope:ident $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident ;
            $($rest:tt)*
        }
    ) => {
        // Un-annotated line: re-enter as the annotated form with no metadata,
        // so the single emit site below stays the only one.
        $crate::__drc!(@parse
            fields:    { $($sf)* }
            defaults:  { $($df)* }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms:  { $($ma)* }
            typed_keys: { $($tk)* }
            cmp_eq:    { $($ce)* }
            cmp_hash:  { $($ch)* }
            roster:    { $($ro)* }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input: {
                $(#[$m])*
                cli_opt @ $scope $cli_key $field : $ty = $default => $extractor @ { } ;
                $($rest)*
            }
        );
    };

    // `cli_opt "<key>" <field>: Option<T> = <default> => <extractor>;`
    // — optional CLI-bound field; extracted T is wrapped in `Some(...)`.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli_opt $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident ;
            $($rest:tt)*
        }
    ) => {
        // Un-annotated line: re-enter as the annotated form with no metadata,
        // so the single emit site below stays the only one.
        $crate::__drc!(@parse
            fields:    { $($sf)* }
            defaults:  { $($df)* }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms:  { $($ma)* }
            typed_keys: { $($tk)* }
            cmp_eq:    { $($ce)* }
            cmp_hash:  { $($ch)* }
            roster:    { $($ro)* }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input: {
                $(#[$m])*
                cli_opt $cli_key $field : $ty = $default => $extractor @ { } ;
                $($rest)*
            }
        );
    };

    // `cli @<scope> "<key>" <field>: <ty> = <default> => <extractor> @ { ... };`
    // — annotated non-print-scope variant; see the annotated `cli` arm for
    // how the metadata suffix is handled.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli @ $scope:ident $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident @ { $($meta:tt)* } ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms: {
                $($arm)*
                $cli_key => {
                    $cfg.$field = $crate::resolved_config::$extractor($key, $value)?;
                    ::core::result::Result::Ok(true)
                }
            }
            host_keys: {
                $($hk)*
                $crate::resolved_config::HostConfigKey {
                    key: $cli_key,
                    field_type: <$ty as $crate::resolved_config::HostWireField>::WIRE_TYPE,
                    scope: ::core::stringify!($scope),
                    default: $crate::resolved_config::HostWireField::wire_default(&$dflt.$field),
                    meta: $crate::resolved_config::HostKeyMeta {
                        $($meta)*
                        ..$crate::resolved_config::HostKeyMeta::NONE
                    },
                    denied_scopes: $crate::resolved_config::host_key_denied_scopes($cli_key),
                    vector_scope: $crate::resolved_config::host_key_vector_scope($cli_key),
                },
            }
            map_arms: {
                $($ma)*
                if let ::core::option::Option::Some($mapped) =
                    $crate::resolved_config::HostMapField::to_config_value(&$cfg.$field)
                {
                    $map.insert($cli_key.to_string(), $mapped);
                }
            }
            typed_keys: { $($tk)* $cli_key, }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };

    // `cli_opt @<scope> "<key>" <field>: Option<T> = ... => <extractor>;`
    // — as `cli_opt`, but declares a non-print preset scope.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli_opt @ $scope:ident $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident @ { $($meta:tt)* } ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms: {
                $($arm)*
                $cli_key => {
                    $cfg.$field = ::core::option::Option::Some(
                        $crate::resolved_config::$extractor($key, $value)?
                    );
                    ::core::result::Result::Ok(true)
                }
            }
            host_keys: {
                $($hk)*
                $crate::resolved_config::HostConfigKey {
                    key: $cli_key,
                    field_type: <$ty as $crate::resolved_config::HostWireField>::WIRE_TYPE,
                    scope: ::core::stringify!($scope),
                    default: $crate::resolved_config::HostWireField::wire_default(&$dflt.$field),
                    meta: $crate::resolved_config::HostKeyMeta {
                        $($meta)*
                        ..$crate::resolved_config::HostKeyMeta::NONE
                    },
                    denied_scopes: $crate::resolved_config::host_key_denied_scopes($cli_key),
                    vector_scope: $crate::resolved_config::host_key_vector_scope($cli_key),
                },
            }
            map_arms: {
                $($ma)*
                if let ::core::option::Option::Some($mapval) = &$cfg.$field {
                    if let ::core::option::Option::Some($mapped) =
                        $crate::resolved_config::HostMapField::to_config_value($mapval)
                    {
                        $map.insert($cli_key.to_string(), $mapped);
                    }
                }
            }
            typed_keys: { $($tk)* $cli_key, }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };

    // `cli "<key>" <field>: <ty> = <default> => <extractor>;`
    // — required CLI-bound field; extractor returns T directly.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident ;
            $($rest:tt)*
        }
    ) => {
        // Un-annotated line: re-enter as the annotated form with no metadata,
        // so the single emit site below stays the only one.
        $crate::__drc!(@parse
            fields:    { $($sf)* }
            defaults:  { $($df)* }
            cli_arms:  { $($arm)* }
            host_keys: { $($hk)* }
            map_arms:  { $($ma)* }
            typed_keys: { $($tk)* }
            cmp_eq:    { $($ce)* }
            cmp_hash:  { $($ch)* }
            roster:    { $($ro)* }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input: {
                $(#[$m])*
                cli $cli_key $field : $ty = $default => $extractor @ { } ;
                $($rest)*
            }
        );
    };

    // Annotated form of the same line. The `@ { ... }` suffix is spliced
    // verbatim as trailing fields into a `HostKeyMeta` literal over
    // `HostKeyMeta::NONE`, so a misspelled or ill-typed metadata key is a
    // compile error at the declaration site.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident @ { $($meta:tt)* } ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms: {
                $($arm)*
                $cli_key => {
                    $cfg.$field = $crate::resolved_config::$extractor($key, $value)?;
                    ::core::result::Result::Ok(true)
                }
            }
            host_keys: {
                $($hk)*
                $crate::resolved_config::HostConfigKey {
                    key: $cli_key,
                    field_type: <$ty as $crate::resolved_config::HostWireField>::WIRE_TYPE,
                    scope: $crate::resolved_config::SCOPE_PRINT,
                    default: $crate::resolved_config::HostWireField::wire_default(&$dflt.$field),
                    meta: $crate::resolved_config::HostKeyMeta {
                        $($meta)*
                        ..$crate::resolved_config::HostKeyMeta::NONE
                    },
                    denied_scopes: $crate::resolved_config::host_key_denied_scopes($cli_key),
                    vector_scope: $crate::resolved_config::host_key_vector_scope($cli_key),
                },
            }
            map_arms: {
                $($ma)*
                if let ::core::option::Option::Some($mapped) =
                    $crate::resolved_config::HostMapField::to_config_value(&$cfg.$field)
                {
                    $map.insert($cli_key.to_string(), $mapped);
                }
            }
            typed_keys: { $($tk)* $cli_key, }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };

    // `cli_opt "<key>" <field>: Option<T> = <default> => <extractor>;`
    // — optional CLI-bound field; extracted T is wrapped in `Some(...)`.
    (@parse
        fields:    { $($sf:tt)* }
        defaults:  { $($df:tt)* }
        cli_arms:  { $($arm:tt)* }
        host_keys: { $($hk:tt)* }
        map_arms:  { $($ma:tt)* }
        typed_keys: { $($tk:tt)* }
        cmp_eq:    { $($ce:tt)* }
        cmp_hash:  { $($ch:tt)* }
        roster:    { $($ro:tt)* }
        cfg:       $cfg:ident
        key:       $key:ident
        value:     $value:ident
        dflt:      $dflt:ident
        map:       $map:ident
        mapval:    $mapval:ident
        mapped:    $mapped:ident
        cmp_self:  $cs:ident
        cmp_other: $co:ident
        cmp_state: $cst:ident
        input: {
            $(#[$m:meta])*
            cli_opt $cli_key:literal $field:ident : $ty:ty = $default:expr => $extractor:ident @ { $($meta:tt)* } ;
            $($rest:tt)*
        }
    ) => {
        $crate::__drc!(@parse
            fields: {
                $($sf)*
                $(#[$m])*
                pub $field: $ty,
            }
            defaults: {
                $($df)*
                $field: $default,
            }
            cli_arms: {
                $($arm)*
                $cli_key => {
                    $cfg.$field = ::core::option::Option::Some(
                        $crate::resolved_config::$extractor($key, $value)?
                    );
                    ::core::result::Result::Ok(true)
                }
            }
            host_keys: {
                $($hk)*
                $crate::resolved_config::HostConfigKey {
                    key: $cli_key,
                    field_type: <$ty as $crate::resolved_config::HostWireField>::WIRE_TYPE,
                    scope: $crate::resolved_config::SCOPE_PRINT,
                    default: $crate::resolved_config::HostWireField::wire_default(&$dflt.$field),
                    meta: $crate::resolved_config::HostKeyMeta {
                        $($meta)*
                        ..$crate::resolved_config::HostKeyMeta::NONE
                    },
                    denied_scopes: $crate::resolved_config::host_key_denied_scopes($cli_key),
                    vector_scope: $crate::resolved_config::host_key_vector_scope($cli_key),
                },
            }
            map_arms: {
                $($ma)*
                if let ::core::option::Option::Some($mapval) = &$cfg.$field {
                    if let ::core::option::Option::Some($mapped) =
                        $crate::resolved_config::HostMapField::to_config_value($mapval)
                    {
                        $map.insert($cli_key.to_string(), $mapped);
                    }
                }
            }
            typed_keys: { $($tk)* $cli_key, }
            cmp_eq: {
                $($ce)*
                $cs.$field.config_eq(&$co.$field) &&
            }
            cmp_hash: {
                $($ch)*
                $cs.$field.config_hash($cst);
            }
            roster: {
                $($ro)*
                ::core::stringify!($field),
            }
            cfg:       $cfg
            key:       $key
            value:     $value
            dflt:      $dflt
            map:       $map
            mapval:    $mapval
            mapped:    $mapped
            cmp_self:  $cs
            cmp_other: $co
            cmp_state: $cst
            input:     { $($rest)* }
        );
    };
}

// ── Field declarations: the single source of truth ─────────────────────────

/// Canonical default of `top_shell_thickness` in millimetres (`coFloat`,
/// default `0.6`; `PrintConfig.cpp` `PrintConfigDef::init_fff_params`).
pub const DEFAULT_TOP_SHELL_THICKNESS_MM: f32 = 0.6;

/// Canonical default of `bottom_shell_thickness` in millimetres (`coFloat`,
/// default `0` = disabled).
pub const DEFAULT_BOTTOM_SHELL_THICKNESS_MM: f32 = 0.0;

/// Canonical default of OrcaSlicer's `resolution` key, in millimetres.
///
/// `PrintConfig.cpp`'s `PrintConfigDef::init_fff_params` declares `resolution`
/// as `coFloat` with `def->min = 0` and default `0.01`.
pub const DEFAULT_RESOLUTION_MM: f32 = 0.01;

/// Canonical default of `resonance_avoidance` (`coBool`, default `false`;
/// `PrintConfig.cpp` `PrintConfigDef::init_fff_params`).
pub const DEFAULT_RESONANCE_AVOIDANCE: bool = false;

/// Canonical default of `min_resonance_avoidance_speed` in mm/s (`coFloat`,
/// default `70.0`, GUI min `0`; `PrintConfig.cpp`
/// `PrintConfigDef::init_fff_params`).
pub const DEFAULT_MIN_RESONANCE_AVOIDANCE_SPEED_MM_S: f32 = 70.0;

/// Canonical default of `max_resonance_avoidance_speed` in mm/s (`coFloat`,
/// default `120.0`, GUI min `0`; `PrintConfig.cpp`
/// `PrintConfigDef::init_fff_params`).
pub const DEFAULT_MAX_RESONANCE_AVOIDANCE_SPEED_MM_S: f32 = 120.0;

/// Canonical lower clamp of `resolution`, in millimetres.
///
/// `DynamicPrintConfig::normalize_fdm` raises any explicitly-set value to at
/// least this floor ("Resolution will be above 1um"), so "disabled" is not
/// expressible in canonical and must not be expressible here. The config
/// resolver applies this clamp after the scope stack is assembled, so the
/// disclosed value is always the applied one.
pub const RESOLUTION_FLOOR_MM: f32 = 0.001;

declare_resolved_config! {
    // Geometry
    /// Layer height in millimeters.
    ///
    /// Stored as `f64` (not `f32`) so the layer-Z formula `initial_layer_print_height
    /// + n * layer_height` computes in untainted `f64` — matching OrcaSlicer's
    /// `coordf_t` (`double`) `print_z += height` loop in
    /// `Slicing.cpp:859`. The f32 bit pattern of `0.2` is
    /// `0.20000000298...`; widening that back to `f64` and multiplying by
    /// `n` drifts onto an adjacent `f32` at ~every 10th layer, missing STL
    /// vertices stored as `f32(mm_value)` and breaking `classify_vertex`'s
    /// exact `f32 ==` plane test. See `extract_f64` for the full rationale.
    cli "layer_height"           layer_height: f64 = 0.2 => extract_f64;
    /// Line width in millimeters.
    cli "line_width"             line_width: f64 = 0.0 => extract_f64;
    /// First layer height in millimeters. `f64` for the same reason as
    /// `layer_height` — feeds the layer-Z formula and must not be re-tainted
    /// by an `f32` round-trip. See `layer_height` and `extract_f64`.
    cli "initial_layer_print_height"     initial_layer_print_height: f64 = 0.2 => extract_f64;
    /// First layer line width in millimeters.
    cli "initial_layer_line_width" initial_layer_line_width: ResolvedFloatOrPercent = ResolvedFloatOrPercent::default() => extract_float_or_percent;
    /// Filament diameter in millimeters. Used by the G-code emitter to convert
    /// extruded volume (width × height × length) into filament length (E).
    /// Filament diameter in mm. Orca declares this `coFloats` (one entry per
    /// filament); this is the default-config scalar, taken from entry 0.
    /// Per-tool diameters reach the estimator through the per-tool config map
    /// built in `slicer-gcode`'s emit path, not from this field.
    cli @filament "filament_diameter"      filament_diameter: f32 = 1.75 => extract_float_or_first;

    // Walls
    /// Number of walls (perimeters). Orca key `wall_loops`.
    cli "wall_loops"             wall_loops: u32 = 2 => extract_int_as_u32;
    /// Outer wall speed in mm/s. Canonical `PrintConfig.cpp`
    /// `init_fff_params` declares 60 for both wall speeds; this typed field is
    /// the lived default (`to_config_map` overlays the module source), so it
    /// must not drift from `FeedrateConfig::default()` and the doc row.
    cli "outer_wall_speed"       outer_wall_speed: f32 = 60.0 => extract_float;
    /// Inner wall speed in mm/s. See `outer_wall_speed`.
    cli "inner_wall_speed"       inner_wall_speed: f32 = 60.0 => extract_float;
    /// Wall generator algorithm. Not CLI-bound today.
    plain                        wall_generator: WallGenerator = WallGenerator::Classic;
    /// Minimum feature size for Arachne (optional).
    cli_opt "arachne_min_feature_size" arachne_min_feature_size: Option<f32> = None => extract_float @ {
        display: Some("Arachne min feature size"),
        description: Some("Smallest wall feature size (mm) Arachne preserves. Empty/absent uses Arachne's built-in threshold."),
        group: Some("Arachne"),
        unit: Some("mm"),
        min: Some(0.0),
    };

    // Infill
    /// Infill type. Not CLI-bound today.
    plain                        infill_type: InfillType = InfillType::Grid;
    /// Sparse infill density in percent (0–100; OrcaSlicer: sparse_infill_density,
    /// coPercent default 20). The infill modules divide by 100 to recover the
    /// density fraction.
    cli "sparse_infill_density"  sparse_infill_density: f32 = 20.0 => extract_percent_float;
    /// Infill direction in degrees.
    cli "infill_direction"     infill_direction: f32 = 45.0 => extract_float;
    /// Minimum sparse-infill island area in mm^2 (OrcaSlicer:
    /// minimum_sparse_infill_area, coFloat default 15). A sparse island whose
    /// area is at or below this threshold is reclassified as internal solid
    /// fill by the host shell-classification prepass. `0` disables the
    /// conversion.
    cli "minimum_sparse_infill_area" minimum_sparse_infill_area: f32 = 15.0 => extract_float;
    /// Sparse infill speed in mm/s. The *emitted* sparse feedrate is the host
    /// FeedrateConfig::sparse_infill_speed decision (OrcaSlicer:
    /// sparse_infill_speed); this field is the resolved-config twin of that
    /// host key (same raw source), emitted into the module config map and the
    /// CONFIG_BLOCK. The infill modules derive no per-path speed factor from
    /// it — sparse paths carry factor 1.0 and the host owns the role speed
    /// (wayfinder ticket 114). Default aligned to canonical 100.0.
    cli "sparse_infill_speed"    sparse_infill_speed: f32 = 100.0 => extract_float;
    /// Solid infill speed in mm/s.
    cli "solid_infill_speed"     solid_infill_speed: f32 = 50.0 => extract_float;
    /// Number of top shell layers.
    cli "top_shell_layers"       top_shell_layers: u32 = 3 => extract_int_as_u32;
    /// Number of bottom shell layers.
    cli "bottom_shell_layers"    bottom_shell_layers: u32 = 3 => extract_int_as_u32;

    // Fill-role holders (packet 37). Per-region overrides flow through
    // `RegionMapIR.entries[*].config`, not CLI keys.
    /// Module ID holding `claim:top-fill`.
    cli "top_fill_holder"          top_fill_holder: String = String::from("rectilinear-infill") => extract_string;
    /// Module ID holding `claim:bottom-fill`.
    cli "bottom_fill_holder"       bottom_fill_holder: String = String::from("rectilinear-infill") => extract_string;
    /// Module ID holding `claim:bridge-fill`.
    cli "bridge_fill_holder"       bridge_fill_holder: String = String::from("rectilinear-infill") => extract_string;
    /// Module ID holding `claim:sparse-fill`.
    cli "sparse_fill_holder"       sparse_fill_holder: String = String::from("rectilinear-infill") => extract_string;
    /// Fill-role claims (e.g. `claim:sparse-fill`) whose holder is permitted to
    /// author per-path tool indices (packet 226). This is the config half of the
    /// two-sided authored-coloring grant; the module half is disclosing
    /// `claim:authored-coloring` in its manifest. Empty (the default) means no
    /// module may author tools and every authored `tool_index` is stripped at
    /// the marshal/commit boundary. The grant is claim-string generic: a module
    /// that holds only `claim:internal-solid-fill` for a region is granted only
    /// when this list names `claim:internal-solid-fill` (ADR-0058 addendum).
    cli "fill_authored_coloring"   fill_authored_coloring: Vec<String> = Vec::new() => extract_string_list @ {
        display: Some("Fill authored coloring"),
        description: Some("Fill-role claims (e.g. claim:sparse-fill) whose holder may author per-path tool indices. Empty: no module may author tools."),
        group: Some("Infill"),
    };

    // Precision / resolution
    /// G-code path resolution in mm (OrcaSlicer: gcode_resolution).
    cli "gcode_resolution"       gcode_resolution: f32 = 0.0125 => extract_float @ {
        display: Some("G-code resolution"),
        description: Some("G-code path resolution — Douglas-Peucker tolerance for walls and brim (mm)."),
        group: Some("Quality"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Infill path-simplification tolerance in mm (OrcaSlicer: resolution).
    cli "infill_resolution"      infill_resolution: f32 = 0.04 => extract_float @ {
        display: Some("Infill resolution"),
        description: Some("Douglas-Peucker simplification tolerance for infill / bridge / top / bottom paths (mm)."),
        group: Some("Quality"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Infill overlap with perimeters in mm (OrcaSlicer: infill_overlap). The
    /// infill path extends past the perimeter boundary by this much so the
    /// linker's boundary anchoring can re-attach. The linker reads this key
    /// from the per-region resolved config.
    cli "infill_overlap"         infill_overlap: f32 = 0.45 => extract_float;
    /// Support path resolution in mm (OrcaSlicer: support_resolution).
    cli "support_resolution"     support_resolution: f32 = 0.0375 => extract_float @ {
        display: Some("Support resolution"),
        description: Some("Support path-simplification tolerance (mm)."),
        group: Some("Quality"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Minimum segment length in mm (OrcaSlicer: min_length_factor).
    cli "min_segment_length"     min_segment_length: f32 = 0.05 => extract_float @ {
        display: Some("Minimum segment length"),
        description: Some("Segments shorter than this (mm) are dropped from G-code paths."),
        group: Some("Quality"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Number of decimal places for G-code XY coordinates.
    cli "gcode_xy_decimals"      gcode_xy_decimals: u32 = 3 => extract_int_as_u32 @ {
        display: Some("G-code XY decimals"),
        description: Some("Decimal places for X/Y coordinates in emitted G-code."),
        group: Some("Output"),
        min: Some(1.0),
        max: Some(6.0),
    };
    /// Arc tolerance for perimeter arcs in mm (OrcaSlicer: arc_fitting_tolerance).
    cli "perimeter_arc_tolerance" perimeter_arc_tolerance: f32 = 0.0125 => extract_float;
    /// Slice closing radius in mm (OrcaSlicer: slice_closing_radius).
    cli "slice_closing_radius"   slice_closing_radius: f32 = 0.049 => extract_float;
    /// **Deprecated serialized-compatibility carrier.** This field previously
    /// held the morphological-closing join used by the flat-bridge enclosure
    /// discriminator. Commit `6db49f0f` removed the behaviour and the field, but
    /// `ResolvedConfig` is serialized positionally with Postcard, so deleting a
    /// mid-struct field shifts every later field and makes every pre-existing
    /// `RegionMapIR` payload undecodable (a `String` length byte is then read as
    /// the `support_enabled` bool). Keeping the field with its original name,
    /// position and type restores the 3.0.0 wire layout. It is declared with the
    /// serialization-only `carrier` row kind, so it is absent from
    /// `to_config_map`, from `typed_field_keys` and from CLI dispatch — the
    /// retired output key does **not** come back, while Postcard field order is
    /// preserved. Removing it again requires a schema version bump plus a
    /// migration, not a silent reorder.
    carrier                      flat_bridge_closing_join: String = String::from("miter");

     // Support
     /// Whether support is enabled.
     cli "enable_support"         support_enabled: bool = false => extract_bool;
     /// Whether to suppress M73 progress commands.
     cli "disable_m73"             disable_m73: bool = false => extract_bool;
     /// Support generation type. Not CLI-bound today.
    plain                        support_type: SupportType = SupportType::NormalAuto;
    /// Overhang angle threshold in degrees above which support is generated.
    ///
    /// Canonical name and default: OrcaSlicer's `support_threshold_angle`
    /// (`PrintConfig.cpp`) is a `coInt` with min 0, max 90 and
    /// `set_default_value(new ConfigOptionInt(30))`. Held as `f32` in-tree.
    /// The legacy in-tree name `support_overhang_angle` remains accepted as an
    /// alias (`slicer_config::canonical_config_key`).
    ///
    /// This macro line is the **single source of truth** for the default; host
    /// consumers must read the typed field, never re-derive a fallback.
    cli "support_threshold_angle" support_threshold_angle: f32 = 30.0 => extract_float;
    /// Support layer height in millimeters. `0.0` means "use the object's
    /// effective layer height". Non-zero values must be at least the
    /// object's effective layer height (printers cannot extrude a layer
    /// thinner than the nominal model layer). Validated per-object in
    /// `slicer_runtime::config_schema`.
     cli "support_layer_height_mm" support_layer_height_mm: f32 = 0.0 => extract_float @ {
        display: Some("Support Layer Height"),
        description: Some("Support layer height in mm; 0 uses the object's effective layer height. Non-zero values must not be thinner than the object's layers."),
        group: Some("Support"),
        unit: Some("mm"),
        min: Some(0.0),
        max: Some(1.0),
    };
     /// Horizontal expansion of generated support in millimeters.
     cli "support_expansion" support_expansion: f32 = 0.0 => extract_float;
     /// Vertical distance from support to the top model surface in millimeters.
     cli "support_top_z_distance" support_top_z_distance: f32 = 0.2 => extract_float;
     /// Vertical distance from support to the bottom model surface in millimeters.
     cli "support_bottom_z_distance" support_bottom_z_distance: f32 = 0.2 => extract_float;
     /// Overlap threshold as an absolute value or percentage.
     cli "support_threshold_overlap" support_threshold_overlap: ResolvedFloatOrPercent = ResolvedFloatOrPercent { value: 50.0, is_percent: true } => extract_float_or_percent;
     /// Support extrusion width as an absolute value or percentage of nozzle diameter.
     /// Default 0 is auto: canonical `Flow::support_material_flow` (`Flow.cpp`)
     /// falls back to `line_width` when the value is not positive (and Orca's
     /// auto `line_width` of 0 resolves on to the nozzle diameter); explicit
     /// percentages resolve against the nozzle and explicit millimeter values
     /// pass through.
     cli "support_line_width" support_line_width: ResolvedFloatOrPercent = ResolvedFloatOrPercent::default() => extract_float_or_percent;
     /// Whether bridging regions suppress support generation.
     cli "bridge_no_support" bridge_no_support: bool = false => extract_bool;
     /// Number of enforced support layers.
     cli "enforce_support_layers" enforce_support_layers: u32 = 0 => extract_int_as_u32;
     /// Whether support is limited to critical regions.
     cli "support_critical_regions_only" support_critical_regions_only: bool = false => extract_bool;
     /// Whether small overhangs are removed from support generation.
     cli "support_remove_small_overhang" support_remove_small_overhang: bool = true => extract_bool;
     /// Gap between the object and support on its first layer in millimeters.
     cli "support_object_first_layer_gap" support_object_first_layer_gap: f32 = 0.2 => extract_float;

    // Non-planar (module-contributed)
    /// Maximum non-planar angle in degrees (optional).
    cli_opt "nonplanar_max_angle_deg"  nonplanar_max_angle_deg: Option<f32> = None => extract_float @ {
        display: Some("Nonplanar max angle"),
        description: Some("Maximum surface angle (deg) the nonplanar module adapts to. Has an effect only while a nonplanar module is installed."),
        group: Some("Nonplanar"),
        unit: Some("deg"),
        min: Some(0.0),
    };
    /// Number of non-planar shells (optional).
    cli_opt "nonplanar_shell_count"    nonplanar_shell_count: Option<u32> = None => extract_int_as_u32 @ {
        display: Some("Nonplanar shell count"),
        description: Some("Number of nonplanar shells. Has an effect only while a nonplanar module is installed."),
        group: Some("Nonplanar"),
        min: Some(0.0),
    };
    /// Non-planar amplitude in millimeters (optional).
    cli_opt "nonplanar_amplitude"      nonplanar_amplitude: Option<f32> = None => extract_float @ {
        display: Some("Nonplanar amplitude"),
        description: Some("Nonplanar wave amplitude (mm). Has an effect only while a nonplanar module is installed."),
        group: Some("Nonplanar"),
        unit: Some("mm"),
        min: Some(0.0),
    };

    // Smoothificator (module-contributed)
    /// Smoothificator target height in millimeters (optional).
    cli_opt "smoothificator_target_height" smoothificator_target_height: Option<f32> = None => extract_float @ {
        display: Some("Smoothificator target height"),
        description: Some("Target layer height (mm) the smoothificator post-processes toward. Has an effect only while a smoothificator module is installed."),
        group: Some("Smoothificator"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Smoothificator adaptive mode (optional).
    cli_opt "smoothificator_adaptive"      smoothificator_adaptive: Option<bool> = None => extract_bool @ {
        display: Some("Smoothificator adaptive"),
        description: Some("Let the smoothificator pick per-region target heights. Has an effect only while a smoothificator module is installed."),
        group: Some("Smoothificator"),
    };

    // Printer bed / tool-change (module-contributed)
    /// Printer bed polygon as [x0, y0, x1, y1, ...] in mm.
    /// Default: 250 × 250 mm square.
    cli "printable_area" printable_area: Vec<f64> = vec![0.0, 0.0, 250.0, 0.0, 250.0, 250.0, 0.0, 250.0] => extract_float_list;
    /// Maximum build-volume height in mm. An object whose world-space Z extent
    /// exceeds this is rejected before slicing (see `validate_printable_height`
    /// in `crates/slicer-model-io/src/loader.rs`).
    ///
    /// Default 250.0 is an intended deviation from canonical's 100.0
    /// (`PrintConfigDef::init_fff_params`, `PrintConfig.cpp`): it matches this
    /// tree's own 250 x 250 mm `printable_area` default and the value the
    /// emitter has always advertised for this key. See DEVIATION_LOG.
    cli "printable_height" printable_height: f32 = 250.0 => extract_float @ {
        display: Some("Printable height"),
        description: Some("Maximum build-volume height (mm). Objects taller than this are rejected before slicing."),
        group: Some("Printer"),
        unit: Some("mm"),
        min: Some(0.0),
    };
    /// Retract length in mm before tool change.
    cli "retract_length" retract_length: f32 = 2.0 => extract_float;
    /// Whether pressure advance is enabled (OrcaSlicer: `enable_pressure_advance`,
    /// `coBools` default false, per-extruder vector).
    ///
    /// Scalar-global subset: canonical reads per tool
    /// (`GCode.cpp` toolchange/start sites via `get_at`); this port resolves
    /// per-tool values through the existing `tool_config:<idx>:` axis
    /// (`tool_configs` map, `retract_length_for_tool` precedent), so a
    /// single-tool print and manual per-tool overrides work without the
    /// Orca vector ingest that ticket 125 owns. An Orca `coBools` vector
    /// spelling takes its first entry (first extruder); full vector ingest
    /// rides 125.
    cli "enable_pressure_advance" enable_pressure_advance: bool = false => extract_bool_or_first;
    /// Pressure advance value (OrcaSlicer: `pressure_advance`, `coFloats`
    /// default 0.02, max 2, per-extruder vector). See `enable_pressure_advance`
    /// for the scalar-subset note (an Orca vector spelling takes its first
    /// entry). Negative values emit nothing, matching
    /// canonical `GCodeWriter::set_pressure_advance`'s `pa < 0` early return.
    cli "pressure_advance" pressure_advance: f32 = 0.02 => extract_float_or_first;
    /// Manual filament change (OrcaSlicer: `manual_filament_change`, `coBool`
    /// default false, scalar). When true, every toolchange emits canonical's
    /// `GCodeWriter::toolchange_prefix` tag line (`; MANUAL_TOOL_CHANGE T<n>`
    /// instead of `T<n>`) and `machine-gcode-emit` skips the first
    /// `change_filament_gcode` injection (`GCode.cpp` toolchange path,
    /// `m_toolchange_count == 1`); later toolchanges still inject. Default
    /// false is byte-identical to today on both seams.
    cli "manual_filament_change" manual_filament_change: bool = false => extract_bool;
    /// Flush temperature in °C when flushing filament on toolchange
    /// (OrcaSlicer: `filament_flush_temp`, `coInts` nullable default 0,
    /// per-filament vector).
    ///
    /// Scalar-global subset: canonical reads per filament
    /// (`GCode::update_placeholder_parser_with_variant_params`,
    /// `GCode::set_extruder`, and the toolchange placeholder builder in
    /// `GCode.cpp` via `get_at`) and falls back to
    /// `nozzle_temperature_range_high` when the entry is 0; both the vector
    /// shape and the fallback key are Tier D (ticket 125 owns the vector
    /// ingest, `nozzle_temperature_range_high` is deferred). This port holds
    /// the scalar here; per-tool values ride the existing
    /// `tool_config:<idx>:` axis (`apply_cli_key` covers every
    /// `cli`-declared field). An Orca `coInts` vector spelling takes its
    /// first entry (first filament). `0` is inert — published as-is, no
    /// fallback — and recorded in the ticket-47 DEV row.
    cli "filament_flush_temp" filament_flush_temp: u32 = 0 => extract_u32_or_first;
    /// Flush volumetric speed in mm³/s when flushing filament on toolchange
    /// (OrcaSlicer: `filament_flush_volumetric_speed`, `coFloats` nullable
    /// default 0, per-filament vector, max 200).
    ///
    /// Same scalar-subset note as `filament_flush_temp`: canonical falls back
    /// to `filament_max_volumetric_speed` (Tier D deferred) when the entry is
    /// 0. An Orca `coFloats` vector spelling takes its first entry (first
    /// filament). `0.0` is inert here — published as-is — per the ticket-47
    /// DEV row.
    cli "filament_flush_volumetric_speed" filament_flush_volumetric_speed: f32 = 0.0 => extract_float_or_first;
    /// Whether the wipe tower is enabled for multi-material purge.
    /// Default false matches single-material shipping behavior.
    cli "enable_prime_tower" enable_prime_tower: bool = false => extract_bool;

    // MMU segmented region (Phase 5 — width limiting / interlocking)
    /// Maximum width of MMU segmented regions in mm. `0.0` means no limit.
    ///
    /// `omit_from_config_block`: emitting this key would change `CONFIG_BLOCK`
    /// bytes for every print (P96 AC-8); the block still carries the value for
    /// consumers through `to_config_map`.
    cli "mmu_segmented_region_max_width" mmu_segmented_region_max_width: f32 = 0.0 => extract_float @ {
        omit_from_config_block: true,
    };
    /// Interlocking depth for MMU segmented regions in mm. `0.0` means no interlocking.
    ///
    /// `omit_from_config_block`: see `mmu_segmented_region_max_width`.
    cli "mmu_segmented_region_interlocking_depth" mmu_segmented_region_interlocking_depth: f32 = 0.0 => extract_float @ {
        omit_from_config_block: true,
    };
    /// When true, Phase 5 width-limiting is skipped entirely (OrcaSlicer
    /// interlocking-beam parity). Default `false` matches single-material behaviour.
    ///
    /// `omit_from_config_block`: see `mmu_segmented_region_max_width`.
    cli "interlocking_beam" interlocking_beam: bool = false => extract_bool @ {
        display: Some("Use beam interlocking"),
        description: Some("Generate interlocking beam structure where different filaments touch (canonical OrcaSlicer `interlocking_beam`, coBool; also skips Phase 5 width limiting)."),
        group: Some("Multimaterial"),
        omit_from_config_block: true,
    };

    // Machine kinematic limits (time estimator; optional — absent keys stay None)
    //
    // Each limit is a stride-2 `(normal, stealth)` pair (wayfinder ticket 117):
    // canonical declares these keys as `coFloats` in
    // `printer_options_with_variant_2` (`PrintConfig.cpp`), one pair per
    // printer variant. `silent_mode` selects the stealth entry for the time
    // estimator; the emitted envelope keeps the normal entry (canonical
    // `GCode::print_machine_envelope` reads `values[extruder * stride]`).
    /// Silent mode (OrcaSlicer: `silent_mode`, `coBool` default false,
    /// `comDevelop`-gated). When true, the time estimator consumes the
    /// stealth variant of every configured `machine_max_*` pair instead of
    /// the normal variant (canonical `GCodeProcessor::apply_config` enables
    /// the stealth time estimator). Default false is byte-identical to today
    /// on every seam. Host-only estimator control like `disable_m73` (P18
    /// precedent): read from the typed field directly, never emitted into the
    /// CONFIG_BLOCK.
    cli "silent_mode" silent_mode: bool = false => extract_bool @ {
        omit_from_config_block: true,
    };
    /// Maximum acceleration while extruding, in mm/s² (optional).
    cli_opt @printer "machine_max_acceleration_extruding" machine_max_acceleration_extruding: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum acceleration for travel moves, in mm/s² (optional).
    cli_opt @printer "machine_max_acceleration_travel" machine_max_acceleration_travel: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum X-axis speed in mm/s (optional).
    cli_opt @printer "machine_max_speed_x" machine_max_speed_x: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum Y-axis speed in mm/s (optional).
    cli_opt @printer "machine_max_speed_y" machine_max_speed_y: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum Z-axis speed in mm/s (optional).
    cli_opt @printer "machine_max_speed_z" machine_max_speed_z: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum extruder (E-axis) speed in mm/s (optional).
    cli_opt @printer "machine_max_speed_e" machine_max_speed_e: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum X-axis jerk in mm/s (optional).
    cli_opt @printer "machine_max_jerk_x" machine_max_jerk_x: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum Y-axis jerk in mm/s (optional).
    cli_opt @printer "machine_max_jerk_y" machine_max_jerk_y: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum Z-axis jerk in mm/s (optional).
    cli_opt @printer "machine_max_jerk_z" machine_max_jerk_z: Option<MachineLimitPair> = None => extract_machine_limit_pair;
    /// Maximum extruder (E-axis) jerk in mm/s (optional).
    cli_opt @printer "machine_max_jerk_e" machine_max_jerk_e: Option<MachineLimitPair> = None => extract_machine_limit_pair;

    // Printer timing and cost (P49; host-emitter statistics only — absent keys
    // stay `None` and are omitted from the config map, keeping CONFIG_BLOCK
    // byte-stable at defaults). Canonical declares all four scalar `coFloat`
    // with default `0.0` (`PrintConfigDef::init_fff_params`, `PrintConfig.cpp`).
    /// Filament load time per tool change in seconds (`machine_load_filament_time`,
    /// canonical `coFloat` default `0.0`; optional). Charged on every
    /// `ToolChange` as part of the plain-sum `load + unload + tool_change`
    /// estimate addition (DEV-260(a)).
    cli_opt @printer "machine_load_filament_time" machine_load_filament_time: Option<f32> = None => extract_float_or_first;
    /// Filament unload time per tool change in seconds (`machine_unload_filament_time`,
    /// canonical `coFloat` default `0.0`; optional). Charged on every
    /// `ToolChange` as part of the plain-sum estimate addition (DEV-260(a)).
    cli_opt @printer "machine_unload_filament_time" machine_unload_filament_time: Option<f32> = None => extract_float_or_first;
    /// Tool change time per tool change in seconds (`machine_tool_change_time`,
    /// canonical `coFloat` default `0.0`; optional). Charged on every
    /// `ToolChange` as part of the plain-sum estimate addition (DEV-260(a)).
    cli_opt @printer "machine_tool_change_time" machine_tool_change_time: Option<f32> = None => extract_float_or_first;
    /// Printer cost per hour (`time_cost`, canonical `coFloat` default `0.0`
    /// money/h; optional). Prices the estimated print hour in the footer stats
    /// block (`; printer cost = time_cost * total_time_s / 3600.0`, DEV-260(b)).
    cli_opt @printer "time_cost" time_cost: Option<f32> = None => extract_float_or_first;

    /// Filament density in g/cm³, or `None` when unconfigured.
    ///
    /// Canonical `Extruder::filament_density` (`Extruder.cpp`) reads
    /// `filament_density.get_at(m_id)` — one value per filament. ADR-0075 keeps
    /// the authored per-filament vector on the tool tier (`tool_configs[t]`),
    /// so this field is the print-wide scalar only. `None` omits every weight
    /// output rather than substituting a default density.
    cli_opt @filament "filament_density" filament_density: Option<f64> = None => extract_f64;
}

/// Array explosion axis authored for one `declare_resolved_config!` CLI key
/// (ADR-0075).
///
/// Only keys canonical OrcaSlicer declares as per-filament or per-extruder
/// vectors are non-`None`. Every `machine_max_*` key is a normal/stealth pair,
/// not a per-index vector, and stays [`VectorScope::None`].
#[must_use]
pub fn host_key_vector_scope(key: &str) -> VectorScope {
    match key {
        "filament_density"
        | "filament_diameter"
        | "filament_flush_temp"
        | "filament_flush_volumetric_speed" => VectorScope::Tool,
        "enable_pressure_advance" | "pressure_advance" | "retract_length" => VectorScope::Extruder,
        _ => VectorScope::None,
    }
}

/// Denied scopes authored for one `declare_resolved_config!` CLI key.
///
/// This is the per-key **scope-eligibility roster** for the `cli` / `cli_opt`
/// rows above (ADR-0069): deliberately hand-authored — a mechanical derivation
/// proposes candidates, the author confirms, and nothing is auto-generated at
/// runtime. Keys absent from the roster are statable at every scope
/// (permissive by default); only [`WHOLE_PRINT_ONLY_SCOPES`] and
/// [`TOOL_CAPABLE_SCOPES`] are authored on the host DSL
/// ([`EXTRUDER_CAPABLE_SCOPES`] rides on its [`HOST_RUNTIME_KEYS`] row).
///
/// The rows stay the single source of the *field set*; this table is the
/// single source of the *policy*. The AC-1 drift test pins the roster exactly,
/// so a policy named for a key that no row declares (or a row added without
/// its policy) fails the tests rather than drifting silently.
///
/// `plain` rows do not appear here: they bind no config key and never reach
/// the registry. `wall_generator`, `use_relative_e_distances` and
/// `thumbnail_path` are carried by their [`HOST_RUNTIME_KEYS`] rows instead.
#[must_use]
pub fn host_key_denied_scopes(key: &str) -> &'static [&'static str] {
    match key {
        // Machine / emitter keys: one value per print by construction, so a
        // narrower statement has no consumer to honour it.
        "printable_area"
        | "disable_m73"
        | "gcode_xy_decimals"
        | "machine_max_acceleration_extruding"
        | "machine_max_acceleration_travel"
        | "machine_max_jerk_e"
        | "machine_max_jerk_x"
        | "machine_max_jerk_y"
        | "machine_max_jerk_z"
        | "machine_max_speed_e"
        | "machine_max_speed_x"
        | "machine_max_speed_y"
        | "machine_max_speed_z"
        // Packet orca-feature-gaps_29 (P49): scalar-global printer timing and
        // cost keys.
        | "machine_load_filament_time"
        | "machine_unload_filament_time"
        | "machine_tool_change_time"
        | "time_cost" => WHOLE_PRINT_ONLY_SCOPES,
        // Per-filament / per-tool keys: a tool statement is meaningful, so the
        // tool scope stays statable.
        "filament_density" | "filament_diameter" | "retract_length" => TOOL_CAPABLE_SCOPES,
        _ => &[],
    }
}

#[cfg(test)]
mod machine_limit_config_tests {
    use super::*;

    const KEYS: [&str; 10] = [
        "machine_max_acceleration_extruding",
        "machine_max_acceleration_travel",
        "machine_max_speed_x",
        "machine_max_speed_y",
        "machine_max_speed_z",
        "machine_max_speed_e",
        "machine_max_jerk_x",
        "machine_max_jerk_y",
        "machine_max_jerk_z",
        "machine_max_jerk_e",
    ];

    fn field(cfg: &ResolvedConfig, key: &str) -> Option<MachineLimitPair> {
        match key {
            "machine_max_acceleration_extruding" => cfg.machine_max_acceleration_extruding,
            "machine_max_acceleration_travel" => cfg.machine_max_acceleration_travel,
            "machine_max_speed_x" => cfg.machine_max_speed_x,
            "machine_max_speed_y" => cfg.machine_max_speed_y,
            "machine_max_speed_z" => cfg.machine_max_speed_z,
            "machine_max_speed_e" => cfg.machine_max_speed_e,
            "machine_max_jerk_x" => cfg.machine_max_jerk_x,
            "machine_max_jerk_y" => cfg.machine_max_jerk_y,
            "machine_max_jerk_z" => cfg.machine_max_jerk_z,
            "machine_max_jerk_e" => cfg.machine_max_jerk_e,
            other => panic!("unknown key {other}"),
        }
    }

    fn pair(normal: f32, stealth: f32) -> Option<MachineLimitPair> {
        Some(MachineLimitPair { normal, stealth })
    }

    #[test]
    fn absent_machine_limit_keys_are_none_and_omitted_from_config_map() {
        let cfg = ResolvedConfig::default();
        let map = cfg.to_config_map();
        for key in KEYS {
            assert_eq!(field(&cfg, key), None, "{key} default must be None");
            assert!(!map.contains_key(key), "{key} must be omitted when None");
        }
        assert!(
            !cfg.silent_mode,
            "silent_mode default must be false (byte-identical estimator)"
        );
        assert_eq!(
            map.get("silent_mode"),
            Some(&ConfigValue::Bool(false)),
            "silent_mode reaches the map for generated/legacy parity;              `omit_from_config_block` keeps it out of the emitted G-code block"
        );
        let silent_mode_row = ResolvedConfig::host_config_keys()
            .into_iter()
            .find(|row| row.key == "silent_mode")
            .expect("silent_mode must be a host key row");
        assert!(
            silent_mode_row.meta.omit_from_config_block,
            "silent_mode is host-only and must never reach CONFIG_BLOCK"
        );
    }

    #[test]
    fn supplied_machine_limit_keys_round_trip() {
        let mut cfg = ResolvedConfig::default();
        for (i, key) in KEYS.iter().enumerate() {
            let v = 10.0 + i as f64;
            let applied = cfg
                .apply_cli_key(key, &ConfigValue::Float(v))
                .expect("type check");
            assert!(applied, "{key} must be a recognized CLI-bound field");
            let f = v as f32;
            assert_eq!(
                field(&cfg, key),
                pair(f, f),
                "{key} scalar must duplicate into both modes"
            );
        }
        let map = cfg.to_config_map();
        for (i, key) in KEYS.iter().enumerate() {
            // Equal variants keep the historical single-value spelling.
            let expected = f64::from(10.0_f32 + i as f32);
            assert_eq!(
                map.get(*key),
                Some(&ConfigValue::Float(expected)),
                "{key} must round-trip through to_config_map"
            );
        }
    }

    /// Orca writes `machine_max_*` as `coFloats`, and a real project's
    /// `project_settings.config` stores them as JSON arrays of strings — e.g.
    /// `resources/cube_4color.3mf` carries `"machine_max_jerk_x": ["9","9"]`.
    /// Before list ingestion existed, every such slice aborted with
    /// `TypeMismatch` (`expected Float value, got List`), which crashed all
    /// four painted / modifier e2e fixtures. The two entries are machine
    /// *time modes* (normal, stealth): both are kept, and `silent_mode`
    /// selects the stealth entry for the time estimator (wayfinder ticket 117;
    /// the envelope keeps the normal entry, canonical
    /// `GCode::print_machine_envelope`).
    #[test]
    fn machine_limit_accepts_orca_string_list_and_keeps_both_modes() {
        let mut cfg = ResolvedConfig::default();
        let applied = cfg
            .apply_cli_key(
                "machine_max_jerk_x",
                &ConfigValue::List(vec![
                    ConfigValue::String("9".to_string()),
                    ConfigValue::String("5".to_string()),
                ]),
            )
            .expect("Orca's list-of-strings form must be accepted");
        assert!(applied, "machine_max_jerk_x must be a recognized field");
        assert_eq!(
            field(&cfg, "machine_max_jerk_x"),
            pair(9.0, 5.0),
            "index 0 is normal mode, index 1 is stealth mode"
        );
    }

    #[test]
    fn machine_limit_accepts_numeric_list_and_bare_scalar() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "machine_max_speed_e",
            &ConfigValue::List(vec![ConfigValue::Int(120), ConfigValue::Int(60)]),
        )
        .expect("numeric list must be accepted");
        assert_eq!(field(&cfg, "machine_max_speed_e"), pair(120.0, 60.0));

        cfg.apply_cli_key("machine_max_speed_x", &ConfigValue::Float(500.0))
            .expect("bare scalar must still be accepted");
        assert_eq!(field(&cfg, "machine_max_speed_x"), pair(500.0, 500.0));
    }

    #[test]
    fn machine_limit_single_element_list_duplicates_into_both_modes() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "machine_max_speed_z",
            &ConfigValue::List(vec![ConfigValue::String("12".to_string())]),
        )
        .expect("single-element list must be accepted");
        assert_eq!(field(&cfg, "machine_max_speed_z"), pair(12.0, 12.0));
    }

    /// Multi-extruder presets carry one pair per printer variant; this port is
    /// single-extruder scalar-subset (DEV-169 (c) precedent), so trailing
    /// pairs are dropped and the first pair wins.
    #[test]
    fn machine_limit_longer_list_keeps_first_pair_only() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "machine_max_speed_x",
            &ConfigValue::List(vec![
                ConfigValue::Int(500),
                ConfigValue::Int(250),
                ConfigValue::Int(400),
                ConfigValue::Int(200),
            ]),
        )
        .expect("longer list must be accepted");
        assert_eq!(field(&cfg, "machine_max_speed_x"), pair(500.0, 250.0));
    }

    /// A pair with distinct variants emits as the canonical comma-separated
    /// `coFloats` pair, so the stealth value round-trips through the config
    /// map instead of being silently dropped.
    #[test]
    fn machine_limit_distinct_variants_emit_pair_in_config_map() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "machine_max_jerk_x",
            &ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(5.0)]),
        )
        .expect("pair list must be accepted");
        assert_eq!(
            cfg.to_config_map().get("machine_max_jerk_x"),
            Some(&ConfigValue::List(vec![
                ConfigValue::Float(9.0),
                ConfigValue::Float(5.0)
            ])),
            "distinct variants must emit as a pair"
        );
    }

    #[test]
    fn silent_mode_parses_bool_and_selects_variant() {
        let mut cfg = ResolvedConfig::default();
        let applied = cfg
            .apply_cli_key("silent_mode", &ConfigValue::Bool(true))
            .expect("type check");
        assert!(applied, "silent_mode must be a recognized CLI-bound field");
        assert!(cfg.silent_mode, "silent_mode must apply");
        let pair = MachineLimitPair {
            normal: 12.0,
            stealth: 6.0,
        };
        assert_eq!(pair.select(false), 12.0);
        assert_eq!(pair.select(true), 6.0);
    }

    /// Accepting Orca's list shape must not turn into accepting rubbish:
    /// unlike canonical (which substitutes 0.0 then falls back to a default),
    /// this port keeps malformed machine limits a hard error.
    #[test]
    fn machine_limit_rejects_unparseable_and_empty_values() {
        let mut cfg = ResolvedConfig::default();
        assert!(
            cfg.apply_cli_key(
                "machine_max_jerk_y",
                &ConfigValue::List(vec![ConfigValue::String("fast".to_string())]),
            )
            .is_err(),
            "a non-numeric string must not be silently accepted"
        );
        assert!(
            cfg.apply_cli_key(
                "machine_max_jerk_y",
                &ConfigValue::List(vec![
                    ConfigValue::Float(9.0),
                    ConfigValue::String("fast".to_string())
                ]),
            )
            .is_err(),
            "a non-numeric stealth entry must not be silently accepted"
        );
        assert!(
            cfg.apply_cli_key("machine_max_jerk_z", &ConfigValue::List(vec![]))
                .is_err(),
            "an empty list has no normal-mode entry to read"
        );
        assert!(
            cfg.apply_cli_key("machine_max_jerk_e", &ConfigValue::Bool(true))
                .is_err(),
            "a bool is not a machine limit"
        );
    }
}

/// Regression (tickets 140 + 47): the four per-filament / per-extruder
/// scalar-subset keys rejected real Orca 3MF vectors at global resolution,
/// failing all five painted / modifier e2e fixtures before any slicing
/// (`config key 'pressure_advance': expected Float value, got List`, and the
/// `enable_pressure_advance` Bool / `filament_flush_temp` Int /
/// `filament_flush_volumetric_speed` Float variants — the reported key varies
/// run to run because `resolve_global_config` iterates a `HashMap`).
///
/// Orca spells each as a per-filament vector (`coFloats` / `coBools` /
/// `coInts`): `resources/cube_4color.3mf` carries 4-element string lists for
/// all four, and the single-filament modifier fixtures carry 1-element lists
/// (e.g. `pressure_advance: ["0.02"]`). The loader coerces elements
/// schema-directedly, so by resolution time the shapes are `List[Float]` for
/// `pressure_advance`, `List[Bool]` for `enable_pressure_advance`, and
/// `List[Int]` for both flush keys. The scalar-global subset takes index 0
/// (first filament / extruder); full vector ingest rides ticket 125.
#[cfg(test)]
mod per_filament_scalar_subset_tests {
    use super::*;

    #[test]
    fn pressure_advance_accepts_orca_vector_and_takes_first_filament() {
        let mut cfg = ResolvedConfig::default();
        // Loader-coerced shape from cube_4color.3mf: 4-element Float list.
        cfg.apply_cli_key(
            "pressure_advance",
            &ConfigValue::List(vec![
                ConfigValue::Float(0.02),
                ConfigValue::Float(0.05),
                ConfigValue::Float(0.05),
                ConfigValue::Float(0.05),
            ]),
        )
        .expect("Orca 4-element coFloats must be accepted");
        assert_eq!(
            cfg.pressure_advance, 0.02,
            "index 0 is the first filament; trailing entries are discarded"
        );

        // Single-filament modifier shape: 1-element list.
        cfg.apply_cli_key(
            "pressure_advance",
            &ConfigValue::List(vec![ConfigValue::Float(0.03)]),
        )
        .expect("single-element list must be accepted");
        assert_eq!(cfg.pressure_advance, 0.03);

        // Bare scalar (hand-written CLI JSON) keeps working.
        cfg.apply_cli_key("pressure_advance", &ConfigValue::Float(0.04))
            .expect("bare scalar must still be accepted");
        assert_eq!(cfg.pressure_advance, 0.04);
    }

    #[test]
    fn enable_pressure_advance_accepts_orca_bool_vector_and_takes_first() {
        let mut cfg = ResolvedConfig::default();
        // Loader-coerced shape from cube_4color.3mf: 4-element Bool list
        // (`"0"` coerces to Bool for a declared-boolean key).
        cfg.apply_cli_key(
            "enable_pressure_advance",
            &ConfigValue::List(vec![
                ConfigValue::Bool(false),
                ConfigValue::Bool(true),
                ConfigValue::Bool(true),
                ConfigValue::Bool(true),
            ]),
        )
        .expect("Orca 4-element coBools must be accepted");
        assert!(
            !cfg.enable_pressure_advance,
            "index 0 is the first extruder; trailing entries are discarded"
        );

        cfg.apply_cli_key(
            "enable_pressure_advance",
            &ConfigValue::List(vec![ConfigValue::Bool(true)]),
        )
        .expect("single-element list must be accepted");
        assert!(cfg.enable_pressure_advance);

        // Numeric 0/1 backstop (mirrors extract_bool) in both shapes.
        cfg.apply_cli_key("enable_pressure_advance", &ConfigValue::Int(1))
            .expect("bare Int 1 must be accepted as true");
        assert!(cfg.enable_pressure_advance);
        cfg.apply_cli_key(
            "enable_pressure_advance",
            &ConfigValue::List(vec![ConfigValue::Int(0), ConfigValue::Int(1)]),
        )
        .expect("Int list must be accepted");
        assert!(!cfg.enable_pressure_advance);
    }

    #[test]
    fn filament_flush_keys_accept_orca_vectors_and_take_first_filament() {
        let mut cfg = ResolvedConfig::default();
        // Loader-coerced shapes from cube_4color.3mf: `"0"` coerces to Int
        // for both non-boolean keys.
        cfg.apply_cli_key(
            "filament_flush_temp",
            &ConfigValue::List(vec![
                ConfigValue::Int(0),
                ConfigValue::Int(0),
                ConfigValue::Int(0),
                ConfigValue::Int(0),
            ]),
        )
        .expect("Orca 4-element coInts must be accepted");
        assert_eq!(cfg.filament_flush_temp, 0);

        cfg.apply_cli_key(
            "filament_flush_volumetric_speed",
            &ConfigValue::List(vec![
                ConfigValue::Int(0),
                ConfigValue::Int(0),
                ConfigValue::Int(0),
                ConfigValue::Int(0),
            ]),
        )
        .expect("Orca 4-element coFloats-as-Int must be accepted");
        assert_eq!(cfg.filament_flush_volumetric_speed, 0.0);

        // Distinct trailing entries prove first-wins rather than last-wins.
        cfg.apply_cli_key(
            "filament_flush_temp",
            &ConfigValue::List(vec![ConfigValue::Int(270), ConfigValue::Int(240)]),
        )
        .expect("multi-element Int list must be accepted");
        assert_eq!(cfg.filament_flush_temp, 270);

        cfg.apply_cli_key(
            "filament_flush_volumetric_speed",
            &ConfigValue::List(vec![ConfigValue::Float(12.5), ConfigValue::Float(8.0)]),
        )
        .expect("multi-element Float list must be accepted");
        assert_eq!(cfg.filament_flush_volumetric_speed, 12.5);

        // Bare scalars keep working.
        cfg.apply_cli_key("filament_flush_temp", &ConfigValue::Int(240))
            .expect("bare Int must still be accepted");
        assert_eq!(cfg.filament_flush_temp, 240);
        cfg.apply_cli_key("filament_flush_volumetric_speed", &ConfigValue::Float(10.0))
            .expect("bare Float must still be accepted");
        assert_eq!(cfg.filament_flush_volumetric_speed, 10.0);
    }

    #[test]
    fn per_filament_subset_rejects_malformed_values() {
        let mut cfg = ResolvedConfig::default();
        assert!(
            cfg.apply_cli_key("pressure_advance", &ConfigValue::List(vec![]))
                .is_err(),
            "an empty list has no first filament to read"
        );
        assert!(
            cfg.apply_cli_key(
                "pressure_advance",
                &ConfigValue::List(vec![ConfigValue::String("fast".to_string())]),
            )
            .is_err(),
            "a non-numeric string must not be silently accepted"
        );
        assert!(
            cfg.apply_cli_key("pressure_advance", &ConfigValue::Bool(true))
                .is_err(),
            "a bool is not a pressure-advance value"
        );
        assert!(
            cfg.apply_cli_key("enable_pressure_advance", &ConfigValue::List(vec![]),)
                .is_err(),
            "an empty list has no first extruder to read"
        );
        assert!(
            cfg.apply_cli_key("enable_pressure_advance", &ConfigValue::Float(1.0))
                .is_err(),
            "a float is not a pressure-advance flag"
        );
        assert!(
            cfg.apply_cli_key("filament_flush_temp", &ConfigValue::List(vec![]))
                .is_err(),
            "an empty list has no first filament to read"
        );
        assert!(
            cfg.apply_cli_key("filament_flush_temp", &ConfigValue::Bool(true))
                .is_err(),
            "a bool is not a flush temperature"
        );
        assert!(
            cfg.apply_cli_key(
                "filament_flush_volumetric_speed",
                &ConfigValue::List(vec![]),
            )
            .is_err(),
            "an empty list has no first filament to read"
        );
    }
}

#[cfg(test)]
mod orca_point_string_tests {
    use super::*;

    /// Regression (wayfinder ticket 107): `sparse_infill_density` is
    /// canonical-percent everywhere, and Orca-authored 3MF metadata preserves
    /// the percent form as a raw string (`"15%"`). Before the
    /// `extract_percent_float` adapter, resolving an object config carrying
    /// the percent string failed with
    /// `config key 'sparse_infill_density': expected Float value, got String`
    /// (the M3 modifier fixture's base object).
    #[test]
    fn sparse_infill_density_accepts_percent_string() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "sparse_infill_density",
            &ConfigValue::String("15%".to_string()),
        )
        .expect("Orca's percent-string form must be accepted");
        assert_eq!(
            cfg.sparse_infill_density, 15.0,
            "the literal percent must be stored (modules divide by 100 at the read site)"
        );
    }

    /// The numeric percent form this port writes itself must keep resolving
    /// unchanged — the adapter widens the input, it does not replace it.
    #[test]
    fn sparse_infill_density_accepts_numeric_percent() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key("sparse_infill_density", &ConfigValue::Float(20.0))
            .expect("numeric percent must be accepted");
        assert_eq!(cfg.sparse_infill_density, 20.0);
    }

    /// Canonical `ConfigOptionPercent::deserialize` (`Config.hpp`) treats the
    /// trailing `%` as optional: a bare numeric string is the same percent
    /// magnitude. `project_settings.config` writes percent keys this way
    /// (wayfinder ticket 184).
    #[test]
    fn sparse_infill_density_accepts_bare_numeric_string() {
        let mut cfg = ResolvedConfig::default();
        cfg.apply_cli_key(
            "sparse_infill_density",
            &ConfigValue::String("15".to_string()),
        )
        .expect("canonical coPercent wire parses a bare numeric string");
        assert_eq!(
            cfg.sparse_infill_density, 15.0,
            "a bare string is a percent magnitude, not an absolute value"
        );
    }

    /// A non-percent string is not a density and must stay a hard error.
    #[test]
    fn sparse_infill_density_rejects_plain_string() {
        let mut cfg = ResolvedConfig::default();
        assert!(
            cfg.apply_cli_key(
                "sparse_infill_density",
                &ConfigValue::String("fast".to_string())
            )
            .is_err(),
            "a non-percent string must not be silently accepted"
        );
    }

    /// Regression (ticket 100): renaming `bed_shape` to Orca's
    /// `printable_area` adopted a key whose upstream serialisation is a list of
    /// `"<x>x<y>"` point strings, not interleaved numbers. Before the adapter,
    /// resolving an Orca 3MF plate failed with
    /// `config key 'printable_area[0]': expected Float value, got String`.
    #[test]
    fn orca_plate_polygon_expands_to_interleaved_floats() {
        let value = ConfigValue::List(vec![
            ConfigValue::String("0x0".into()),
            ConfigValue::String("250x0".into()),
            ConfigValue::String("250x210".into()),
            ConfigValue::String("0x210".into()),
        ]);
        assert_eq!(
            extract_float_list("printable_area", &value).expect("Orca plate polygon must resolve"),
            vec![0.0, 0.0, 250.0, 0.0, 250.0, 210.0, 0.0, 210.0]
        );
    }

    /// The interleaved float form this port writes itself must keep resolving
    /// unchanged — the adapter widens the input, it does not replace it.
    #[test]
    fn interleaved_float_polygon_is_unchanged() {
        let value = ConfigValue::List(vec![
            ConfigValue::Float(0.0),
            ConfigValue::Float(0.0),
            ConfigValue::Int(250),
            ConfigValue::Float(0.0),
        ]);
        assert_eq!(
            extract_float_list("printable_area", &value).expect("interleaved floats must resolve"),
            vec![0.0, 0.0, 250.0, 0.0]
        );
    }

    /// A plain numeric string is *not* a point string and must still resolve to
    /// exactly one entry — Orca serialises `coFloats` lists that way
    /// (`filament_density = ["1.24", "1.24"]`).
    #[test]
    fn plain_numeric_strings_still_resolve_one_per_entry() {
        let value = ConfigValue::List(vec![
            ConfigValue::String("1.24".into()),
            ConfigValue::String("1.24".into()),
        ]);
        assert_eq!(
            extract_float_list("filament_density", &value).expect("coFloats list must resolve"),
            vec![1.24, 1.24]
        );
    }

    /// Anything that is not two `x`-separated finite floats is not a point
    /// string, so it falls through to the scalar path and its error.
    #[test]
    fn non_point_strings_are_rejected_not_silently_dropped() {
        assert_eq!(parse_orca_point_string("250x210"), Some((250.0, 210.0)));
        assert_eq!(parse_orca_point_string(" 250 x 210 "), Some((250.0, 210.0)));
        assert_eq!(parse_orca_point_string("250"), None);
        assert_eq!(parse_orca_point_string("250x210x5"), None);
        assert_eq!(parse_orca_point_string("axb"), None);
        assert_eq!(parse_orca_point_string("NaNx0"), None);

        let value = ConfigValue::List(vec![ConfigValue::String("not-a-point".into())]);
        assert!(
            extract_float_list("printable_area", &value).is_err(),
            "an unparseable entry must surface as a type mismatch"
        );
    }
}

#[cfg(test)]
mod filament_max_volumetric_speed_tests {
    use super::*;
    use std::hash::{Hash, Hasher};

    const KEY: &str = "filament_max_volumetric_speed";

    fn hash(config: &ResolvedConfig) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        config.hash(&mut hasher);
        hasher.finish()
    }

    /// The accessor reads the existing extension carrier: an absent key is the
    /// "unavailable" state and reads as 0.0, and every accepted envelope shape
    /// resolves to the carried magnitude.
    #[test]
    fn accessor_reads_extension_carrier_shapes_and_absent_default() {
        let config = ResolvedConfig::default();
        assert_eq!(
            config.filament_max_volumetric_speed(),
            Ok(0.0),
            "an absent key is the unavailable maximum and must read as 0.0"
        );
        assert!(
            !config.to_config_map().contains_key(KEY),
            "an absent extension key is not synthesized into the config map"
        );

        // The reverted packet-10 carrier is an extension key, not a CLI-typed
        // declared field: routing the key must report "not typed" and leave the
        // value for the extension path, or the accessor and the registry seed
        // rule would disagree about the carrier.
        let mut config = ResolvedConfig::default();
        let applied = config
            .apply_cli_key(KEY, &ConfigValue::Float(8.0))
            .expect("routing an extension key must not error");
        assert!(
            !applied,
            "the volumetric maximum must stay an extension key, not a typed field"
        );
        assert!(
            config.extensions.is_empty(),
            "apply_cli_key must not write the extension bucket itself"
        );
        assert!(
            !ResolvedConfig::typed_field_keys().contains(&KEY),
            "the volumetric maximum must not be a typed field key"
        );

        for (label, value, expected) in [
            ("float", ConfigValue::Float(8.0), 8.0),
            ("int", ConfigValue::Int(12), 12.0),
            (
                "numeric string",
                ConfigValue::String(" 7.25 ".to_string()),
                7.25,
            ),
            (
                "oracle coFloats envelope",
                ConfigValue::List(vec![ConfigValue::Float(120.0), ConfigValue::Float(60.0)]),
                120.0,
            ),
            (
                "single-element list",
                ConfigValue::List(vec![ConfigValue::Int(9)]),
                9.0,
            ),
        ] {
            let mut config = ResolvedConfig::default();
            config.extensions.insert(KEY.to_string(), value);
            assert_eq!(
                config.filament_max_volumetric_speed(),
                Ok(expected),
                "{label}: the accessor must resolve the carried magnitude"
            );
        }
    }

    /// Rejections are named and total: wrong variants, an empty envelope, a
    /// non-numeric first element, non-finite magnitudes, and negative values are
    /// never silently clamped or substituted.
    #[test]
    fn accessor_rejects_invalid_values_with_named_errors() {
        for (label, value) in [
            ("bool", ConfigValue::Bool(true)),
            ("percent magnitude", ConfigValue::Percent(25.0)),
            (
                "float-or-percent",
                ConfigValue::FloatOrPercent {
                    value: 8.0,
                    is_percent: false,
                },
            ),
            ("nil sentinel", ConfigValue::String("nil".to_string())),
            ("empty envelope", ConfigValue::List(vec![])),
            (
                "non-numeric first element",
                ConfigValue::List(vec![ConfigValue::String("fast".to_string())]),
            ),
            ("negative float", ConfigValue::Float(-0.5)),
            ("negative int", ConfigValue::Int(-3)),
            ("NaN", ConfigValue::Float(f64::NAN)),
            ("+Inf", ConfigValue::Float(f64::INFINITY)),
        ] {
            let mut config = ResolvedConfig::default();
            config.extensions.insert(KEY.to_string(), value);
            let error = config
                .filament_max_volumetric_speed()
                .expect_err(&format!("{label} must be rejected as a maximum"));
            assert!(
                error.contains(KEY),
                "{label}: the rejection must name the key, got: {error}"
            );
        }
    }

    /// The extension carrier is part of the config identity: the map and the
    /// hand-written `PartialEq`/`Hash` see a changed extension value, and
    /// `-0.0`/`+0.0` bit patterns stay distinct through the interner.
    #[test]
    fn extension_value_participates_in_equality_and_hash() {
        let mut with_extension = ResolvedConfig::default();
        with_extension
            .extensions
            .insert(KEY.to_string(), ConfigValue::Float(8.0));

        assert_ne!(ResolvedConfig::default(), with_extension);
        assert_ne!(hash(&ResolvedConfig::default()), hash(&with_extension));
        assert_eq!(
            with_extension.to_config_map().get(KEY),
            Some(&ConfigValue::Float(8.0)),
            "the extension value must reach the flattened config map"
        );

        let mut positive_zero = ResolvedConfig::default();
        positive_zero
            .extensions
            .insert(KEY.to_string(), ConfigValue::Float(0.0));
        let mut negative_zero = ResolvedConfig::default();
        negative_zero
            .extensions
            .insert(KEY.to_string(), ConfigValue::Float(-0.0));
        assert_ne!(
            ConfigValue::Float(0.0),
            ConfigValue::Float(-0.0),
            "ConfigValue compares floats bitwise"
        );
        assert_ne!(positive_zero, negative_zero);
        assert_ne!(hash(&positive_zero), hash(&negative_zero));

        // IEEE `-0.0 < 0.0` is false, and the registry's own `value >= min`
        // bound accepts it too, so `-0.0` stays admissible and reads as the
        // unavailable maximum rather than failing the non-negative check.
        assert_eq!(
            negative_zero
                .filament_max_volumetric_speed()
                .expect("-0.0 is not less than 0.0"),
            -0.0
        );
    }
}

/// AC-13 parity: the macro-generated [`ResolvedConfig::to_config_map`] must
/// render every key the retired hand map emitted with an identical
/// [`ConfigValue`], and must additionally emit the declared rows the hand map
/// never listed. The oracle is [`ResolvedConfig::legacy_to_config_map`].
#[cfg(test)]
mod config_map_parity_tests {
    use super::*;

    /// `ResolvedConfig::default()` plus the three non-default shapes AC-13
    /// names: a configured `filament_density`, a tree `support_type`, and one
    /// `cli_opt` row set to `Some`.
    fn non_default_config() -> ResolvedConfig {
        ResolvedConfig {
            filament_density: Some(1.24),
            support_type: SupportType::TreeAuto,
            arachne_min_feature_size: Some(0.25),
            ..ResolvedConfig::default()
        }
    }

    /// `resolution` rides in the `extensions` carrier (a typed field would break
    /// the frozen `RegionMapIR` layout), so pin that it still reaches the config
    /// map — the appendix and the per-module `ConfigView` both read it there —
    /// and that two configs differing only in it are unequal.
    #[test]
    fn resolution_extension_reaches_the_config_map_and_participates_in_eq() {
        let mut coarse = ResolvedConfig::default();
        coarse
            .extensions
            .insert("resolution".into(), ConfigValue::Float(0.01));
        let mut coarse_twin = ResolvedConfig::default();
        coarse_twin
            .extensions
            .insert("resolution".into(), ConfigValue::Float(0.01));
        let mut fine = ResolvedConfig::default();
        fine.extensions
            .insert("resolution".into(), ConfigValue::Float(0.03));

        assert_eq!(coarse, coarse_twin);
        assert_ne!(coarse, fine);
        assert!((coarse.resolution() - 0.01).abs() < 1e-6);
        assert!((fine.resolution() - 0.03).abs() < 1e-6);
        assert_eq!(
            coarse.to_config_map().get("resolution"),
            Some(&ConfigValue::Float(0.01)),
            "the appendix and module views read the key from the merged map"
        );
    }

    #[test]
    fn resolution_absent_reads_as_the_canonical_default() {
        assert!((ResolvedConfig::default().resolution() - 0.01).abs() < 1e-6);
    }

    /// Packet `orca-feature-gaps_47` AC-1 reconciliation: `interface_shells`
    /// rides the `extensions` carrier (a typed field would break the frozen
    /// `RegionMapIR` postcard layout), defaults to canonical `false`, and its
    /// live `ConfigValue::Bool` reaches the flattened config map.
    #[test]
    fn interface_shells_extension_defaults_false_and_reaches_config_map() {
        let default = ResolvedConfig::default();
        assert!(!default.interface_shells());
        assert!(
            !default.to_config_map().contains_key("interface_shells"),
            "an absent extension key is not synthesized into the config map"
        );

        let mut enabled = ResolvedConfig::default();
        enabled
            .extensions
            .insert("interface_shells".into(), ConfigValue::Bool(true));
        assert!(enabled.interface_shells());
        assert_eq!(
            enabled.to_config_map().get("interface_shells"),
            Some(&ConfigValue::Bool(true)),
            "the generated map carries the live bool value"
        );

        let mut integer_true = ResolvedConfig::default();
        integer_true
            .extensions
            .insert("interface_shells".into(), ConfigValue::Int(1));
        assert!(
            integer_true.interface_shells(),
            "extract_bool accepts Int(1) as true"
        );
    }

    /// Packet `orca-feature-gaps_39` AC-1 reconciliation: `small_perimeter_speed`
    /// and `small_perimeter_threshold` ride the `extensions` carrier (typed
    /// fields would break the frozen `RegionMapIR` Postcard layout), default to
    /// canonical `50%` / `0.0`, and live values reach the flattened config map.
    #[test]
    fn small_perimeter_extension_defaults_and_values_reach_config_map() {
        let default = ResolvedConfig::default();
        assert_eq!(
            default.small_perimeter_speed(),
            ResolvedFloatOrPercent {
                value: 50.0,
                is_percent: true
            }
        );
        assert_eq!(default.small_perimeter_threshold(), 0.0);
        let map = default.to_config_map();
        assert!(
            !map.contains_key("small_perimeter_speed")
                && !map.contains_key("small_perimeter_threshold"),
            "absent extension keys are not synthesized into the config map"
        );

        let mut configured = ResolvedConfig::default();
        configured.extensions.insert(
            "small_perimeter_speed".into(),
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        );
        configured
            .extensions
            .insert("small_perimeter_threshold".into(), ConfigValue::Float(10.0));
        assert_eq!(
            configured.small_perimeter_speed(),
            ResolvedFloatOrPercent {
                value: 50.0,
                is_percent: true
            }
        );
        assert_eq!(configured.small_perimeter_threshold(), 10.0);
        let map = configured.to_config_map();
        assert_eq!(
            map.get("small_perimeter_speed"),
            Some(&ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true
            })
        );
        assert_eq!(
            map.get("small_perimeter_threshold"),
            Some(&ConfigValue::Float(10.0))
        );

        // Malformed or negative values read as the disabled defaults.
        let mut malformed = ResolvedConfig::default();
        malformed.extensions.insert(
            "small_perimeter_speed".into(),
            ConfigValue::String("fast".into()),
        );
        malformed
            .extensions
            .insert("small_perimeter_threshold".into(), ConfigValue::Float(-1.0));
        assert_eq!(
            malformed.small_perimeter_speed(),
            ResolvedFloatOrPercent {
                value: 50.0,
                is_percent: true
            }
        );
        assert_eq!(malformed.small_perimeter_threshold(), 0.0);
    }

    #[test]
    fn generated_to_config_map_matches_legacy_rendering() {
        let cases = [
            ("default", ResolvedConfig::default()),
            ("non-default", non_default_config()),
        ];
        for (label, cfg) in &cases {
            let generated = cfg.to_config_map();
            let legacy = cfg.legacy_to_config_map();
            for (key, value) in &legacy {
                assert_eq!(
                    generated.get(key),
                    Some(value),
                    "{label}: generated map disagrees with the legacy oracle on {key}"
                );
            }
            // Every key the oracle emitted names a declared typed field, so
            // the registry seed rule (membership in `typed_field_keys`) can
            // see it. `extensions` is empty in both cases, so every generated
            // key must be declared too.
            for key in legacy.keys() {
                assert!(
                    ResolvedConfig::typed_field_keys().contains(&key.as_str()),
                    "{label}: oracle key {key} is missing from typed_field_keys()"
                );
            }
            for key in generated.keys() {
                assert!(
                    ResolvedConfig::typed_field_keys().contains(&key.as_str()),
                    "{label}: generated key {key} is not a declared field"
                );
            }
        }

        let default_map = ResolvedConfig::default().to_config_map();
        assert_eq!(
            default_map.get("support_type"),
            Some(&ConfigValue::String("normal(auto)".to_string())),
            "support_type must render through as_canonical_str(), not Debug"
        );
        assert_eq!(
            default_map.get("infill_type"),
            Some(&ConfigValue::String("Grid".to_string())),
            "infill_type keeps its current Debug rendering"
        );
        assert!(
            !default_map.contains_key("filament_density"),
            "filament_density must stay omitted while unconfigured"
        );

        let non_default_map = non_default_config().to_config_map();
        assert_eq!(
            non_default_map.get("support_type"),
            Some(&ConfigValue::String("tree(auto)".to_string()))
        );
        assert_eq!(
            non_default_map.get("filament_density"),
            Some(&ConfigValue::Float(1.24)),
            "a configured density emits as the print-wide scalar (ADR-0075)"
        );
        assert_eq!(
            non_default_map.get("arachne_min_feature_size"),
            Some(&ConfigValue::Float(0.25)),
            "a Some cli_opt row must emit"
        );

        // Representative rows the hand map never listed — one per declaration
        // form and per field type the generated map must now cover.
        for key in [
            "filament_diameter",      // cli @filament, f32
            "printable_area",         // cli, float-list
            "fill_authored_coloring", // cli, string-list
            "disable_m73",            // cli, bool
            "interlocking_beam",      // cli, annotated bool
            "gcode_resolution",       // cli, annotated f32
            "retract_length",         // cli, f32
            "enable_prime_tower",     // cli, bool
        ] {
            assert!(
                default_map.contains_key(key),
                "{key} is a declared cli row and must appear in the generated map"
            );
        }
    }

    /// The `config_block = false` marking is carried by the declaration
    /// channels, so the registry can filter emission without a second roster.
    #[test]
    fn omit_from_config_block_is_marked_on_the_declared_host_only_keys() {
        let mut omitted: Vec<&str> = ResolvedConfig::host_config_keys()
            .iter()
            .filter(|row| row.meta.omit_from_config_block)
            .map(|row| row.key)
            .collect();
        omitted.extend(
            HOST_RUNTIME_KEYS
                .iter()
                .filter(|row| row.meta.omit_from_config_block)
                .map(|row| row.key),
        );
        omitted.sort_unstable();
        assert_eq!(
            omitted,
            [
                "belt_z_shift",
                "fuzzy_skin_noise_type",
                "interlocking_beam",
                "mmu_segmented_region_interlocking_depth",
                "mmu_segmented_region_max_width",
                "model_rotation_deg",
                "pnp_claim_holders",
                "pnp_disabled_modules",
                "silent_mode",
                "small_perimeter_speed",
                "small_perimeter_threshold",
                "support_base_fill_holder",
                "support_interface_fill_holder",
                "thumbnail_path",
            ],
            "exactly the declared host-only keys carry config_block = false"
        );
        assert!(
            !HostKeyMeta::NONE.omit_from_config_block,
            "the default metadata must emit"
        );
    }
}

/// Packet `config-scope-resolution_07` AC-1 drift pin, host half.
///
/// Every host declaration channel must carry exactly the canonical policy for
/// the keys AC-1 names — no key silently permissive, no key carrying a policy
/// AC-1 does not name, and the canonical scope sets ordered as consumers
/// compare them.
///
/// The module half of the roster is authored in the core-module manifests and
/// pinned by `crates/slicer-config/tests/scope_eligibility_tdd.rs`.
#[cfg(test)]
mod scope_eligibility_tests {
    use super::*;

    /// AC-1 whole-print-only keys authored on host channels, excluding the 26
    /// `SPEED_KEYS` (which carry the same policy, pinned by the speed table).
    const WHOLE_PRINT_ONLY_HOST_KEYS: &[&str] = &[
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
        // Packet orca-feature-gaps_29: printer timing and cost keys.
        "machine_load_filament_time",
        "machine_unload_filament_time",
        "machine_tool_change_time",
        "time_cost",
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
        "use_relative_e_distances",
        "thumbnail_path",
        "wall_generator",
        "gcode_add_line_number",
        "post_process",
        // Packet orca-feature-gaps_24: G-code output modes.
        "exclude_object",
        "gcode_label_objects",
        "gcode_comments",
        "gcode_skip_config_block",
        // Packet orca-feature-gaps_37: slow-down layer ramp.
        "slow_down_layers",
        // Packet orca-feature-gaps_41 (P66): print-wide tool-order sequences.
        "first_layer_print_sequence",
        "other_layers_print_sequence",
        "other_layers_print_sequence_nums",
        // Packet orca-feature-gaps_28 (P48): resonance avoidance is a
        // print-global scalar emitter adjustment (whole-print roster denies
        // both `extruder` and `tool`).
        "resonance_avoidance",
        "min_resonance_avoidance_speed",
        "max_resonance_avoidance_speed",
        // Ticket 10 (P2.1) belt-printer keys (HOST_RUNTIME_KEYS rows).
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
        // Ticket 09 (P1.1) IMEX multi-gantry keys (HOST_RUNTIME_KEYS rows).
        "is_imex",
        "imex_gantry_count",
        "imex_tools_per_gantry",
        "imex_tool_layout",
        "imex_nozzle_clearance_x",
        "imex_mode_names",
        "imex_mode_active_tools",
        "imex_mode_gcodes",
        // Packet 57: sequential-print clearance keys (HOST_RUNTIME_KEYS rows).
        "print_sequence",
        "nozzle_height",
        "extruder_clearance_radius",
        "extruder_clearance_height_to_rod",
        "extruder_clearance_height_to_lid",
        // ADR-0075.
        "filament_map",
        // Packet 68: canonical 0-based logical-extruder -> physical-tool map.
        "physical_extruder_map",
        // PnpModularFrontendMap ticket 05: lifecycle is print-wide; claim
        // holders intentionally have no denials and need no roster entry.
        "pnp_disabled_modules",
        // Packet orca-feature-gaps_69: scalar nozzle hardness override.
        "nozzle_hrc",
        // P38 + P78 (packet 70): printer-level bed selection and compat gate.
        "curr_bed_type",
        "bed_temperature_formula",
        "support_multi_bed_types",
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
        // Packet orca-feature-gaps_23: firmware retraction and Z offset.
        "use_firmware_retraction",
        "z_offset",
        // Packet orca-feature-gaps_30: arc fitting toggle.
        "enable_arc_fitting",
        // Packet orca-feature-gaps_24: G-code output modes.
        "exclude_object",
        "gcode_label_objects",
        "gcode_comments",
        "gcode_skip_config_block",
        // Packet orca-feature-gaps_37: first-layer speed ramp.
        "slow_down_layers",
        // Packet orca-feature-gaps_10: fuzzy-skin noise-type selector.
        "fuzzy_skin_noise_type",
    ];

    /// AC-1 tool-capable host keys. `nozzle_diameter` and `extruder_offset`
    /// carry the per-extruder hardware policy, whose denied set equals the
    /// tool-capable one (`EXTRUDER_CAPABLE_SCOPES == TOOL_CAPABLE_SCOPES`).
    const TOOL_CAPABLE_HOST_KEYS: &[&str] = &[
        "filament_density",
        "filament_diameter",
        "filament_max_volumetric_speed",
        "nozzle_diameter",
        "extruder_offset",
        "retract_length",
        // Packet orca-feature-gaps_69: per-extruder type and per-tool HRC.
        "nozzle_type",
        "required_nozzle_HRC",
        // P38 + P78 (packet 70): 12 per-filament plate-temperature vectors.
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

    /// Packet 11: host-published per-object key with its own denied set
    /// (`object` stays statable so the host can publish there).
    const MODEL_ROTATION_HOST_KEYS: &[&str] = &["model_rotation_deg"];

    /// Packet 31, 42, 46 & 47: object/region-capable host keys denied at
    /// extruder and tool scopes (`["extruder", "tool"]`).
    const EXTRUDER_AND_TOOL_DENIED_HOST_KEYS: &[&str] = &[
        "seam_gap",
        "slicing_mode",
        "interface_shells",
        "top_shell_thickness",
        "bottom_shell_thickness",
    ];

    #[test]
    fn host_declaration_channels_carry_exactly_the_ac1_policies() {
        let mut seen: Vec<(&'static str, &'static [&'static str])> = Vec::new();
        seen.extend(
            ResolvedConfig::host_config_keys()
                .into_iter()
                .map(|row| (row.key, row.denied_scopes)),
        );
        seen.extend(
            HOST_RUNTIME_KEYS
                .iter()
                .map(|row| (row.key, row.denied_scopes)),
        );

        for key in WHOLE_PRINT_ONLY_HOST_KEYS {
            let policy = seen
                .iter()
                .find(|(declared, _)| declared == key)
                .unwrap_or_else(|| panic!("{key} is not declared on any host channel"))
                .1;
            assert_eq!(
                policy, WHOLE_PRINT_ONLY_SCOPES,
                "{key} must deny object/layer_range/modifier/paint_semantic/extruder/tool, in order"
            );
        }
        for key in TOOL_CAPABLE_HOST_KEYS {
            let policy = seen
                .iter()
                .find(|(declared, _)| declared == key)
                .unwrap_or_else(|| panic!("{key} is not declared on any host channel"))
                .1;
            assert_eq!(
                policy, TOOL_CAPABLE_SCOPES,
                "{key} must deny object/layer_range/modifier/paint_semantic and allow tool"
            );
        }

        for key in MODEL_ROTATION_HOST_KEYS {
            let policy = seen
                .iter()
                .find(|(declared, _)| declared == key)
                .unwrap_or_else(|| panic!("{key} is not declared on any host channel"))
                .1;
            assert_eq!(
                policy, MODEL_ROTATION_DENIED_SCOPES,
                "{key} must deny layer_range/modifier/paint_semantic/tool and keep object statable"
            );
        }

        for key in EXTRUDER_AND_TOOL_DENIED_HOST_KEYS {
            let policy = seen
                .iter()
                .find(|(declared, _)| declared == key)
                .unwrap_or_else(|| panic!("{key} is not declared on any host channel"))
                .1;
            assert_eq!(
                policy,
                ["extruder", "tool"],
                "{key} must deny extruder and tool while staying object/region capable"
            );
        }

        // Every authored denial names an AC-1 key; otherwise a policy rides on
        // a key the roster does not account for.
        for (key, policy) in &seen {
            if policy.is_empty() {
                continue;
            }
            assert!(
                WHOLE_PRINT_ONLY_HOST_KEYS.contains(key)
                    || TOOL_CAPABLE_HOST_KEYS.contains(key)
                    || MODEL_ROTATION_HOST_KEYS.contains(key)
                    || EXTRUDER_AND_TOOL_DENIED_HOST_KEYS.contains(key),
                "{key} carries authored denials but is absent from AC-1's host roster"
            );
        }

        // The canonical scope sets themselves: order and membership are what
        // consumers compare against, so pin them literally.
        assert_eq!(
            WHOLE_PRINT_ONLY_SCOPES,
            [
                "object",
                "layer_range",
                "modifier",
                "paint_semantic",
                "extruder",
                "tool"
            ]
        );
        assert_eq!(
            EXTRUDER_CAPABLE_SCOPES,
            ["object", "layer_range", "modifier", "paint_semantic"]
        );
        assert_eq!(
            TOOL_CAPABLE_SCOPES,
            ["object", "layer_range", "modifier", "paint_semantic"]
        );
    }

    /// The speed table is positionally aligned and length-locked; the three
    /// tables cannot drift apart without a compile error or this failure.
    #[test]
    fn speed_denial_table_is_positionally_aligned_with_speed_keys() {
        use crate::feedrate::{SPEED_DENIED_SCOPES, SPEED_KEYS, SPEED_KEY_COUNT, SPEED_META};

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
                "speed {key} must deny object/layer_range/modifier/paint_semantic/tool"
            );
        }
    }
}

/// P0.2 schema regression (ticket 12) + P2.1 belt-key presence (ticket 10).
///
/// `module config-schema`'s `host[]` array is built from three declaration
/// channels: the DSL rows, the speed table, and [`HOST_RUNTIME_KEYS`]. The
/// belt keys ride the third channel (frozen-fixture constraint), so this test
/// queries all three the way `build_host_key_entries` does, and asserts the
/// presence, wire type, default and scope of every belt key in the P2.1
/// table. All ten are `printer`-scoped machine-frame keys.
#[cfg(test)]
mod belt_schema_tests {
    use super::*;

    /// (key, field_type, default) per the P2.1 table.
    const BELT_KEYS: &[(&str, &str, Option<&str>)] = &[
        ("belt_printer", "bool", Some("false")),
        ("belt_printer_infinite_y", "bool", Some("true")),
        ("belt_slice_rotation", "string", Some("x")),
        ("belt_slice_rotation_angle", "float", Some("45")),
        ("build_plate_tilt_x", "float", Some("0")),
        ("gcode_remap_x", "string", Some("pos_x")),
        ("gcode_remap_y", "string", Some("pos_y")),
        ("gcode_remap_z", "string", Some("pos_z")),
        ("printable_height", "float", Some("250")),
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

    fn belt_row(
        key: &str,
    ) -> (
        String,
        String,
        Option<String>,
        String,
        &'static [&'static str],
    ) {
        // Channel order matches build_host_key_entries: DSL rows first, then
        // runtime rows; first declaration wins.
        for row in ResolvedConfig::host_config_keys() {
            if row.key == key {
                return (
                    row.field_type.to_string(),
                    row.scope.to_string(),
                    row.default,
                    row.key.to_string(),
                    row.denied_scopes,
                );
            }
        }
        for row in HOST_RUNTIME_KEYS {
            if row.key == key {
                return (
                    row.field_type.to_string(),
                    row.scope.to_string(),
                    row.default.map(str::to_string),
                    row.key.to_string(),
                    row.denied_scopes,
                );
            }
        }
        panic!("{key} is not declared on any host channel");
    }

    #[test]
    fn host_schema_declares_every_belt_key_with_type_default_and_scope() {
        for (key, field_type, default) in BELT_KEYS {
            let (ty, scope, dflt, name, denied) = belt_row(key);
            assert_eq!(ty, *field_type, "{key} wire type must match the P2.1 table");
            assert_eq!(
                dflt.as_deref(),
                *default,
                "{key} default must match the P2.1 table"
            );
            let expected_scope = if *key == "printable_height" {
                SCOPE_PRINT
            } else {
                SCOPE_PRINTER
            };
            assert_eq!(scope, expected_scope, "{name} scope mismatch");
            if *key != "printable_height" {
                assert_eq!(
                    denied, WHOLE_PRINT_ONLY_SCOPES,
                    "{name} is a machine-frame key and must deny the narrower scopes"
                );
            }
        }
    }

    #[test]
    fn belt_defaults_read_through_belt_config() {
        let cfg = ResolvedConfig::default();
        let belt = cfg.belt_config().expect("defaults must resolve");
        assert!(!belt.belt_printer, "belt_printer defaults to false");
        assert!(belt.infinite_y, "belt_printer_infinite_y defaults to true");
        assert_eq!(belt.rotation_axis, "x");
        assert_eq!(belt.rotation_angle, 45.0);
        assert_eq!(belt.tilt, 0.0);
        assert_eq!(belt.remap_x, "pos_x");
        assert_eq!(belt.remap_y, "pos_y");
        assert_eq!(belt.remap_z, "pos_z");
        assert_eq!(belt.printable_height, 250.0);
        assert_eq!(belt.extruder_ids, vec![1]);
    }

    #[test]
    fn belt_values_read_through_extension_carrier() {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions
            .insert("belt_printer".into(), ConfigValue::Bool(true));
        cfg.extensions.insert(
            "belt_slice_rotation".into(),
            ConfigValue::String("x".into()),
        );
        cfg.extensions
            .insert("gcode_remap_x".into(), ConfigValue::String("rev_x".into()));
        cfg.extensions.insert(
            "printer_extruder_id".into(),
            ConfigValue::List(vec![ConfigValue::Int(1), ConfigValue::String("2".into())]),
        );
        let belt = cfg.belt_config().expect("authored values must resolve");
        assert!(belt.belt_printer);
        assert_eq!(belt.rotation_axis, "x");
        assert_eq!(belt.remap_x, "rev_x");
        assert_eq!(belt.extruder_ids, vec![1, 2]);
    }

    #[test]
    fn tilt_mismatch_is_an_error_naming_both_keys() {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions
            .insert("belt_printer".into(), ConfigValue::Bool(true));
        cfg.extensions
            .insert("build_plate_tilt_x".into(), ConfigValue::Float(44.0));
        let err = cfg
            .belt_config()
            .expect_err("tilt 44 with angle 45 must be refused");
        assert_eq!(
            err,
            BeltConfigError::TiltMismatch {
                key: "build_plate_tilt_x",
                tilt: 44.0,
                angle: 45.0,
                expected: 45.0,
            }
        );
        let message = err.to_string();
        assert!(
            message.contains("build_plate_tilt_x") && message.contains("belt_slice_rotation_angle"),
            "the error must name both keys, got: {message}"
        );
    }

    #[test]
    fn unknown_remap_or_axis_is_refused_by_name() {
        for (key, value) in [("gcode_remap_y", "pos_w"), ("belt_slice_rotation", "xy")] {
            let mut cfg = ResolvedConfig::default();
            cfg.extensions
                .insert(key.into(), ConfigValue::String(value.into()));
            let err = cfg
                .belt_config()
                .expect_err("an unknown enum value must not read as identity");
            assert_eq!(
                err,
                BeltConfigError::UnknownValue {
                    key: key.into(),
                    value: value.into()
                }
            );
        }
    }

    #[test]
    fn plate_tilt_is_checked_against_the_physical_tilt() {
        let cfg_with = |pairs: &[(&str, ConfigValue)]| {
            let mut cfg = ResolvedConfig::default();
            cfg.extensions
                .insert("belt_printer".into(), ConfigValue::Bool(true));
            for (k, v) in pairs {
                cfg.extensions.insert((*k).into(), v.clone());
            }
            cfg.belt_config()
        };
        // A negative belt angle: the GUI syncs the tilt to |angle|.
        assert!(cfg_with(&[
            ("belt_slice_rotation_angle", ConfigValue::Float(-45.0)),
            ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ])
        .is_ok());
        // A Y-axis belt: tilt_y carries the tilt, tilt_x must stay unset.
        assert!(cfg_with(&[
            ("belt_slice_rotation", ConfigValue::String("y".into())),
            ("build_plate_tilt_y", ConfigValue::Float(45.0)),
        ])
        .is_ok());
        let err = cfg_with(&[
            ("belt_slice_rotation", ConfigValue::String("y".into())),
            ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ])
        .expect_err("an X tilt on a Y-axis belt is stale");
        assert!(err.to_string().contains("build_plate_tilt_x"), "{err}");
        // The decouple moves the machine frame, not the plate tilt.
        let cfg = cfg_with(&[
            ("belt_frame_tilt_decouple", ConfigValue::Bool(true)),
            ("belt_frame_tilt_angle", ConfigValue::Float(40.0)),
            ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ])
        .expect("plate tilt follows the rotation");
        assert_eq!(cfg.frame_tilt(), 40.0);
    }

    #[test]
    fn belt_z_shift_reads_from_the_host_carrier() {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions
            .insert("belt_z_shift".into(), ConfigValue::Float(12.5));
        assert_eq!(cfg.belt_config().expect("valid").z_shift, 12.5);
        assert_eq!(
            ResolvedConfig::default()
                .belt_config()
                .expect("valid")
                .z_shift,
            0.0
        );
    }

    #[test]
    fn zero_tilt_follows_the_belt_angle() {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions
            .insert("belt_printer".into(), ConfigValue::Bool(true));
        let belt = cfg
            .belt_config()
            .expect("unset tilt follows the belt angle");
        assert_eq!(belt.tilt, 0.0);
    }
}

/// Packet 68: host schema rows and parsers for `extruder_offset` and
/// `physical_extruder_map`.
#[cfg(test)]
mod packet68_extruder_identity_tests {
    use super::*;

    #[test]
    fn host_rows_declare_extruder_offset_and_physical_extruder_map() {
        let extruder_offset = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == "extruder_offset")
            .expect("extruder_offset must be declared");
        assert_eq!(extruder_offset.field_type, "string");
        assert_eq!(extruder_offset.scope, SCOPE_PRINTER);
        assert_eq!(extruder_offset.default, Some("0x0"));
        assert_eq!(extruder_offset.meta, HostKeyMeta::NONE);
        assert!(!extruder_offset.selector);
        assert_eq!(extruder_offset.denied_scopes, EXTRUDER_CAPABLE_SCOPES);
        assert_eq!(extruder_offset.vector_scope, VectorScope::Extruder);

        let physical_map = HOST_RUNTIME_KEYS
            .iter()
            .find(|row| row.key == "physical_extruder_map")
            .expect("physical_extruder_map must be declared");
        assert_eq!(physical_map.field_type, "int-list");
        assert_eq!(physical_map.scope, SCOPE_PRINTER);
        assert_eq!(physical_map.default, None);
        assert_eq!(physical_map.meta, HostKeyMeta::NONE);
        assert!(!physical_map.selector);
        assert_eq!(physical_map.denied_scopes, WHOLE_PRINT_ONLY_SCOPES);
        assert_eq!(physical_map.vector_scope, VectorScope::None);

        // Unchanged existing row (tickets 09/10): exactly one declaration.
        let printer_extruder_id: Vec<_> = HOST_RUNTIME_KEYS
            .iter()
            .filter(|row| row.key == "printer_extruder_id")
            .collect();
        assert_eq!(printer_extruder_id.len(), 1);
        assert_eq!(printer_extruder_id[0].field_type, "int-list");
        assert_eq!(printer_extruder_id[0].default, Some("1"));
    }

    #[test]
    fn parse_extruder_offset_xy_accepts_only_finite_point_strings() {
        assert_eq!(
            parse_extruder_offset_xy(&ConfigValue::String("0x0".into())),
            Some((0.0, 0.0))
        );
        assert_eq!(
            parse_extruder_offset_xy(&ConfigValue::String("-2.5x1.25".into())),
            Some((-2.5, 1.25))
        );
        for malformed in ["18", "18x0x5", "NaNx0", "axb"] {
            assert_eq!(
                parse_extruder_offset_xy(&ConfigValue::String(malformed.into())),
                None,
                "{malformed:?} must not parse as an extruder offset"
            );
        }
        assert_eq!(parse_extruder_offset_xy(&ConfigValue::Int(0)), None);
    }

    #[test]
    fn parse_physical_extruder_map_accepts_int_float_and_numeric_string_entries() {
        let value = ConfigValue::List(vec![
            ConfigValue::Int(1),
            ConfigValue::Float(0.0),
            ConfigValue::String("2".into()),
        ]);
        assert_eq!(parse_physical_extruder_map(&value), Ok(vec![1, 0, 2]));

        let negative = ConfigValue::List(vec![ConfigValue::Int(-1), ConfigValue::Int(0)]);
        assert!(matches!(
            parse_physical_extruder_map(&negative),
            Err(ConfigResolutionError::OutOfRange {
                index: Some(0),
                value,
                min: Some(0.0),
                ..
            }) if value == -1.0
        ));

        let non_integer = ConfigValue::List(vec![ConfigValue::String("abc".into())]);
        assert!(matches!(
            parse_physical_extruder_map(&non_integer),
            Err(ConfigResolutionError::TypeMismatch { .. })
        ));
        let fractional = ConfigValue::List(vec![ConfigValue::Float(1.5)]);
        assert!(matches!(
            parse_physical_extruder_map(&fractional),
            Err(ConfigResolutionError::TypeMismatch { .. })
        ));
        assert!(matches!(
            parse_physical_extruder_map(&ConfigValue::String("1,0".into())),
            Err(ConfigResolutionError::TypeMismatch { .. })
        ));
    }
}

/// Ticket 09 (P0.2 / P1.1): every IMEX host key plus `printer_extruder_id` is
/// declared on the host channel with its P1.1 wire type, default, and `printer`
/// scope.
#[cfg(test)]
mod imex_schema_tests {
    use super::*;

    const IMEX_KEYS: &[(&str, &str, Option<&str>)] = &[
        ("is_imex", "bool", Some("false")),
        ("imex_gantry_count", "int", Some("1")),
        ("imex_tools_per_gantry", "int", Some("2")),
        ("imex_tool_layout", "string", Some("front-left")),
        ("imex_nozzle_clearance_x", "float", Some("30.0")),
        ("imex_mode_names", "string-list", Some("")),
        ("imex_mode_active_tools", "string-list", Some("")),
        ("imex_mode_gcodes", "string-list", Some("")),
        ("printer_extruder_id", "int-list", Some("1")),
    ];

    #[test]
    fn host_schema_declares_every_imex_key_with_type_default_and_scope() {
        for (key, field_type, default) in IMEX_KEYS {
            let row = HOST_RUNTIME_KEYS
                .iter()
                .find(|r| r.key == *key)
                .unwrap_or_else(|| panic!("{key} is not declared in HOST_RUNTIME_KEYS"));
            assert_eq!(row.field_type, *field_type, "{key} wire type mismatch");
            assert_eq!(row.default, *default, "{key} default mismatch");
            assert_eq!(row.scope, SCOPE_PRINTER, "{key} scope must be printer");
            assert_eq!(
                row.denied_scopes, WHOLE_PRINT_ONLY_SCOPES,
                "{key} must deny narrower scopes"
            );
        }
    }
}
