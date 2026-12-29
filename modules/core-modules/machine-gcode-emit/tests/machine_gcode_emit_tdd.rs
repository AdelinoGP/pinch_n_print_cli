//! Behavioral tests for the machine-gcode-emit `PostpassModule`.
//!
//! Exercises `run_gcode_postprocess` through the public trait API: start/end
//! G-code prepend/append, single-pass `[key]` placeholder substitution (known
//! keys, verbatim pass-through of unresolved keys, unclosed bracket, multiline,
//! non-ASCII template text, legacy aliases), and verbatim pass-through of every
//! `GCodeCommand` variant.

#![allow(missing_docs)]

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand, RetractMode};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::test_support::{install_log_capture, take_log_messages};
use slicer_sdk::host::LogLevel;
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

/// Required declared keys (machine-gcode-emit.toml) seeded at their manifest
/// defaults when a test config omits them, mirroring the production
/// `seed_registry_defaults` step so per-test pairs remain the only overrides.
fn with_declared_defaults(
    config_pairs: &[(&str, ConfigValue)],
) -> std::collections::HashMap<String, ConfigValue> {
    let mut fields = std::collections::HashMap::new();
    fields.insert(
        "bed_temperature_initial_layer_single".to_string(),
        ConfigValue::Int(60),
    );
    fields.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(200),
    );
    for (key, value) in config_pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    fields
}

fn run(config_pairs: &[(&str, ConfigValue)], commands: &[GCodeCommand]) -> GcodeOutputBuilder {
    let cfg = ConfigView::from_map(with_declared_defaults(config_pairs));
    let module = MachineGcodeEmit::from_config(&cfg).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    module
        .run_gcode_postprocess(commands, &mut output, &cfg)
        .expect("run_gcode_postprocess must succeed");
    output
}

/// Like [`run`], but surfaces the module's `Result` instead of unwrapping it.
/// Returns the (possibly partially filled) output builder alongside it so a
/// test can assert nothing was emitted on the error path.
fn try_run(
    config_pairs: &[(&str, ConfigValue)],
    commands: &[GCodeCommand],
) -> (Result<(), ModuleError>, GcodeOutputBuilder) {
    let cfg = ConfigView::from_map(with_declared_defaults(config_pairs));
    let module = MachineGcodeEmit::from_config(&cfg).expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    let result = module.run_gcode_postprocess(commands, &mut output, &cfg);
    (result, output)
}

/// Raw command bodies in emission order.
fn raw_texts(output: &GcodeOutputBuilder) -> Vec<String> {
    output
        .commands()
        .iter()
        .filter_map(|c| match c {
            GcodeOutputCommand::Command(GCodeCommand::Raw { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Start / end gcode framing
// ---------------------------------------------------------------------------

#[test]
fn start_and_end_gcode_frame_the_command_stream() {
    let output = run(
        &[
            ("machine_start_gcode", ConfigValue::String("START".into())),
            ("machine_end_gcode", ConfigValue::String("END".into())),
        ],
        &[GCodeCommand::FanSpeed { value: 255 }],
    );

    let cmds = output.commands();
    // Position of START raw, the FanSpeed command, and END raw.
    let start_idx = cmds.iter().position(
        |c| matches!(c, GcodeOutputCommand::Command(GCodeCommand::Raw { text }) if text == "START"),
    );
    let fan_idx = cmds.iter().position(|c| {
        matches!(
            c,
            GcodeOutputCommand::Command(GCodeCommand::FanSpeed { value: 255 })
        )
    });
    let end_idx = cmds.iter().position(
        |c| matches!(c, GcodeOutputCommand::Command(GCodeCommand::Raw { text }) if text == "END"),
    );

    let (s, f, e) = (
        start_idx.expect("START must be emitted"),
        fan_idx.expect("FanSpeed must be re-emitted"),
        end_idx.expect("END must be emitted"),
    );
    assert!(
        s < f && f < e,
        "order must be START({s}) < FanSpeed({f}) < END({e})"
    );
}

#[test]
fn empty_templates_emit_no_raw_wrappers() {
    install_log_capture();
    let output = run(&[], &[GCodeCommand::FanSpeed { value: 128 }]);
    let logs = take_log_messages();
    assert!(
        raw_texts(&output).is_empty(),
        "absent start/end gcode must emit no Raw wrapper commands"
    );
    assert_eq!(
        output.commands().len(),
        1,
        "only the single input command should pass through"
    );
    assert!(
        logs.is_empty(),
        "absent templates must not log any unresolved-placeholder warning: {logs:?}"
    );
}

#[test]
fn explicit_empty_end_template_emits_no_raw_end_block_and_preserves_shutdown() {
    let output = run(
        &[("machine_end_gcode", ConfigValue::String(String::new()))],
        &[GCodeCommand::FanSpeed { value: 0 }],
    );
    assert!(
        raw_texts(&output).is_empty(),
        "empty end template adds no Raw block"
    );
    assert_eq!(
        output.commands(),
        &[GcodeOutputCommand::Command(GCodeCommand::FanSpeed {
            value: 0
        })],
        "cooling shutdown is input, not an end-template wrapper"
    );

    // Literal nonempty control proves this boundary can observe a custom end
    // block rather than mistaking all terminal commands for template output.
    let nonempty = run(
        &[("machine_end_gcode", ConfigValue::String("M104 S0".into()))],
        &[GCodeCommand::FanSpeed { value: 0 }],
    );
    assert_eq!(raw_texts(&nonempty), vec!["M104 S0"]);
    assert_eq!(
        nonempty.commands(),
        &[
            GcodeOutputCommand::Command(GCodeCommand::FanSpeed { value: 0 }),
            GcodeOutputCommand::Command(GCodeCommand::Raw {
                text: "M104 S0".into()
            }),
        ]
    );
}

#[test]
fn whitespace_only_template_is_skipped() {
    install_log_capture();
    let output = run(
        &[("machine_start_gcode", ConfigValue::String("   \n  ".into()))],
        &[GCodeCommand::FanSpeed { value: 128 }],
    );
    let logs = take_log_messages();
    assert!(
        raw_texts(&output).is_empty(),
        "a whitespace-only template must not emit a Raw command"
    );
    assert!(
        logs.is_empty(),
        "a whitespace-only template must not log any unresolved-placeholder warning: {logs:?}"
    );
}

// ---------------------------------------------------------------------------
// Layer-scoped custom G-code
// ---------------------------------------------------------------------------

#[test]
fn layer_scoped_points_emit_in_canonical_order() {
    let output = run(
        &[
            (
                "before_layer_change_gcode",
                ConfigValue::String("BEFORE".into()),
            ),
            ("time_lapse_gcode", ConfigValue::String("TIMELAPSE".into())),
            ("layer_change_gcode", ConfigValue::String("CHANGE".into())),
        ],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.200".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.200".into(),
            },
            GCodeCommand::Raw {
                text: "G1 X1".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";LAYER_CHANGE",
            ";Z:0.200",
            ";HEIGHT:0.200",
            "BEFORE",
            "TIMELAPSE",
            "CHANGE",
            "G1 X1",
        ],
        "layer-scoped points must follow the complete layer marker triple in canonical order"
    );
}

#[test]
fn layer_variables_are_one_based_and_carry_source_text() {
    let output = run(
        &[(
            "layer_change_gcode",
            ConfigValue::String("L=[layer_num] Z=[layer_z] MAX=[max_layer_z]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.6".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.6".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";LAYER_CHANGE",
            ";Z:0.2",
            ";HEIGHT:0.2",
            "L=1 Z=0.2 MAX=0.2",
            ";LAYER_CHANGE",
            ";Z:0.4",
            ";HEIGHT:0.4",
            "L=2 Z=0.4 MAX=0.4",
            ";LAYER_CHANGE",
            ";Z:0.6",
            ";HEIGHT:0.6",
            "L=3 Z=0.6 MAX=0.6",
        ],
        "layer variables must be one-based and preserve the source Z text"
    );
}

#[test]
fn machine_end_gcode_sees_final_layer_context() {
    let output = run(
        &[(
            "machine_end_gcode",
            ConfigValue::String("END L=[layer_num] Z=[layer_z] MAX=[max_layer_z]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.6".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.6".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";LAYER_CHANGE",
            ";Z:0.2",
            ";HEIGHT:0.2",
            ";LAYER_CHANGE",
            ";Z:0.4",
            ";HEIGHT:0.4",
            ";LAYER_CHANGE",
            ";Z:0.6",
            ";HEIGHT:0.6",
            "END L=3 Z=0.6 MAX=0.6",
        ],
        "machine_end_gcode must resolve against the final layer context"
    );
}

#[test]
fn unset_layer_points_emit_nothing() {
    let output = run(
        &[
            ("machine_start_gcode", ConfigValue::String("START".into())),
            (
                "before_layer_change_gcode",
                ConfigValue::String(String::new()),
            ),
            ("time_lapse_gcode", ConfigValue::String(String::new())),
            ("layer_change_gcode", ConfigValue::String(String::new())),
            ("machine_end_gcode", ConfigValue::String("END".into())),
        ],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.6".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.6".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.8".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.8".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            "START",
            ";LAYER_CHANGE",
            ";Z:0.2",
            ";HEIGHT:0.2",
            ";LAYER_CHANGE",
            ";Z:0.4",
            ";HEIGHT:0.4",
            ";LAYER_CHANGE",
            ";Z:0.6",
            ";HEIGHT:0.6",
            ";LAYER_CHANGE",
            ";Z:0.8",
            ";HEIGHT:0.8",
            "END",
        ],
        "unset layer points must emit no additional Raw commands"
    );
}

#[test]
fn layer_macro_in_start_gcode_passes_through_with_warning() {
    install_log_capture();
    let (result, output) = try_run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("START:[layer_num]".into()),
            ),
            (
                "before_layer_change_gcode",
                ConfigValue::String("BEFORE".into()),
            ),
        ],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.200".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.200".into(),
            },
        ],
    );
    let logs = take_log_messages();

    result.expect("an unavailable layer macro at start must not fail the slice");
    assert!(
        raw_texts(&output).contains(&"START:[layer_num]".to_string()),
        "an unavailable layer macro must pass through verbatim: {:?}",
        raw_texts(&output)
    );
    assert!(
        raw_texts(&output).contains(&"BEFORE".to_string()),
        "the layer registry must still emit configured layer points: {:?}",
        raw_texts(&output)
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, msg)| msg.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "an unavailable start-layer macro must produce exactly one warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("layer_num")
            && warnings[0].contains("machine_start_gcode")
            && warnings[0].contains("PrintStart"),
        "the warning must name the unavailable key and its site: {warnings:?}"
    );
}

/// Per `docs/adr/0051-gcode-marker-contract-ownership.md` (amendment
/// recorded as `D-285-ADR-0051-AMENDED` in `docs/DEVIATION_LOG.md`): a
/// `;LAYER_CHANGE` with no `;Z:` within two commands emits exactly one
/// `ERR_MALFORMED_LAYER_MARKER` warning, reuses the prior layer Z, and
/// returns `Ok`. The warning is the obligation; the prior Z is the documented
/// fallback.
#[test]
fn malformed_layer_marker_warns_and_uses_prior_z_per_adr_0051() {
    install_log_capture();
    let (result, output) = try_run(
        &[(
            "layer_change_gcode",
            ConfigValue::String("Z=[layer_z]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.250".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.250".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: "G1 X1".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.250".into(),
            },
        ],
    );
    let logs = take_log_messages();

    result.expect("a malformed layer marker must not fail the slice");
    let emitted = raw_texts(&output);
    assert_eq!(
        emitted
            .iter()
            .filter(|text| text.as_str() == "Z=0.250")
            .count(),
        2,
        "a malformed layer marker must reuse the prior source Z: {emitted:?}"
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, msg)| msg.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "a malformed layer marker must produce exactly one warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("ERR_MALFORMED_LAYER_MARKER")
            && warnings[0].contains("command index 3")
            && warnings[0].contains("LayerChange"),
        "the malformed-marker warning must carry its identifier, command index, and site: {warnings:?}"
    );
}

#[test]
fn unknown_macro_in_layer_change_gcode_passes_through_with_warning() {
    install_log_capture();
    let (result, output) = try_run(
        &[(
            "layer_change_gcode",
            ConfigValue::String("CHANGE:[unknown_layer_key]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.200".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.200".into(),
            },
        ],
    );
    let logs = take_log_messages();

    result.expect("an unknown layer-change macro must not fail the slice");
    assert!(
        raw_texts(&output).contains(&"CHANGE:[unknown_layer_key]".to_string()),
        "an unknown layer-change macro must pass through verbatim: {:?}",
        raw_texts(&output)
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, msg)| msg.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "an unknown layer-change macro must produce exactly one warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("unknown_layer_key")
            && warnings[0].contains("layer_change_gcode")
            && warnings[0].contains("LayerChange"),
        "the warning must name the unknown key and its site: {warnings:?}"
    );
}

// ---------------------------------------------------------------------------
// Placeholder substitution
// ---------------------------------------------------------------------------

#[test]
fn known_placeholder_is_substituted() {
    let output = run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("M140 S[bed_temperature_initial_layer_single]".into()),
            ),
            ("bed_temperature_initial_layer_single", ConfigValue::Int(60)),
        ],
        &[],
    );
    assert!(
        raw_texts(&output).contains(&"M140 S60".to_string()),
        "known [key] must be substituted: {:?}",
        raw_texts(&output)
    );
}

