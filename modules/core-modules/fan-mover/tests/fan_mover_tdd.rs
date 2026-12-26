// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/FanMover.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Packet 62: canonical `FanMover` parity tests (AC-14..AC-16, AC-N1).
#![allow(missing_docs)]

use std::collections::HashMap;

use fan_mover::FanMover;
use slicer_ir::{ConfigValue, ConfigView};
use slicer_sdk::traits::PostpassModule;

fn config(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = HashMap::from([
        ("fan_speedup_time".to_string(), ConfigValue::Float(0.0)),
        ("fan_speedup_overhangs".to_string(), ConfigValue::Bool(true)),
        ("fan_kickstart".to_string(), ConfigValue::Float(0.0)),
        ("part_cooling_fan_min_pwm".to_string(), ConfigValue::Int(0)),
    ]);
    for (key, value) in pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn run(pairs: &[(&str, ConfigValue)], text: &str) -> String {
    let cfg = config(pairs);
    let module = FanMover::from_config(&cfg).expect("config must be valid");
    module
        .run_text_postprocess(text, &cfg)
        .expect("run_text_postprocess must succeed")
}

fn lines(text: &str) -> Vec<&str> {
    text.lines().collect()
}

// ---------------------------------------------------------------------------
// AC-14 disabled returns input verbatim
// ---------------------------------------------------------------------------

#[test]
fn disabled_returns_input_verbatim() {
    let text = ";LAYER_CHANGE\n;Z:0.2\n;TYPE:Outer wall\nG1 X1 E1\nM106 S255\n;LAYER_CHANGE\n;Z:0.4\n;TYPE:Inner wall\nG1 X2 E2\nM106 S255\n;LAYER_CHANGE\n;Z:0.6\n;TYPE:Top surface\nG1 X3 E3\nM106 S0\n";
    let output = run(&[], text);
    assert_eq!(
        output, text,
        "defaults (speedup 0, kickstart 0) must be a no-op"
    );
}

// ---------------------------------------------------------------------------
// AC-15 speed-up, split, layer boundary and decreases
// ---------------------------------------------------------------------------

fn speedup_text() -> String {
    ";LAYER_CHANGE\nG1 F600\nG1 X10 E1\nG1 X20 E2\nM106 S255\n".to_string()
}

#[test]
fn speedup_moves_and_splits_g1() {
    // fan_speedup_time=1.0: G1 X10 and G1 X20 are 1 s each (F600 = 10 mm/s).
    // The delay is 1 s, so M106 S255 moves from after G1 X20 to the boundary
    // after G1 X10 (canonical `FanMover::_process_gcode_line` delayed branch).
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        &speedup_text(),
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            "G1 F600",
            "G1 X10 E1",
            "M106 S255",
            "G1 X20 E2",
        ],
        "M106 must land between the two G1 lines"
    );

    // fan_speedup_time=0.5: delay 0.5 s into the 1 s G1 X20 line -> split at
    // percent 0.5, X=10+10*.5=15.000, absolute E=1+1*.5=1.50000.
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(0.5)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        &speedup_text(),
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            "G1 F600",
            "G1 X10 E1",
            "G1 X15.000 E1.50000",
            "M106 S255",
            "G1 X20 E2",
        ],
        "the second G1 must split around the moved fan command"
    );

    // Negative fan_speedup_time uses abs (sign ignored): same as +1.0.
    let output_negative = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(-1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        &speedup_text(),
    );
    let output_positive = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        &speedup_text(),
    );
    assert_eq!(output_negative, output_positive);

    // Increases cross no ;LAYER_CHANGE: a fan command near the end of layer 1
    // stays inside layer 1's chunk (each chunk flushes).
    let two_layers = ";LAYER_CHANGE\nG1 F600\nG1 X10 E1\nG1 X20 E2\nM106 S255\n;LAYER_CHANGE\nG1 F600\nG1 X30 E3\nM106 S255\n";
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(10.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        two_layers,
    );
    let first_layer_change = output.find(";LAYER_CHANGE").unwrap();
    let second_layer_change = output[first_layer_change + 1..]
        .find(";LAYER_CHANGE")
        .map(|p| p + first_layer_change + 1)
        .unwrap();
    let first_m106 = output.find("M106 S255").unwrap();
    assert!(
        first_m106 < second_layer_change,
        "the layer-1 fan increase must not cross ;LAYER_CHANGE: {output}"
    );

    // Decreases are never moved: a decrease stays after the move that follows
    // it? Canonical only delays `back_buffer_fan_speed < fan_speed`; M107 is a
    // decrease and is emitted in order without being pulled earlier.
    let decrease = ";LAYER_CHANGE\nG1 F600\nM106 S255\nG1 X10 E1\nG1 X20 E2\nM107\n";
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(false)),
        ],
        decrease,
    );
    let m107_index = output.find("M107").unwrap();
    let last_g1 = output.rfind("G1 X20 E2").unwrap();
    assert!(
        m107_index > last_g1,
        "M107 (decrease) must stay after G1 X20, not move earlier: {output}"
    );
}

