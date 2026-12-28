//! RED tests for the five supported G-code flavor dialects.
//!
//! The expected command forms follow canonical `GCodeWriter.cpp` functions:
//! `set_temperature`, `set_acceleration_internal`, `set_jerk_xy`,
//! `set_junction_deviation`, `set_pressure_advance`, and
//! `supports_separate_travel_acceleration`.

use slicer_gcode::GcodeFlavor;
use slicer_ir::resolved_config::PowerLossRecoveryMode;
use std::sync::{Mutex, OnceLock};

struct CapturingLogger(Mutex<Vec<(log::Level, String)>>);

static CAPTURED: OnceLock<CapturingLogger> = OnceLock::new();

impl log::Log for CapturingLogger {
    fn enabled(&self, _: &log::Metadata<'_>) -> bool {
        true
    }

    fn log(&self, record: &log::Record<'_>) {
        self.0
            .lock()
            .unwrap()
            .push((record.level(), format!("{}", record.args())));
    }

    fn flush(&self) {}
}

fn install_capture() -> &'static CapturingLogger {
    let logger = CAPTURED.get_or_init(|| CapturingLogger(Mutex::new(Vec::new())));
    let _ = log::set_logger(logger);
    log::set_max_level(log::LevelFilter::Trace);
    logger
}

#[test]
fn flavor_parses_five_config_strings() {
    assert_eq!(GcodeFlavor::from_config_str("marlin"), GcodeFlavor::Marlin);
    assert_eq!(
        GcodeFlavor::from_config_str("marlin2"),
        GcodeFlavor::Marlin2
    );
    assert_eq!(
        GcodeFlavor::from_config_str("klipper"),
        GcodeFlavor::Klipper
    );
    assert_eq!(
        GcodeFlavor::from_config_str("reprapfirmware"),
        GcodeFlavor::RepRapFirmware
    );
    assert_eq!(
        GcodeFlavor::from_config_str("repetier"),
        GcodeFlavor::Repetier
    );
    assert_eq!(GcodeFlavor::default(), GcodeFlavor::Marlin);
}

/// Mirrors canonical `GCodeWriter.cpp::set_temperature`, including RRF's
/// separate wait-for-all command.
#[test]
fn rrf_temperature_uses_g10_and_m116() {
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_temperature(0, 210.5, false),
        "G10 P0 S210.5\n"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_temperature(0, 210.5, true),
        "G10 P0 S210.5\nM116\n"
    );

    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::Klipper,
        GcodeFlavor::Repetier,
    ] {
        assert_eq!(flavor.set_temperature(0, 210.5, false), "M104 T0 S210.5\n");
        assert_eq!(flavor.set_temperature(0, 210.5, true), "M109 T0 S210.5\n");
    }
}

/// Mirrors canonical `GCodeWriter.cpp::set_acceleration_internal`.
#[test]
fn acceleration_dialect_per_flavor() {
    assert_eq!(
        GcodeFlavor::Marlin.set_acceleration(1000, None),
        "M204 S1000\n"
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_acceleration(1000, None),
        "M204 P1000\n"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_acceleration(1000, None),
        "M204 P1000\n"
    );
    assert_eq!(
        GcodeFlavor::Repetier.set_acceleration(1000, None),
        "M201 X1000 Y1000\n"
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_acceleration(1000, None),
        "SET_VELOCITY_LIMIT ACCEL=1000\n"
    );
    // Klipper `ACCEL_TO_DECEL` uses canonical unsigned integer division
    // (`accel * factor / 100`), matching `GCodeWriter::set_acceleration_internal`.
    assert_eq!(
        GcodeFlavor::Klipper.set_acceleration(1000, Some(50)),
        "SET_VELOCITY_LIMIT ACCEL=1000 ACCEL_TO_DECEL=500\n"
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_acceleration(301, Some(50)),
        "SET_VELOCITY_LIMIT ACCEL=301 ACCEL_TO_DECEL=150\n",
        "301 * 50 / 100 truncates to 150"
    );
    // The factor is a Klipper-only concern; other flavors ignore it.
    assert_eq!(
        GcodeFlavor::Marlin2.set_acceleration(1000, Some(50)),
        "M204 P1000\n"
    );
    assert_eq!(
        GcodeFlavor::Marlin.set_acceleration(1000, Some(50)),
        "M204 S1000\n"
    );
    assert_eq!(
        GcodeFlavor::Repetier.set_acceleration(1000, Some(50)),
        "M201 X1000 Y1000\n"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_acceleration(1000, Some(50)),
        "M204 P1000\n"
    );
}