/// An unresolved `[key]` is **not** a slice error. A module's `ConfigView` is
/// scoped to its own manifest, so a template may legitimately name a key owned
/// by a module that is not loaded. The key passes through verbatim (the module
/// warns once) and the slice proceeds.
#[test]
fn unknown_placeholder_passes_through_verbatim() {
    let (result, output) = try_run(
        &[(
            "machine_start_gcode",
            ConfigValue::String("X[unknown_key]Y".into()),
        )],
        &[],
    );

    result.expect("an unresolved [key] must not fail the slice");
    assert!(
        raw_texts(&output).contains(&"X[unknown_key]Y".to_string()),
        "unresolved [key] must be emitted verbatim, brackets included: {:?}",
        raw_texts(&output)
    );
}

#[test]
fn non_ascii_template_text_survives_substitution() {
    let output = run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String(
                    "; café ☕ M140 S[bed_temperature_initial_layer_single]".into(),
                ),
            ),
            ("bed_temperature_initial_layer_single", ConfigValue::Int(60)),
        ],
        &[],
    );

    let want = "; café ☕ M140 S60".to_string();
    let got = raw_texts(&output);
    assert!(
        got.contains(&want),
        "non-ASCII literal text must survive byte-identically; want {:?}, got {:?}",
        want,
        got
    );
}

/// Every unresolved key across *both* injection points survives verbatim into
/// the emitted text, and the module logs exactly **one** aggregated warning:
/// keys sorted and deduplicated across sites (the same key in both templates
/// appears once), and both contributing injection points named.
#[test]
fn every_unresolved_placeholder_passes_through_verbatim() {
    install_log_capture();
    let (result, output) = try_run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("A[zzz_two]B[zzz_one]C".into()),
            ),
            (
                "machine_end_gcode",
                ConfigValue::String("D[zzz_three]E[zzz_one]F".into()),
            ),
        ],
        &[],
    );
    let logs = take_log_messages();

    result.expect("unresolved placeholders must not fail the slice");

    let emitted = raw_texts(&output);
    assert!(
        emitted.contains(&"A[zzz_two]B[zzz_one]C".to_string()),
        "both start-template placeholders must survive verbatim: {emitted:?}"
    );
    assert!(
        emitted.contains(&"D[zzz_three]E[zzz_one]F".to_string()),
        "the end-template placeholders must survive verbatim: {emitted:?}"
    );

    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, msg)| msg.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "unresolved keys across both templates must produce exactly one aggregated warning: {logs:?}"
    );
    let warning = warnings[0];
    let occurrences = |needle: &str| warning.matches(needle).count();
    assert_eq!(
        occurrences("[zzz_one]"),
        1,
        "a key present in both templates must appear exactly once (sorted, deduplicated): {warning}"
    );
    assert_eq!(
        occurrences("[zzz_two]"),
        1,
        "key must appear once: {warning}"
    );
    assert_eq!(
        occurrences("[zzz_three]"),
        1,
        "key must appear once: {warning}"
    );
    let (one_at, three_at, two_at) = (
        warning.find("[zzz_one]").expect("[zzz_one] must be named"),
        warning
            .find("[zzz_three]")
            .expect("[zzz_three] must be named"),
        warning.find("[zzz_two]").expect("[zzz_two] must be named"),
    );
    assert!(
        one_at < three_at && three_at < two_at,
        "keys must be listed in sorted order (zzz_one < zzz_three < zzz_two): {warning}"
    );
    assert_eq!(
        occurrences("machine_start_gcode"),
        1,
        "the start injection point must be named exactly once: {warning}"
    );
    assert_eq!(
        occurrences("machine_end_gcode"),
        1,
        "the end injection point must be named exactly once: {warning}"
    );
}

#[test]
fn first_layer_temperature_alias_resolves_to_nozzle_temperature_initial_layer() {
    let (result, output) = try_run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("M109 S[first_layer_temperature]".into()),
            ),
            ("nozzle_temperature_initial_layer", ConfigValue::Int(200)),
        ],
        &[],
    );
    result.expect("the legacy first_layer_temperature alias must resolve");
    assert!(
        raw_texts(&output).contains(&"M109 S200".to_string()),
        "[first_layer_temperature] must alias nozzle_temperature_initial_layer: {:?}",
        raw_texts(&output)
    );
}

