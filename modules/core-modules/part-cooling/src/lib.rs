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

use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, LayerAnnotation, LayerAnnotationKind};
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

/// Required `percent` read: the raw magnitude (`0..=100`), not the fraction.
fn required_percent_magnitude(config: &ConfigView, key: &str) -> Result<f32, ModuleError> {
    match config.get(key) {
        Some(ConfigValue::Percent(magnitude)) => Ok(*magnitude as f32),
        _ => Err(slicer_ir::slice_ir::ConfigReadError::new(key, "percent").into()),
    }
}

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

/// Part cooling fan command generator.
pub struct PartCooling {
    fan_max_speed: f32,
    fan_min_speed: f32,
    close_fan_the_first_x_layers: u32,
    enable_overhang_bridge_fan: bool,
    overhang_fan_speed: i32,
    reduce_fan_stop_start_freq: bool,
    slow_down_layer_time: f32,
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

    /// Estimate one layer's print time (seconds) from its geometry:
    /// Σ path length (mm, from consecutive points) ÷ (base speed × speed
    /// factor). Travels and zero-speed paths contribute nothing, matching the
    /// estimator's extrusion-only accounting. This is the module's single
    /// time model.
    fn estimate_layer_time(&self, view: &LayerCollectionView) -> f32 {
        let mut total = 0.0_f32;
        for entity in view.ordered_entities() {
            let base = self.base_speed_for_role(&entity.path.role);
            if !(base > 0.0) {
                continue;
            }
            let factor = entity.path.speed_factor.clamp(0.05, 5.0);
            let speed = base * factor;
            if !(speed > 0.0) {
                continue;
            }
            let mut length = 0.0_f32;
            for pair in entity.path.points.windows(2) {
                let dx = pair[1].x - pair[0].x;
                let dy = pair[1].y - pair[0].y;
                let dz = pair[1].z - pair[0].z;
                length += (dx * dx + dy * dy + dz * dz).sqrt();
            }
            if length > 0.0 {
                total += length / speed;
            }
        }
        total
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
        let layer_time = self.estimate_layer_time(view);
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
            // Route layer/entity cooling through the canonical curve: the
            // layer-time estimate feeds the base/ceiling/interpolation/ramp
            // bands, then percent converts to S via `percent_to_fan_s`.
            let layer_time = self.estimate_layer_time(view);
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
