// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/CoolingBuffer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Part cooling fan module for M106/M107 emission.
//!
//! Runs in the `PostPass::LayerFinalization` stage, operating on the full
//! set of `LayerCollectionIR` outputs. Emits fan speed commands per layer.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{
    ConfigView, ExtrusionRole, LayerAnnotation, LayerAnnotationKind, Point3WithWidth, PrintEntity,
};
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{
    EntityMutation, FinalizationModule, FinalizationOutputBuilder, LayerCollectionView,
};

/// Canonical `CoolingBuffer.cpp` `EPSILON`.
const EPSILON: f32 = 1e-4;

/// Canonical `OverhangFanThreshold` enum (`PrintConfig.cpp`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverhangFanThreshold {
    /// `"0%"` — every external perimeter point, regardless of overlap.
    None,
    /// `"10%"` — `overlap <= 0.9`.
    Ten,
    /// `"25%"` — `overlap <= 0.75`.
    TwentyFive,
    /// `"50%"` — `overlap <= 0.5`.
    Fifty,
    /// `"75%"` — `overlap <= 0.25`.
    SeventyFive,
    /// `"95%"` — `overlap <= 0.05`.
    NinetyFive,
}

impl OverhangFanThreshold {
    fn parse(text: &str) -> Option<Self> {
        match text {
            "0%" => Some(Self::None),
            "10%" => Some(Self::Ten),
            "25%" => Some(Self::TwentyFive),
            "50%" => Some(Self::Fifty),
            "75%" => Some(Self::SeventyFive),
            "95%" => Some(Self::NinetyFive),
            _ => None,
        }
    }
}

/// One layer's fan-decision state, port of canonical
/// `CoolingBuffer::apply_layer_cooldown`'s `change_extruder_set_fan` prologue.
/// Every speed is in percent.
#[derive(Debug, Clone, Copy)]
struct LayerFanState {
    base: f32,
    overhang: f32,
    overhang_control: bool,
    internal_bridge: f32,
    internal_bridge_control: bool,
    supp_interface: f32,
    supp_interface_control: bool,
    ironing: f32,
    ironing_control: bool,
    additional: i32,
}

/// One timed move in the canonical layer-time model (port of
/// `CoolingBuffer.cpp::parse_layer_gcode`'s `CoolingLine`).
#[doc(hidden)]
#[derive(Debug, Clone)]
pub struct LayerTimeSegment {
    /// Index into `LayerCollectionView::ordered_entities`, or `usize::MAX`
    /// for non-entity moves (retract, z-hop, travel, dwell).
    pub entity_index: usize,
    /// Index of the point this segment ends at; `usize::MAX` marks
    /// non-entity moves.
    pub point_index: usize,
    /// Move length in mm.
    pub length: f32,
    /// Feedrate before the slowdown solver, in mm/s.
    pub original_feedrate: f32,
    /// Current feedrate in mm/s (the solver overwrites this).
    pub feedrate: f32,
    /// Current duration in seconds.
    pub time: f32,
    /// Maximum duration the segment may be slowed to, in seconds.
    pub time_max: f32,
    /// Whether the segment is an adjustable (slowable) unit.
    pub adjustable: bool,
    /// Whether the slowdown solver slowed this segment.
    pub slowed: bool,
}

/// Part cooling fan command generator.
pub struct PartCooling {
    fan_max_speed: f32,
    fan_min_speed: f32,
    close_fan_the_first_x_layers: u32,
    enable_overhang_bridge_fan: bool,
    overhang_fan_speed: i32,
    overhang_fan_threshold: OverhangFanThreshold,
    initial_layer_fan_speed: i32,
    internal_bridge_fan_speed: i32,
    support_material_interface_fan_speed: i32,
    ironing_fan_speed: i32,
    additional_cooling_fan_speed: i32,
    auxiliary_fan: bool,
    reduce_fan_stop_start_freq: bool,
    slow_down_layer_time: f32,
    slow_down_for_layer_cooling: bool,
    slow_down_min_speed: f32,
    dont_slow_down_outer_wall: bool,
    fan_cooling_layer_time: f32,
    full_fan_speed_layer: u32,
    part_cooling_fan_min_pwm: i32,
    // Guest-side role base-speed table (mm/s) for the layer-time estimate.
    //
    // The SDK exposes no host feedrate accessor, so — mirroring the DIV-D
    // precedent in packet 253's design — this module re-declares the SPEED_KEYS
    // names it needs and mirrors `DefaultGCodeEmitter::role_base_speed_mm_per_s`
    // (`crates/slicer-gcode/src/emit.rs`) in `base_speed_for_role`.
    outer_wall_speed: f32,
    inner_wall_speed: f32,
    thin_wall_speed: f32,
    top_surface_speed: f32,
    bottom_surface_speed: f32,
    sparse_infill_speed: f32,
    internal_solid_infill_speed: f32,
    bridge_speed: f32,
    internal_bridge_speed: f32,
    support_speed: f32,
    support_interface_speed: f32,
    gap_infill_speed: f32,
    ironing_speed: f32,
    filament_ironing_speed: f32,
    skirt_speed: f32,
    wipe_tower_max_purge_speed: f32,
    prime_tower_speed: f32,
    travel_speed: f32,
    wipe_speed: f32,
}