/// Regression pin (packet 186 / F2): real 3MF input supplies per-extruder
/// settings as vectors, so `nozzle_diameter` reaches the module as
/// `ConfigValue::List(['0.4'])`, never as a scalar. The `config.keys()` sweep
/// used to drop every `List` on its catch-all arm, which made the packet's
/// headline `[nozzle_diameter]` placeholder inert for every real slice while
/// the scalar-schema-default unit test stayed green.
#[test]
fn list_valued_config_key_resolves_from_first_element() {
    let (result, output) = try_run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("; nozzle is [nozzle_diameter]".into()),
            ),
            (
                "nozzle_diameter",
                ConfigValue::List(vec![ConfigValue::Float(0.4)]),
            ),
        ],
        &[],
    );
    result.expect("a list-valued config key must resolve from its first element");
    assert!(
        raw_texts(&output).contains(&"; nozzle is 0.4".to_string()),
        "[nozzle_diameter] must render element 0 of the per-extruder vector: {:?}",
        raw_texts(&output)
    );
}

/// An *empty* list must stay unresolved rather than substitute an empty string:
/// silently emitting `M104 S` is the failure mode `design.md` §Rejected
/// alternatives rules out.
#[test]
fn empty_list_config_key_passes_through_verbatim() {
    let (result, output) = try_run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("M104 S[nozzle_temperature]".into()),
            ),
            ("nozzle_temperature", ConfigValue::List(vec![])),
        ],
        &[],
    );

    result.expect("an unresolved [key] must not fail the slice");
    let emitted = raw_texts(&output);
    assert!(
        emitted.contains(&"M104 S[nozzle_temperature]".to_string()),
        "an empty-list key must stay unresolved and be emitted verbatim: {emitted:?}"
    );
    assert!(
        !emitted.contains(&"M104 S".to_string()),
        "an empty list must never substitute an empty string: {emitted:?}"
    );
}

#[test]
fn unclosed_bracket_is_literal() {
    let output = run(
        &[(
            "machine_start_gcode",
            ConfigValue::String("hello [world".into()),
        )],
        &[],
    );
    assert!(
        raw_texts(&output).contains(&"hello [world".to_string()),
        "an unclosed '[' must be treated as literal text: {:?}",
        raw_texts(&output)
    );
}

#[test]
fn multiline_template_substitutes_per_line() {
    let output = run(
        &[
            (
                "machine_start_gcode",
                ConfigValue::String("L1\n[bed_temperature_initial_layer_single]\nL3".into()),
            ),
            ("bed_temperature_initial_layer_single", ConfigValue::Int(60)),
        ],
        &[],
    );
    assert!(
        raw_texts(&output).contains(&"L1\n60\nL3".to_string()),
        "multiline template must substitute inline and keep newlines: {:?}",
        raw_texts(&output)
    );
}

// ---------------------------------------------------------------------------
// Command pass-through
// ---------------------------------------------------------------------------

