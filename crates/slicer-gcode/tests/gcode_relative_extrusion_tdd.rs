//! TDD tests for Track B: use_relative_e_distances config key and G-code relative extrusion.

use slicer_gcode::{DefaultGCodeSerializer, GCodeSerializer};
use slicer_ir::{ExtrusionRole, GCodeCommand, GCodeIR, PrintMetadata, RetractMode};

// ---------------------------------------------------------------------------
// Helper: build a minimal GCodeIR with a sequence of extrusion moves.
//
// `e_values` are absolute E positions (as the emitter would produce them).
// All moves use X/Y/Z values that increment by 1.0 mm each step.
// ---------------------------------------------------------------------------

fn make_gcode_ir(e_values: &[f32]) -> GCodeIR {
    make_gcode_ir_with_mode(e_values, false)
}

/// `absolute_e_mode = false` matches `DefaultGCodeSerializer::new()` (M83);
/// `absolute_e_mode = true` matches `with_extrusion_mode(false)` (M82).
fn make_gcode_ir_with_mode(e_values: &[f32], absolute_e_mode: bool) -> GCodeIR {
    // The production emitter inserts `ExtrusionMode` at the head of the
    // command list â€” see `DefaultGCodeEmitter::emit` â€” so the serializer
    // only emits M82/M83 when it sees that command in the IR. Tests that
    // hit the serializer directly must construct that header themselves.
    let mut commands: Vec<GCodeCommand> = vec![GCodeCommand::ExtrusionMode {
        absolute: absolute_e_mode,
    }];
    for (i, &e) in e_values.iter().enumerate() {
        commands.push(GCodeCommand::Move {
            x: Some(i as f32 + 1.0),
            y: Some(2.0),
            z: Some(0.2),
            e: if e > 0.0 { Some(e) } else { None },
            f: Some(3000.0),
            role: ExtrusionRole::OuterWall,
        });
    }
    GCodeIR {
        commands,
        metadata: PrintMetadata {
            estimated_print_time_s: 0,
            filament_used_mm: vec![0.0],
            layer_count: 1,
            slicer_version: "test".to_string(),
        },
        ..Default::default()
    }
}

/// Parse G1 lines from serialized gcode and extract E token value (if present).
fn extract_e_values(gcode: &str) -> Vec<f64> {
    let mut result = Vec::new();
    for line in gcode.lines() {
        let line = line.trim();
        if !line.starts_with("G1") && !line.starts_with("G0") {
            continue;
        }
        for token in line.split_whitespace() {
            if token.starts_with('E') {
                if let Ok(v) = token.strip_prefix('E').unwrap_or("").parse::<f64>() {
                    result.push(v);
                }
            }
        }
    }
    result
}

/// Extract all G1/G0 lines from the serialized output.
fn extract_move_lines(gcode: &str) -> Vec<&str> {
    gcode
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with("G1") || l.starts_with("G0"))
        .collect()
}

/// Extract the XYZ/F tokens from a G1/G0 line (exclude E tokens).
fn xyzf_tokens(line: &str) -> Vec<&str> {
    line.split_whitespace()
        .filter(|tok| {
            let first = tok.chars().next().unwrap_or(' ');
            matches!(first, 'G' | 'X' | 'Y' | 'Z' | 'F')
        })
        .collect()
}

// ---------------------------------------------------------------------------
// AC-2: default mode emits M83, no M82
// ---------------------------------------------------------------------------

#[test]
fn default_is_relative_m83() {
    let ir = make_gcode_ir(&[0.1, 0.2, 0.35]);
    let serializer = DefaultGCodeSerializer::new();
    let output = serializer
        .serialize_gcode(&ir)
        .expect("serialization must succeed");

    // M83 must appear exactly once
    let m83_count = output.lines().filter(|l| l.trim() == "M83").count();
    assert_eq!(
        m83_count, 1,
        "M83 must appear exactly once in relative mode; found {m83_count}"
    );

    // M82 must be absent
    assert!(
        !output.lines().any(|l| l.trim() == "M82"),
        "M82 must not appear in relative mode"
    );
}