impl PartCooling {
    /// Construct from a config view, reading cooling settings with defaults.
    pub fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required reads (packet 06 fail-closed semantics; mirrors
        // arachne-perimeters): the registry seeds every declared default into
        // a bound view, so an absent key is a contract violation, not a
        // configurable fallback.
        let fan_max_speed = required_percent_magnitude(config, "fan_max_speed")?;
        let fan_min_speed = required_percent_magnitude(config, "fan_min_speed")?;

        let close_fan_the_first_x_layers =
            config.require_int("close_fan_the_first_x_layers")? as u32;

        let enable_overhang_bridge_fan = config.require_bool("enable_overhang_bridge_fan")?;

        let overhang_fan_speed = config.require_int("overhang_fan_speed")? as i32;
        let overhang_fan_threshold_text = config.require_string("overhang_fan_threshold")?;
        let overhang_fan_threshold =
            OverhangFanThreshold::parse(overhang_fan_threshold_text).ok_or_else(|| {
                ModuleError::fatal(
                    1,
                    format!(
                        "config key 'overhang_fan_threshold' has invalid value '{overhang_fan_threshold_text}'"
                    ),
                )
            })?;
        let initial_layer_fan_speed = config.require_int("initial_layer_fan_speed")? as i32;
        let internal_bridge_fan_speed = config.require_int("internal_bridge_fan_speed")? as i32;
        let support_material_interface_fan_speed =
            config.require_int("support_material_interface_fan_speed")? as i32;
        let ironing_fan_speed = config.require_int("ironing_fan_speed")? as i32;
        let additional_cooling_fan_speed =
            config.require_int("additional_cooling_fan_speed")? as i32;
        // Strict bool: a CLI-spelling string ("yes") is not a bool value for
        // this key (packet 62 AC-N1).
        let auxiliary_fan = match config.get("auxiliary_fan") {
            Some(slicer_ir::ConfigValue::Bool(value)) => *value,
            _ => {
                return Err(
                    slicer_ir::slice_ir::ConfigReadError::new("auxiliary_fan", "bool").into(),
                )
            }
        };
        let reduce_fan_stop_start_freq = config.require_bool("reduce_fan_stop_start_freq")?;
        let slow_down_layer_time = config.require_float("slow_down_layer_time")? as f32;
        let slow_down_for_layer_cooling = config.require_bool("slow_down_for_layer_cooling")?;
        let slow_down_min_speed = config.require_float("slow_down_min_speed")? as f32;
        let dont_slow_down_outer_wall = config.require_bool("dont_slow_down_outer_wall")?;
        let fan_cooling_layer_time = config.require_float("fan_cooling_layer_time")? as f32;
        let full_fan_speed_layer = config.require_int("full_fan_speed_layer")? as u32;
        let part_cooling_fan_min_pwm = config.require_int("part_cooling_fan_min_pwm")? as i32;

        // Guest-side base-speed reads. `internal_bridge_speed` is
        // `coFloatsOrPercents`: percent resolves against `bridge_speed`
        // (`resolve_internal_bridge_speed_mm`); otherwise absolute.
        let bridge_speed = config.require_float("bridge_speed")? as f32;
        let internal_bridge_speed = config
            .get_abs_value("internal_bridge_speed", f64::from(bridge_speed))
            .unwrap_or(f64::from(bridge_speed) * 1.5) as f32;

        Ok(Self {
            fan_max_speed,
            fan_min_speed,
            close_fan_the_first_x_layers,
            enable_overhang_bridge_fan,
            overhang_fan_speed,
            overhang_fan_threshold,
            initial_layer_fan_speed,
            internal_bridge_fan_speed,
            support_material_interface_fan_speed,
            ironing_fan_speed,
            additional_cooling_fan_speed,
            auxiliary_fan,
            reduce_fan_stop_start_freq,
            slow_down_layer_time,
            slow_down_for_layer_cooling,
            slow_down_min_speed,
            dont_slow_down_outer_wall,
            fan_cooling_layer_time,
            full_fan_speed_layer,
            part_cooling_fan_min_pwm,
            outer_wall_speed: config.require_float("outer_wall_speed")? as f32,
            inner_wall_speed: config.require_float("inner_wall_speed")? as f32,
            thin_wall_speed: config.require_float("thin_wall_speed")? as f32,
            top_surface_speed: config.require_float("top_surface_speed")? as f32,
            bottom_surface_speed: config.require_float("bottom_surface_speed")? as f32,
            sparse_infill_speed: config.require_float("sparse_infill_speed")? as f32,
            internal_solid_infill_speed: config.require_float("internal_solid_infill_speed")?
                as f32,
            bridge_speed,
            internal_bridge_speed,
            support_speed: config.require_float("support_speed")? as f32,
            support_interface_speed: config.require_float("support_interface_speed")? as f32,
            gap_infill_speed: config.require_float("gap_infill_speed")? as f32,
            ironing_speed: config.require_float("ironing_speed")? as f32,
            filament_ironing_speed: config.require_float("filament_ironing_speed")? as f32,
            skirt_speed: config.require_float("skirt_speed")? as f32,
            wipe_tower_max_purge_speed: config.require_float("wipe_tower_max_purge_speed")? as f32,
            prime_tower_speed: config.require_float("prime_tower_speed")? as f32,
            travel_speed: config.require_float("travel_speed")? as f32,
            wipe_speed: config.require_float("wipe_speed")? as f32,
        })
    }

    /// Canonical `GCodeWriter::set_fan`: the `part_cooling_fan_min_pwm` floor
    /// is compared in the *percent* domain (a non-zero command below the floor
    /// is raised to it; zero is honoured exactly), and only then converted to
    /// the `S` value as `trunc(255.5 × p / 100)`.
    fn percent_to_fan_s(&self, percent: f32) -> u8 {
        let mut p = percent.clamp(0.0, 100.0);
        let floor_pct = self.part_cooling_fan_min_pwm.clamp(0, 100) as f32;
        if p > 0.0 && floor_pct > 0.0 && p < floor_pct {
            p = floor_pct;
        }
        ((255.5_f32 * p / 100.0) as i32).clamp(0, 255) as u8
    }

    /// The guest-side role → base-speed (mm/s) lookup, mirroring
    /// `DefaultGCodeEmitter::role_base_speed_mm_per_s`.
    fn base_speed_for_role(&self, role: &ExtrusionRole) -> f32 {
        match role {
            ExtrusionRole::OuterWall => self.outer_wall_speed,
            ExtrusionRole::InnerWall => self.inner_wall_speed,
            ExtrusionRole::ThinWall => self.thin_wall_speed,
            ExtrusionRole::OverhangPerimeter => self.bridge_speed,
            ExtrusionRole::TopSolidInfill => self.top_surface_speed,
            ExtrusionRole::BottomSolidInfill => self.bottom_surface_speed,
            ExtrusionRole::InternalSolidInfill => self.internal_solid_infill_speed,
            ExtrusionRole::SparseInfill => self.sparse_infill_speed,
            ExtrusionRole::BridgeInfill => self.bridge_speed,
            ExtrusionRole::InternalBridgeInfill => self.internal_bridge_speed,
            ExtrusionRole::SupportMaterial => self.support_speed,
            ExtrusionRole::SupportInterface => self.support_interface_speed,
            ExtrusionRole::SupportBaseInterface => self.support_interface_speed,
            ExtrusionRole::Skirt => self.skirt_speed,
            ExtrusionRole::Brim => self.skirt_speed,
            ExtrusionRole::WipeTower => self
                .wipe_tower_max_purge_speed
                .min(self.sparse_infill_speed),
            ExtrusionRole::PrimeTower => self.prime_tower_speed,
            ExtrusionRole::Ironing => {
                if self.filament_ironing_speed > 0.0 {
                    self.filament_ironing_speed
                } else {
                    self.ironing_speed
                }
            }
            ExtrusionRole::Custom(s) => match s.as_str() {
                "Travel" => self.travel_speed,
                "Wipe" => self.wipe_speed,
                "GapInfill" => self.gap_infill_speed,
                _ => self.outer_wall_speed,
            },
            ExtrusionRole::GapFill => self.gap_infill_speed,
            ExtrusionRole::RaftInfill => self.outer_wall_speed,
        }
    }

