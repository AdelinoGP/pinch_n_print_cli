// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source paths: src/libslic3r/GCode/CoolingBuffer.cpp and
// src/libslic3r/GCodeWriter.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Opt-in property tests for the part-cooling fan curve and per-event decision.
//!
//! Charter (`docs/spec_packets/proptest-openrscad_16_pbt-io-gcode/packet.spec.md`
//! § H-COOLING; registry record `H-COOLING` in `test-properties.toml`):
//!
//! * `H-COOLING` — the real private `PartCooling::base_fan_percent` (the
//!   canonical percent curve) and the real public
//!   `PartCooling::cooling_decision_for_event` (the overhang replacement and
//!   the PWM-floor `S` conversion) against an independent model of the
//!   canonical cooling logic, over the manifest-declared config ranges, layer
//!   indices around the close-fan boundary, layer times in every band, the
//!   `full_fan_speed_layer` ramp on/past, and bounded entity-role sequences.
//!
//! Registered from `src/lib.rs` with the required stacked, separate gates:
//!
//! ```text
//! #[cfg(test)]
//! #[cfg(feature = "property_testing")]
//! mod property_tests;
//! ```
//!
//! `base_fan_percent`, `stretched_layer_time` and `percent_to_fan_s` are
//! private, `cooling_decision_for_event` is public (and the doc-hidden
//! `layer_time_breakdown` exposes the timed units to tests). This module is a
//! crate-internal unit-test child, so the private methods are reachable through
//! `super::PartCooling` without widening production visibility.
//!
//! # Independent expected model
//!
//! Every clause is transcribed from the canonical C++ function named beside it,
//! **not** from `src/lib.rs`. The production helpers are never called to obtain
//! an expected value.
//!
//! ```text
//! percent(layer, time)                       -- CoolingBuffer.cpp::apply_layer_cooldown
//!   layer <  close_fan_the_first_x_layers -> 0
//!   time  <  slow_down_layer_time         -> fan_max_speed
//!   time  <  fan_cooling_layer_time       -> floor(t*min + (1-t)*max),
//!                                            t = (time-slow_down)/(fan_cooling-slow_down)
//!   otherwise                             -> reduce ? fan_min_speed : 0
//!   ramp, when layer+1 < full_fan_speed_layer:
//!     floor(value * (layer+1-close)/(full-close) + 0.5)
//!
//! s(percent)                                 -- GCodeWriter.cpp::set_fan
//!   p = (percent > 0 && floor > 0 && percent < floor) ? floor : percent
//!   s = trunc(255.5 * p / 100)
//!
//! event(view)                                -- CoolingBuffer.cpp::apply_layer_cooldown
//!   base = percent(layer, estimate(view))      (`overhang_fan_control`)
//!   over = ramped overhang_fan_speed           (the same ramp factor as base)
//!   use  = (enable_overhang_bridge_fan
//!           && any(role == BridgeInfill)
//!           && over > base) ? over : base      -- GCode.cpp's enable_overhang_bridge_fan gate
//!   s(use)
//! ```
//!
//! Exact arithmetic, no tolerance. Three properties of the canonical code make
//! the model exact rather than approximate:
//!
//! * The percent carried into `GCodeWriter::set_fan` is always integral — every
//!   band floors, the ramp floors, and the remaining branches read an integer
//!   config value — so `trunc(255.5 * p / 100)` is exact on the declared
//!   domain. Canonical passes the value as `unsigned int speed`, which is the
//!   same truncation.
//! * Canonical's band expression is `int(floor(t*min + (1-t)*max) + 0.5)`.
//!   `floor(..) + 0.5` is a `double` and the `int(..)` cast truncates it, so the
//!   answer is `floor(x)`, **not** `round(x)`. `t` is a `double` canonically, so
//!   the model computes it in `f64` as well.
//! * The ramp is skipped when `full_fan_speed_layer <= close`: canonical gates
//!   on `layer_id + 1 < full_fan_speed_layer` inside its `layer_id >=
//!   close_fan_the_first_x_layers` arm, and that pair of conditions is
//!   unsatisfiable for `full <= close`, so no separate canonical clause is lost.
//!
//! `fan_min_speed` reaches the curve in exactly two ways — the interpolation
//! floor and the `reduce_fan_stop_start_freq` idle — and the model says so
//! explicitly instead of the old multiplicative reading.
//!
//! Only `BridgeInfill` is an overhang role: canonical's role-based fan marker
//! gates on `erBridgeInfill` (and `erOverhangPerimeter`, which PnP does not
//! classify), and `InternalBridgeInfill` carries its own separate canonical
//! control (`internal_bridge_fan_control`) that this module does not model.
//! `InternalBridgeInfill` is therefore the discriminating non-overhang role.
//!
//! # What the model deliberately does not claim
//!
//! The **layer-time model** is the canonical `CoolingBuffer.cpp::parse_layer_gcode`
//! accumulation exposed through `layer_time_breakdown`. The property uses it
//! only to fix a case's *input* — the case declares `t` seconds and supplies a
//! path of `60 * t` units with `outer_wall_speed` pinned at its manifest default
//! of 60 mm/s; the entry move is zeroed by the pre-first-extrusion rule, and
//! `slow_down_for_layer_cooling` is seeded `false` so the slowdown solver is
//! skipped — and asserts the timed units sum to exactly `t` before checking any
//! fan value. No fan-speed monotonicity is claimed: the canonical curve is a
//! three-band table plus a ramp, and a higher `overhang_fan_speed` can leave the
//! integer `S` value unchanged.
//!
//! # Literal review (manual; the scanners do not cover this file)
//!
//! `cargo xtask check-literals` is **not** evidence for this file:
//! `collect_enforced_files` (`xtask/src/check_literals.rs`) never collects
//! `modules/core-modules/*/src`, and `LiteralVisitor::visit_item_mod` does not
//! follow an out-of-line `mod property_tests;`.
//!
//! Watched-type literal sites here (a watched type is a `pub` struct with at
//! least five named fields under `crates/*/src`):
//!
//! * `PrintEntity` (`crates/slicer-ir/src/slice_ir.rs`) — both sites take
//!   `entity_id` plus (for the timed entity) `path` from
//!   `print_entity_base(role)` via `..` FRU.
//! * `ExtrusionPath3D` — the timed entity sets `points` and takes
//!   `role`/`speed_factor`/`tool_index`/`order_lock` from
//!   `extrusion_path3d_base(role)` via `..` FRU.
//! * `LayerCollectionIR` — `view_for` sets `global_layer_index` and
//!   `ordered_entities` and takes the rest from `..Default::default()` (FRU).
//! * `Point3WithWidth` — every literal takes the rest from
//!   `..Default::default()` (FRU).
//!
//! `Modes`, `Flags`, `CoolingCase`, `CoolingModel`, `CoolingLimits` and the
//! mode enums are module-private test types, not `pub` structs under
//! `crates/*/src`, so they are outside the watchlist whatever their field
//! count; their literals are exhaustive by construction because the fields are
//! the fixture.
//!
//! # Test-quality review (manual)
//!
//! `cargo xtask check-test-quality` scans `modules/core-modules/**`, so this
//! file is inside its scope; the review below records the judgement the scanner
//! cannot make. `cooling_controls` is a set of mutation controls over the
//! **same** `check_cooling_case` the property uses: each first asserts the
//! unmodified decision is accepted, then asserts the single-clause mutation is
//! rejected by the surface that disagreed (`base_fan_percent` or
//! `cooling_decision_for_event`). The property requires non-vacuous positive
//! populations (counters asserted after the run), so a generator regression
//! that stopped producing a close-band layer, a band-branch layer time or an
//! active ramp would fail rather than pass silently. The shrink probe walks a
//! fixed-shape witness per role mode and per `enable` value; it asserts the
//! retained mode at every step and never claims global minimality or a
//! shrink-step count.