// ---------------------------------------------------------------------------
// AC-16 overhangs-only, kickstart and PWM floor
// ---------------------------------------------------------------------------

#[test]
fn overhangs_only_and_kickstart() {
    // fan_speedup_overhangs = true: inside ;TYPE:Outer wall the command stays
    // after the moves; inside ;TYPE:Overhang wall it moves to the boundary.
    let outer = ";LAYER_CHANGE\n;TYPE:Outer wall\nG1 F600\nG1 X10 E1\nG1 X20 E2\nM106 S255\n";
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(true)),
        ],
        outer,
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            ";TYPE:Outer wall",
            "G1 F600",
            "G1 X10 E1",
            "G1 X20 E2",
            "M106 S255",
        ],
        "an Outer wall fan increase must not be moved"
    );

    let overhang = ";LAYER_CHANGE\n;TYPE:Overhang wall\nG1 F600\nG1 X10 E1\nG1 X20 E2\nM106 S255\n";
    let output = run(
        &[
            ("fan_speedup_time", ConfigValue::Float(1.0)),
            ("fan_speedup_overhangs", ConfigValue::Bool(true)),
        ],
        overhang,
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            ";TYPE:Overhang wall",
            "G1 F600",
            "G1 X10 E1",
            "M106 S255",
            "G1 X20 E2",
        ],
        "an Overhang wall fan increase moves to the boundary"
    );

    // fan_kickstart = 0.5 with an increase from 0 to 50% (M106 S128:
    // canonical `100 * S / 255` truncated to int16 = 50 %), no speed-up.
    // Kickstart duration = 0.5 * 50 / 100 = 0.25 s. Canonical `FanMover`
    // (`GCode/FanMover.cpp`: `m_current_kickstart.raw = line.raw()`) copies
    // the original target line verbatim into the buffer, so the target stays
    // M106 S128 and lands 0.25 s into the 1 s G1 X10 E1 line -> split at 25 %:
    // X2.500, E0.25000.
    let kickstart_text = ";LAYER_CHANGE\n;TYPE:Outer wall\nG1 F600\nM106 S128\nG1 X10 E1\n";
    let output = run(
        &[("fan_kickstart", ConfigValue::Float(0.5))],
        kickstart_text,
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            ";TYPE:Outer wall",
            "G1 F600",
            "M106 S255",
            "G1 X2.500 E0.25000",
            "M106 S128",
            "G1 X10 E1",
        ],
        "kickstart emits M106 S255 then the original target line 0.25 s later"
    );

    // part_cooling_fan_min_pwm = 60: the kickstart max `_set_fan(100)` is
    // already S255, and canonical copies the target line verbatim rather than
    // rewriting it through `_set_fan`, so the target stays M106 S128 (live
    // OrcaSlicer 2.5.1 differential confirms an M106 S99 target is preserved).
    let output = run(
        &[
            ("fan_kickstart", ConfigValue::Float(0.5)),
            ("part_cooling_fan_min_pwm", ConfigValue::Int(60)),
        ],
        kickstart_text,
    );
    assert_eq!(
        lines(&output),
        vec![
            ";LAYER_CHANGE",
            ";TYPE:Outer wall",
            "G1 F600",
            "M106 S255",
            "G1 X2.500 E0.25000",
            "M106 S128",
            "G1 X10 E1",
        ],
        "min PWM floor leaves the verbatim kickstart target unchanged: {output}"
    );
}

// ---------------------------------------------------------------------------
// AC-N1 wrong key types
// ---------------------------------------------------------------------------

#[test]
fn rejects_wrong_key_types() {
    let cfg = config(&[("fan_kickstart", ConfigValue::String("x".to_string()))]);
    assert!(
        FanMover::from_config(&cfg).is_err(),
        "fan_kickstart = String(\"x\") must be rejected"
    );
}