    /// Whether `role` is an extruding role in the canonical time model.
    ///
    /// Every role except `Custom("Travel" | "travel" | "Wipe")` is extruding;
    /// canonical marks those moves with `;_EXTRUDE_SET_SPEED`.
    fn is_extruding_role(role: &ExtrusionRole) -> bool {
        !matches!(role, ExtrusionRole::Custom(s) if matches!(s.as_str(), "Travel" | "travel" | "Wipe"))
    }

    /// Push one timed move into the layer-time model.
    ///
    /// `adjustable_eligible` corresponds to canonical `TYPE_ADJUSTABLE` (set
    /// on `_EXTRUDE_SET_SPEED` moves that are neither wipes nor excluded outer
    /// walls). Non-eligible moves mirror canonical `line.time_max = line.time`.
    fn push_time_unit(
        &self,
        units: &mut Vec<LayerTimeSegment>,
        entity_index: usize,
        point_index: usize,
        length: f32,
        feedrate: f32,
        adjustable_eligible: bool,
    ) {
        let time = if feedrate > 0.0 && length > 0.0 {
            length / feedrate
        } else {
            0.0
        };
        let time_max = if adjustable_eligible {
            if self.slow_down_min_speed == 0.0 {
                f32::INFINITY
            } else {
                time.max(length / self.slow_down_min_speed)
            }
        } else {
            time
        };
        let adjustable = adjustable_eligible && time < time_max;
        units.push(LayerTimeSegment {
            entity_index,
            point_index,
            length,
            original_feedrate: feedrate,
            feedrate,
            time,
            time_max,
            adjustable,
            slowed: false,
        });
    }

    /// Push one `G4` dwell unit (`time = time_max = seconds`, non-adjustable).
    fn push_dwell_unit(units: &mut Vec<LayerTimeSegment>, time: f32) {
        units.push(LayerTimeSegment {
            entity_index: usize::MAX,
            point_index: usize::MAX,
            length: 0.0,
            original_feedrate: 0.0,
            feedrate: 0.0,
            time,
            time_max: time,
            adjustable: false,
            slowed: false,
        });
    }

    /// Port of `CoolingBuffer.cpp::parse_layer_gcode`'s line-time collection.
    ///
    /// Walks the layer in `DefaultGCodeEmitter::emit_gcode` order and produces
    /// the timed units the slowdown solver operates on. Segment `i-1 → i` of an
    /// entity runs at `base(role) × factor[i]`; the entry move to point 0 runs
    /// at `base(role) × factor[0]` and is non-adjustable. After each entity:
    /// retracts, z-hop up, travels, anchored `G4` dwells, z-hop down,
    /// unretracts. Every move before the layer's first extruding segment is
    /// zeroed (`layer_had_extrusion`).
    fn time_layer(&self, view: &LayerCollectionView) -> Vec<LayerTimeSegment> {
        let mut units: Vec<LayerTimeSegment> = Vec::new();
        let entities = view.ordered_entities();
        let entity_count = entities.len() as u32;
        let layer_z = view.z();
        let travel_speed = self.travel_speed;
        let mut pos = (0.0_f32, 0.0_f32, 0.0_f32);
        let mut first_extrusion_unit: Option<usize> = None;

        for (entity_index, entity) in entities.iter().enumerate() {
            let role = &entity.path.role;
            let base = self.base_speed_for_role(role);
            let points = &entity.path.points;
            let profile = view.speed_profile_for(entity.entity_id);
            let effective_factor = |point_index: usize| -> f32 {
                profile
                    .and_then(|factors| factors.get(point_index).copied())
                    .unwrap_or(entity.path.speed_factor)
                    .clamp(0.05, 5.0)
            };
            let speed_at = |point_index: usize| -> f32 {
                if base > 0.0 {
                    base * effective_factor(point_index)
                } else {
                    0.0
                }
            };
            let extruding = Self::is_extruding_role(role);
            let adjustable_eligible = extruding
                && base > 0.0
                && !(self.dont_slow_down_outer_wall && matches!(role, ExtrusionRole::OuterWall));

            if let Some(first) = points.first() {
                // Entry move from the tracked position to point 0. It has no E
                // and is non-adjustable (canonical travels sit outside
                // `_EXTRUDE_SET_SPEED` blocks).
                let dx = first.x - pos.0;
                let dy = first.y - pos.1;
                let dz = first.z - pos.2;
                let length = (dx * dx + dy * dy + dz * dz).sqrt();
                self.push_time_unit(&mut units, entity_index, 0, length, speed_at(0), false);
                pos = (first.x, first.y, first.z);

                for i in 1..points.len() {
                    let prev = &points[i - 1];
                    let point = &points[i];
                    let dx = point.x - prev.x;
                    let dy = point.y - prev.y;
                    let dz = point.z - prev.z;
                    let length = (dx * dx + dy * dy + dz * dz).sqrt();
                    if extruding && first_extrusion_unit.is_none() {
                        first_extrusion_unit = Some(units.len());
                    }
                    self.push_time_unit(
                        &mut units,
                        entity_index,
                        i,
                        length,
                        speed_at(i),
                        adjustable_eligible,
                    );
                    pos = (point.x, point.y, point.z);
                }
            }

            let entity_idx_u32 = entity_index as u32;

            // 1. Retracts (and unretracts, handled after the z-hop down below).
            for retract in view
                .retracts()
                .iter()
                .filter(|r| r.after_entity_index == entity_idx_u32 && !r.is_unretract)
            {
                if retract.mode == slicer_ir::RetractMode::Gcode {
                    self.push_time_unit(
                        &mut units,
                        usize::MAX,
                        usize::MAX,
                        retract.length.abs(),
                        retract.speed,
                        false,
                    );
                }
            }

            // 2. Z-hop up.
            let z_hop = view
                .z_hops()
                .iter()
                .find(|zh| zh.after_entity_index == entity_idx_u32);
            if let Some(zh) = z_hop {
                self.push_time_unit(
                    &mut units,
                    usize::MAX,
                    usize::MAX,
                    zh.hop_height.abs(),
                    travel_speed,
                    false,
                );
                pos.2 = layer_z + zh.hop_height;
            }

            // 3. Travel moves (2D Euclidean distance at `f` or `travel_speed`).
            for travel in view
                .travel_moves()
                .iter()
                .filter(|tm| tm.entity_id == entity.entity_id)
            {
                let target_x = travel.x.unwrap_or(pos.0);
                let target_y = travel.y.unwrap_or(pos.1);
                let dx = target_x - pos.0;
                let dy = target_y - pos.1;
                let length = (dx * dx + dy * dy).sqrt();
                let feedrate = travel.f.unwrap_or(travel_speed);
                self.push_time_unit(&mut units, usize::MAX, usize::MAX, length, feedrate, false);
                pos.0 = target_x;
                pos.1 = target_y;
            }

            // 4. `G4` dwells from raw annotations anchored at this entity.
            for annotation in view
                .annotations()
                .iter()
                .filter(|a| a.after_entity_index == entity_idx_u32)
            {
                if let LayerAnnotationKind::Raw(text) = &annotation.kind {
                    if let Some(seconds) = parse_g4_dwell(text) {
                        Self::push_dwell_unit(&mut units, seconds);
                    }
                }
            }

            // 5. Z-hop down.
            if let Some(zh) = z_hop {
                self.push_time_unit(
                    &mut units,
                    usize::MAX,
                    usize::MAX,
                    zh.hop_height.abs(),
                    travel_speed,
                    false,
                );
                pos.2 = layer_z;
            }

            // 6. Unretracts count like retracts.
            for retract in view
                .retracts()
                .iter()
                .filter(|r| r.after_entity_index == entity_idx_u32 && r.is_unretract)
            {
                if retract.mode == slicer_ir::RetractMode::Gcode {
                    self.push_time_unit(
                        &mut units,
                        usize::MAX,
                        usize::MAX,
                        retract.length.abs(),
                        retract.speed,
                        false,
                    );
                }
            }
        }

        // Trailing annotations (anchor past the last entity) emit after the
        // entity loop in the emitter.
        for annotation in view
            .annotations()
            .iter()
            .filter(|a| a.after_entity_index >= entity_count)
        {
            if let LayerAnnotationKind::Raw(text) = &annotation.kind {
                if let Some(seconds) = parse_g4_dwell(text) {
                    Self::push_dwell_unit(&mut units, seconds);
                }
            }
        }

        // Pre-first-extrusion rule (`layer_had_extrusion`): every move before
        // the layer's first extruding segment has time = time_max = 0.
        let zero_until = first_extrusion_unit.unwrap_or(units.len());
        for unit in &mut units[..zero_until] {
            unit.time = 0.0;
            unit.time_max = 0.0;
            unit.adjustable = false;
        }
        units
    }