/// Mirrors canonical `GCodeWriter.cpp::set_accel_and_jerk`: one combined
/// Klipper `SET_VELOCITY_LIMIT` line, updating only the dedup state it writes,
/// with `None` when nothing changed or on a non-Klipper flavor.
#[test]
fn klipper_combined_accel_and_jerk_dedup_and_rounding() {
    let flavor = GcodeFlavor::Klipper;
    let mut last_accel = 0u32;
    let mut last_jerk = 0.0f32;

    assert_eq!(
        flavor.set_accel_and_jerk(500, 9.0, Some(50), &mut last_accel, &mut last_jerk),
        Some(
            "SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250 SQUARE_CORNER_VELOCITY=9\n"
                .to_string()
        )
    );
    assert_eq!((last_accel, last_jerk), (500, 9.0));

    // Same accel and jerk: nothing changed, no command, state untouched.
    assert_eq!(
        flavor.set_accel_and_jerk(500, 9.0, Some(50), &mut last_accel, &mut last_jerk),
        None
    );
    assert_eq!((last_accel, last_jerk), (500, 9.0));

    // `enable = false` is represented by `None`: suffix omitted.
    assert_eq!(
        flavor.set_accel_and_jerk(301, 9.0, None, &mut last_accel, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT ACCEL=301\n".to_string()),
        "disabled accel_to_decel must omit ACCEL_TO_DECEL; jerk is unchanged"
    );
    assert_eq!((last_accel, last_jerk), (301, 9.0));

    // Integer division: 301 * 50 / 100 = 150.
    let mut last_accel = 0u32;
    let mut last_jerk = 0.0f32;
    assert_eq!(
        flavor.set_accel_and_jerk(301, 0.0, Some(50), &mut last_accel, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT ACCEL=301 ACCEL_TO_DECEL=150\n".to_string())
    );

    // Jerk-only change keeps last_accel unchanged.
    let mut last_accel = 500u32;
    let mut last_jerk = 0.0f32;
    assert_eq!(
        flavor.set_accel_and_jerk(500, 9.5, Some(50), &mut last_accel, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=9.5\n".to_string())
    );
    assert_eq!((last_accel, last_jerk), (500, 9.5));

    // Jerk at or below 0.01 is not emitted; with unchanged accel it is `None`.
    let mut last_accel = 500u32;
    let mut last_jerk = 0.0f32;
    assert_eq!(
        flavor.set_accel_and_jerk(500, 0.01, Some(50), &mut last_accel, &mut last_jerk),
        None
    );
    assert_eq!(last_accel, 500);
    assert_eq!(last_jerk, 0.0);

    // Only Klipper supports the combined command.
    for other in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let mut accel = 0u32;
        let mut jerk = 0.0f32;
        assert_eq!(
            other.set_accel_and_jerk(500, 9.0, Some(50), &mut accel, &mut jerk),
            None,
            "{other:?} must not emit the Klipper combined command"
        );
        assert_eq!((accel, jerk), (0, 0.0));
    }
}

/// Mirrors canonical `GCodeWriter.cpp::supports_separate_travel_acceleration`
/// and the travel branch of `set_acceleration_internal`.
#[test]
fn travel_acceleration_capability_matrix() {
    assert!(GcodeFlavor::Repetier.supports_separate_travel_acceleration());
    assert!(GcodeFlavor::Marlin2.supports_separate_travel_acceleration());
    assert!(GcodeFlavor::RepRapFirmware.supports_separate_travel_acceleration());
    assert!(!GcodeFlavor::Marlin.supports_separate_travel_acceleration());
    assert!(!GcodeFlavor::Klipper.supports_separate_travel_acceleration());

    assert_eq!(
        GcodeFlavor::Repetier.set_travel_acceleration(2000),
        Some("M202 X2000 Y2000\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_travel_acceleration(2000),
        Some("M204 T2000\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_travel_acceleration(2000),
        Some("M204 T2000\n".to_string())
    );
    assert_eq!(GcodeFlavor::Marlin.set_travel_acceleration(2000), None);
    assert_eq!(GcodeFlavor::Klipper.set_travel_acceleration(2000), None);
}

/// Mirrors canonical `GCodeWriter.cpp::set_jerk_xy`: standard floating-point
/// formatting (no integer truncation), `< 0.01` and near-duplicate suppression
/// through the shared `last_jerk` writer state, and X/Y machine-max clamping.
#[test]
fn jerk_xy_dialect_per_flavor() {
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Klipper.set_jerk_xy(10.0, 0.0, 0.0, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10\n".to_string())
    );
    assert_eq!(last_jerk, 10.0);
    assert_eq!(
        GcodeFlavor::Klipper.set_jerk_xy(10.0, 0.0, 0.0, &mut last_jerk),
        None,
        "an approximately equal jerk must be suppressed by shared last_jerk"
    );

    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Repetier.set_jerk_xy(10.0, 0.0, 0.0, &mut last_jerk),
        Some("M207 X10\n".to_string())
    );
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::RepRapFirmware,
    ] {
        let mut last_jerk = 0.0;
        assert_eq!(
            flavor.set_jerk_xy(10.0, 0.0, 0.0, &mut last_jerk),
            Some("M205 X10 Y10\n".to_string())
        );
    }

    // Fractional jerk is preserved, not rounded or truncated.
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Marlin2.set_jerk_xy(9.5, 0.0, 0.0, &mut last_jerk),
        Some("M205 X9.5 Y9.5\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_jerk_xy(9.50005, 0.0, 0.0, &mut last_jerk),
        None,
        "difference below 1e-4 is approximately equal"
    );

    // Threshold: below 0.01 emits nothing and does not touch last_jerk.
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Marlin2.set_jerk_xy(0.005, 0.0, 0.0, &mut last_jerk),
        None
    );
    assert_eq!(last_jerk, 0.0);

    // Per-axis clamping against positive machine maxima.
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Marlin2.set_jerk_xy(15.0, 12.0, 10.0, &mut last_jerk),
        Some("M205 X12 Y10\n".to_string())
    );
    assert_eq!(
        last_jerk, 15.0,
        "canonical records the unclamped input in m_last_jerk"
    );
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Repetier.set_jerk_xy(15.0, 12.0, 10.0, &mut last_jerk),
        Some("M207 X10\n".to_string())
    );
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Klipper.set_jerk_xy(15.0, 12.0, 10.0, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=10\n".to_string())
    );
}

