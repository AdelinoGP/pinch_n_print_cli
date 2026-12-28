// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/PressureEqualizer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Packet 36: canonical `PressureEqualizer` parity tests (AC-2..AC-5, AC-N1).
//!
//! Every expected value below is hand-derived from `PressureEqualizer.cpp`
//! (function names in the comments), never captured from this implementation:
//!
//! - `rate = F * dE / dist_xyz` (canonical
//!   `PressureEqualizer::process_line`'s `m_filament_crossections[...] * F *
//!   sqrt(dE^2 / len2)`, with the cross-section cancelled).
//! - `slope_mm3_per_min2 = slope * 60 * 60`
//!   (`PressureEqualizer::PressureEqualizer`).
//! - `rate_start = sqrt(rate_end^2 + 2 * rate * dist_xyz * slope / feedrate)`
//!   (`PressureEqualizer::adjust_volumetric_rate`).
//! - `feedrate * 0.5 * (rate_start + rate_end) / rate`, floored at 0.05, then
//!   `max(60, round(f / 60) * 60)` (`volumetric_correction_avg` +
//!   `PressureEqualizer::push_line_to_output`).
#![allow(missing_docs)]

use std::collections::HashMap;

use pressure_equalizer::PressureEqualizer;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand, RetractMode};
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;

const SLOPE: &str = "max_volumetric_extrusion_rate_slope";
const SEGMENT: &str = "max_volumetric_extrusion_rate_slope_segment_length";
const EXTERNAL_ONLY: &str = "extrusion_rate_smoothing_external_perimeter_only";

fn config(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = HashMap::from([
        (SLOPE.to_string(), ConfigValue::Float(0.0)),
        (SEGMENT.to_string(), ConfigValue::Float(3.0)),
        (EXTERNAL_ONLY.to_string(), ConfigValue::Bool(false)),
    ]);
    for (key, value) in pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn run_with(pairs: &[(&str, ConfigValue)], commands: &[GCodeCommand]) -> Vec<GCodeCommand> {
    let cfg = config(pairs);
    let module = PressureEqualizer::from_config(&cfg).expect("config must be valid");
    let mut builder = GcodeOutputBuilder::new();
    module
        .run_gcode_postprocess(commands, &mut builder, &cfg)
        .expect("run_gcode_postprocess must succeed");
    builder
        .commands()
        .iter()
        .map(|command| match command {
            GcodeOutputCommand::Command(command) => command.clone(),
            other => panic!("the equalizer must never emit a builder action: {other:?}"),
        })
        .collect()
}

/// One emitted `Move`'s `(e, f, role)` triple.
fn moves(commands: &[GCodeCommand]) -> Vec<(Option<f32>, Option<f32>, ExtrusionRole)> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Move { e, f, role, .. } => Some((*e, *f, role.clone())),
            _ => None,
        })
        .collect()
}

/// Only the extruding moves (travels carry `ExtrusionRole::Custom("Travel")`).
fn extrusions(commands: &[GCodeCommand]) -> Vec<(Option<f32>, Option<f32>, ExtrusionRole)> {
    moves(commands)
        .into_iter()
        .filter(|(_, _, role)| role != &ExtrusionRole::Custom("Travel".to_string()))
        .collect()
}

fn non_moves(commands: &[GCodeCommand]) -> Vec<GCodeCommand> {
    commands
        .iter()
        .filter(|command| !matches!(command, GCodeCommand::Move { .. }))
        .cloned()
        .collect()
}

/// Total deposited filament in mm: `Move.e` is an absolute E position, so this
/// sums the deltas from the origin.
fn total_extrusion(commands: &[GCodeCommand]) -> f64 {
    let mut previous = 0.0f64;
    let mut total = 0.0f64;
    for command in commands {
        if let GCodeCommand::Move { e: Some(e), .. } = command {
            total += f64::from(*e) - previous;
            previous = f64::from(*e);
        }
    }
    total
}

fn extrude(x: f32, e: f32, f: f32, role: ExtrusionRole, z: f32) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(0.0),
        z: Some(z),
        e: Some(e),
        f: Some(f),
        role,
    }
}