    /// Timed-unit breakdown for one layer, before slowdown.
    ///
    /// Test-facing view of `time_layer` (packet 56 AC-7/8/10). The returned
    /// units are in emitter order.
    #[doc(hidden)]
    pub fn layer_time_breakdown(&self, view: &LayerCollectionView) -> Vec<LayerTimeSegment> {
        self.time_layer(view)
    }

    /// Port of `CoolingBuffer.cpp::calculate_layer_slowdown`, collapsed to a
    /// single scalar-global group.
    ///
    /// Returns the stretched total time (`elapsed_time_total0`). When
    /// `slow_down_for_layer_cooling` is false (or there are no units), returns
    /// the unstretched total.
    fn calculate_layer_slowdown(&self, units: &mut [LayerTimeSegment]) -> f32 {
        if !self.slow_down_for_layer_cooling || units.is_empty() {
            return elapsed_time_total(units);
        }

        let total = elapsed_time_total(units);
        let max_time = maximum_time_after_slowdown(units);
        let (order, n_lines_adjustable) = sort_lines_by_decreasing_feedrate(units);
        let target = self.slow_down_layer_time * 1.001_f32;

        if total > target {
            // Above the threshold: don't adjust anything.
        } else if max_time > target {
            extruder_range_slow_down_non_proportional(
                units,
                &order,
                n_lines_adjustable,
                self.slow_down_min_speed,
                target - total,
            );
        } else {
            // Slow down to maximum possible.
            slowdown_to_minimum_feedrate(units);
        }
        elapsed_time_total(units)
    }

    /// Build the full-length per-point factor vectors for every entity with
    /// at least one slowed segment (packet 56 mutation carrier).
    ///
    /// Each slowed segment `i` gets `new[i] = feedrate_new / base(role)`.
    /// Every other index, including `factor[0]` (the entry move), keeps its
    /// current stored value (profile value or scalar, unclamped). Entities
    /// with no slowed segment produce no mutation.
    fn slowdown_mutations(
        &self,
        view: &LayerCollectionView,
        units: &[LayerTimeSegment],
    ) -> Vec<(u64, Vec<f32>)> {
        let entities = view.ordered_entities();
        let mut mutations = Vec::new();
        for (entity_index, entity) in entities.iter().enumerate() {
            if !units
                .iter()
                .any(|unit| unit.entity_index == entity_index && unit.slowed)
            {
                continue;
            }
            let point_count = entity.path.points.len();
            let profile = view.speed_profile_for(entity.entity_id);
            let mut factors: Vec<f32> = (0..point_count)
                .map(|point_index| {
                    profile
                        .and_then(|stored| stored.get(point_index).copied())
                        .unwrap_or(entity.path.speed_factor)
                })
                .collect();
            let base = self.base_speed_for_role(&entity.path.role);
            if base > 0.0 {
                for unit in units
                    .iter()
                    .filter(|unit| unit.entity_index == entity_index && unit.slowed)
                {
                    if unit.point_index < factors.len() {
                        factors[unit.point_index] = unit.feedrate / base;
                    }
                }
            }
            mutations.push((entity.entity_id, factors));
        }
        mutations
    }

    /// Recompute the layer total from the slowed units as written (emitter
    /// divergence 1: factors are re-clamped to `0.05..5.0`).
    ///
    /// For each slowed unit, the written factor is `unit.feedrate / base(role)`;
    /// the emitted speed is `base(role) × clamp(factor, 0.05, 5.0)`, so the
    /// emitted time is `length / emitted_speed`. Non-slowed units keep the
    /// solver's time.
    fn stretched_layer_time(&self, view: &LayerCollectionView, units: &[LayerTimeSegment]) -> f32 {
        let entities = view.ordered_entities();
        let mut total = 0.0_f32;
        for unit in units {
            if unit.slowed && unit.entity_index < entities.len() {
                let base = self.base_speed_for_role(&entities[unit.entity_index].path.role);
                if base > 0.0 {
                    let factor = (unit.feedrate / base).clamp(0.05, 5.0);
                    let speed = base * factor;
                    total += if speed > 0.0 {
                        unit.length / speed
                    } else {
                        unit.time
                    };
                    continue;
                }
            }
            total += unit.time;
        }
        total
    }

    /// Time the layer, solve the slowdown, and return the post-slowdown total
    /// (re-clamped from the written factors) for the fan curve.
    fn layer_time_for_fan(&self, view: &LayerCollectionView) -> f32 {
        let mut units = self.time_layer(view);
        let _ = self.calculate_layer_slowdown(&mut units);
        self.stretched_layer_time(view, &units)
    }

