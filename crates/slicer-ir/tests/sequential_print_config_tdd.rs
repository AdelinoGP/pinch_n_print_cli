//! Packet `orca-feature-gaps_57_sequential-print-clearance-validation` AC-1 /
//! AC-N1: the sequential-print configuration surface.
//!
//! Canonical reads `print_sequence` and the four toolhead-clearance keys in
//! `Print::sequential_print_clearance_valid` (`src/libslic3r/Print.cpp`) and
//! declares them in `PrintConfig.cpp`. This port carries the five keys as
//! `HOST_RUNTIME_KEYS` rows (`ResolvedConfig`'s Postcard layout is frozen at
//! 3.0.0) and exposes them through `ResolvedConfig::sequential_print_config`.

use std::collections::HashMap;

use slicer_ir::resolved_config::ResolvedConfig;
use slicer_ir::{ConfigValue, PrintSequence, SequentialPrintConfig, SequentialPrintConfigError};

fn config_with(pairs: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    for (key, value) in pairs {
        config.extensions.insert((*key).to_owned(), value.clone());
    }
    config
}

/// `PrintConfig.cpp` declares `print_sequence = by layer`, `nozzle_height 2.5`,
/// `extruder_clearance_radius 40`, `extruder_clearance_height_to_rod 40`,
/// `extruder_clearance_height_to_lid 120`; `printable_height_mm` is this port's
/// typed-field default 250 (divergence 6).
#[test]
fn defaults_match_canonical() {
    let config = SequentialPrintConfig::default();
    assert_eq!(config.print_sequence, PrintSequence::ByLayer);
    assert_eq!(config.nozzle_height_mm, 2.5);
    assert_eq!(config.extruder_clearance_radius_mm, 40.0);
    assert_eq!(config.extruder_clearance_height_to_rod_mm, 40.0);
    assert_eq!(config.extruder_clearance_height_to_lid_mm, 120.0);
    assert_eq!(config.printable_height_mm, 250.0);
}

#[test]
fn canonical_wire_spellings_parse_and_render() {
    assert_eq!(
        PrintSequence::from_wire("by layer"),
        Ok(PrintSequence::ByLayer)
    );
    assert_eq!(
        PrintSequence::from_wire("by object"),
        Ok(PrintSequence::ByObject)
    );
    assert_eq!(PrintSequence::ByLayer.as_wire(), "by layer");
    assert_eq!(PrintSequence::ByObject.as_wire(), "by object");
}

/// AC-N1: rejection is structured, not a panic. The canonical spellings are
/// exact; a trailing space and the underscore form are refused rather than
/// trimmed or normalized.
#[test]
fn unknown_print_sequence_is_a_structured_error() {
    for bad in ["by object ", "by_object", "By Object", ""] {
        assert_eq!(
            PrintSequence::from_wire(bad),
            Err(SequentialPrintConfigError::UnknownPrintSequence {
                value: bad.to_owned()
            }),
            "PrintSequence::from_wire({bad:?}) must be refused"
        );
        let error = config_with(&[("print_sequence", ConfigValue::String(bad.to_owned()))])
            .sequential_print_config()
            .expect_err("an unknown print_sequence must not read as by layer");
        assert_eq!(
            error,
            SequentialPrintConfigError::UnknownPrintSequence {
                value: bad.to_owned()
            }
        );
    }

    let error = config_with(&[("print_sequence", ConfigValue::Int(1))])
        .sequential_print_config()
        .expect_err("a non-string print_sequence is a type mismatch");
    assert_eq!(
        error,
        SequentialPrintConfigError::TypeMismatch {
            key: "print_sequence".to_owned(),
            expected: "String",
            actual: "Int".to_owned(),
        }
    );
    assert!(error.to_string().contains("print_sequence"), "{error}");
}

#[test]
fn clearance_floats_read_from_the_extension_carrier() {
    let config = config_with(&[
        ("print_sequence", ConfigValue::String("by object".into())),
        ("nozzle_height", ConfigValue::Float(1.25)),
        ("extruder_clearance_radius", ConfigValue::Int(12)),
        (
            "extruder_clearance_height_to_rod",
            ConfigValue::String("30.5".into()),
        ),
        (
            "extruder_clearance_height_to_lid",
            ConfigValue::List(vec![ConfigValue::Float(90.0)]),
        ),
    ])
    .sequential_print_config()
    .expect("authored clearance values must resolve");
    assert_eq!(config.print_sequence, PrintSequence::ByObject);
    assert_eq!(config.nozzle_height_mm, 1.25);
    assert_eq!(config.extruder_clearance_radius_mm, 12.0);
    assert_eq!(config.extruder_clearance_height_to_rod_mm, 30.5);
    assert_eq!(config.extruder_clearance_height_to_lid_mm, 90.0);

    let error = config_with(&[("nozzle_height", ConfigValue::String("thick".into()))])
        .sequential_print_config()
        .expect_err("a non-numeric nozzle_height is a type mismatch");
    assert_eq!(
        error,
        SequentialPrintConfigError::TypeMismatch {
            key: "nozzle_height".to_owned(),
            expected: "Float",
            actual: "String".to_owned(),
        }
    );
}