/// Mirrors canonical `GCodeWriter.cpp::set_accel_and_jerk`: Klipper's
/// combined `SET_VELOCITY_LIMIT` command, integer `ACCEL_TO_DECEL`
/// division, change-only parts, and non-Klipper no-op.
#[test]
fn klipper_set_accel_and_jerk_combines_and_dedups() {
    let mut last_accel = 0;
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(
            500,
            8.0,
            Some(50),
            &mut last_accel,
            &mut last_jerk
        ),
        Some(
            "SET_VELOCITY_LIMIT ACCEL=500 ACCEL_TO_DECEL=250 SQUARE_CORNER_VELOCITY=8\n"
                .to_string()
        )
    );
    assert_eq!((last_accel, last_jerk), (500, 8.0));
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(
            500,
            8.0,
            Some(50),
            &mut last_accel,
            &mut last_jerk
        ),
        None,
        "unchanged accel and jerk emit nothing"
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(
            500,
            9.5,
            Some(50),
            &mut last_accel,
            &mut last_jerk
        ),
        Some("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=9.5\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(
            301,
            9.5,
            Some(50),
            &mut last_accel,
            &mut last_jerk
        ),
        Some("SET_VELOCITY_LIMIT ACCEL=301 ACCEL_TO_DECEL=150\n".to_string()),
        "integer division floors 301 * 50 / 100 to 150"
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(800, 9.5, None, &mut last_accel, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT ACCEL=800\n".to_string()),
        "accel_to_decel_enable=false omits ACCEL_TO_DECEL"
    );
    let mut last_accel = 0;
    let mut last_jerk = 0.0;
    assert_eq!(
        GcodeFlavor::Klipper.set_accel_and_jerk(0, 8.0, None, &mut last_accel, &mut last_jerk),
        Some("SET_VELOCITY_LIMIT SQUARE_CORNER_VELOCITY=8\n".to_string()),
        "jerk-only update (packet 38 acceleration 0)"
    );
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        let mut accel = 0;
        let mut jerk = 0.0;
        assert_eq!(
            flavor.set_accel_and_jerk(500, 8.0, Some(50), &mut accel, &mut jerk),
            None
        );
        assert_eq!((accel, jerk), (0, 0.0));
    }
}