    /// Canonical `GCode::_extrude` `check_overhang_fan`: whether the overhang
    /// fan requests the overhang speed at `overlap` for `role`.
    fn check_overhang_fan(&self, overlap: f32, role: &ExtrusionRole) -> bool {
        if matches!(
            role,
            ExtrusionRole::BridgeInfill | ExtrusionRole::OverhangPerimeter
        ) {
            return true;
        }
        match self.overhang_fan_threshold {
            OverhangFanThreshold::Ten => overlap <= 0.9,
            OverhangFanThreshold::TwentyFive => overlap <= 0.75,
            OverhangFanThreshold::Fifty => overlap <= 0.5,
            OverhangFanThreshold::SeventyFive => overlap <= 0.25,
            OverhangFanThreshold::NinetyFive => overlap <= 0.05,
            OverhangFanThreshold::None => {
                matches!(role, ExtrusionRole::OuterWall | ExtrusionRole::ThinWall)
            }
        }
    }

    /// Canonical `ExtrusionQualityEstimator::estimate_extrusion_quality`
    /// overlap at point `index`: `min(1 - d_i / w_i, 1 - d_{i+1} / w_i)`,
    /// with `next = index` at the end and a `None` distance counting as
    /// overlap `1`.
    fn point_overlap(points: &[Point3WithWidth], index: usize) -> f32 {
        let width = points[index].width;
        let term = |point: &Point3WithWidth| -> f32 {
            match point.overhang_distance_mm {
                Some(distance) if width > 0.0 => 1.0 - distance / width,
                _ => 1.0,
            }
        };
        let current = term(&points[index]);
        let next = if index + 1 < points.len() {
            term(&points[index + 1])
        } else {
            current
        };
        current.min(next)
    }

    /// Canonical `change_extruder_set_fan`: the layer-level fan decision for
    /// one layer (override, anchored ramp, factor ramp, gates, close-window
    /// zeros and the auxiliary fan speed). All values in percent.
    fn layer_fan_state(&self, layer_index: u32, layer_time: f32) -> LayerFanState {
        let fan_min = self.fan_min_speed;
        let fan_max = self.fan_max_speed;
        let mut fan_speed_new: f32 = if self.reduce_fan_stop_start_freq {
            fan_min
        } else {
            0.0
        };
        let mut additional_fan_speed_new: i32 = self.additional_cooling_fan_speed;
        let close_layers = self.close_fan_the_first_x_layers as i32;
        let full_fan_speed_layer = self.full_fan_speed_layer as i32;
        let initial = self.initial_layer_fan_speed;
        let has_initial_layer_override = initial >= 0 && close_layers <= 0;
        let mut overhang_fan_speed: i32;
        let overhang_fan_control: bool;
        let mut internal_bridge_fan_speed: i32;
        let mut internal_bridge_fan_control: bool;
        let supp_interface_fan_speed: i32;
        let supp_interface_fan_control: bool;
        let ironing_fan_speed: i32;
        let ironing_fan_control: bool;

        if has_initial_layer_override && layer_index == 0 {
            fan_speed_new = initial as f32;
            overhang_fan_speed = initial;
            overhang_fan_control = false;
            internal_bridge_fan_speed = initial;
            internal_bridge_fan_control = false;
            supp_interface_fan_speed = initial;
            supp_interface_fan_control = false;
            ironing_fan_speed = initial;
            ironing_fan_control = false;
            // additional_fan_speed_new stays at its configured value: the
            // auxiliary fan is independent of the part-cooling override.
        } else if layer_index as i32 >= close_layers {
            if layer_time < self.slow_down_layer_time {
                fan_speed_new = fan_max;
            } else if layer_time < self.fan_cooling_layer_time {
                // Canonical `change_extruder_set_fan`:
                //   `int(floor(t * fan_min_speed + (1. - t) * fan_max_speed) + 0.5)`.
                // `floor(..) + 0.5` is a `double` and the `int(..)` cast
                // truncates it, so the result is `floor(x)` — truncation, NOT
                // rounding. `t` is a `double` canonically; compute in f64.
                let denom = self.fan_cooling_layer_time - self.slow_down_layer_time;
                if denom > 0.0 {
                    let t = f64::from(layer_time - self.slow_down_layer_time) / f64::from(denom);
                    let x = t * f64::from(fan_min) + (1.0 - t) * f64::from(fan_max);
                    fan_speed_new = x.floor() as f32;
                }
            }
            overhang_fan_speed = self.overhang_fan_speed;
            if layer_index as i32 + 1 < full_fan_speed_layer {
                if has_initial_layer_override && close_layers == 0 && full_fan_speed_layer > 1 {
                    // Canonical Option-B anchored ramp: interpolate from the
                    // first-layer override anchor on layer 0 to the computed
                    // target on layer `full_fan_speed_layer - 1`.
                    let anchor = initial as f32;
                    let denom = (full_fan_speed_layer - 1) as f32;
                    let t = layer_index as f32 / denom;
                    fan_speed_new = (anchor + t * (fan_speed_new - anchor) + 0.5)
                        .trunc()
                        .clamp(0.0, 255.0);
                    overhang_fan_speed = (anchor + t * (overhang_fan_speed as f32 - anchor) + 0.5)
                        .trunc()
                        .clamp(0.0, 255.0) as i32;
                } else {
                    // Ramp from `close_fan_the_first_x_layers` to
                    // `full_fan_speed_layer`.
                    let factor = (layer_index as i32 + 1 - close_layers) as f32
                        / (full_fan_speed_layer - close_layers) as f32;
                    fan_speed_new = (fan_speed_new * factor + 0.5).trunc().clamp(0.0, 255.0);
                    overhang_fan_speed = (overhang_fan_speed as f32 * factor + 0.5)
                        .trunc()
                        .clamp(0.0, 255.0) as i32;
                }
            }
            supp_interface_fan_speed = self.support_material_interface_fan_speed;
            supp_interface_fan_control = supp_interface_fan_speed >= 0;
            overhang_fan_control = overhang_fan_speed as f32 > fan_speed_new;
            internal_bridge_fan_speed = self.internal_bridge_fan_speed;
            internal_bridge_fan_control = internal_bridge_fan_speed >= 0;
            if internal_bridge_fan_speed < 0 {
                // Backwards compatibility: -1 (default) reuses the overhang
                // fan speed and control.
                internal_bridge_fan_speed = overhang_fan_speed;
                internal_bridge_fan_control = overhang_fan_control;
            }
            ironing_fan_speed = self.ironing_fan_speed;
            ironing_fan_control = ironing_fan_speed >= 0;
        } else {
            overhang_fan_control = false;
            overhang_fan_speed = 0;
            fan_speed_new = 0.0;
            additional_fan_speed_new = 0;
            supp_interface_fan_control = false;
            supp_interface_fan_speed = 0;
            internal_bridge_fan_control = false;
            internal_bridge_fan_speed = 0;
            ironing_fan_control = false;
            ironing_fan_speed = 0;
        }

        LayerFanState {
            base: fan_speed_new,
            overhang: overhang_fan_speed as f32,
            overhang_control: overhang_fan_control,
            internal_bridge: internal_bridge_fan_speed as f32,
            internal_bridge_control: internal_bridge_fan_control,
            supp_interface: supp_interface_fan_speed as f32,
            supp_interface_control: supp_interface_fan_control,
            ironing: ironing_fan_speed as f32,
            ironing_control: ironing_fan_control,
            additional: additional_fan_speed_new,
        }
    }