#[test]
fn all_command_variants_pass_through_in_order() {
    let commands = vec![
        GCodeCommand::Move {
            x: Some(1.0),
            y: Some(2.0),
            z: None,
            e: Some(0.5),
            f: Some(1200.0),
            role: ExtrusionRole::OuterWall,
        },
        GCodeCommand::Retract {
            length: 1.0,
            speed: 30.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::Unretract {
            length: 1.0,
            speed: 30.0,
            mode: RetractMode::Gcode,
        },
        GCodeCommand::FanSpeed { value: 200 },
        GCodeCommand::Temperature {
            tool: 0,
            celsius: 210.0,
            wait: false,
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::Comment {
            text: "hello".into(),
        },
        GCodeCommand::Raw { text: "G28".into() },
    ];
    let output = run(&[], &commands);

    let emitted: Vec<&GCodeCommand> = output
        .commands()
        .iter()
        .filter_map(|c| match c {
            GcodeOutputCommand::Command(inner) => Some(inner),
            _ => None,
        })
        .collect();

    assert_eq!(
        emitted.len(),
        commands.len(),
        "every input command must be re-emitted exactly once"
    );
    for (got, want) in emitted.iter().zip(commands.iter()) {
        assert_eq!(
            *got, want,
            "command pass-through must preserve order and content"
        );
    }
}

/// Regression pin: `machine_start_gcode` must precede BOTH the M73 progress
/// pair and the `ExtrusionMode` declaration.
///
/// `DefaultGCodeEmitter::emit_gcode` builds its stream with `ExtrusionMode`
/// first and then calls `inject_m73`, which *prepends* an `M73 P0 R<n>` /
/// `M73 Q0 S<n>` pair — so by the time this module sees the stream,
/// `ExtrusionMode` sits at index 2, not index 0. `emit.rs` still documents an
/// "ExtrusionMode at index 0 so the postpass can prepend machine_start_gcode
/// before it" rationale; that index is now wrong even though the *ordering* it
/// was protecting still holds, because this module rebuilds the stream (start
/// template, then every input command in order) rather than splicing at an
/// index.
///
/// The ordering holds by construction rather than by the index the comment
/// named, which is exactly the kind of accident worth pinning: a future change
/// that reintroduced an `insert(0, ..)` would put the start block *after* the
/// M73 pair and emit progress reporting before the printer is homed.
#[test]
fn machine_start_gcode_precedes_m73_and_extrusion_mode() {
    // Shaped like a real post-`inject_m73` emitter stream.
    let commands = vec![
        GCodeCommand::Raw {
            text: "M73 P0 R10".into(),
        },
        GCodeCommand::Raw {
            text: "M73 Q0 S10".into(),
        },
        GCodeCommand::ExtrusionMode { absolute: true },
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
    ];

    let output = run(
        &[(
            "machine_start_gcode",
            ConfigValue::String("G28 ; home".into()),
        )],
        &commands,
    );

    let cmds = output.commands();
    let position_of = |pred: &dyn Fn(&GcodeOutputCommand) -> bool| {
        cmds.iter()
            .position(|c| pred(c))
            .unwrap_or_else(|| panic!("command not found in {cmds:#?}"))
    };

    let start_at = position_of(
        &|c| matches!(c, GcodeOutputCommand::Command(GCodeCommand::Raw { text }) if text == "G28 ; home"),
    );
    let first_m73_at = position_of(
        &|c| matches!(c, GcodeOutputCommand::Command(GCodeCommand::Raw { text }) if text.starts_with("M73 ")),
    );
    // The module lowers `ExtrusionMode` to its `M82`/`M83` raw form on
    // re-emit, so accept either shape.
    let extrusion_mode_at = position_of(&|c| match c {
        GcodeOutputCommand::Command(GCodeCommand::ExtrusionMode { .. }) => true,
        GcodeOutputCommand::Command(GCodeCommand::Raw { text }) => text == "M82" || text == "M83",
        _ => false,
    });

    assert!(
        start_at < first_m73_at,
        "machine_start_gcode must precede the M73 progress pair; got start at \
         {start_at}, first M73 at {first_m73_at} in {cmds:#?}"
    );
    assert!(
        start_at < extrusion_mode_at,
        "machine_start_gcode must precede the ExtrusionMode declaration; got \
         start at {start_at}, ExtrusionMode at {extrusion_mode_at} in {cmds:#?}"
    );
}

// ---------------------------------------------------------------------------
// Conditional toolchange and extrusion-role G-code
// ---------------------------------------------------------------------------

#[test]
fn toolchange_trio_brackets_the_tool_select_in_canonical_order() {
    let output = run(
        &[
            ("filament_end_gcode", ConfigValue::String("FEND".into())),
            ("change_filament_gcode", ConfigValue::String("FCHG".into())),
            ("filament_start_gcode", ConfigValue::String("FSTART".into())),
        ],
        &[GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 2,
        }],
    );

    let cmds = output.commands();
    let position_of_raw = |text: &str| {
        cmds.iter()
            .position(|command| {
                matches!(
                    command,
                    GcodeOutputCommand::Command(GCodeCommand::Raw { text: actual })
                        if actual == text
                )
            })
            .unwrap_or_else(|| panic!("raw command {text:?} not found in {cmds:#?}"))
    };
    let fend_at = position_of_raw("FEND");
    let fchg_at = position_of_raw("FCHG");
    let toolchange_at = cmds
        .iter()
        .position(|command| {
            matches!(
                command,
                GcodeOutputCommand::Command(GCodeCommand::ToolChange { from: 0, to: 2, .. })
            )
        })
        .expect("the tool change must be re-emitted");
    let fstart_at = position_of_raw("FSTART");

    assert!(
        fend_at < fchg_at && fchg_at < toolchange_at && toolchange_at < fstart_at,
        "toolchange G-code must be FEND({fend_at}) < FCHG({fchg_at}) < ToolChange({toolchange_at}) < FSTART({fstart_at}); got {cmds:#?}"
    );
}

#[test]
fn toolchange_variables_carry_from_to_and_running_count() {
    let output = run(
        &[(
            "change_filament_gcode",
            ConfigValue::String(
                "T[previous_extruder]->[next_extruder] N=[toolchange_count] L=[layer_num]".into(),
            ),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 2,
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 2,
                to: 1,
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";LAYER_CHANGE",
            ";Z:0.2",
            ";HEIGHT:0.2",
            ";LAYER_CHANGE",
            ";Z:0.4",
            ";HEIGHT:0.2",
            "T0->2 N=1 L=2",
            "T2->1 N=2 L=2",
        ],
        "toolchange placeholders must use from/to, a print-wide 1-based count, and the current layer"
    );
}

#[test]
fn role_trio_precedes_the_type_marker_with_current_and_last_role() {
    let output = run(
        &[
            (
                "change_extrusion_role_gcode",
                ConfigValue::String("R1[extrusion_role]".into()),
            ),
            (
                "filament_change_extrusion_role_gcode",
                ConfigValue::String("R2[last_extrusion_role]".into()),
            ),
            (
                "process_change_extrusion_role_gcode",
                ConfigValue::String("R3".into()),
            ),
        ],
        &[
            GCodeCommand::Raw {
                text: ";TYPE:Outer wall".into(),
            },
            GCodeCommand::Raw {
                text: ";TYPE:Sparse infill".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            "R1Outer wall",
            "R2",
            "R3",
            ";TYPE:Outer wall",
            "R1Sparse infill",
            "R2Outer wall",
            "R3",
            ";TYPE:Sparse infill",
        ],
        "role-change G-code must precede each TYPE marker and carry current/previous labels"
    );
}

#[test]
fn unset_toolchange_and_role_points_emit_nothing() {
    let output = run(
        &[
            ("filament_end_gcode", ConfigValue::String(String::new())),
            ("change_filament_gcode", ConfigValue::String(String::new())),
            ("filament_start_gcode", ConfigValue::String(String::new())),
            (
                "change_extrusion_role_gcode",
                ConfigValue::String(String::new()),
            ),
            (
                "filament_change_extrusion_role_gcode",
                ConfigValue::String(String::new()),
            ),
            (
                "process_change_extrusion_role_gcode",
                ConfigValue::String(String::new()),
            ),
        ],
        &[
            GCodeCommand::Raw {
                text: ";TYPE:Outer wall".into(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 1,
            },
            GCodeCommand::Raw {
                text: ";TYPE:Sparse infill".into(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 1,
                to: 0,
            },
            GCodeCommand::Raw {
                text: ";TYPE:Top surface".into(),
            },
            GCodeCommand::Raw {
                text: ";TYPE:Inner wall".into(),
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";TYPE:Outer wall",
            ";TYPE:Sparse infill",
            ";TYPE:Top surface",
            ";TYPE:Inner wall",
        ],
        "empty conditional points must not insert Raw commands"
    );
    let toolchanges: Vec<_> = output
        .commands()
        .iter()
        .filter(|command| {
            matches!(
                command,
                GcodeOutputCommand::Command(GCodeCommand::ToolChange { .. })
            )
        })
        .collect();
    assert_eq!(
        toolchanges.len(),
        2,
        "empty conditional points must preserve both input tool changes"
    );
}

#[test]
fn role_sites_carry_layer_num_plus_one_while_toolchange_sites_do_not() {
    let output = run(
        &[
            (
                "change_extrusion_role_gcode",
                ConfigValue::String("R=[layer_num]".into()),
            ),
            (
                "change_filament_gcode",
                ConfigValue::String("T=[layer_num]".into()),
            ),
        ],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";TYPE:Sparse infill".into(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 1,
            },
        ],
    );

    assert_eq!(
        raw_texts(&output),
        vec![
            ";LAYER_CHANGE",
            ";Z:0.2",
            ";HEIGHT:0.2",
            ";LAYER_CHANGE",
            ";Z:0.4",
            ";HEIGHT:0.2",
            "R=3",
            ";TYPE:Sparse infill",
            "T=2",
        ],
        "role sites use N+1 while toolchange sites use the current emitted layer N"
    );
}

#[test]
fn layer_variables_resolve_at_filament_start_gcode() {
    let output = run(
        &[(
            "filament_start_gcode",
            ConfigValue::String("S=[layer_num] Z=[layer_z]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 2,
            },
        ],
    );

    assert!(
        raw_texts(&output).contains(&"S=2 Z=0.4".to_string()),
        "filament_start_gcode must resolve layer variables at the toolchange site: {:?}",
        raw_texts(&output)
    );
}

#[test]
fn max_layer_z_in_role_gcode_passes_through_verbatim() {
    install_log_capture();
    let (result, output) = try_run(
        &[(
            "change_extrusion_role_gcode",
            ConfigValue::String("M=[max_layer_z]".into()),
        )],
        &[
            GCodeCommand::Raw {
                text: ";LAYER_CHANGE".into(),
            },
            GCodeCommand::Raw {
                text: ";Z:0.4".into(),
            },
            GCodeCommand::Raw {
                text: ";HEIGHT:0.2".into(),
            },
            GCodeCommand::Raw {
                text: ";TYPE:Sparse infill".into(),
            },
        ],
    );
    let logs = take_log_messages();

    result.expect("an unavailable role macro must not fail the slice");
    let emitted = raw_texts(&output);
    let marker_at = emitted
        .iter()
        .position(|text| text == ";TYPE:Sparse infill")
        .expect("the TYPE marker must be re-emitted");
    let injection_at = emitted
        .iter()
        .position(|text| text == "M=[max_layer_z]")
        .expect("the unavailable role macro must pass through verbatim");
    assert!(
        injection_at < marker_at,
        "the unresolved role macro must be emitted before its TYPE marker: {emitted:?}"
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, message)| message.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "an unavailable role macro must produce exactly one warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("max_layer_z") && warnings[0].contains("change_extrusion_role_gcode"),
        "the warning must name the unavailable key and role injection point: {warnings:?}"
    );
}

#[test]
fn next_extruder_in_filament_start_gcode_passes_through_verbatim() {
    install_log_capture();
    let (result, output) = try_run(
        &[(
            "filament_start_gcode",
            ConfigValue::String("F=[next_extruder]".into()),
        )],
        &[GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 2,
        }],
    );
    let logs = take_log_messages();

    result.expect("an unavailable filament-start macro must not fail the slice");
    assert!(
        raw_texts(&output).contains(&"F=[next_extruder]".to_string()),
        "the unavailable filament-start macro must pass through verbatim: {:?}",
        raw_texts(&output)
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, message)| message.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "an unavailable filament-start macro must produce exactly one warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("next_extruder") && warnings[0].contains("filament_start_gcode"),
        "the warning must name the unavailable key and filament-start injection point: {warnings:?}"
    );
}

// ---------------------------------------------------------------------------
// `printer_structure` time-lapse gate (wayfinder ticket 27 / P20)
// ---------------------------------------------------------------------------

/// One layer-marker triple followed by a move, so the layer-scoped injection
/// window fires exactly once.
fn one_layer_commands() -> Vec<GCodeCommand> {
    vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
        GCodeCommand::Raw {
            text: ";Z:0.200".into(),
        },
        GCodeCommand::Raw {
            text: ";HEIGHT:0.200".into(),
        },
        GCodeCommand::Raw {
            text: "G1 X1".into(),
        },
    ]
}

fn timelapse_config(structure: Option<&str>) -> Vec<(&'static str, ConfigValue)> {
    let mut pairs: Vec<(&'static str, ConfigValue)> = vec![
        ("time_lapse_gcode", ConfigValue::String("TIMELAPSE".into())),
        ("layer_change_gcode", ConfigValue::String("CHANGE".into())),
    ];
    if let Some(structure) = structure {
        pairs.push((
            "printer_structure",
            ConfigValue::String(structure.to_string()),
        ));
    }
    pairs
}

#[test]
fn timelapse_injects_when_printer_structure_is_absent_or_undefine() {
    for structure in [None, Some("undefine")] {
        let output = run(&timelapse_config(structure), &one_layer_commands());
        assert!(
            raw_texts(&output).contains(&"TIMELAPSE".to_string()),
            "printer_structure {structure:?} must not suppress time-lapse injection \
             (recorded divergence: canonical suppresses on undefined single-extruder \
             machines; this port keeps the pre-gate behaviour at the default)"
        );
    }
}

#[test]
fn timelapse_injects_on_i3_printers() {
    let output = run(&timelapse_config(Some("i3")), &one_layer_commands());
    assert!(
        raw_texts(&output).contains(&"TIMELAPSE".to_string()),
        "canonical `need_insert_timelapse_gcode_for_traditional` is true for psI3, \
         so an i3 printer must inject time_lapse_gcode"
    );
}

#[test]
fn timelapse_is_suppressed_on_non_i3_single_tool_printers() {
    for structure in ["corexy", "hbot", "delta"] {
        let output = run(&timelapse_config(Some(structure)), &one_layer_commands());
        let texts = raw_texts(&output);
        assert!(
            !texts.contains(&"TIMELAPSE".to_string()),
            "printer_structure = {structure} is not psI3, so canonical injects no \
             time-lapse G-code on a single-tool print; got {texts:?}"
        );
        assert!(
            texts.contains(&"CHANGE".to_string()),
            "the gate must suppress only the time-lapse site, not the neighbouring \
             layer_change_gcode injection; got {texts:?}"
        );
    }
}

#[test]
fn timelapse_survives_suppression_when_the_print_performs_a_toolchange() {
    let mut commands = one_layer_commands();
    commands.push(GCodeCommand::ToolChange {
        after_entity_index: 0,
        from: 0,
        to: 1,
    });
    let config = timelapse_config(Some("corexy"));

    // ADR-0075 / `DEV-168` clause (c): the arm is the host's extruder count, so
    // a two-extruder machine opens the gate regardless of `printer_structure`.
    let output = slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        || run(&config, &commands),
    );
    assert!(
        raw_texts(&output).contains(&"TIMELAPSE".to_string()),
        "canonical's `is_multi_extruder` arm forces injection regardless of structure; \
         the port reads it from `host-services.extruder-count`"
    );

    // The same stream on a one-extruder machine keeps the structure
    // suppression: a toolchange is no longer a stand-in for the machine.
    let single =
        slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
            run(&config, &commands)
        });
    assert!(
        !raw_texts(&single).contains(&"TIMELAPSE".to_string()),
        "a toolchange in the stream is not evidence of a multi-extruder machine"
    );
}