/// The vertical clearance pass must read the same height the existing
/// `validate_printable_height` gate reads: the typed field, never a stale
/// `extensions` shadow.
#[test]
fn printable_height_comes_from_the_typed_field_not_extensions() {
    let mut config = ResolvedConfig {
        printable_height: 180.0,
        ..ResolvedConfig::default()
    };
    config
        .extensions
        .insert("printable_height".to_owned(), ConfigValue::Float(300.0));
    let parsed = config
        .sequential_print_config()
        .expect("typed printable_height must resolve");
    assert_eq!(parsed.printable_height_mm, 180.0);

    // Canonical `Slic3r::validate` does not range-check `printable_height`, so
    // neither does this accessor; the runner's gate returns `Ok` for a
    // non-positive limit (packet 57 divergence 6).
    let zero_height = ResolvedConfig {
        printable_height: 0.0,
        ..ResolvedConfig::default()
    };
    let parsed = zero_height
        .sequential_print_config()
        .expect("printable_height is not range-checked");
    assert_eq!(parsed.printable_height_mm, 0.0);
}

/// AC-N1: canonical `Slic3r::validate` (`PrintConfig.cpp`) rejects the four
/// clearance floats at `<= 0` even though every `ConfigOptionDef` declares
/// `min = 0`. The accessor mirrors that with a structured `OutOfRange` naming
/// the key, so a zero or negative clearance cannot reach the hull offset.
#[test]
fn non_positive_clearance_floats_are_out_of_range() {
    for key in [
        "nozzle_height",
        "extruder_clearance_radius",
        "extruder_clearance_height_to_rod",
        "extruder_clearance_height_to_lid",
    ] {
        for value in [0.0f32, -2.5] {
            let error = config_with(&[(key, ConfigValue::Float(f64::from(value)))])
                .sequential_print_config()
                .expect_err("a non-positive clearance value must be refused");
            assert_eq!(
                error,
                SequentialPrintConfigError::OutOfRange {
                    key: key.to_owned(),
                    value,
                },
                "config key {key} at {value} must be OutOfRange"
            );
            let rendered = error.to_string();
            assert!(
                rendered.contains(key),
                "the error must name the key, got: {rendered}"
            );
            assert!(
                rendered.contains("must be greater than 0"),
                "the error must state the bound, got: {rendered}"
            );
        }
    }

    // The integer carrier reaches the same check, not only `ConfigValue::Float`.
    let error = config_with(&[("extruder_clearance_radius", ConfigValue::Int(0))])
        .sequential_print_config()
        .expect_err("an integer zero radius must be refused");
    assert_eq!(
        error,
        SequentialPrintConfigError::OutOfRange {
            key: "extruder_clearance_radius".to_owned(),
            value: 0.0,
        }
    );
}

#[test]
fn missing_extension_falls_back_to_the_default() {
    let config = ResolvedConfig::default();
    assert!(
        config.extensions.is_empty(),
        "the default config must carry no extensions, or this test is vacuous"
    );
    assert_eq!(
        config.sequential_print_config(),
        Ok(SequentialPrintConfig::default())
    );
}

/// `sequential_print_config_from_source` sees only the pre-resolution map, so
/// `printable_height_mm` is the typed-field default rather than a source value.
#[test]
fn source_map_parse_matches_the_resolved_path() {
    let mut source = HashMap::new();
    source.insert(
        "print_sequence".to_owned(),
        ConfigValue::String("by object".into()),
    );
    source.insert("nozzle_height".to_owned(), ConfigValue::Float(3.5));
    let parsed = ResolvedConfig::sequential_print_config_from_source(&source)
        .expect("authored source values must resolve");
    assert_eq!(parsed.print_sequence, PrintSequence::ByObject);
    assert_eq!(parsed.nozzle_height_mm, 3.5);
    assert_eq!(parsed.extruder_clearance_radius_mm, 40.0);
    assert_eq!(parsed.printable_height_mm, 250.0);
}