    /// Per-segment fan request machine, port of the `GCode::_extrude`
    /// role-based fan markers. Returns `(point_index, target_percent,
    /// overhang_target)` for every extruding segment `i - 1 -> i` (`i >= 1`)
    /// of `entity`, in order. The target is the first active request whose
    /// control is true (OVERHANG, INTERNAL_BRIDGE, SUPP_INTERFACE, IRONING),
    /// or the layer base; `overhang_target` marks the OVERHANG winner so the
    /// caller can re-assert it after the anchor-0 layer-duty command.
    fn segment_requests(
        &self,
        entity: &PrintEntity,
        state: &LayerFanState,
    ) -> Vec<(u32, f32, bool)> {
        let points = &entity.path.points;
        let role = &entity.path.role;
        let mut requests = Vec::new();
        if points.len() < 2 || !Self::is_extruding_role(role) {
            return requests;
        }

        let overhang_enabled = self.enable_overhang_bridge_fan;
        let has_any_distance = points
            .iter()
            .any(|point| point.overhang_distance_mm.is_some());
        let mut overhang_constant = false;
        let mut overhang_per_point = false;
        let mut pre = false;
        if overhang_enabled {
            match role {
                ExtrusionRole::BridgeInfill | ExtrusionRole::OverhangPerimeter => {
                    // External bridge and overhang wall: on for every segment.
                    overhang_constant = true;
                }
                ExtrusionRole::OuterWall | ExtrusionRole::InnerWall | ExtrusionRole::ThinWall => {
                    if has_any_distance {
                        overhang_per_point = true;
                        pre = self.check_overhang_fan(Self::point_overlap(points, 0), role);
                    } else {
                        // Constant arm: only 0% on an external role.
                        overhang_constant =
                            matches!(self.overhang_fan_threshold, OverhangFanThreshold::None)
                                && matches!(
                                    role,
                                    ExtrusionRole::OuterWall | ExtrusionRole::ThinWall
                                );
                    }
                }
                ExtrusionRole::InternalBridgeInfill if has_any_distance => {
                    overhang_per_point = true;
                    // Canonical forces `pre_fan_enabled = true` for
                    // internal bridges.
                    pre = true;
                }
                _ => {}
            }
        }
        let internal_bridge_requested =
            overhang_enabled && matches!(role, ExtrusionRole::InternalBridgeInfill);
        let supp_interface_requested = matches!(
            role,
            ExtrusionRole::SupportInterface | ExtrusionRole::SupportBaseInterface
        ) && self.support_material_interface_fan_speed >= 0;
        let ironing_requested =
            matches!(role, ExtrusionRole::Ironing) && self.ironing_fan_speed >= 0;

        for i in 1..points.len() {
            let overhang_requested = if overhang_enabled {
                if overhang_constant {
                    true
                } else if overhang_per_point {
                    let cur = self.check_overhang_fan(Self::point_overlap(points, i), role);
                    let requested = pre && cur;
                    pre = cur;
                    requested
                } else {
                    false
                }
            } else {
                false
            };
            let (target, overhang_target) = if overhang_requested && state.overhang_control {
                (state.overhang, true)
            } else if internal_bridge_requested && state.internal_bridge_control {
                (state.internal_bridge, false)
            } else if supp_interface_requested && state.supp_interface_control {
                (state.supp_interface, false)
            } else if ironing_requested && state.ironing_control {
                (state.ironing, false)
            } else {
                (state.base, false)
            };
            requests.push((i as u32, target, overhang_target));
        }
        requests
    }

    /// Compute the cooling decision for one independently executed event view.
    ///
    /// Returns the `S` value of the first non-base target any segment request
    /// yields in the view, or of the layer base when no request fires. This is
    /// the per-event counterpart to the ordinary full-layer finalization pass
    /// and does not emit commands or annotations.
    pub fn cooling_decision_for_event(&self, view: &LayerCollectionView) -> u8 {
        let layer_time = self.layer_time_for_fan(view);
        let layer_index = view.layer_index();
        let state = self.layer_fan_state(layer_index, layer_time);
        for entity in view.ordered_entities() {
            for (_, target, _) in self.segment_requests(entity, &state) {
                if target != state.base {
                    return self.percent_to_fan_s(target);
                }
            }
        }
        self.percent_to_fan_s(state.base)
    }
}

/// Canonical `PerExtruderAdjustments::elapsed_time_total`.
fn elapsed_time_total(units: &[LayerTimeSegment]) -> f32 {
    let mut time_total = 0.0_f32;
    for unit in units {
        time_total += unit.time;
    }
    time_total
}

/// Canonical `PerExtruderAdjustments::maximum_time_after_slowdown(true)`.
fn maximum_time_after_slowdown(units: &[LayerTimeSegment]) -> f32 {
    let mut time_total = 0.0_f32;
    for unit in units {
        if unit.adjustable {
            if unit.time_max.is_infinite() {
                return f32::INFINITY;
            }
            time_total += unit.time_max;
        } else {
            time_total += unit.time;
        }
    }
    time_total
}

/// Canonical `PerExtruderAdjustments::adjustable_time(true)`.
fn adjustable_time(units: &[LayerTimeSegment]) -> f32 {
    let mut time_total = 0.0_f32;
    for unit in units {
        if unit.adjustable {
            time_total += unit.time;
        }
    }
    time_total
}

/// Canonical `PerExtruderAdjustments::sort_lines_by_decreasing_feedrate`.
///
/// Sorts an index vector (adjustable first, higher feedrate first) without
/// reordering `units`, and returns it with the number of adjustable lines at
/// the front.
fn sort_lines_by_decreasing_feedrate(units: &[LayerTimeSegment]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..units.len()).collect();
    order.sort_by(|&a, &b| {
        let line_a = &units[a];
        let line_b = &units[b];
        let adj_a = line_a.adjustable;
        let adj_b = line_b.adjustable;
        if adj_a == adj_b {
            line_b
                .feedrate
                .partial_cmp(&line_a.feedrate)
                .unwrap_or(std::cmp::Ordering::Equal)
        } else if adj_a {
            std::cmp::Ordering::Less
        } else {
            std::cmp::Ordering::Greater
        }
    });
    let n_lines_adjustable = order
        .iter()
        .take_while(|&&index| units[index].adjustable)
        .count();
    (order, n_lines_adjustable)
}