// ---------------------------------------------------------------------------
// P40 (ticket 47): flush temp/speed placeholders
// ---------------------------------------------------------------------------

#[test]
fn flush_temp_and_speed_substitute_into_change_filament_template() {
    let output = run(
        &[
            (
                "change_filament_gcode",
                ConfigValue::String(
                    "M104 S[filament_flush_temp] ; flush at [filament_flush_volumetric_speed]mm3/s"
                        .into(),
                ),
            ),
            ("filament_flush_temp", ConfigValue::Int(270)),
            ("filament_flush_volumetric_speed", ConfigValue::Float(12.5)),
            // Distinct fallback values prove the explicit entries win.
            ("nozzle_temperature_range_high", ConfigValue::Int(240)),
            ("filament_max_volumetric_speed", ConfigValue::Float(8.0)),
        ],
        &[GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        }],
    );
    let texts = raw_texts(&output);
    assert!(
        texts.iter().any(|t| t.contains("M104 S270")),
        "non-default flush temp must substitute into the template; got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("12.5")),
        "non-default flush volumetric speed must substitute into the template; got {texts:?}"
    );
}

#[test]
fn flush_temp_and_speed_default_to_canonical_fallbacks() {
    let output = run(
        &[
            (
                "change_filament_gcode",
                ConfigValue::String(
                    "T=[filament_flush_temp] V=[filament_flush_volumetric_speed]".into(),
                ),
            ),
            ("filament_flush_temp", ConfigValue::Int(0)),
            ("filament_flush_volumetric_speed", ConfigValue::Float(0.0)),
            ("nozzle_temperature_range_high", ConfigValue::Int(240)),
            ("filament_max_volumetric_speed", ConfigValue::Float(8.0)),
        ],
        &[GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        }],
    );
    let texts = raw_texts(&output);
    assert!(
        texts.iter().any(|t| t.contains("T=240")),
        "zero flush temp must fall back to nozzle_temperature_range_high; got {texts:?}"
    );
    assert!(
        texts.iter().any(|t| t.contains("V=8")),
        "zero flush speed must fall back to filament_max_volumetric_speed; got {texts:?}"
    );
}

// ---------------------------------------------------------------------------
// `manual_filament_change` first-toolchange skip (wayfinder ticket 50 / P43)
// ---------------------------------------------------------------------------

/// Canonical `GCode.cpp` toolchange path skips `change_filament_gcode` on the
/// first toolchange (`m_toolchange_count == 1`) when `manual_filament_change`
/// is set; later toolchanges still inject. The count here is 1-based,
/// matching canonical.
#[test]
fn manual_filament_change_skips_first_change_filament_injection_only() {
    let commands = &[
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::ToolChange {
            after_entity_index: 1,
            from: 1,
            to: 2,
        },
    ];

    // Default (absent key): both toolchanges inject.
    let output = run(
        &[("change_filament_gcode", ConfigValue::String("FCHG".into()))],
        commands,
    );
    let texts = raw_texts(&output);
    assert_eq!(
        texts.iter().filter(|t| *t == "FCHG").count(),
        2,
        "default must inject change_filament_gcode at every toolchange; got {texts:?}"
    );

    // Enabled: first injection skipped, second still injected, and both
    // ToolChange commands are re-emitted (the skip affects the template only).
    let output = run(
        &[
            ("change_filament_gcode", ConfigValue::String("FCHG".into())),
            ("manual_filament_change", ConfigValue::Bool(true)),
        ],
        commands,
    );
    let texts = raw_texts(&output);
    assert_eq!(
        texts.iter().filter(|t| *t == "FCHG").count(),
        1,
        "enabled must skip the first change_filament_gcode only; got {texts:?}"
    );
    let toolchanges = output
        .commands()
        .iter()
        .filter(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GCodeCommand::ToolChange { .. })
            )
        })
        .count();
    assert_eq!(
        toolchanges, 2,
        "both ToolChange commands must still be re-emitted; got {toolchanges}"
    );
}

/// The skip is scoped to the `FilamentChange` site: `filament_end_gcode`
/// still injects at the first toolchange under `manual_filament_change`.
#[test]
fn manual_filament_change_does_not_skip_filament_end_gcode() {
    let commands = &[GCodeCommand::ToolChange {
        after_entity_index: 0,
        from: 0,
        to: 1,
    }];
    let output = run(
        &[
            ("filament_end_gcode", ConfigValue::String("FEND".into())),
            ("change_filament_gcode", ConfigValue::String("FCHG".into())),
            ("manual_filament_change", ConfigValue::Bool(true)),
        ],
        commands,
    );
    let texts = raw_texts(&output);
    assert!(
        texts.iter().any(|t| *t == "FEND"),
        "filament_end_gcode must still inject at the first toolchange; got {texts:?}"
    );
    assert!(
        !texts.iter().any(|t| *t == "FCHG"),
        "change_filament_gcode must be skipped at the first toolchange; got {texts:?}"
    );
}

// ── ADR-0075: `is_multi_extruder` reads the host extruder count ──────────

/// The time-lapse gate is `is_multi_extruder` (canonical
/// `GCode::process_layer`), which this port now reads from the host
/// (`host-services.extruder-count`) instead of inferring it from a toolchange in
/// the stream. Closes `DEV-168` clause (c).
fn timelapse_gate_run(extruder_count: u32, with_toolchange: bool) -> GcodeOutputBuilder {
    let mut commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
        GCodeCommand::Raw {
            text: ";Z:0.2".into(),
        },
    ];
    if with_toolchange {
        commands.push(GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        });
    }
    let config = [
        ("printer_structure", ConfigValue::String("corexy".into())),
        ("time_lapse_gcode", ConfigValue::String("T=2".into())),
    ];
    slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: extruder_count.max(1),
            extruder_count,
            filament_map: (0..extruder_count.max(1)).map(|_| 0).collect(),
        },
        || run(&config, &commands),
    )
}