#![allow(missing_docs)]

use std::cell::Cell;
use std::collections::{BTreeMap, HashMap};

use proptest::prelude::*;
use proptest::strategy::ValueTree;
use proptest::test_runner::{TestCaseError, TestCaseResult, TestRunner};

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};
use slicer_sdk::test_support::property_testing::PropertyRun;
use slicer_sdk::traits::LayerCollectionView;

use super::PartCooling;

const PROPERTY_ID: &str = "H-COOLING";
const PROPERTY_TEST: &str = "property_tests::proptest_cooling_decision_table";
/// Exact `PropertyRun::bound` keys of the registry record.
const BOUND_KEYS: [&str; 2] = ["max_layer_index", "max_close_layers"];

/// Deterministic controls have no `PropertyRun` context; these are the exact
/// registry routine-profile bound values (`max_layer_index = 8`,
/// `max_close_layers = 4`; the extended profile shares them).
const CONTROL_MAX_LAYER_INDEX: u32 = 8;
const CONTROL_MAX_CLOSE_LAYERS: u32 = 4;

/// `outer_wall_speed` is pinned at its manifest default (`part-cooling.toml`)
/// so that a timed path of `60 × t` points realises exactly `t` seconds through
/// the module's documented length ÷ speed estimate. A pinned speed keeps the
/// case's declared layer time an exact input rather than a derived float.
const PINNED_OUTER_WALL_SPEED: f32 = 60.0;

fn fail(message: impl Into<String>) -> TestCaseResult {
    Err(TestCaseError::fail(message.into()))
}

// ─────────────────────────────────────────────────────────────────────────────
// Bounds
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy)]
struct CoolingLimits {
    max_layer_index: u32,
    max_close_layers: u32,
}

fn live_limits(run: &PropertyRun) -> CoolingLimits {
    let mut bounds = BTreeMap::new();
    for key in BOUND_KEYS {
        let value = run
            .bound(key)
            .unwrap_or_else(|error| panic!("H-COOLING bound `{key}`: {error}"));
        bounds.insert(key, value);
    }
    CoolingLimits {
        max_layer_index: u32::try_from(bounds["max_layer_index"])
            .expect("layer-index bound fits in u32"),
        max_close_layers: u32::try_from(bounds["max_close_layers"])
            .expect("close-layer bound fits in u32"),
    }
}

fn control_limits() -> CoolingLimits {
    CoolingLimits {
        max_layer_index: CONTROL_MAX_LAYER_INDEX,
        max_close_layers: CONTROL_MAX_CLOSE_LAYERS,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Domain
// ─────────────────────────────────────────────────────────────────────────────

/// `fan_max_speed` classes. `Half` exists so a case always has a base below
/// the 100 % overhang ceiling; `Random` fills the rest of the declared range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FanMode {
    Zero,
    Half,
    Max,
    Random,
}

const FAN_MODES: [FanMode; 4] = [FanMode::Zero, FanMode::Half, FanMode::Max, FanMode::Random];

/// Layer index relative to `close_fan_the_first_x_layers`, the boundary
/// canonical's `layer_id >= close_fan_the_first_x_layers` arm sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BoundaryMode {
    Before,
    At,
    After,
    Random,
}

const BOUNDARY_MODES: [BoundaryMode; 4] = [
    BoundaryMode::Before,
    BoundaryMode::At,
    BoundaryMode::After,
    BoundaryMode::Random,
];

/// Which canonical time band the generated layer time lands in. `Band` and
/// `AtFanCooling` adjust `slow_down_layer_time`/`fan_cooling_layer_time` so the
/// class is reachable, which keeps the branch coverage non-vacuous by
/// construction while every adjusted value stays inside the manifest ranges.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeMode {
    /// `layer_time = 0` (forces `slow_down_layer_time >= 1`, the ceiling band).
    Ceiling,
    /// An integer second inside `[slow_down, fan_cooling)`.
    Band,
    /// `layer_time == fan_cooling_layer_time` (the idle/base band).
    AtFanCooling,
    /// Any half-second value in `[0, max_layer_index + 1]`.
    Random,
}

const TIME_MODES: [TimeMode; 4] = [
    TimeMode::Ceiling,
    TimeMode::Band,
    TimeMode::AtFanCooling,
    TimeMode::Random,
];

/// Position of `full_fan_speed_layer` relative to this case's layer index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RampMode {
    /// `full_fan_speed_layer = 0`, canonical's "ramp disabled" default.
    Disabled,
    /// `full_fan_speed_layer = layer_index + 2`, so the ramp applies.
    Active,
    /// `full_fan_speed_layer = layer_index + 1`, so the ramp is already over.
    Past,
}

const RAMP_MODES: [RampMode; 3] = [RampMode::Disabled, RampMode::Active, RampMode::Past];

/// Entity-role shapes. Selected with `prop::sample::select(...).no_shrink()` in
/// the property, so shrinking can remove *extra* roles but never flips a
/// witness between "has a `BridgeInfill`" and "has none".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RoleMode {
    /// No entities at all (the layer time is forced to 0).
    NoEntities,
    /// The timed `OuterWall` path only.
    TimedOnly,
    /// Exactly one zero-length `BridgeInfill`.
    SingleBridge,
    /// A zero-length `BridgeInfill` between bounded plain roles.
    BridgeAndPlain,
    /// One to three zero-length roles drawn from the full role set.
    MultiRole,
}

const ROLE_MODES: [RoleMode; 5] = [
    RoleMode::NoEntities,
    RoleMode::TimedOnly,
    RoleMode::SingleBridge,
    RoleMode::BridgeAndPlain,
    RoleMode::MultiRole,
];

