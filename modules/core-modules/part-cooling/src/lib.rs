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

use slicer_ir::{ConfigView, ExtrusionRole, LayerAnnotation, LayerAnnotationKind};
use slicer_sdk::config_predicates::required_percent_magnitude;
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{
    EntityMutation, FinalizationModule, FinalizationOutputBuilder, LayerCollectionView,
};

/// Canonical `CoolingBuffer.cpp` `EPSILON`.
const EPSILON: f32 = 1e-4;

/// One layer's overhang fan-run state inside `PartCooling::run_finalization`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OverhangRun {
    /// No overhang entity seen on this layer; the event decision is not computed.
    Idle,
    /// Inside a run; `fan_s` is this layer's cached whole-layer event decision.
    Open { fan_s: u8 },
    /// Between runs; `fan_s` is retained for a later run on the same layer.
    Closed { fan_s: u8 },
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

    /// Canonical `change_extruder_set_fan` curve, returning the base fan
    /// percent (0..=100) for one layer.
    ///
    /// Mirrors `CoolingBuffer.cpp::apply_layer_cooldown`'s branch chain:
    /// base = `reduce ? fan_min : 0`; first layers force 0; `layer_time <
    /// slow_down` → max; `slow_down ≤ layer_time < fan_cooling` →
    /// linear interpolation from ceiling to floor; `layer_time ≥ fan_cooling`
    /// → base. The `full_fan_speed_layer` ramp then scales the result.
    fn base_fan_percent(&self, layer_index: u32, layer_time: f32) -> f32 {
        let fan_min = self.fan_min_speed;
        let base: f32 = if self.reduce_fan_stop_start_freq {
            fan_min
        } else {
            0.0
        };
        if layer_index < self.close_fan_the_first_x_layers {
            return 0.0;
        }
        let fan_max = self.fan_max_speed;
        let mut fan_speed_new: f32 = base;
        if layer_time < self.slow_down_layer_time {
            fan_speed_new = fan_max;
        } else if layer_time < self.fan_cooling_layer_time {
            // Interpolation band. Canonical asserts `layer_time >= slow_down`
            // here (guaranteed by the first arm) and divides by
            // `fan_cooling - slow_down`; guard the degenerate window.
            let denom = self.fan_cooling_layer_time - self.slow_down_layer_time;
            if denom > 0.0 {
                // Canonical `change_extruder_set_fan`:
                //   `int(floor(t * fan_min + (1. - t) * fan_max) + 0.5)`.
                // `floor(..) + 0.5` is a `double` and the `int(..)` cast
                // truncates it, so the result is `floor(x)` — truncation, NOT
                // rounding. `t` is a `double` canonically; compute in f64.
                let t = f64::from(layer_time - self.slow_down_layer_time) / f64::from(denom);
                let x = t * f64::from(fan_min) + (1.0 - t) * f64::from(fan_max);
                fan_speed_new = x.floor() as f32;
            }
        }
        // Ramp: when `layer+1 < full_fan_speed_layer`, scale by
        // `(layer+1 − close) / (full − close)`.
        if (layer_index + 1) < self.full_fan_speed_layer
            && self.full_fan_speed_layer > self.close_fan_the_first_x_layers
        {
            let factor = (layer_index + 1 - self.close_fan_the_first_x_layers) as f32
                / (self.full_fan_speed_layer - self.close_fan_the_first_x_layers) as f32;
            fan_speed_new = (fan_speed_new * factor + 0.5).floor();
        }
        fan_speed_new.clamp(0.0, 100.0)
    }

    /// Overhang percent for the layer, after the canonical `>` gate.
    ///
    /// Canonical `overhang_fan_control = overhang_fan_speed > fan_speed_new`;
    /// only then does the overhang value replace the base outright (no `max`
    /// merge, no scaling). The ramp applies to the overhang value too.
    fn overhang_percent(&self, layer_index: u32, layer_time: f32) -> Option<f32> {
        if layer_index < self.close_fan_the_first_x_layers {
            return None;
        }
        let base = self.base_fan_percent(layer_index, layer_time);
        let mut overhang = self.overhang_fan_speed as f32;
        if (layer_index + 1) < self.full_fan_speed_layer
            && self.full_fan_speed_layer > self.close_fan_the_first_x_layers
        {
            let factor = (layer_index + 1 - self.close_fan_the_first_x_layers) as f32
                / (self.full_fan_speed_layer - self.close_fan_the_first_x_layers) as f32;
            overhang = (overhang * factor + 0.5).floor();
        }
        if overhang > base {
            Some(overhang)
        } else {
            None
        }
    }

    /// Whether the given extrusion role represents an overhang region.
    fn is_overhang_role(role: &ExtrusionRole) -> bool {
        matches!(role, ExtrusionRole::BridgeInfill)
    }

    /// Compute the cooling decision for one independently executed event view.
    ///
    /// This is the per-event counterpart to the ordinary full-layer
    /// finalization pass and does not emit commands or annotations.
    pub fn cooling_decision_for_event(&self, view: &LayerCollectionView) -> u8 {
        let layer_time = self.layer_time_for_fan(view);
        let layer_index = view.layer_index();
        let base_percent = self.base_fan_percent(layer_index, layer_time);
        if self.enable_overhang_bridge_fan
            && view
                .ordered_entities()
                .iter()
                .any(|entity| Self::is_overhang_role(&entity.path.role))
        {
            if let Some(overhang_pct) = self.overhang_percent(layer_index, layer_time) {
                return self.percent_to_fan_s(overhang_pct);
            }
        }
        self.percent_to_fan_s(base_percent)
    }

    /// Walk one layer's entities emitting overhang fan bump/restore annotations.
    ///
    /// The six-arm match is the protocol: the state set is the variant set, and
    /// a fourth meaning cannot be added without a compile error. The emitted
    /// annotations are byte-identical to the previous `in_overhang` +
    /// `cached_event_speed` locals: the bump anchor stays
    /// `entity_idx.saturating_sub(1)`, the restore anchor stays
    /// `entity_idx - 1`, and the restore stays a raw `M106 S{base_fan_s}`.
    fn emit_overhang_fan_runs(
        &self,
        view: &LayerCollectionView,
        layer_index: u32,
        base_fan_s: u8,
        output: &mut FinalizationOutputBuilder,
    ) {
        let entities = view.ordered_entities();
        let mut run = OverhangRun::Idle;

        for (entity_idx, entity) in entities.iter().enumerate() {
            let is_overhang = Self::is_overhang_role(&entity.path.role);
            match (run, is_overhang) {
                (OverhangRun::Idle, false) => {}
                (OverhangRun::Idle, true) => {
                    let fan_s = self.cooling_decision_for_event(view);
                    let anchor = (entity_idx.saturating_sub(1)) as u32;
                    let _ = output.push_annotation(
                        layer_index,
                        LayerAnnotation {
                            after_entity_index: anchor,
                            kind: LayerAnnotationKind::Raw(format!("M106 S{fan_s}")),
                        },
                    );
                    run = OverhangRun::Open { fan_s };
                }
                (OverhangRun::Open { .. }, true) => {}
                (OverhangRun::Open { fan_s }, false) => {
                    let anchor = (entity_idx - 1) as u32;
                    let _ = output.push_annotation(
                        layer_index,
                        LayerAnnotation {
                            after_entity_index: anchor,
                            kind: LayerAnnotationKind::Raw(format!("M106 S{base_fan_s}")),
                        },
                    );
                    run = OverhangRun::Closed { fan_s };
                }
                (OverhangRun::Closed { .. }, false) => {}
                (OverhangRun::Closed { fan_s }, true) => {
                    let anchor = (entity_idx.saturating_sub(1)) as u32;
                    let _ = output.push_annotation(
                        layer_index,
                        LayerAnnotation {
                            after_entity_index: anchor,
                            kind: LayerAnnotationKind::Raw(format!("M106 S{fan_s}")),
                        },
                    );
                    run = OverhangRun::Open { fan_s };
                }
            }
        }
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

        // fan_max_speed == 0% → single M107 on the first layer, nothing else.
        if self.fan_max_speed == 0.0 {
            let first_layer = layers[0].layer_index();
            let _ = output.push_fan_speed(first_layer, 0);
            return Ok(());
        }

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
            // Route layer/entity cooling through the canonical curve: the
            // post-slowdown layer time feeds the base/ceiling/interpolation/
            // ramp bands, then percent converts to S via `percent_to_fan_s`.
            let layer_time = self.stretched_layer_time(view, &units);
            let base_speed = self.percent_to_fan_s(self.base_fan_percent(layer_index, layer_time));
            let _ = output.push_fan_speed(layer_index, base_speed);

            if self.enable_overhang_bridge_fan {
                self.emit_overhang_fan_runs(view, layer_index, base_speed, output);
            }
        }

        // Fan off after the last layer.
        let last_layer = layers[layers.len() - 1].layer_index();
        let _ = output.push_annotation(
            last_layer,
            LayerAnnotation {
                after_entity_index: u32::MAX,
                kind: LayerAnnotationKind::Raw("M107".to_string()),
            },
        );

        Ok(())
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