/// Packet 20 AC-10: smooth timelapse with the prime tower enabled suppresses
/// `InjectionSite::TimeLapse` on every topology (`GCode.cpp::process_layer`),
/// while traditional spellings and `enable_prime_tower = false` keep the
/// pre-existing `printer_structure`/`extruder_count` gate.
#[test]
fn smooth_timelapse_suppresses_traditional_snapshots() {
    let base: Vec<(&str, ConfigValue)> = vec![
        ("time_lapse_gcode", ConfigValue::String("TIMELAPSE".into())),
        ("layer_change_gcode", ConfigValue::String("CHANGE".into())),
    ];

    let two_extruders = slicer_sdk::host::ToolTopology {
        tool_count: 2,
        extruder_count: 2,
        filament_map: vec![0, 1],
    };
    for smooth in ["smooth", "1"] {
        for structure in ["undefine", "corexy"] {
            let mut pairs = base.clone();
            pairs.push(("enable_prime_tower", ConfigValue::Bool(true)));
            pairs.push(("timelapse_type", ConfigValue::String(smooth.into())));
            pairs.push(("printer_structure", ConfigValue::String(structure.into())));
            for topology in [
                slicer_sdk::host::ToolTopology::single(),
                two_extruders.clone(),
            ] {
                let raws = slicer_sdk::host::with_tool_topology(topology, || {
                    raw_texts(&run(&pairs, &one_layer_commands()))
                });
                assert!(
                    !raws.iter().any(|text| text == "TIMELAPSE"),
                    "enable_prime_tower=true + timelapse_type={smooth} structure={structure} \
                     must suppress traditional timelapse regardless of extruder_count; got {raws:?}"
                );
                assert!(
                    raws.iter().any(|text| text == "CHANGE"),
                    "smooth suppression must not remove layer_change_gcode; got {raws:?}"
                );
            }
        }
    }

    // Traditional spellings keep the existing printer_structure gate on a
    // single-extruder machine.
    for traditional in ["traditional", "0"] {
        let mut pairs = base.clone();
        pairs.push(("enable_prime_tower", ConfigValue::Bool(true)));
        pairs.push(("timelapse_type", ConfigValue::String(traditional.into())));
        pairs.push(("printer_structure", ConfigValue::String("undefine".into())));
        let injects =
            slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
                raw_texts(&run(&pairs, &one_layer_commands()))
            });
        assert!(
            injects.iter().any(|text| text == "TIMELAPSE"),
            "traditional timelapse on an undefined single-extruder machine must inject; got {injects:?}"
        );

        let suppressed =
            slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
                raw_texts(&run(&pairs, &one_layer_commands()))
            });
        *pairs.last_mut().expect("printer_structure pair") =
            ("printer_structure", ConfigValue::String("corexy".into()));
        let corexy =
            slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
                raw_texts(&run(&pairs, &one_layer_commands()))
            });
        assert!(
            !corexy.iter().any(|text| text == "TIMELAPSE"),
            "traditional timelapse on a single-extruder corexy must still be suppressed; got {corexy:?}"
        );
        assert!(suppressed.iter().any(|text| text == "TIMELAPSE"));
    }

    // enable_prime_tower=false leaves smooth in the existing structure gate.
    let mut pairs = base.clone();
    pairs.push(("enable_prime_tower", ConfigValue::Bool(false)));
    pairs.push(("timelapse_type", ConfigValue::String("smooth".into())));
    pairs.push(("printer_structure", ConfigValue::String("undefine".into())));
    let injects =
        slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
            raw_texts(&run(&pairs, &one_layer_commands()))
        });
    assert!(
        injects.iter().any(|text| text == "TIMELAPSE"),
        "enable_prime_tower=false + smooth on undefine must match the old gate (inject); got {injects:?}"
    );
    *pairs.last_mut().expect("printer_structure pair") =
        ("printer_structure", ConfigValue::String("corexy".into()));
    let suppressed =
        slicer_sdk::host::with_tool_topology(slicer_sdk::host::ToolTopology::single(), || {
            raw_texts(&run(&pairs, &one_layer_commands()))
        });
    assert!(
        !suppressed.iter().any(|text| text == "TIMELAPSE"),
        "enable_prime_tower=false + smooth on single-extruder corexy keeps old suppression; got {suppressed:?}"
    );
}

/// Packet 20 AC-18: `wait_for_temp_on_wipe_tower` emits a non-blocking preheat
/// temperature ahead of `ToolChange { to: 1 }` and a blocking wait immediately
/// before the first wipe-tower extrusion (`GCode::set_extruder` `defer_temp_wait`
/// + `WipeTower2::toolchange_Change`).
#[test]
fn wait_for_temp_on_wipe_tower_defers_blocking_wait_to_tower() {
    let commands = vec![
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
        GCodeCommand::Raw {
            text: ";Z:0.2".into(),
        },
        GCodeCommand::Raw {
            text: ";HEIGHT:0.2".into(),
        },
        GCodeCommand::Raw {
            text: ";LAYER_CHANGE".into(),
        },
        GCodeCommand::Raw {
            text: ";Z:0.4".into(),
        },
        GCodeCommand::Raw {
            text: ";HEIGHT:0.2".into(),
        },
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::Move {
            x: Some(10.0),
            y: Some(10.0),
            z: Some(0.4),
            e: Some(0.01),
            f: Some(1800.0),
            role: ExtrusionRole::WipeTower,
        },
    ];

    // Canonical `WipeTower2::wait_for_temp_enabled` is
    // `wait_for_temp_on_wipe_tower && !single_extruder_multi_material`, so the
    // deferred wait fixture sets SEMM off (packet 67 gate closure).
    let enabled_pairs = [
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wait_for_temp_on_wipe_tower", ConfigValue::Bool(true)),
        ("single_extruder_multi_material", ConfigValue::Bool(false)),
        (
            "nozzle_temperature",
            ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(230)]),
        ),
    ];
    let output = run(&enabled_pairs, &commands);
    let emitted = output.commands();
    let temperatures: Vec<(usize, u32, f32, bool)> = emitted
        .iter()
        .enumerate()
        .filter_map(|(index, command)| match command {
            GcodeOutputCommand::Command(GCodeCommand::Temperature {
                tool,
                celsius,
                wait,
            }) => Some((index, *tool, *celsius, *wait)),
            _ => None,
        })
        .collect();
    let tool_change_at = emitted
        .iter()
        .position(|command| {
            matches!(
                command,
                GcodeOutputCommand::Command(GCodeCommand::ToolChange { to: 1, .. })
            )
        })
        .expect("ToolChange to tool 1 must be re-emitted");
    let wipe_move_at = emitted
        .iter()
        .position(|command| {
            matches!(
                command,
                GcodeOutputCommand::Command(GCodeCommand::Move {
                    role: ExtrusionRole::WipeTower,
                    ..
                })
            )
        })
        .expect("wipe-tower Move must be re-emitted");

    assert_eq!(
        temperatures.len(),
        2,
        "expected one preheat and one blocking wait, got {temperatures:?}"
    );
    let (preheat_at, preheat_tool, preheat_c, preheat_wait) = temperatures[0];
    assert_eq!((preheat_tool, preheat_c, preheat_wait), (1, 230.0, false));
    assert!(
        preheat_at < tool_change_at,
        "non-blocking M104 must precede ToolChange({tool_change_at}), got {preheat_at}"
    );
    let (wait_at, wait_tool, wait_c, wait_wait) = temperatures[1];
    assert_eq!((wait_tool, wait_c, wait_wait), (1, 230.0, true));
    assert!(
        tool_change_at < wait_at && wait_at < wipe_move_at,
        "blocking M109 must sit between ToolChange({tool_change_at}) and tower wipe ({wipe_move_at}), got {wait_at}"
    );

    // Default false: neither temperature command is synthesized.
    let disabled_output = run(
        &[
            ("enable_prime_tower", ConfigValue::Bool(true)),
            (
                "nozzle_temperature",
                ConfigValue::List(vec![ConfigValue::Int(200), ConfigValue::Int(230)]),
            ),
        ],
        &commands,
    );
    let any_temperature = disabled_output.commands().iter().any(|command| {
        matches!(
            command,
            GcodeOutputCommand::Command(GCodeCommand::Temperature { .. })
        )
    });
    assert!(
        !any_temperature,
        "wait_for_temp_on_wipe_tower=false must emit no wait temperatures; got {:?}",
        disabled_output.commands()
    );
}

#[test]
fn timelapse_gate_reads_extruder_count_not_the_command_stream() {
    // Two extruders: the gate opens even with no ToolChange in the stream.
    let two_extruders = timelapse_gate_run(2, false);
    assert!(
        raw_texts(&two_extruders).iter().any(|text| text == "T=2"),
        "a multi-extruder machine injects the time-lapse template; got {:?}",
        raw_texts(&two_extruders)
    );

    // One extruder, ToolChange present: the canonical gate still suppresses.
    let one_extruder = timelapse_gate_run(1, true);
    assert!(
        !raw_texts(&one_extruder).iter().any(|text| text == "T=2"),
        "a single-extruder corexy machine suppresses time-lapse even with a toolchange; got {:?}",
        raw_texts(&one_extruder)
    );
}

// ---------------------------------------------------------------------------
// Packet 72: fast-purge `flush_temperatures` placeholder switching
// ---------------------------------------------------------------------------

const FLUSH_TEMP_TEMPLATE: &str =
    "; [flush_temperatures] [flush_temperatures[0]] [flush_temperatures[1]] [filament_flush_temp]";

fn flush_temp_config(
    mode: &str,
    flush_temp: ConfigValue,
    flush_temp_fast: ConfigValue,
    range_high: ConfigValue,
) -> Vec<(String, ConfigValue)> {
    vec![
        (
            "machine_start_gcode".to_string(),
            ConfigValue::String(format!("START {FLUSH_TEMP_TEMPLATE}")),
        ),
        (
            "change_filament_gcode".to_string(),
            ConfigValue::String(format!("CHANGE {FLUSH_TEMP_TEMPLATE}")),
        ),
        (
            "machine_end_gcode".to_string(),
            ConfigValue::String(format!("END {FLUSH_TEMP_TEMPLATE}")),
        ),
        (
            "prime_volume_mode".to_string(),
            ConfigValue::String(mode.to_string()),
        ),
        ("filament_flush_temp".to_string(), flush_temp),
        ("filament_flush_temp_fast".to_string(), flush_temp_fast),
        ("nozzle_temperature_range_high".to_string(), range_high),
    ]
}