const PLAIN_ROLES: [ExtrusionRole; 4] = [
    ExtrusionRole::OuterWall,
    ExtrusionRole::InnerWall,
    ExtrusionRole::SparseInfill,
    ExtrusionRole::Skirt,
];

const FULL_ROLES: [ExtrusionRole; 6] = [
    ExtrusionRole::OuterWall,
    ExtrusionRole::InnerWall,
    ExtrusionRole::SparseInfill,
    ExtrusionRole::BridgeInfill,
    ExtrusionRole::InternalBridgeInfill,
    ExtrusionRole::Skirt,
];

/// The five `no_shrink` selectors, grouped so the case builder stays under the
/// argument-count lint without losing the per-mode witness labels.
#[derive(Debug, Clone, Copy)]
struct Modes {
    fan: FanMode,
    boundary: BoundaryMode,
    role: RoleMode,
    time: TimeMode,
    ramp: RampMode,
}

/// The two config flags carried by the shrinkable half of the strategy.
#[derive(Debug, Clone, Copy)]
struct Flags {
    enable_overhang_bridge_fan: bool,
    reduce_fan_stop_start_freq: bool,
}

#[derive(Debug, Clone)]
struct CoolingCase {
    /// Percent (`0..=100`, `part-cooling.toml` `fan_max_speed`).
    fan_max_speed: u8,
    /// Percent (`0..=100`, `fan_min_speed`).
    fan_min_speed: u8,
    /// Percent (`0..=100`, `overhang_fan_speed`).
    overhang_fan_speed: u8,
    /// Percent (`0..=100`, `part_cooling_fan_min_pwm`).
    min_pwm: u8,
    close_layers: u32,
    full_fan_speed_layer: u32,
    /// Whole seconds (`slow_down_layer_time`, declared `min = 0`, no maximum).
    slow_down_layer_time: u32,
    /// Whole seconds (`fan_cooling_layer_time`, declared `[0, 1000]`).
    fan_cooling_layer_time: u32,
    enable_overhang_bridge_fan: bool,
    reduce_fan_stop_start_freq: bool,
    layer_index: u32,
    /// Whole seconds, realised through `60 × t` points of the timed entity.
    layer_time_seconds: u32,
    /// Whether the view carries the timed `OuterWall` entity.
    timed_entity: bool,
    /// The zero-length entities that follow the timed one.
    roles: Vec<ExtrusionRole>,
    modes: Modes,
}

fn roles_for(mode: RoleMode, seeds: &[u32; 3]) -> Vec<ExtrusionRole> {
    let count = (seeds[0] % 4) as usize;
    let extra: Vec<ExtrusionRole> = (0..count)
        .map(|index| {
            PLAIN_ROLES[((seeds[1] >> (index * 4)) & 0xff) as usize % PLAIN_ROLES.len()].clone()
        })
        .collect();
    match mode {
        RoleMode::NoEntities | RoleMode::TimedOnly => Vec::new(),
        RoleMode::SingleBridge => vec![ExtrusionRole::BridgeInfill],
        RoleMode::BridgeAndPlain => {
            let mut roles = extra;
            let position = roles.len() / 2;
            roles.insert(position, ExtrusionRole::BridgeInfill);
            roles
        }
        RoleMode::MultiRole => (0..count.max(1))
            .map(|index| {
                FULL_ROLES[((seeds[2] >> (index * 4)) & 0xff) as usize % FULL_ROLES.len()].clone()
            })
            .collect(),
    }
}