/// Mirrors canonical `GCodeWriter.cpp::set_junction_deviation`; the Rust
/// dialect uses `None` rather than an empty string for unsupported flavors.
/// Marlin2 formats three decimals and clamps to `max_jd`; zero on either side
/// (or any non-Marlin2 flavor) returns `None`.
#[test]
fn junction_deviation_marlin2_only() {
    assert_eq!(
        GcodeFlavor::Marlin2.set_junction_deviation(0.05, 0.05),
        Some("M205 J0.050\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_junction_deviation(0.05, 0.03),
        Some("M205 J0.030\n".to_string()),
        "values above max_jd must clamp to max_jd"
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_junction_deviation(0.01, 0.03),
        Some("M205 J0.010\n".to_string())
    );
    assert_eq!(GcodeFlavor::Marlin2.set_junction_deviation(0.0, 0.05), None);
    assert_eq!(GcodeFlavor::Marlin2.set_junction_deviation(0.05, 0.0), None);
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        assert_eq!(flavor.set_junction_deviation(0.05, 0.05), None);
    }
}

/// Mirrors canonical `GCodeWriter.cpp::set_input_shaping` across flavors:
/// Marlin2 emits `M593 [X|Y] [F..] [D..]`; RRF emits `M593 [P".."] [F..]
/// [S..]`; Klipper emits `SET_INPUT_SHAPER`; Disable normalizes to axis A with
/// zero parameters; invalid bounds and unsupported flavors return `Err`.
#[test]
fn input_shaping_dialect_per_flavor() {
    assert_eq!(
        GcodeFlavor::Marlin2
            .set_input_shaping('X', 0.1, 45.5, "MZV")
            .unwrap(),
        Some("M593 X F45.50 D0.100\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2
            .set_input_shaping('Y', 0.15, 38.2, "")
            .unwrap(),
        Some("M593 Y F38.20 D0.150\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2
            .set_input_shaping('A', 0.0, 0.0, "Default")
            .unwrap(),
        None,
        "no params -> no command"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware
            .set_input_shaping('X', 0.1, 40.0, "ZV")
            .unwrap(),
        Some("M593 P\"ZV\" F40.00 S0.100\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware
            .set_input_shaping('X', 0.1, 40.0, "Default")
            .unwrap(),
        Some("M593 F40.00 S0.100\n".to_string()),
        "Default and DAA omit the P parameter"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware
            .set_input_shaping('X', 0.1, 40.0, "DAA")
            .unwrap(),
        Some("M593 F40.00 S0.100\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2
            .set_input_shaping('X', 0.8, 30.0, "Disable")
            .unwrap(),
        Some("M593 F0.00 D0.000\n".to_string()),
        "Disable drops the axis and forces zero freq/damp (canonical 3-decimal D)"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware
            .set_input_shaping('X', 0.8, 30.0, "Disable")
            .unwrap(),
        Some("M593 F0.00 S0.000\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Klipper
            .set_input_shaping('X', 0.1, 45.5, "MZV")
            .unwrap(),
        Some(
            "SET_INPUT_SHAPER SHAPER_TYPE=MZV SHAPER_FREQ_X=45.50 DAMPING_RATIO_X=0.100\n"
                .to_string()
        )
    );
    assert_eq!(
        GcodeFlavor::Klipper
            .set_input_shaping('A', 0.1, 45.5, "Default")
            .unwrap(),
        Some(
            "SET_INPUT_SHAPER SHAPER_FREQ_X=45.50 SHAPER_FREQ_Y=45.50 \
             DAMPING_RATIO_X=0.100 DAMPING_RATIO_Y=0.100\n"
                .to_string()
        )
    );
    assert_eq!(
        GcodeFlavor::Klipper
            .set_input_shaping('X', 0.8, 30.0, "Disable")
            .unwrap(),
        Some(
            "SET_INPUT_SHAPER SHAPER_FREQ_X=0.00 SHAPER_FREQ_Y=0.00 \
             DAMPING_RATIO_X=0.000 DAMPING_RATIO_Y=0.000\n"
                .to_string()
        )
    );

    for flavor in [GcodeFlavor::Marlin, GcodeFlavor::Repetier] {
        assert!(
            flavor.set_input_shaping('X', 0.1, 45.0, "MZV").is_err(),
            "unsupported flavor {flavor:?} must error"
        );
    }
    for (axis, damp, freq) in [
        ('X', 0.1, -1.0),
        ('X', -0.1, 45.0),
        ('X', 1.5, 45.0),
        ('W', 0.1, 45.0),
    ] {
        assert!(
            GcodeFlavor::Marlin2
                .set_input_shaping(axis, damp, freq, "MZV")
                .is_err(),
            "invalid input shaping parameters (axis={axis}, damp={damp}, freq={freq}) must error"
        );
    }
}

/// Mirrors canonical `GCodeWriter.cpp::enable_power_loss_recovery`: Marlin2
/// only, `M413 S1` / `M413 S0`; PrinterConfiguration emits nothing and every
/// other flavor returns `None` (Bambu `M1003` deferred).
#[test]
fn power_loss_recovery_dialect_per_flavor() {
    assert_eq!(
        GcodeFlavor::Marlin2.enable_power_loss_recovery(PowerLossRecoveryMode::Enable),
        Some("M413 S1\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2.enable_power_loss_recovery(PowerLossRecoveryMode::Disable),
        Some("M413 S0\n".to_string())
    );
    assert_eq!(
        GcodeFlavor::Marlin2
            .enable_power_loss_recovery(PowerLossRecoveryMode::PrinterConfiguration),
        None
    );
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        assert_eq!(
            flavor.enable_power_loss_recovery(PowerLossRecoveryMode::Enable),
            None
        );
        assert_eq!(
            flavor.enable_power_loss_recovery(PowerLossRecoveryMode::Disable),
            None
        );
    }
}

/// Mirrors canonical `GCodeWriter.cpp::set_pressure_advance`. The dialect
/// contract pins four fractional digits for every flavor.
#[test]
fn pressure_advance_dialect_per_flavor() {
    assert_eq!(
        GcodeFlavor::Marlin.set_pressure_advance(0.05),
        "M900 K0.0500\n"
    );
    assert_eq!(
        GcodeFlavor::Marlin2.set_pressure_advance(0.05),
        "M900 K0.0500\n"
    );
    assert_eq!(
        GcodeFlavor::Klipper.set_pressure_advance(0.05),
        "SET_PRESSURE_ADVANCE ADVANCE=0.0500\n"
    );
    assert_eq!(
        GcodeFlavor::RepRapFirmware.set_pressure_advance(0.05),
        "M572 D0 S0.0500\n"
    );
    assert_eq!(
        GcodeFlavor::Repetier.set_pressure_advance(0.05),
        "M233 X0.0500 Y0.0500\n"
    );
}

#[test]
fn bed_temperature_uniform() {
    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::Klipper,
        GcodeFlavor::RepRapFirmware,
        GcodeFlavor::Repetier,
    ] {
        assert_eq!(flavor.set_bed_temperature(60.5, false), "M140 S60.5\n");
        assert_eq!(flavor.set_bed_temperature(60.5, true), "M190 S60.5\n");
    }
}

#[test]
fn unknown_flavor_falls_back_to_marlin() {
    let logger = install_capture();
    logger.0.lock().unwrap().clear();

    let result = GcodeFlavor::from_config_str("smoothie");
    let messages = logger.0.lock().unwrap().clone();

    assert_eq!(result, GcodeFlavor::Marlin);
    assert!(
        messages
            .iter()
            .any(|(level, message)| *level == log::Level::Warn && message.contains("smoothie")),
        "expected log::warn! to mention 'smoothie'; got: {messages:?}"
    );
}

#[test]
fn config_str_roundtrip() {
    for (flavor, config) in [
        (GcodeFlavor::Marlin, "marlin"),
        (GcodeFlavor::Marlin2, "marlin2"),
        (GcodeFlavor::Klipper, "klipper"),
        (GcodeFlavor::RepRapFirmware, "reprapfirmware"),
        (GcodeFlavor::Repetier, "repetier"),
    ] {
        assert_eq!(flavor.config_str(), config);
        assert_eq!(GcodeFlavor::from_config_str(flavor.config_str()), flavor);
    }
}