fn run_tool_pairs(pairs: &[(String, ConfigValue)], tool_count: u32) -> Vec<String> {
    let borrowed: Vec<(&str, ConfigValue)> = pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count,
            extruder_count: tool_count.max(1),
            filament_map: (0..tool_count.max(1)).collect(),
        },
        || {
            let output = run(
                &borrowed,
                &[GCodeCommand::ToolChange {
                    after_entity_index: 0,
                    from: 0,
                    to: 1,
                }],
            );
            raw_texts(&output)
        },
    )
}

/// AC-5: `flush_temperatures` / `flush_temperatures[i]` switch from
/// `filament_flush_temp` to `filament_flush_temp_fast` under `Saving`/`Default`
/// parity and `Fast` (`GCode::update_placeholder_parser_with_variant_params`,
/// `GCode::set_extruder`, `WipeTowerIntegration::append_tcr`), with `0`
/// falling back to `nozzle_temperature_range_high(t)` and raw
/// `[filament_flush_temp]` staying invariant.
#[test]
fn flush_temperatures_fast_mode_switches_and_keeps_raw_flush_temp() {
    let flush_temp = || ConfigValue::List(vec![ConfigValue::Int(220), ConfigValue::Int(0)]);
    let flush_temp_fast = || ConfigValue::List(vec![ConfigValue::Int(265), ConfigValue::Int(0)]);
    let range_high = || ConfigValue::List(vec![ConfigValue::Int(240), ConfigValue::Int(250)]);

    for mode in ["Default", "Saving"] {
        let pairs = flush_temp_config(mode, flush_temp(), flush_temp_fast(), range_high());
        let texts = run_tool_pairs(&pairs, 2);
        for expected in [
            "START ; 220 220 250 220",
            "CHANGE ; 220 220 250 220",
            "END ; 220 220 250 220",
        ] {
            assert!(
                texts.iter().any(|text| text == expected),
                "{mode}: expected {expected:?} at its site; got {texts:?}"
            );
        }
    }

    let fast_pairs = flush_temp_config("Fast", flush_temp(), flush_temp_fast(), range_high());
    let fast_texts = run_tool_pairs(&fast_pairs, 2);
    for expected in [
        "START ; 265 265 250 220",
        "CHANGE ; 265 265 250 220",
        "END ; 265 265 250 220",
    ] {
        assert!(
            fast_texts.iter().any(|text| text == expected),
            "Fast: expected {expected:?} at its site; got {fast_texts:?}"
        );
    }
}

/// AC-N3: in `Fast` mode a zero `filament_flush_temp_fast` falls back to
/// `nozzle_temperature_range_high(t)` and never emits `0`; raw
/// `[filament_flush_temp_fast]` / `[filament_flush_temp_fast[i]]` still expose
/// the raw authored values.
#[test]
fn flush_temperatures_fast_mode_zero_fallback_and_raw_fast_placeholders() {
    let range_high = ConfigValue::List(vec![ConfigValue::Int(240), ConfigValue::Int(250)]);
    let flush_temp = ConfigValue::List(vec![ConfigValue::Int(220), ConfigValue::Int(0)]);

    // Per-tool fast vector [0, 0]: both entries fall back to range high.
    let zero_vec_pairs = flush_temp_config(
        "Fast",
        flush_temp.clone(),
        ConfigValue::List(vec![ConfigValue::Int(0), ConfigValue::Int(0)]),
        range_high.clone(),
    );
    let zero_vec_texts = run_tool_pairs(&zero_vec_pairs, 2);
    assert!(
        zero_vec_texts
            .iter()
            .any(|text| text == "START ; 240 240 250 220"),
        "zero fast flush temps must fall back to [240, 250]; got {zero_vec_texts:?}"
    );

    // Scalar 0 on a two-tool print: per-tool lookup falls back to each tool's
    // range-high entry ([240, 250]).
    let zero_scalar_pairs = flush_temp_config("Fast", flush_temp, ConfigValue::Int(0), range_high);
    let zero_scalar_texts = run_tool_pairs(&zero_scalar_pairs, 2);
    assert!(
        zero_scalar_texts
            .iter()
            .any(|text| text == "START ; 240 240 250 220"),
        "scalar zero fast flush temp must fall back per tool; got {zero_scalar_texts:?}"
    );

    // Raw fast placeholders resolve from the tool vector without the derived
    // zero fallback rewriting them.
    let raw_pairs = vec![
        (
            "machine_start_gcode".to_string(),
            ConfigValue::String(
                "RAW [filament_flush_temp_fast] [filament_flush_temp_fast[0]] [filament_flush_temp_fast[1]]"
                    .to_string(),
            ),
        ),
        (
            "prime_volume_mode".to_string(),
            ConfigValue::String("Fast".to_string()),
        ),
        (
            "filament_flush_temp_fast".to_string(),
            ConfigValue::List(vec![ConfigValue::Int(265), ConfigValue::Int(0)]),
        ),
    ];
    let raw_texts_out = run_tool_pairs(&raw_pairs, 2);
    assert!(
        raw_texts_out
            .iter()
            .any(|text| text == "RAW 265 265 0"),
        "raw [filament_flush_temp_fast] placeholders must resolve authored values; got {raw_texts_out:?}"
    );
}

// ---------------------------------------------------------------------------
// Packet orca-feature-gaps_22: long_retraction(s)_when_cut placeholders
// ---------------------------------------------------------------------------

/// AC-7: `machine-gcode-emit.toml` declares `long_retractions_when_cut` with
/// no `default` (host-key rule), and both canonical placeholder spellings are
/// published: singular `[long_retraction_when_cut]` follows the active tool's
/// `1`/`0`, plural `[long_retractions_when_cut]` is the comma-separated
/// per-tool list.
#[test]
fn long_retraction_placeholder() {
    // Manifest declaration shape: bool, no default.
    let manifest: toml::Value = toml::from_str(include_str!("../machine-gcode-emit.toml"))
        .expect("machine-gcode-emit.toml must parse");
    let entry = manifest["config"]["schema"]
        .get("long_retractions_when_cut")
        .expect("long_retractions_when_cut must be declared in the manifest");
    assert_eq!(entry["type"].as_str(), Some("bool"));
    assert!(
        entry.get("default").is_none(),
        "host key long_retractions_when_cut must carry no module default"
    );

    let template = "TEMPLATE [long_retraction_when_cut] / [long_retractions_when_cut]";
    let commands = [
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::ToolChange {
            after_entity_index: 1,
            from: 1,
            to: 0,
        },
    ];

    // Root-vector fixture (from_map form; per-tool indexing fallback).
    let pairs = [
        (
            "machine_start_gcode".to_string(),
            ConfigValue::String(format!("START {template}")),
        ),
        (
            "change_filament_gcode".to_string(),
            ConfigValue::String(format!("CHANGE {template}")),
        ),
        (
            "long_retractions_when_cut".to_string(),
            ConfigValue::List(vec![ConfigValue::Bool(false), ConfigValue::Bool(true)]),
        ),
    ];
    let borrowed: Vec<(&str, ConfigValue)> = pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    let rendered = slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        || raw_texts(&run(&borrowed, &commands)),
    );
    assert!(
        rendered.iter().any(|text| text == "START TEMPLATE 0 / 0,1"),
        "tool 0 singular/plural must render 0 / 0,1; got {rendered:?}"
    );
    assert!(
        rendered
            .iter()
            .any(|text| text == "CHANGE TEMPLATE 1 / 0,1"),
        "tool 1 singular/plural must render 1 / 0,1; got {rendered:?}"
    );

    // Scoped tool-view fixture (`ConfigView::for_tool` production path).
    let parent_pairs = [
        (
            "machine_start_gcode",
            ConfigValue::String(format!("START {template}")),
        ),
        (
            "change_filament_gcode",
            ConfigValue::String(format!("CHANGE {template}")),
        ),
    ];
    let parent_map = with_declared_defaults(&parent_pairs);
    let tool_views = std::collections::BTreeMap::from([
        (
            0u32,
            ConfigView::from_map(std::collections::HashMap::from([(
                "long_retractions_when_cut".to_string(),
                ConfigValue::Bool(false),
            )])),
        ),
        (
            1u32,
            ConfigView::from_map(std::collections::HashMap::from([(
                "long_retractions_when_cut".to_string(),
                ConfigValue::Bool(true),
            )])),
        ),
    ]);
    let cfg = ConfigView::from_map(parent_map)
        .with_scoped_views(tool_views, std::collections::BTreeMap::new());
    let scoped_rendered = slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        || {
            let module = MachineGcodeEmit::from_config(&cfg).expect("from_config");
            let mut output = GcodeOutputBuilder::new();
            module
                .run_gcode_postprocess(&commands, &mut output, &cfg)
                .expect("run_gcode_postprocess");
            raw_texts(&output)
        },
    );
    assert!(
        scoped_rendered
            .iter()
            .any(|text| text == "START TEMPLATE 0 / 0,1"),
        "scoped tool 0 singular/plural must render 0 / 0,1; got {scoped_rendered:?}"
    );
    assert!(
        scoped_rendered
            .iter()
            .any(|text| text == "CHANGE TEMPLATE 1 / 0,1"),
        "scoped tool 1 singular/plural must render 1 / 0,1; got {scoped_rendered:?}"
    );
}