/// Construction-first case builder. Every numeric input is derived from the
/// integer seed by bounded arithmetic inside the manifest-declared ranges, so
/// no case is ever rejected.
fn build_case(modes: Modes, flags: Flags, seed: [u32; 4], limits: &CoolingLimits) -> CoolingCase {
    let fan_max_speed = match modes.fan {
        FanMode::Zero => 0,
        FanMode::Half => 50,
        FanMode::Max => 100,
        FanMode::Random => (seed[0] % 101) as u8,
    };
    let fan_min_speed = ((seed[0] >> 8) % 101) as u8;
    let overhang_fan_speed = ((seed[0] >> 16) % 101) as u8;
    let min_pwm = ((seed[0] >> 24) % 101) as u8;
    let close_layers = seed[1] % (limits.max_close_layers + 1);
    let raw_layer_index = seed[2] % (limits.max_layer_index + 1);
    let layer_index = match modes.boundary {
        BoundaryMode::Before => close_layers.saturating_sub(1),
        BoundaryMode::At => close_layers,
        // The registry profiles satisfy `max_close_layers < max_layer_index`;
        // the clamp only keeps a hypothetical profile inside its own declared
        // index bound and is never observed on the measured profiles.
        BoundaryMode::After => (close_layers + 1).min(limits.max_layer_index),
        BoundaryMode::Random => raw_layer_index,
    };

    let mut slow_down_layer_time = seed[3] % (limits.max_layer_index + 1);
    let mut fan_cooling_layer_time = (seed[3] >> 8) % (limits.max_layer_index + 1);
    let layer_time_seconds = match modes.time {
        TimeMode::Ceiling => {
            // A strictly-below-`slow_down` time. `slow_down = 0` has no such
            // time, so the builder lifts it by one second.
            if slow_down_layer_time == 0 {
                slow_down_layer_time = 1;
            }
            0
        }
        TimeMode::Band => {
            // A non-empty `[slow_down, fan_cooling)` window, then its integer
            // midpoint (which is `slow_down` for a width-1 window).
            if fan_cooling_layer_time <= slow_down_layer_time {
                fan_cooling_layer_time = slow_down_layer_time + 2;
            }
            (slow_down_layer_time + fan_cooling_layer_time) / 2
        }
        TimeMode::AtFanCooling => fan_cooling_layer_time,
        TimeMode::Random => (seed[3] >> 16) % (limits.max_layer_index + 2),
    };

    let full_fan_speed_layer = match modes.ramp {
        RampMode::Disabled => 0,
        RampMode::Active => layer_index + 2,
        RampMode::Past => layer_index + 1,
    };

    let role_seeds = [seed[3], seed[3] >> 8, seed[3] >> 16];
    let roles = roles_for(modes.role, &role_seeds);
    let timed_entity = modes.role != RoleMode::NoEntities;
    let layer_time_seconds = if timed_entity { layer_time_seconds } else { 0 };

    CoolingCase {
        fan_max_speed,
        fan_min_speed,
        overhang_fan_speed,
        min_pwm,
        close_layers,
        full_fan_speed_layer,
        slow_down_layer_time,
        fan_cooling_layer_time,
        enable_overhang_bridge_fan: flags.enable_overhang_bridge_fan,
        reduce_fan_stop_start_freq: flags.reduce_fan_stop_start_freq,
        layer_index,
        layer_time_seconds,
        timed_entity,
        roles,
        modes,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Fixtures through the real constructors
// ─────────────────────────────────────────────────────────────────────────────

/// Every key `PartCooling::from_config` reads, at its `part-cooling.toml`
/// default. The reads are fail-closed `require_*` calls, so a missing key is a
/// contract violation rather than a fallback; the property seeds them all and
/// then overrides only the generated case's keys.
fn seeded_fields() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("fan_max_speed".to_string(), ConfigValue::Percent(100.0)),
        ("fan_min_speed".to_string(), ConfigValue::Percent(20.0)),
        (
            "close_fan_the_first_x_layers".to_string(),
            ConfigValue::Int(1),
        ),
        (
            "enable_overhang_bridge_fan".to_string(),
            ConfigValue::Bool(true),
        ),
        ("overhang_fan_speed".to_string(), ConfigValue::Int(100)),
        (
            "overhang_fan_threshold".to_string(),
            ConfigValue::String("95%".to_string()),
        ),
        ("initial_layer_fan_speed".to_string(), ConfigValue::Int(-1)),
        (
            "internal_bridge_fan_speed".to_string(),
            ConfigValue::Int(-1),
        ),
        (
            "support_material_interface_fan_speed".to_string(),
            ConfigValue::Int(-1),
        ),
        ("ironing_fan_speed".to_string(), ConfigValue::Int(-1)),
        (
            "additional_cooling_fan_speed".to_string(),
            ConfigValue::Int(0),
        ),
        ("auxiliary_fan".to_string(), ConfigValue::Bool(false)),
        (
            "reduce_fan_stop_start_freq".to_string(),
            ConfigValue::Bool(false),
        ),
        ("slow_down_layer_time".to_string(), ConfigValue::Float(5.0)),
        (
            "slow_down_for_layer_cooling".to_string(),
            ConfigValue::Bool(false),
        ),
        ("slow_down_min_speed".to_string(), ConfigValue::Float(10.0)),
        (
            "dont_slow_down_outer_wall".to_string(),
            ConfigValue::Bool(false),
        ),
        (
            "fan_cooling_layer_time".to_string(),
            ConfigValue::Float(60.0),
        ),
        ("full_fan_speed_layer".to_string(), ConfigValue::Int(0)),
        ("part_cooling_fan_min_pwm".to_string(), ConfigValue::Int(0)),
        (
            "outer_wall_speed".to_string(),
            ConfigValue::Float(f64::from(PINNED_OUTER_WALL_SPEED)),
        ),
        ("inner_wall_speed".to_string(), ConfigValue::Float(60.0)),
        ("thin_wall_speed".to_string(), ConfigValue::Float(30.0)),
        ("top_surface_speed".to_string(), ConfigValue::Float(100.0)),
        (
            "bottom_surface_speed".to_string(),
            ConfigValue::Float(100.0),
        ),
        ("sparse_infill_speed".to_string(), ConfigValue::Float(100.0)),
        (
            "internal_solid_infill_speed".to_string(),
            ConfigValue::Float(100.0),
        ),
        ("bridge_speed".to_string(), ConfigValue::Float(25.0)),
        (
            "internal_bridge_speed".to_string(),
            ConfigValue::FloatOrPercent {
                value: 37.5,
                is_percent: false,
            },
        ),
        ("support_speed".to_string(), ConfigValue::Float(80.0)),
        (
            "support_interface_speed".to_string(),
            ConfigValue::Float(80.0),
        ),
        ("gap_infill_speed".to_string(), ConfigValue::Float(30.0)),
        ("ironing_speed".to_string(), ConfigValue::Float(20.0)),
        (
            "filament_ironing_speed".to_string(),
            ConfigValue::Float(0.0),
        ),
        ("skirt_speed".to_string(), ConfigValue::Float(50.0)),
        (
            "wipe_tower_max_purge_speed".to_string(),
            ConfigValue::Float(90.0),
        ),
        ("prime_tower_speed".to_string(), ConfigValue::Float(90.0)),
        ("travel_speed".to_string(), ConfigValue::Float(120.0)),
        ("wipe_speed".to_string(), ConfigValue::Float(96.0)),
    ])
}

fn config_for(case: &CoolingCase) -> ConfigView {
    let mut fields = seeded_fields();
    fields.insert(
        "fan_max_speed".to_string(),
        ConfigValue::Percent(f64::from(case.fan_max_speed)),
    );
    fields.insert(
        "fan_min_speed".to_string(),
        ConfigValue::Percent(f64::from(case.fan_min_speed)),
    );
    fields.insert(
        "overhang_fan_speed".to_string(),
        ConfigValue::Int(i64::from(case.overhang_fan_speed)),
    );
    fields.insert(
        "part_cooling_fan_min_pwm".to_string(),
        ConfigValue::Int(i64::from(case.min_pwm)),
    );
    fields.insert(
        "close_fan_the_first_x_layers".to_string(),
        ConfigValue::Int(i64::from(case.close_layers)),
    );
    fields.insert(
        "full_fan_speed_layer".to_string(),
        ConfigValue::Int(i64::from(case.full_fan_speed_layer)),
    );
    fields.insert(
        "slow_down_layer_time".to_string(),
        ConfigValue::Float(f64::from(case.slow_down_layer_time)),
    );
    fields.insert(
        "fan_cooling_layer_time".to_string(),
        ConfigValue::Float(f64::from(case.fan_cooling_layer_time)),
    );
    fields.insert(
        "enable_overhang_bridge_fan".to_string(),
        ConfigValue::Bool(case.enable_overhang_bridge_fan),
    );
    fields.insert(
        "reduce_fan_stop_start_freq".to_string(),
        ConfigValue::Bool(case.reduce_fan_stop_start_freq),
    );
    ConfigView::from_map(fields)
}

fn module_for(case: &CoolingCase) -> Result<PartCooling, String> {
    let config = config_for(case);
    PartCooling::from_config(&config).map_err(|error| format!("from_config: {}", error.message))
}