/// The AC-3 fixture: two fast `OuterWall` moves (300 mm³/min each) followed by
/// two slow `SparseInfill` moves (60.0002 mm³/min each), wrapped in the
/// non-kinematic baggage the skip list must leave alone.
///
/// `header` is `M82` or `M83` so both serialization modes can be exercised: the
/// IR's `Move.e` is an absolute position in either mode, so the equalizer must
/// reach the same answer for both.
fn transition_stream(header: &str) -> Vec<GCodeCommand> {
    vec![
        GCodeCommand::Raw {
            text: header.to_string(),
        },
        GCodeCommand::Retract {
            length: 0.8,
            speed: 2700.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::Move {
            x: Some(0.0),
            y: Some(0.0),
            z: Some(0.2),
            e: None,
            f: Some(3000.0),
            role: ExtrusionRole::Custom("Travel".to_string()),
        },
        GCodeCommand::Comment {
            text: "LAYER_CHANGE".to_string(),
        },
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(21.0, 2.1, 600.0, ExtrusionRole::SparseInfill, 0.2),
        extrude(22.0, 2.2, 600.0, ExtrusionRole::SparseInfill, 0.2),
        GCodeCommand::FanSpeed { value: 255 },
        GCodeCommand::Unretract {
            length: 0.8,
            speed: 2700.0,
            mode: RetractMode::Gcode,
        },
    ]
}

// ---------------------------------------------------------------------------
// AC-2: the disabled stage is an identity
// ---------------------------------------------------------------------------

#[test]
fn default_and_zero_slope_are_identity() {
    let input = transition_stream("M83");

    for pairs in [
        vec![],
        vec![
            (SLOPE, ConfigValue::Float(0.0)),
            (SEGMENT, ConfigValue::Float(1.0)),
            (EXTERNAL_ONLY, ConfigValue::Bool(true)),
        ],
    ] {
        let output = run_with(&pairs, &input);
        assert_eq!(
            output.len(),
            input.len(),
            "a disabled equalizer must not add or drop commands"
        );
        for (before, after) in input.iter().zip(output.iter()) {
            assert_eq!(
                after, before,
                "the disabled stage must re-emit every command verbatim"
            );
        }
        assert_eq!(moves(&output), moves(&input), "F and E must be untouched");
    }
}

// ---------------------------------------------------------------------------
// AC-3: slope-limited transition retiming
// ---------------------------------------------------------------------------

#[test]
fn slope_limit_retimes_transition() {
    let input = transition_stream("M83");
    let output = run_with(&[(SLOPE, ConfigValue::Float(5.0))], &input);

    // Two `;_EXTRUDE_SET_SPEED` blocks of four 2.5 mm / 5 mm / 7.5 mm / 10 mm
    // segments, then the two untouched SparseInfill moves.
    assert_eq!(
        extrusions(&output),
        vec![
            (Some(0.25), Some(2640.0), ExtrusionRole::OuterWall),
            (Some(0.5), Some(2460.0), ExtrusionRole::OuterWall),
            (Some(0.75), Some(2280.0), ExtrusionRole::OuterWall),
            (Some(1.0), Some(1980.0), ExtrusionRole::OuterWall),
            (Some(1.25), Some(1800.0), ExtrusionRole::OuterWall),
            (Some(1.5), Some(1440.0), ExtrusionRole::OuterWall),
            (Some(1.75), Some(1140.0), ExtrusionRole::OuterWall),
            (Some(2.0), Some(600.0), ExtrusionRole::OuterWall),
            (Some(2.1), Some(600.0), ExtrusionRole::SparseInfill),
            (Some(2.2), Some(600.0), ExtrusionRole::SparseInfill),
        ],
        "F must ramp 3000 → 1980 → 600 across the four-segment splits"
    );
    assert_eq!(
        moves(&output)[0],
        (
            None,
            Some(3000.0),
            ExtrusionRole::Custom("Travel".to_string())
        ),
        "the travel move's F is untouched"
    );

    // Travels, retracts, unretracts, fan, comments and mode headers survive
    // byte-for-byte and in order.
    assert_eq!(
        non_moves(&output),
        non_moves(&input),
        "the equalizer may only touch extrusion moves"
    );

    // Total E is conserved: every split interpolates the same absolute E.
    let before = total_extrusion(&input);
    let after = total_extrusion(&output);
    assert!(
        (before - after).abs() < 1e-5,
        "total E must be conserved: {before} mm in, {after} mm out"
    );

    // `M82` (absolute) and `M83` (relative) headers must not change the result.
    let absolute = run_with(
        &[(SLOPE, ConfigValue::Float(5.0))],
        &transition_stream("M82"),
    );
    assert_eq!(
        moves(&absolute),
        moves(&output),
        "Move.e is absolute in the IR, so both serialization modes agree"
    );
    assert_eq!(
        non_moves(&absolute)[0],
        GCodeCommand::Raw {
            text: "M82".to_string()
        },
        "the mode header itself is passed through unchanged"
    );
}

// ---------------------------------------------------------------------------
// AC-4: canonical skip list and the external-perimeter-only gate
// ---------------------------------------------------------------------------

#[test]
fn skip_list_and_external_only_gate() {
    // With the gate off, `BridgeInfill` and `Ironing` are still never retimed
    // (canonical `adjust_volumetric_rate`'s role skip list, plus the ironing
    // slope zeroed in the constructor).
    let bridge_stream = vec![
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(21.0, 2.1, 600.0, ExtrusionRole::BridgeInfill, 0.2),
        extrude(22.0, 2.2, 600.0, ExtrusionRole::Ironing, 0.2),
    ];
    let output = run_with(&[(SLOPE, ConfigValue::Float(5.0))], &bridge_stream);
    assert!(
        moves(&output)
            .iter()
            .any(|(_, f, role)| role == &ExtrusionRole::OuterWall && *f != Some(3000.0)),
        "the OuterWall moves before the bridge must be retimed: {:?}",
        moves(&output)
    );
    let bridge_moves: Vec<_> = moves(&output)
        .into_iter()
        .filter(|(_, _, role)| matches!(role, ExtrusionRole::BridgeInfill | ExtrusionRole::Ironing))
        .collect();
    assert_eq!(
        bridge_moves,
        vec![
            (Some(2.1), Some(600.0), ExtrusionRole::BridgeInfill),
            (Some(2.2), Some(600.0), ExtrusionRole::Ironing),
        ],
        "bridge and ironing keep their original F and E"
    );

    // With the gate on, only `OuterWall` may be retimed.
    let wall_stream = vec![
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(21.0, 2.1, 600.0, ExtrusionRole::InnerWall, 0.2),
        extrude(22.0, 2.2, 600.0, ExtrusionRole::SparseInfill, 0.2),
    ];
    let gated = run_with(
        &[
            (SLOPE, ConfigValue::Float(5.0)),
            (EXTERNAL_ONLY, ConfigValue::Bool(true)),
        ],
        &wall_stream,
    );
    let outer: Vec<_> = moves(&gated)
        .into_iter()
        .filter(|(_, _, role)| role == &ExtrusionRole::OuterWall)
        .collect();
    assert!(
        outer.iter().any(|(_, f, _)| *f != Some(3000.0)),
        "OuterWall transitions stay retimed under the gate: {outer:?}"
    );
    let gated_moves = moves(&gated);
    let inner: Vec<_> = gated_moves
        .iter()
        .filter(|(_, _, role)| {
            matches!(role, ExtrusionRole::InnerWall | ExtrusionRole::SparseInfill)
        })
        .cloned()
        .collect();
    assert_eq!(
        inner,
        vec![
            (Some(2.1), Some(600.0), ExtrusionRole::InnerWall),
            (Some(2.2), Some(600.0), ExtrusionRole::SparseInfill),
        ],
        "non-perimeter roles are untouched and unsplit under the gate"
    );

    // Negative control: put the `InnerWall` move *before* the slow successor, so
    // the backward pass would retime it if the gate were inert.
    let control_stream = vec![
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::InnerWall, 0.2),
        extrude(21.0, 2.1, 600.0, ExtrusionRole::InnerWall, 0.2),
        extrude(22.0, 2.2, 600.0, ExtrusionRole::SparseInfill, 0.2),
    ];
    let control_gated = moves(&run_with(
        &[
            (SLOPE, ConfigValue::Float(5.0)),
            (EXTERNAL_ONLY, ConfigValue::Bool(true)),
        ],
        &control_stream,
    ));
    assert_eq!(
        control_gated,
        vec![
            (Some(1.0), Some(3000.0), ExtrusionRole::OuterWall),
            (Some(2.0), Some(3000.0), ExtrusionRole::InnerWall),
            (Some(2.1), Some(600.0), ExtrusionRole::InnerWall),
            (Some(2.2), Some(600.0), ExtrusionRole::SparseInfill),
        ],
        "the gate leaves every non-OuterWall move exactly as emitted"
    );
    let control_ungated = moves(&run_with(
        &[(SLOPE, ConfigValue::Float(5.0))],
        &control_stream,
    ));
    assert!(
        control_ungated
            .iter()
            .any(|(_, f, role)| role == &ExtrusionRole::InnerWall && *f != Some(3000.0)),
        "negative control: without the gate the InnerWall predecessor is retimed: {control_ungated:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-5: segment-length sensitivity and the trivial-delta floor
// ---------------------------------------------------------------------------

#[test]
fn segment_length_and_trivial_floor() {
    let input = transition_stream("M83");

    let coarse = run_with(
        &[
            (SLOPE, ConfigValue::Float(5.0)),
            (SEGMENT, ConfigValue::Float(5.0)),
        ],
        &input,
    );
    let fine = run_with(
        &[
            (SLOPE, ConfigValue::Float(5.0)),
            (SEGMENT, ConfigValue::Float(1.0)),
        ],
        &input,
    );

    // A 10 mm move becomes ceil(10 / 5) = 2 segments at 5 mm, and 10 segments
    // at 1 mm (canonical `nSegments = ceil(l / m_max_segment_length)`).
    assert_eq!(
        extrusions(&coarse).len(),
        2 + 2 + 1 + 1,
        "coarse segment length splits each 10 mm move into two"
    );
    assert_eq!(
        extrusions(&fine).len(),
        10 + 10 + 1 + 1,
        "fine segment length splits each 10 mm move into ten"
    );
    assert!(
        extrusions(&fine).len() > extrusions(&coarse).len(),
        "a shorter segment length must emit strictly more moves"
    );
    for (label, commands) in [("coarse", &coarse), ("fine", &fine)] {
        let before = total_extrusion(&input);
        let after = total_extrusion(commands);
        assert!(
            (before - after).abs() < 1e-5,
            "{label}: total E must be conserved ({before} vs {after})"
        );
    }

    // A transition of 8.0 mm³/min is below `NON_TRIVIAL_RATE_DELTA` (10), so the
    // move is retimed in place instead of split:
    //   M2 rate 3000 * 1.0 / 10 = 300 mm³/min
    //   M3 rate 2920 * 0.1 / 1  = 292 mm³/min  → delta 8 < 10
    //   F = 3000 * 0.5 * (300 + 292) / 300 = 2960  → max(60, round(2960/60)*60)
    //     = round(49.333) * 60 = 49 * 60 = 2940
    let trivial = vec![
        extrude(10.0, 1.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(20.0, 2.0, 3000.0, ExtrusionRole::OuterWall, 0.2),
        extrude(21.0, 2.1, 2920.0, ExtrusionRole::SparseInfill, 0.2),
        extrude(22.0, 2.2, 2920.0, ExtrusionRole::SparseInfill, 0.2),
    ];
    let floored = run_with(&[(SLOPE, ConfigValue::Float(5.0))], &trivial);
    assert_eq!(
        moves(&floored),
        vec![
            (Some(1.0), Some(3000.0), ExtrusionRole::OuterWall),
            (Some(2.0), Some(2940.0), ExtrusionRole::OuterWall),
            (Some(2.1), Some(2920.0), ExtrusionRole::SparseInfill),
            (Some(2.2), Some(2920.0), ExtrusionRole::SparseInfill),
        ],
        "a sub-threshold delta retimes one move in place (count unchanged)"
    );
}

// ---------------------------------------------------------------------------
// AC-N1: bounds and type rejection
// ---------------------------------------------------------------------------

#[test]
fn rejects_out_of_range_and_bad_types() {
    let rejects = |pairs: &[(&str, ConfigValue)]| {
        let cfg = config(pairs);
        assert!(
            PressureEqualizer::from_config(&cfg).is_err(),
            "{pairs:?} must be rejected"
        );
    };

    rejects(&[(SLOPE, ConfigValue::Float(-1.0))]);
    rejects(&[(SEGMENT, ConfigValue::Float(0.4))]);
    rejects(&[(SEGMENT, ConfigValue::Float(5.1))]);
    rejects(&[(EXTERNAL_ONLY, ConfigValue::String("yes".to_string()))]);

    // The exact bounds are accepted.
    for segment in [0.5, 3.0, 5.0] {
        let cfg = config(&[
            (SLOPE, ConfigValue::Float(0.0)),
            (SEGMENT, ConfigValue::Float(segment)),
        ]);
        assert!(
            PressureEqualizer::from_config(&cfg).is_ok(),
            "segment length {segment} is within the canonical 0.5..=5.0 bounds"
        );
    }
}