/// Packet orca-feature-gaps_23 AC-8: the cut/EC distance host keys are
/// declared in the manifest without a module default and publish both the
/// singular active-tool placeholders and the plural comma-separated lists.
#[test]
fn cut_and_ec_distance_placeholders() {
    let manifest: toml::Value = toml::from_str(include_str!("../machine-gcode-emit.toml"))
        .expect("machine-gcode-emit.toml must parse");
    for key in [
        "retraction_distances_when_cut",
        "retraction_distances_when_ec",
    ] {
        let entry = manifest["config"]["schema"]
            .get(key)
            .unwrap_or_else(|| panic!("{key} must be declared in the manifest"));
        assert_eq!(entry["type"].as_str(), Some("float"), "{key} type");
        assert!(
            entry.get("default").is_none(),
            "host key {key} must carry no module default"
        );
    }

    let template = "TEMPLATE cut=[retraction_distance_when_cut]/[retraction_distances_when_cut] ec=[retraction_distance_when_ec]/[retraction_distances_when_ec]";
    let commands = [
        GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        },
        GCodeCommand::ToolChange {
            after_entity_index: 1,
            from: 1,
            to: 0,
        },
    ];

    // Root-vector fixture (from_map form; per-tool indexing fallback).
    let pairs = [
        (
            "machine_start_gcode".to_string(),
            ConfigValue::String(format!("START {template}")),
        ),
        (
            "change_filament_gcode".to_string(),
            ConfigValue::String(format!("CHANGE {template}")),
        ),
        (
            "retraction_distances_when_cut".to_string(),
            ConfigValue::List(vec![ConfigValue::Float(18.0), ConfigValue::Float(14.0)]),
        ),
        (
            "retraction_distances_when_ec".to_string(),
            ConfigValue::List(vec![ConfigValue::Float(10.0), ConfigValue::Float(6.0)]),
        ),
    ];
    let borrowed: Vec<(&str, ConfigValue)> = pairs
        .iter()
        .map(|(key, value)| (key.as_str(), value.clone()))
        .collect();
    let rendered = slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        || raw_texts(&run(&borrowed, &commands)),
    );
    assert!(
        rendered
            .iter()
            .any(|text| text == "START TEMPLATE cut=18/18,14 ec=10/10,6"),
        "tool 0 singular/plural must render 18/18,14 and 10/10,6; got {rendered:?}"
    );
    assert!(
        rendered
            .iter()
            .any(|text| text == "CHANGE TEMPLATE cut=14/18,14 ec=6/10,6"),
        "tool 1 singular/plural must render 14/18,14 and 6/10,6; got {rendered:?}"
    );
    assert!(
        rendered
            .iter()
            .any(|text| text == "CHANGE TEMPLATE cut=18/18,14 ec=10/10,6"),
        "returning to tool 0 must render tool 0 singular values; got {rendered:?}"
    );

    // Scoped tool-view fixture (`ConfigView::for_tool` production path).
    let parent_pairs = [
        (
            "machine_start_gcode",
            ConfigValue::String(format!("START {template}")),
        ),
        (
            "change_filament_gcode",
            ConfigValue::String(format!("CHANGE {template}")),
        ),
    ];
    let parent_map = with_declared_defaults(&parent_pairs);
    let tool_views = std::collections::BTreeMap::from([
        (
            0u32,
            ConfigView::from_map(std::collections::HashMap::from([
                (
                    "retraction_distances_when_cut".to_string(),
                    ConfigValue::Float(18.0),
                ),
                (
                    "retraction_distances_when_ec".to_string(),
                    ConfigValue::Float(10.0),
                ),
            ])),
        ),
        (
            1u32,
            ConfigView::from_map(std::collections::HashMap::from([
                (
                    "retraction_distances_when_cut".to_string(),
                    ConfigValue::Float(14.0),
                ),
                (
                    "retraction_distances_when_ec".to_string(),
                    ConfigValue::Float(6.0),
                ),
            ])),
        ),
    ]);
    let cfg = ConfigView::from_map(parent_map)
        .with_scoped_views(tool_views, std::collections::BTreeMap::new());
    let scoped_rendered = slicer_sdk::host::with_tool_topology(
        slicer_sdk::host::ToolTopology {
            tool_count: 2,
            extruder_count: 2,
            filament_map: vec![0, 1],
        },
        || {
            let module = MachineGcodeEmit::from_config(&cfg).expect("from_config");
            let mut output = GcodeOutputBuilder::new();
            module
                .run_gcode_postprocess(&commands, &mut output, &cfg)
                .expect("run_gcode_postprocess");
            raw_texts(&output)
        },
    );
    assert!(
        scoped_rendered
            .iter()
            .any(|text| text == "START TEMPLATE cut=18/18,14 ec=10/10,6"),
        "scoped tool 0 singular/plural must render from for_tool views; got {scoped_rendered:?}"
    );
    assert!(
        scoped_rendered
            .iter()
            .any(|text| text == "CHANGE TEMPLATE cut=14/18,14 ec=6/10,6"),
        "scoped tool 1 singular/plural must render from for_tool views; got {scoped_rendered:?}"
    );
}

/// Packet 05 AC-9: the manifest declares `start_end_points`,
/// `bed_exclude_area` and the six host-injected `travel_point_*` keys with
/// no module default, and a multi-tool template referencing all six resolves
/// to numeric values with no unresolved-key warning naming any of them.
#[test]
fn manifest_declares_travel_path_keys_and_placeholders_resolve() {
    let manifest: toml::Value = toml::from_str(include_str!("../machine-gcode-emit.toml"))
        .expect("machine-gcode-emit.toml must parse");
    let schema = manifest["config"]["schema"]
        .as_table()
        .expect("config.schema table");

    for (key, expected_type, expected_group) in [
        ("start_end_points", "float-list", "Machine G-code"),
        ("bed_exclude_area", "float-list", "Printer"),
        ("travel_point_1_x", "float", "Machine G-code"),
        ("travel_point_1_y", "float", "Machine G-code"),
        ("travel_point_2_x", "float", "Machine G-code"),
        ("travel_point_2_y", "float", "Machine G-code"),
        ("travel_point_3_x", "float", "Machine G-code"),
        ("travel_point_3_y", "float", "Machine G-code"),
    ] {
        let entry = schema
            .get(key)
            .unwrap_or_else(|| panic!("manifest must declare {key}"));
        assert_eq!(entry["type"].as_str(), Some(expected_type), "{key} type");
        assert!(
            entry.get("default").is_none(),
            "{key} must carry no module default, got {:?}",
            entry.get("default")
        );
        assert_eq!(entry["group"].as_str(), Some(expected_group), "{key} group");
    }
    assert_eq!(
        schema["bed_exclude_area"]["display"].as_str(),
        Some("Excluded bed area")
    );
    assert_eq!(schema["bed_exclude_area"]["advanced"].as_bool(), Some(true));
    assert_eq!(
        schema["start_end_points"]["display"].as_str(),
        Some("Start End Points")
    );
    for index in 1..=3 {
        for (axis, axis_label) in [("x", "X"), ("y", "Y")] {
            let key = format!("travel_point_{index}_{axis}");
            let expected = format!("Travel Point {index} {axis_label} (host-injected)");
            let entry = schema
                .get(&key)
                .unwrap_or_else(|| panic!("manifest must declare {key}"));
            assert_eq!(
                entry["display"].as_str(),
                Some(expected.as_str()),
                "{key} display"
            );
        }
    }

    let template = "TRAVEL [travel_point_1_x] [travel_point_1_y] [travel_point_2_x] [travel_point_2_y] [travel_point_3_x] [travel_point_3_y]";
    let pairs = [
        (
            "change_filament_gcode",
            ConfigValue::String(template.to_string()),
        ),
        ("travel_point_1_x", ConfigValue::Float(48.0)),
        ("travel_point_1_y", ConfigValue::Float(0.0)),
        ("travel_point_2_x", ConfigValue::Float(48.0)),
        ("travel_point_2_y", ConfigValue::Float(0.0)),
        ("travel_point_3_x", ConfigValue::Float(48.0)),
        ("travel_point_3_y", ConfigValue::Float(245.0)),
    ];
    install_log_capture();
    let rendered = raw_texts(&run(
        &pairs,
        &[GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to: 1,
        }],
    ));
    let logs = take_log_messages();
    assert!(
        rendered
            .iter()
            .any(|text| text == "TRAVEL 48 0 48 0 48 245"),
        "all six travel_point placeholders must resolve to numeric values; got {rendered:?}"
    );
    for (_, message) in &logs {
        for key in [
            "travel_point_1_x",
            "travel_point_1_y",
            "travel_point_2_x",
            "travel_point_2_y",
            "travel_point_3_x",
            "travel_point_3_y",
        ] {
            assert!(
                !message.contains(key),
                "no unresolved-key warning may name {key}; got: {message}"
            );
        }
    }
}