// ---------------------------------------------------------------------------
// AC-3: use_relative_e_distances=false emits M82, no M83
// ---------------------------------------------------------------------------

#[test]
fn absolute_mode_when_flag_false() {
    let inputs: [Vec<f32>; 2] = [vec![0.12345, 0.24690, 0.37035], vec![0.1, 0.2, 0.35]];
    for e_vals in &inputs {
        // Pair the IR's ExtrusionMode with the serializer's mode to model how
        // the emitter prepares input for the serializer: emitter writes
        // `ExtrusionMode { absolute: !relative }` matching the serializer flag.
        let ir = make_gcode_ir_with_mode(e_vals, true);
        let serializer = DefaultGCodeSerializer::with_extrusion_mode(false);
        let output = serializer
            .serialize_gcode(&ir)
            .expect("serialization must succeed");

        // M82 must appear exactly once
        let m82_count = output.lines().filter(|l| l.trim() == "M82").count();
        assert_eq!(
            m82_count, 1,
            "M82 must appear exactly once in absolute mode; found {m82_count} for {e_vals:?}"
        );

        // M83 must be absent
        assert!(
            !output.lines().any(|l| l.trim() == "M83"),
            "M83 must not appear in absolute mode for {e_vals:?}"
        );

        // E values must match the original IR values (absolute, 5 decimal places)
        let emitted_e = extract_e_values(&output);
        assert_eq!(
            emitted_e.len(),
            e_vals.len(),
            "must have same number of E tokens as moves with E"
        );
        for (emitted, &original) in emitted_e.iter().zip(e_vals.iter()) {
            let diff = (emitted - original as f64).abs();
            assert!(
                diff < 1e-4,
                "absolute E value {emitted} does not match IR value {original} (diff={diff})"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// AC-4: relative-mode E values are the successive differences of the absolute
// inputs
// ---------------------------------------------------------------------------

#[test]
fn e_values_are_per_move_deltas() {
    let inputs: [Vec<f32>; 2] = [
        vec![0.05, 0.12, 0.22, 0.35, 0.50],
        (1..=8).map(|i| i as f32 * 0.15).collect(),
    ];
    for e_vals in &inputs {
        let ir = make_gcode_ir(e_vals);
        let serializer = DefaultGCodeSerializer::new(); // relative mode
        let output = serializer
            .serialize_gcode(&ir)
            .expect("serialization must succeed");

        let emitted_e = extract_e_values(&output);
        assert_eq!(
            emitted_e.len(),
            e_vals.len(),
            "must have same number of E tokens as moves with E"
        );

        // The serializer prints E with five decimals, hence the 1e-5 bound.
        let mut previous = 0.0_f64;
        for (&emitted, &absolute) in emitted_e.iter().zip(e_vals.iter()) {
            let expected = absolute as f64 - previous;
            assert!(
                (emitted - expected).abs() < 1e-5,
                "relative-mode E {emitted} must equal the delta {expected} for {e_vals:?}; \
                 emitted={emitted_e:?}"
            );
            previous = absolute as f64;
        }
    }
}

// ---------------------------------------------------------------------------
// AC-5: X/Y/Z/F tokens are identical between relative and absolute modes
// ---------------------------------------------------------------------------

#[test]
fn xyzf_unchanged_across_modes() {
    let e_values = [0.1, 0.2, 0.35, 0.52];
    let ir = make_gcode_ir(&e_values);
    let rel_output = DefaultGCodeSerializer::with_extrusion_mode(true)
        .serialize_gcode(&ir)
        .expect("relative serialization must succeed");
    let abs_output = DefaultGCodeSerializer::with_extrusion_mode(false)
        .serialize_gcode(&ir)
        .expect("absolute serialization must succeed");

    let rel_lines = extract_move_lines(&rel_output);
    let abs_lines = extract_move_lines(&abs_output);

    assert_eq!(
        rel_lines.len(),
        e_values.len(),
        "one move line per input move: {rel_output}"
    );
    assert_eq!(
        rel_lines.len(),
        abs_lines.len(),
        "both modes must emit the same number of move lines"
    );

    for (rel_line, abs_line) in rel_lines.iter().zip(abs_lines.iter()) {
        let rel_xyzf: Vec<&str> = xyzf_tokens(rel_line);
        let abs_xyzf: Vec<&str> = xyzf_tokens(abs_line);
        assert_eq!(
            rel_xyzf, abs_xyzf,
            "X/Y/Z/F tokens must be identical between modes.\n  relative: {rel_line}\n  absolute: {abs_line}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-6: sum of relative E deltas matches absolute E within 1e-3 mm (per G92 block)
// ---------------------------------------------------------------------------

#[test]
fn delta_sum_matches_absolute_per_g92_block() {
    // Build IR with a G92 E0 reset in the middle
    let mut commands = Vec::new();

    // First block: E goes from 0 to 0.5
    let first_block: Vec<f32> = vec![0.05, 0.15, 0.30, 0.50];
    for (i, &e) in first_block.iter().enumerate() {
        commands.push(GCodeCommand::Move {
            x: Some(i as f32 + 1.0),
            y: Some(2.0),
            z: Some(0.2),
            e: Some(e),
            f: Some(3000.0),
            role: ExtrusionRole::OuterWall,
        });
    }

    // Reset extruder via G92 E0 (raw)
    commands.push(GCodeCommand::Raw {
        text: "G92 E0".to_string(),
    });

    // Second block: E continues from 0 (after reset) to 0.4
    let second_block: Vec<f32> = vec![0.10, 0.25, 0.40];
    for (i, &e) in second_block.iter().enumerate() {
        commands.push(GCodeCommand::Move {
            x: Some(i as f32 + 10.0),
            y: Some(5.0),
            z: Some(0.2),
            e: Some(e),
            f: Some(3000.0),
            role: ExtrusionRole::OuterWall,
        });
    }

    let ir = GCodeIR {
        commands,
        metadata: PrintMetadata {
            estimated_print_time_s: 0,
            filament_used_mm: vec![0.0],
            layer_count: 1,
            slicer_version: "test".to_string(),
        },
        ..Default::default()
    };

    let serializer = DefaultGCodeSerializer::new(); // relative mode
    let output = serializer
        .serialize_gcode(&ir)
        .expect("serialization must succeed");

    // Collect deltas for first block (before G92 E0)
    // and second block (after G92 E0) separately.
    let mut first_deltas: Vec<f64> = Vec::new();
    let mut second_deltas: Vec<f64> = Vec::new();
    let mut past_reset = false;

    for line in output.lines() {
        let line = line.trim();
        if line == "G92 E0" {
            past_reset = true;
            continue;
        }
        if !line.starts_with("G1") && !line.starts_with("G0") {
            continue;
        }
        for token in line.split_whitespace() {
            if token.starts_with('E') {
                if let Ok(v) = token.strip_prefix('E').unwrap_or("").parse::<f64>() {
                    if past_reset {
                        second_deltas.push(v);
                    } else {
                        first_deltas.push(v);
                    }
                }
            }
        }
    }

    // Sum of first-block deltas must equal final absolute E of first block (0.50)
    let first_sum: f64 = first_deltas.iter().sum();
    assert!(
        (first_sum - 0.50_f64).abs() < 1e-3,
        "first block: sum of deltas {first_sum:.5} must equal final absolute E 0.50 within 1e-3"
    );

    // Sum of second-block deltas must equal final absolute E of second block (0.40)
    let second_sum: f64 = second_deltas.iter().sum();
    assert!(
        (second_sum - 0.40_f64).abs() < 1e-3,
        "second block: sum of deltas {second_sum:.5} must equal final absolute E 0.40 within 1e-3"
    );
}

// ---------------------------------------------------------------------------
// Regression: absolute-mode Gcode retract/unretract emitted deltas and never
// maintained the E accumulator.
//
// Root cause: `DefaultGCodeSerializer::serialize_commands_chunk` took its
// `Retract`/`Unretract` absolute branch from the relative branch's text
// (`G1 E-<length>` / `G1 E<length>` with the retract length printed at four
// trimmed decimals) and updated `e_accumulator` only in relative mode; the
// absolute `Move` branch also never set the accumulator, and a `G92 E<value>`
// reset was honoured only in relative mode. The documented contract
// (`docs/02_ir_schemas.md` § Stream-level extrusion mode) is absolute E
// positions in both modes.
//
// Formerly failing input: M82 stream with Move e=2.0, Retract 0.5 mm at 40 mm/s,
// Unretract 0.5 mm at 40 mm/s, Move e=2.6, `G92 E0`, Retract 0.5, Unretract 0.5,
// Move e=0.1. Formerly emitted `G1 E-0.5 F40` / `G1 E0.5 F40` for both retract
// pairs (bare deltas, stale accumulator); the `G92 E0` had no effect in
// absolute mode, so the second retract pair repeated the same delta text.
// ---------------------------------------------------------------------------

#[test]
fn absolute_mode_gcode_retract_emits_updated_absolute_e_position() {
    let mut commands: Vec<GCodeCommand> = vec![GCodeCommand::ExtrusionMode { absolute: true }];
    let extrude = |x: f32, e: f32| GCodeCommand::Move {
        x: Some(x),
        y: Some(2.0),
        z: Some(0.2),
        e: Some(e),
        f: Some(3000.0),
        role: ExtrusionRole::OuterWall,
    };
    commands.push(extrude(1.0, 2.0));
    commands.push(GCodeCommand::Retract {
        length: 0.5,
        speed: 40.0,
        mode: RetractMode::Gcode,
    });
    commands.push(GCodeCommand::Unretract {
        length: 0.5,
        speed: 40.0,
        mode: RetractMode::Gcode,
    });
    commands.push(extrude(2.0, 2.6));
    commands.push(GCodeCommand::Raw {
        text: "G92 E0".to_string(),
    });
    commands.push(GCodeCommand::Retract {
        length: 0.5,
        speed: 40.0,
        mode: RetractMode::Gcode,
    });
    commands.push(GCodeCommand::Unretract {
        length: 0.5,
        speed: 40.0,
        mode: RetractMode::Gcode,
    });
    commands.push(extrude(3.0, 0.1));

    let ir = GCodeIR {
        commands,
        metadata: PrintMetadata {
            filament_used_mm: vec![0.0],
            layer_count: 1,
            slicer_version: "regression".to_string(),
            ..Default::default()
        },
        ..Default::default()
    };
    let output = DefaultGCodeSerializer::with_extrusion_mode(false)
        .serialize_gcode(&ir)
        .expect("absolute-mode serialization must succeed");

    for expected in [
        "G1 X1 Y2 Z0.2 E2.00000 F3000",
        "G1 E1.50000 F40",
        "G1 E2.00000 F40",
        "G1 X2 Y2 Z0.2 E2.60000 F3000",
        "G92 E0",
        "G1 E-0.50000 F40",
        "G1 E0.00000 F40",
        "G1 X3 Y2 Z0.2 E0.10000 F3000",
    ] {
        assert!(
            output.lines().any(|line| line == expected),
            "absolute mode must emit `{expected}`; output:\n{output}"
        );
    }
    for former_delta in ["G1 E-0.5 F40", "G1 E0.5 F40", "G1 E2.1 F40"] {
        assert!(
            !output.lines().any(|line| line == former_delta),
            "the former delta/stale-accumulator output `{former_delta}` must not appear; output:\n{output}"
        );
    }
}