/// The timed entity: two points `60 × t` apart, so the module's documented
/// estimate (path length ÷ speed) yields exactly `t` seconds.
fn timed_entity(layer_time_seconds: u32) -> PrintEntity {
    PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points: vec![
                Point3WithWidth {
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
                Point3WithWidth {
                    x: PINNED_OUTER_WALL_SPEED * layer_time_seconds as f32,
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
            ],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    }
}

fn view_for(case: &CoolingCase) -> LayerCollectionView {
    let mut entities: Vec<PrintEntity> = Vec::new();
    if case.timed_entity {
        entities.push(timed_entity(case.layer_time_seconds));
    }
    let timed_endpoint = if case.timed_entity {
        Some((
            PINNED_OUTER_WALL_SPEED * case.layer_time_seconds as f32,
            0.2_f32,
        ))
    } else {
        None
    };
    for (index, role) in case.roles.iter().enumerate() {
        // These single-point role entities carry no extrusion segment; placing
        // their sole point at the timed entity's endpoint makes their entry
        // move zero-length so they cannot perturb the declared layer time.
        let mut entity = PrintEntity {
            entity_id: index as u64 + 2,
            ..print_entity_base(role.clone())
        };
        if let Some((x, z)) = timed_endpoint {
            entity.path.points = vec![Point3WithWidth {
                x,
                y: 0.0,
                z,
                width: 0.4,
                ..Default::default()
            }];
        }
        // Duplicate the sole point so the entity carries one zero-length
        // extruding segment `0 -> 1`: the per-segment request machine
        // evaluates requests on segments, and a zero-length segment adds no
        // time to the layer estimate.
        if let Some(point) = entity.path.points.first().cloned() {
            entity.path.points.push(point);
        }
        entities.push(entity);
    }
    LayerCollectionView::new(LayerCollectionIR {
        global_layer_index: case.layer_index,
        ordered_entities: entities,
        ..Default::default()
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Independent canonical model
// ─────────────────────────────────────────────────────────────────────────────

/// Single-clause mutations for the deterministic controls. The property always
/// passes `CoolingModel::default()`.
#[derive(Debug, Clone, Copy, Default)]
struct CoolingModel {
    /// Treat the close band as `layer_index <= close_layers`.
    strict_boundary: bool,
    /// `round(x)` the interpolation band instead of canonical's truncating
    /// `int(floor(x) + 0.5)`.
    round_band: bool,
    /// Ramp by `(layer+1)/full` instead of `(layer+1-close)/(full-close)`.
    ramp_ignores_close: bool,
    /// Scale the base by the overhang percentage instead of replacing it
    /// outright (the pre-ticket-161 multiplicative table).
    multiplicative_overhang: bool,
    /// Replace the base with the overhang value even when it is not higher.
    no_overhang_gate: bool,
    /// Apply the overhang bump even when the feature is disabled.
    bump_when_disabled: bool,
    /// Ignore `InternalBridgeInfill`'s copied overhang fan control (with the
    /// default `internal_bridge_fan_speed = -1` it reuses the overhang speed).
    ignore_internal_bridge_fan_role: bool,
    /// Compare the PWM floor against the already-converted `S` value.
    floor_compared_in_s: bool,
}

fn is_overhang_role(role: &ExtrusionRole, model: &CoolingModel) -> bool {
    match role {
        ExtrusionRole::BridgeInfill => true,
        ExtrusionRole::InternalBridgeInfill => !model.ignore_internal_bridge_fan_role,
        _ => false,
    }
}

/// Canonical `apply_layer_cooldown`'s `else` arm: the fan is off below the
/// close-fan gate.
fn fan_off_band(case: &CoolingCase, model: &CoolingModel) -> bool {
    if model.strict_boundary {
        case.layer_index <= case.close_layers
    } else {
        case.layer_index < case.close_layers
    }
}

/// Canonical's ramp factor, or `None` when the ramp does not apply.
fn ramp_factor(case: &CoolingCase, model: &CoolingModel) -> Option<f32> {
    if case.layer_index + 1 >= case.full_fan_speed_layer {
        return None;
    }
    // Unreachable canonically (see the module docs); guarded so the model can
    // never divide by zero on a hypothetical profile.
    if case.full_fan_speed_layer <= case.close_layers {
        return None;
    }
    let factor = if model.ramp_ignores_close {
        (case.layer_index + 1) as f32 / case.full_fan_speed_layer as f32
    } else {
        // Safe: the fan-on gate above guarantees `layer_index >= close_layers`.
        (case.layer_index + 1 - case.close_layers) as f32
            / (case.full_fan_speed_layer - case.close_layers) as f32
    };
    Some(factor)
}

/// Canonical fan percentage for one layer, before the `S` conversion.
fn expected_base_percent(case: &CoolingCase, model: &CoolingModel) -> f32 {
    if fan_off_band(case, model) {
        return 0.0;
    }
    let fan_max = f64::from(case.fan_max_speed);
    let fan_min = f64::from(case.fan_min_speed);
    let mut value = if case.reduce_fan_stop_start_freq {
        fan_min
    } else {
        0.0
    };
    let layer_time = f64::from(case.layer_time_seconds);
    let slow_down = f64::from(case.slow_down_layer_time);
    let fan_cooling = f64::from(case.fan_cooling_layer_time);
    if layer_time < slow_down {
        value = fan_max;
    } else if layer_time < fan_cooling {
        let t = (layer_time - slow_down) / (fan_cooling - slow_down);
        let x = t * fan_min + (1.0 - t) * fan_max;
        value = if model.round_band {
            x.round()
        } else {
            x.floor()
        };
    }
    let mut value = value as f32;
    if let Some(factor) = ramp_factor(case, model) {
        value = (value * factor + 0.5).floor();
    }
    value
}

/// Canonical ramped `overhang_fan_speed`, or `None` in the fan-off band where
/// canonical clears `overhang_fan_control`.
fn ramped_overhang(case: &CoolingCase, model: &CoolingModel) -> Option<f32> {
    if fan_off_band(case, model) {
        return None;
    }
    let mut overhang = f32::from(case.overhang_fan_speed);
    if let Some(factor) = ramp_factor(case, model) {
        overhang = (overhang * factor + 0.5).floor();
    }
    Some(overhang)
}

/// Canonical `GCodeWriter::set_fan`: the `part_cooling_fan_min_pwm` floor is
/// compared in the percent domain (zero stays off), then
/// `S = trunc(255.5 × p / 100)`.
fn expected_fan_s(percent: f32, min_pwm: u8, model: &CoolingModel) -> u8 {
    let percent = f64::from(percent.clamp(0.0, 100.0));
    let floor_pct = f64::from(min_pwm.min(100));
    if model.floor_compared_in_s {
        let s = (255.5 * percent / 100.0).trunc();
        let raised = if s > 0.0 && floor_pct > 0.0 && s < floor_pct {
            floor_pct
        } else {
            s
        };
        return raised.clamp(0.0, 255.0) as u8;
    }
    let p = if percent > 0.0 && floor_pct > 0.0 && percent < floor_pct {
        floor_pct
    } else {
        percent
    };
    (255.5 * p / 100.0).trunc().clamp(0.0, 255.0) as u8
}

/// The full per-event decision: the overhang replacement gate, then the floor
/// and the `S` conversion.
fn expected_event(case: &CoolingCase, model: &CoolingModel) -> u8 {
    let base = expected_base_percent(case, model);
    let enabled = case.enable_overhang_bridge_fan || model.bump_when_disabled;
    let has_overhang = case.roles.iter().any(|role| is_overhang_role(role, model));
    let mut chosen = base;
    if enabled && has_overhang {
        if let Some(overhang) = ramped_overhang(case, model) {
            if model.no_overhang_gate || overhang > base {
                chosen = if model.multiplicative_overhang {
                    (overhang * base / 100.0).floor()
                } else {
                    overhang
                };
            }
        }
    }
    expected_fan_s(chosen, case.min_pwm, model)
}

fn check_cooling_case(case: &CoolingCase, model: &CoolingModel) -> Result<(), String> {
    let module = module_for(case)?;
    let view = view_for(case);

    // The case's declared layer time is an input, not a production result: the
    // geometry is chosen so the canonical time model sums to it exactly.
    let expected_time = case.layer_time_seconds as f32;
    let measured_time: f32 = module
        .layer_time_breakdown(&view)
        .iter()
        .map(|unit| unit.time)
        .sum();
    if measured_time != expected_time {
        return Err(format!(
            "layer_time_breakdown on {case:?} summed to {measured_time}, expected the case's \
             declared {expected_time}"
        ));
    }

    let expected_base = expected_base_percent(case, model);
    let actual_base = module.layer_fan_state(case.layer_index, expected_time).base;
    if actual_base != expected_base {
        return Err(format!(
            "base_fan_percent({}, {expected_time}) on {case:?} returned {actual_base}, expected \
             {expected_base}",
            case.layer_index
        ));
    }

    let expected = expected_event(case, model);
    let actual = module.cooling_decision_for_event(&view);
    if actual != expected {
        return Err(format!(
            "cooling_decision_for_event on {case:?} returned {actual}, expected {expected}"
        ));
    }
    Ok(())
}

// ─────────────────────────────────────────────────────────────────────────────
// Coverage classification (shared by the counters and the control cases)
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TimeBand {
    /// `layer_time < slow_down_layer_time` → `fan_max_speed`.
    Ceiling,
    /// `slow_down <= layer_time < fan_cooling` → the interpolation band.
    Interpolation,
    /// `layer_time >= fan_cooling_layer_time` → the idle/base value.
    Base,
}

fn time_band(case: &CoolingCase) -> TimeBand {
    if case.layer_time_seconds < case.slow_down_layer_time {
        TimeBand::Ceiling
    } else if case.layer_time_seconds < case.fan_cooling_layer_time {
        TimeBand::Interpolation
    } else {
        TimeBand::Base
    }
}

fn ramp_applies(case: &CoolingCase) -> bool {
    case.layer_index + 1 < case.full_fan_speed_layer
        && case.full_fan_speed_layer > case.close_layers
}

fn has_bridge(case: &CoolingCase) -> bool {
    case.roles
        .iter()
        .any(|role| matches!(role, ExtrusionRole::BridgeInfill))
}

fn has_fan_role(case: &CoolingCase) -> bool {
    case.roles.iter().any(|role| {
        matches!(
            role,
            ExtrusionRole::BridgeInfill | ExtrusionRole::InternalBridgeInfill
        )
    })
}

// ─────────────────────────────────────────────────────────────────────────────
// Strategy
// ─────────────────────────────────────────────────────────────────────────────

/// The shrinkable part of a case: the two config flags (fixed through
/// shrinking) plus four integer seeds that `build_case` maps into the declared
/// domain.
type CoreSeed = (bool, bool, [u32; 4]);

fn core_strategy() -> impl Strategy<Value = CoreSeed> {
    (
        prop::sample::select(vec![false, true]).no_shrink(),
        prop::sample::select(vec![false, true]).no_shrink(),
        any::<[u32; 4]>(),
    )
}

// ─────────────────────────────────────────────────────────────────────────────
// Property
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn proptest_cooling_decision_table() {
    let run = PropertyRun::new(PROPERTY_ID, PROPERTY_TEST).expect("H-COOLING context");
    let limits = live_limits(&run);

    let strategy = (
        prop::sample::select(FAN_MODES.to_vec()).no_shrink(),
        prop::sample::select(BOUNDARY_MODES.to_vec()).no_shrink(),
        prop::sample::select(ROLE_MODES.to_vec()).no_shrink(),
        prop::sample::select(TIME_MODES.to_vec()).no_shrink(),
        prop::sample::select(RAMP_MODES.to_vec()).no_shrink(),
        core_strategy(),
    )
        .prop_map(
            move |(fan, boundary, role, time, ramp, (enable, reduce, seed))| {
                let modes = Modes {
                    fan,
                    boundary,
                    role,
                    time,
                    ramp,
                };
                let flags = Flags {
                    enable_overhang_bridge_fan: enable,
                    reduce_fan_stop_start_freq: reduce,
                };
                build_case(modes, flags, seed, &limits)
            },
        );

    let cases = Cell::new(0u64);
    let close_band = Cell::new(0u64);
    let at_boundary = Cell::new(0u64);
    let ceiling = Cell::new(0u64);
    let interpolation = Cell::new(0u64);
    let base_band = Cell::new(0u64);
    let ramp_cases = Cell::new(0u64);
    let reduce_cases = Cell::new(0u64);
    let pwm_floor_raised = Cell::new(0u64);
    let bridge_cases = Cell::new(0u64);
    let disabled_with_bridge = Cell::new(0u64);
    let no_entities = Cell::new(0u64);

    run.check(&strategy, |case, _guard| {
        cases.set(cases.get() + 1);

        if let Err(message) = check_cooling_case(&case, &CoolingModel::default()) {
            return fail(message);
        }

        let honest = CoolingModel::default();
        if fan_off_band(&case, &honest) {
            close_band.set(close_band.get() + 1);
        } else {
            match time_band(&case) {
                TimeBand::Ceiling => ceiling.set(ceiling.get() + 1),
                TimeBand::Interpolation => interpolation.set(interpolation.get() + 1),
                TimeBand::Base => base_band.set(base_band.get() + 1),
            }
            if ramp_applies(&case) {
                ramp_cases.set(ramp_cases.get() + 1);
            }
            let base = expected_base_percent(&case, &honest);
            let chosen = if has_fan_role(&case) && case.enable_overhang_bridge_fan {
                ramped_overhang(&case, &honest).filter(|overhang| *overhang > base)
            } else {
                None
            }
            .unwrap_or(base);
            let pct = f64::from(chosen.clamp(0.0, 100.0));
            let floor_pct = f64::from(case.min_pwm.min(100));
            if pct > 0.0 && floor_pct > 0.0 && pct < floor_pct {
                pwm_floor_raised.set(pwm_floor_raised.get() + 1);
            }
        }
        if case.layer_index == case.close_layers && case.close_layers > 0 {
            at_boundary.set(at_boundary.get() + 1);
        }
        if case.reduce_fan_stop_start_freq {
            reduce_cases.set(reduce_cases.get() + 1);
        }
        if has_bridge(&case) {
            if case.enable_overhang_bridge_fan {
                bridge_cases.set(bridge_cases.get() + 1);
            } else {
                disabled_with_bridge.set(disabled_with_bridge.get() + 1);
            }
        }
        if !case.timed_entity {
            no_entities.set(no_entities.get() + 1);
        }
        Ok(())
    })
    .expect("H-COOLING canonical fan curve and overhang decision");

    assert!(cases.get() > 0, "no cooling case was generated");
    assert!(
        close_band.get() > 0,
        "no case sat inside the close-fan band"
    );
    assert!(
        at_boundary.get() > 0,
        "no case sat exactly on the close-fan boundary"
    );
    assert!(
        ceiling.get() > 0,
        "no case landed in the slow-down ceiling band"
    );
    assert!(
        interpolation.get() > 0,
        "no case landed in the layer-time interpolation band"
    );
    assert!(
        base_band.get() > 0,
        "no case landed at or above fan_cooling_layer_time"
    );
    assert!(
        ramp_cases.get() > 0,
        "no case applied the full_fan_speed_layer ramp"
    );
    assert!(
        reduce_cases.get() > 0,
        "no case enabled reduce_fan_stop_start_freq"
    );
    assert!(
        pwm_floor_raised.get() > 0,
        "no case raised a non-zero command to the part_cooling_fan_min_pwm floor"
    );
    assert!(
        bridge_cases.get() > 0,
        "no enabled case carried a BridgeInfill overhang role"
    );
    assert!(
        disabled_with_bridge.get() > 0,
        "no disabled case carried a BridgeInfill overhang role"
    );
    assert!(no_entities.get() > 0, "no case used an empty entity set");
}

// ─────────────────────────────────────────────────────────────────────────────
// Deterministic controls and shrink probe
// ─────────────────────────────────────────────────────────────────────────────

/// Fully specified case for the controls. Every field is explicit so each
/// control's single knob is visible at the call site.
fn control_case(
    fan_max_speed: u8,
    fan_min_speed: u8,
    overhang_fan_speed: u8,
    min_pwm: u8,
    close_layers: u32,
    full_fan_speed_layer: u32,
    slow_down_layer_time: u32,
    fan_cooling_layer_time: u32,
    layer_index: u32,
    layer_time_seconds: u32,
    roles: Vec<ExtrusionRole>,
) -> CoolingCase {
    CoolingCase {
        fan_max_speed,
        fan_min_speed,
        overhang_fan_speed,
        min_pwm,
        close_layers,
        full_fan_speed_layer,
        slow_down_layer_time,
        fan_cooling_layer_time,
        enable_overhang_bridge_fan: true,
        reduce_fan_stop_start_freq: false,
        layer_index,
        layer_time_seconds,
        timed_entity: true,
        roles,
        modes: Modes {
            fan: FanMode::Random,
            boundary: BoundaryMode::At,
            role: RoleMode::MultiRole,
            time: TimeMode::Random,
            ramp: RampMode::Disabled,
        },
    }
}

/// Assert the honest model accepts `case` and the mutated model rejects it,
/// naming the surface that disagreed.
fn expect_mutation_rejected(
    case: &CoolingCase,
    honest: &CoolingModel,
    model: &CoolingModel,
    surface: &str,
) {
    check_cooling_case(case, honest).expect("the unmutated case must be accepted");
    let error = match check_cooling_case(case, model) {
        Err(error) => error,
        Ok(()) => panic!("the {surface} mutation was accepted"),
    };
    assert!(error.contains(surface), "{error}");
}

#[test]
fn cooling_controls() {
    let honest = CoolingModel::default();

    // 1. The close band is `layer_index < close_layers`, not `<=`
    //    (canonical `layer_id >= close_fan_the_first_x_layers`).
    let boundary = control_case(100, 20, 0, 0, 2, 0, 5, 60, 2, 2, Vec::new());
    expect_mutation_rejected(
        &boundary,
        &honest,
        &CoolingModel {
            strict_boundary: true,
            ..Default::default()
        },
        "base_fan_percent",
    );

    // 2. The interpolation band truncates: canonical is
    //    `int(floor(t*min + (1-t)*max) + 0.5)`, so `floor`, never `round`.
    //    slow_down=0, fan_cooling=8, time=3 → t=0.375, x=62.5 → 62 %, S158;
    //    rounding would give 63 % → S160.
    let truncating = control_case(100, 0, 0, 0, 0, 0, 0, 8, 3, 3, Vec::new());
    check_cooling_case(&truncating, &honest).expect("x=62.5 truncates to 62 %");
    assert_eq!(
        expected_fan_s(62.0, 0, &honest),
        158,
        "62 % is S158 by trunc(255.5 * 62 / 100)"
    );
    expect_mutation_rejected(
        &truncating,
        &honest,
        &CoolingModel {
            round_band: true,
            ..Default::default()
        },
        "base_fan_percent",
    );

    // 3. The ramp factor is `(layer+1-close)/(full-close)`.
    let ramp = control_case(100, 20, 0, 0, 2, 6, 5, 60, 3, 2, Vec::new());
    check_cooling_case(&ramp, &honest).expect("layer 3 of the 2..6 ramp sits at 50 %");
    expect_mutation_rejected(
        &ramp,
        &honest,
        &CoolingModel {
            ramp_ignores_close: true,
            ..Default::default()
        },
        "base_fan_percent",
    );

    // 4. The overhang value replaces the base outright; it is not a percentage
    //    of it (the pre-ticket-161 multiplicative reading).
    let replacing = control_case(
        50,
        20,
        100,
        0,
        0,
        0,
        5,
        60,
        3,
        2,
        vec![ExtrusionRole::BridgeInfill],
    );
    check_cooling_case(&replacing, &honest).expect("100 % replaces a 50 % base");
    expect_mutation_rejected(
        &replacing,
        &honest,
        &CoolingModel {
            multiplicative_overhang: true,
            ..Default::default()
        },
        "cooling_decision_for_event",
    );

    // 5. The gate is `overhang > base`: an overhang at or below the base leaves
    //    the base untouched (canonical `overhang_fan_control =
    //    overhang_fan_speed > fan_speed_new`).
    let gated = control_case(
        100,
        20,
        40,
        0,
        0,
        0,
        5,
        60,
        3,
        2,
        vec![ExtrusionRole::BridgeInfill],
    );
    check_cooling_case(&gated, &honest).expect("40 % does not replace a 100 % base");
    expect_mutation_rejected(
        &gated,
        &honest,
        &CoolingModel {
            no_overhang_gate: true,
            ..Default::default()
        },
        "cooling_decision_for_event",
    );

    // 6. A disabled feature never applies the overhang value.
    let mut disabled = control_case(
        50,
        20,
        100,
        0,
        0,
        0,
        5,
        60,
        3,
        2,
        vec![ExtrusionRole::BridgeInfill],
    );
    disabled.enable_overhang_bridge_fan = false;
    check_cooling_case(&disabled, &honest).expect("a disabled feature keeps the base speed");
    expect_mutation_rejected(
        &disabled,
        &honest,
        &CoolingModel {
            bump_when_disabled: true,
            ..Default::default()
        },
        "cooling_decision_for_event",
    );

    // 7. `InternalBridgeInfill` carries its own control, but with the default
    //    `internal_bridge_fan_speed = -1` canonical copies the overhang speed
    //    and its `>` control, so it reaches the overhang speed too.
    let role_set = control_case(
        50,
        20,
        100,
        0,
        0,
        0,
        5,
        60,
        3,
        2,
        vec![ExtrusionRole::InternalBridgeInfill],
    );
    check_cooling_case(&role_set, &honest)
        .expect("InternalBridgeInfill reuses the overhang fan control at -1");
    expect_mutation_rejected(
        &role_set,
        &honest,
        &CoolingModel {
            ignore_internal_bridge_fan_role: true,
            ..Default::default()
        },
        "cooling_decision_for_event",
    );

    // 8. The floor is compared in the percent domain, not against the already
    //    converted `S` value: 20 % with a 80 % floor is S204, not S51.
    //    A 60 s layer time sits at `fan_cooling_layer_time`, the band where the
    //    reduce idle value is the base.
    let mut floor = control_case(100, 20, 0, 80, 0, 0, 5, 60, 3, 60, Vec::new());
    floor.reduce_fan_stop_start_freq = true;
    check_cooling_case(&floor, &honest).expect("a 20 % idle is raised to the 80 % floor");
    assert_eq!(
        expected_fan_s(80.0, 80, &honest),
        204,
        "an 80 % floor converts to S204"
    );
    expect_mutation_rejected(
        &floor,
        &honest,
        &CoolingModel {
            floor_compared_in_s: true,
            ..Default::default()
        },
        "cooling_decision_for_event",
    );

    cooling_witness_probe();
}

fn check_witness(case: &CoolingCase, role_mode: RoleMode, enable: bool) {
    assert_eq!(case.modes.role, role_mode, "the role mode changed");
    assert_eq!(case.modes.fan, FanMode::Random, "the fan mode changed");
    assert_eq!(
        case.modes.boundary,
        BoundaryMode::At,
        "the boundary mode changed"
    );
    assert_eq!(case.modes.time, TimeMode::Band, "the time mode changed");
    assert_eq!(case.modes.ramp, RampMode::Active, "the ramp mode changed");
    assert_eq!(
        case.layer_index, case.close_layers,
        "the boundary witness moved off the close boundary"
    );
    assert_eq!(
        case.enable_overhang_bridge_fan, enable,
        "the enable mode changed"
    );
    match role_mode {
        RoleMode::NoEntities => {
            assert!(
                !case.timed_entity,
                "a {role_mode:?} witness gained an entity"
            );
            assert_eq!(
                case.layer_time_seconds, 0,
                "an empty view cannot carry a layer time"
            );
        }
        RoleMode::TimedOnly => {
            assert!(
                case.timed_entity,
                "a {role_mode:?} witness lost its timed entity"
            );
            assert!(
                !has_bridge(case),
                "a {role_mode:?} witness gained a BridgeInfill"
            );
        }
        RoleMode::SingleBridge | RoleMode::BridgeAndPlain => {
            assert!(
                has_bridge(case),
                "a {role_mode:?} witness lost its BridgeInfill"
            );
        }
        RoleMode::MultiRole => {}
    }
    check_cooling_case(case, &CoolingModel::default()).expect("the witness case checks");
}

fn cooling_witness_probe() {
    let limits = control_limits();

    for role_mode in ROLE_MODES {
        for enable in [false, true] {
            let strategy = any::<[u32; 4]>().prop_map(move |seed| {
                let modes = Modes {
                    fan: FanMode::Random,
                    boundary: BoundaryMode::At,
                    role: role_mode,
                    time: TimeMode::Band,
                    ramp: RampMode::Active,
                };
                let flags = Flags {
                    enable_overhang_bridge_fan: enable,
                    reduce_fan_stop_start_freq: false,
                };
                build_case(modes, flags, seed, &limits)
            });
            let mut runner = TestRunner::deterministic();
            let mut tree = strategy
                .new_tree(&mut runner)
                .expect("cooling witness tree");

            check_witness(&tree.current(), role_mode, enable);
            let initial = format!("{:?}", tree.current());
            let mut simplified = 0usize;
            let mut changed = false;
            while tree.simplify() {
                simplified += 1;
                let current = tree.current();
                check_witness(&current, role_mode, enable);
                changed |= format!("{current:?}") != initial;
                assert!(
                    tree.complicate(),
                    "complicate must restore the last simplification"
                );
                check_witness(&tree.current(), role_mode, enable);
            }
            assert!(
                simplified > 0,
                "false-only shrink probe for the {role_mode:?}/enable={enable} witness"
            );
            assert!(
                changed,
                "no allowed reduction changed the {role_mode:?}/enable={enable} witness from its nonminimal start"
            );
            println!(
                "role_mode={role_mode:?} enable={enable} simplify={simplified} changed={changed}"
            );
        }
    }

    // The role-mode, fan-mode, boundary-mode, time-mode and ramp-mode selectors
    // must never shrink: a shrinking mode tree could switch a witness's class
    // mid-search.
    assert_mode_selector_does_not_shrink(ROLE_MODES.to_vec());
    assert_mode_selector_does_not_shrink(FAN_MODES.to_vec());
    assert_mode_selector_does_not_shrink(BOUNDARY_MODES.to_vec());
    assert_mode_selector_does_not_shrink(TIME_MODES.to_vec());
    assert_mode_selector_does_not_shrink(RAMP_MODES.to_vec());
}

fn assert_mode_selector_does_not_shrink<T>(modes: Vec<T>)
where
    T: Clone + std::fmt::Debug + 'static,
{
    let mut runner = TestRunner::deterministic();
    let strategy = prop::sample::select(modes).no_shrink();
    let mut tree = strategy.new_tree(&mut runner).expect("mode-selector tree");
    let before = format!("{:?}", tree.current());
    assert!(!tree.simplify(), "the mode selector simplified");
    assert!(!tree.complicate(), "the mode selector complicated");
    assert_eq!(format!("{:?}", tree.current()), before);
}