/// Canonical `PerExtruderAdjustments::time_stretch_when_slowing_down_to_feedrate`.
fn time_stretch_when_slowing_down_to_feedrate(
    units: &[LayerTimeSegment],
    order: &[usize],
    n_lines_adjustable: usize,
    min_feedrate: f32,
) -> f32 {
    let mut time_stretch = 0.0_f32;
    for &index in &order[..n_lines_adjustable] {
        let line = &units[index];
        if line.feedrate > min_feedrate {
            time_stretch += line.time * (line.feedrate / min_feedrate - 1.0);
        }
    }
    time_stretch
}

/// Canonical `PerExtruderAdjustments::slow_down_to_feedrate`.
fn slow_down_to_feedrate(
    units: &mut [LayerTimeSegment],
    order: &[usize],
    n_lines_adjustable: usize,
    min_feedrate: f32,
) -> f32 {
    let mut time_total = 0.0_f32;
    for &index in &order[..n_lines_adjustable] {
        let line = &mut units[index];
        if line.feedrate > min_feedrate {
            line.time *= (line.feedrate / min_feedrate).max(1.0);
            line.feedrate = min_feedrate;
            line.slowed = true;
        }
        time_total += line.time;
    }
    time_total
}

/// Canonical `PerExtruderAdjustments::slow_down_proportional`.
fn slow_down_proportional(units: &mut [LayerTimeSegment], factor: f32) -> f32 {
    let mut time_total = 0.0_f32;
    for line in units.iter_mut() {
        if line.adjustable {
            line.slowed = true;
            line.time = line.time_max.min(line.time * factor);
            if line.time > 0.0 {
                line.feedrate = line.length / line.time;
            }
        }
        time_total += line.time;
    }
    time_total
}

/// Canonical `PerExtruderAdjustments::slowdown_to_minimum_feedrate`.
fn slowdown_to_minimum_feedrate(units: &mut [LayerTimeSegment]) -> f32 {
    let mut time_total = 0.0_f32;
    for line in units.iter_mut() {
        if line.adjustable {
            line.slowed = true;
            line.time = line.time_max;
            if line.time > 0.0 {
                line.feedrate = line.length / line.time;
            }
        }
        time_total += line.time;
    }
    time_total
}

/// Canonical `new_feedrate_to_reach_time_stretch` (single group).
///
/// Returns a new feedrate when slowing down by `time_stretch` for segments
/// faster than `min_feedrate`; accumulates `nomin`/`denom` in `f64` and caps
/// at `max_iter = 20` iterations.
fn new_feedrate_to_reach_time_stretch(
    units: &[LayerTimeSegment],
    order: &[usize],
    n_lines_adjustable: usize,
    mut min_feedrate: f32,
    time_stretch: f32,
    max_iter: usize,
) -> f32 {
    let mut new_feedrate = min_feedrate;
    for _iteration in 0..max_iter {
        let mut nomin: f64 = 0.0;
        let mut denom: f64 = f64::from(time_stretch);
        for &index in &order[..n_lines_adjustable] {
            let line = &units[index];
            if line.feedrate > min_feedrate {
                nomin += f64::from(line.time) * f64::from(line.feedrate);
                denom += f64::from(line.time);
            }
        }
        if denom < 0.0 {
            return min_feedrate;
        }
        new_feedrate = (nomin / denom) as f32;
        if new_feedrate < min_feedrate + EPSILON {
            return new_feedrate;
        }
        let mut redo = false;
        for &index in &order[..n_lines_adjustable] {
            let line = &units[index];
            if line.feedrate > min_feedrate && line.feedrate < new_feedrate {
                // Some of the segments taken into account in nomin/denom are
                // now slower than new_feedrate; recompute with the new limit
                // so they are not counted.
                redo = true;
                break;
            }
        }
        if !redo {
            return new_feedrate;
        }
        min_feedrate = new_feedrate;
    }
    new_feedrate
}

/// Canonical `extruder_range_slow_down_non_proportional`, collapsed to one
/// scalar-global group.
fn extruder_range_slow_down_non_proportional(
    units: &mut [LayerTimeSegment],
    order: &[usize],
    n_lines_adjustable: usize,
    slow_down_min_speed: f32,
    mut time_stretch: f32,
) {
    if time_stretch <= 0.0 || n_lines_adjustable == 0 {
        // Zero remaining stretch / nothing adjustable: no-op. (Canonical's
        // zero-stretch arm reaches 0/0; preserving the emitted time is the
        // canonical intent of a zero stretch.)
        return;
    }
    // Find the next highest adjustable feedrate among the (one) group.
    let mut feedrate = 0.0_f32;
    let mut idx_line_begin = 0usize;
    let mut idx_line_end;
    if units[order[idx_line_begin]].feedrate > feedrate {
        feedrate = units[order[idx_line_begin]].feedrate;
    }
    loop {
        // Find the span of lines with a feedrate close to `feedrate`.
        idx_line_end = idx_line_begin;
        while idx_line_end < n_lines_adjustable
            && units[order[idx_line_end]].feedrate > feedrate - EPSILON
        {
            idx_line_end += 1;
        }
        // Find the next highest adjustable feedrate.
        let feedrate_next = if idx_line_end < n_lines_adjustable {
            units[order[idx_line_end]].feedrate.max(0.0)
        } else {
            0.0
        };
        if slow_down_min_speed == 0.0 {
            // All the adjustable speeds are now lowered to the same speed,
            // and the minimum speed is set to zero.
            let time_adjustable = adjustable_time(units);
            let rate = (time_adjustable + time_stretch) / time_adjustable;
            slow_down_proportional(units, rate);
            return;
        }
        // Slow down, limited by max(feedrate_next, slow_down_min_speed).
        let mut feedrate_limit = feedrate_next.max(slow_down_min_speed);
        let mut done = false;
        let time_stretch_max = time_stretch_when_slowing_down_to_feedrate(
            units,
            order,
            n_lines_adjustable,
            feedrate_limit,
        );
        if time_stretch_max >= time_stretch {
            feedrate_limit = new_feedrate_to_reach_time_stretch(
                units,
                order,
                n_lines_adjustable,
                feedrate_limit,
                time_stretch,
                20,
            );
            done = true;
        } else {
            time_stretch -= time_stretch_max;
        }
        slow_down_to_feedrate(units, order, n_lines_adjustable, feedrate_limit);
        if done {
            return;
        }
        if feedrate_next == 0.0 {
            // There are no other extrusions available for slow down.
            break;
        }
        idx_line_begin = idx_line_end;
        feedrate = feedrate_next;
    }
}

/// Canonical `CoolingBuffer.cpp::parse_layer_gcode` `G4 ` dwell parse.
///
/// `S<seconds>` counts. A `P`-only line costs 0: in canonical `pos_S` stays
/// `npos`, which passes `pos_S > 0`, and `npos + 1` wraps to the start of the
/// line — `atof("G4 P2000")` parses the leading `G` as 0.
fn parse_g4_dwell(line: &str) -> Option<f32> {
    if !line.starts_with("G4 ") {
        return None;
    }
    let pos_s = line[3..].find('S').map(|offset| offset + 3);
    let seconds = match pos_s {
        Some(pos) => parse_leading_f32(&line[pos + 1..]),
        None => 0.0,
    };
    Some(seconds)
}

/// `atof`-like leading-float parse (invalid or empty input yields 0.0).
fn parse_leading_f32(text: &str) -> f32 {
    let text = text.trim_start();
    let mut end = 0;
    let mut seen_dot = false;
    let mut seen_exp = false;
    for (index, ch) in text.char_indices() {
        let accepted = match ch {
            '0'..='9' | '+' | '-' => true,
            '.' if !seen_dot && !seen_exp => {
                seen_dot = true;
                true
            }
            'e' | 'E' if !seen_exp => {
                seen_exp = true;
                true
            }
            _ => false,
        };
        if !accepted {
            break;
        }
        end = index + ch.len_utf8();
    }
    if end == 0 {
        0.0
    } else {
        text[..end].parse::<f32>().unwrap_or(0.0)
    }
}

#[slicer_module]
impl FinalizationModule for PartCooling {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        Self::from_config(config)
    }

    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        if layers.is_empty() {
            return Ok(());
        }

        // Canonical `GCodeWriter::set_additional_fan`: truncating `(int)(255.0
        // * speed / 100.0)` with no `part_cooling_fan_min_pwm` floor.
        let additional_raw = |percent: i32| -> String {
            let s = (255.0 * f64::from(percent) / 100.0) as i32;
            format!("M106 P2 S{s}")
        };
        // The auxiliary channel is independent of the part-cooling
        // `fan_max_speed == 0%` short-circuit (packet 62 AC-11).
        let push_additional =
            |percent: i32,
             previous: &mut i32,
             layer_index: u32,
             output: &mut FinalizationOutputBuilder| {
                if percent != *previous {
                    *previous = percent;
                    if self.auxiliary_fan {
                        let _ = output.push_annotation(
                            layer_index,
                            LayerAnnotation {
                                after_entity_index: 0,
                                kind: LayerAnnotationKind::Raw(additional_raw(percent)),
                            },
                        );
                    }
                }
            };

        // fan_max_speed == 0% → single M107 on the first layer, plus the
        // auxiliary-fan channel and its trailing zero.
        if self.fan_max_speed == 0.0 {
            let first_layer = layers[0].layer_index();
            let _ = output.push_fan_speed(first_layer, 0);
            let mut previous_additional = -1_i32;
            for view in layers {
                let layer_index = view.layer_index();
                let additional = self.layer_fan_state(layer_index, 0.0).additional;
                push_additional(additional, &mut previous_additional, layer_index, output);
            }
            let last_layer = layers[layers.len() - 1].layer_index();
            if self.auxiliary_fan {
                let _ = output.push_annotation(
                    last_layer,
                    LayerAnnotation {
                        after_entity_index: u32::MAX,
                        kind: LayerAnnotationKind::Raw("M106 P2 S0".to_string()),
                    },
                );
            }
            return Ok(());
        }

        let mut previous_additional = -1_i32;
        for view in layers {
            let layer_index = view.layer_index();
            // Canonical layer-time model + slowdown solver. Mutations are
            // emitted for every entity with at least one slowed segment.
            let mut units = self.time_layer(view);
            let _ = self.calculate_layer_slowdown(&mut units);
            for (entity_id, factors) in self.slowdown_mutations(view, &units) {
                let _ = output.modify_entity(
                    layer_index,
                    entity_id,
                    EntityMutation::SetPointSpeedFactors(factors),
                );
            }
            // Route layer/entity cooling through the canonical
            // `change_extruder_set_fan` state: post-slowdown layer time,
            // override, anchored/factor ramp, gates and close-window zeros.
            let layer_time = self.stretched_layer_time(view, &units);
            let state = self.layer_fan_state(layer_index, layer_time);
            let base_speed = self.percent_to_fan_s(state.base);
            let _ = output.push_fan_speed(layer_index, base_speed);
            // Auxiliary fan command goes after `push_fan_speed` (the by-object
            // remap treats the row's first anchor-0 annotation as the part-fan
            // duty).
            push_additional(
                state.additional,
                &mut previous_additional,
                layer_index,
                output,
            );

            // Per-segment requests: switch the fan at the exact extrusion
            // segment, emitting only when the target percent changes.
            let mut current_percent = state.base;
            // The layer-duty `push_fan_speed` annotation is anchored at
            // `after_entity_index: 0`, so the emitter writes it after the
            // layer's first entity. Track the fan duty the emitted G-code
            // actually leaves behind so a persistent request (e.g. a second
            // overhang entity in the same layer) re-asserts its speed after
            // that base command when the two differ.
            let mut physical_percent = state.base;
            for (entity_idx, entity) in view.ordered_entities().iter().enumerate() {
                for (point_index, target, overhang_target) in self.segment_requests(entity, &state)
                {
                    if target != current_percent || (overhang_target && target != physical_percent)
                    {
                        current_percent = target;
                        physical_percent = target;
                        let fan_s = self.percent_to_fan_s(target);
                        let _ = output.push_point_annotation(
                            layer_index,
                            entity.entity_id,
                            point_index,
                            LayerAnnotationKind::Raw(format!("M106 S{fan_s}")),
                        );
                    }
                }
                if entity_idx == 0 {
                    physical_percent = state.base;
                }
            }
        }

        // Fan off after the last layer, then the auxiliary fan off.
        let last_layer = layers[layers.len() - 1].layer_index();
        let _ = output.push_annotation(
            last_layer,
            LayerAnnotation {
                after_entity_index: u32::MAX,
                kind: LayerAnnotationKind::Raw("M107".to_string()),
            },
        );
        if self.auxiliary_fan {
            let _ = output.push_annotation(
                last_layer,
                LayerAnnotation {
                    after_entity_index: u32::MAX,
                    kind: LayerAnnotationKind::Raw("M106 P2 S0".to_string()),
                },
            );
        }

        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
