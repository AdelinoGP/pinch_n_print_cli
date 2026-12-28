//! By-object inter-object transition: manifest keys and the module splice.
//!
//! Acceptance tests of
//! `docs/spec_packets/orca-feature-gaps_59_inter-object-block-completeness`:
//! AC-1 (manifest), AC-2–AC-5 and AC-N1–AC-N4 (the `ByObjectTransition`
//! splice before every `;OBJECT:` marker after the first).
//!
//! Canonical ground for AC-1 (`PrintConfig.cpp`): `printing_by_object_gcode`
//! is `coString`, empty default, `multiline`, `comAdvanced`, label
//! "Between Object G-code". `multiline` has no manifest attribute, and the
//! sibling template keys omit it.
//!
//! `gcode_flavor` is a `HOST_RUNTIME_KEYS` row
//! (`crates/slicer-ir/src/resolved_config.rs`: `string`, `default: None`,
//! `SCOPE_PRINTER`). `assemble_registry` lets a module co-declare a host key,
//! but a module default would raise `RegistryWarning::ModuleDefaultForHostKey`
//! and would never win, so the module declaration carries no `default` — the
//! `printable_area` no-default precedent in `wipe-tower.toml`.
//!
//! Splice fixtures are hand-built `GCodeCommand` streams run through
//! `MachineGcodeEmit::run_gcode_postprocess`. Every expected temperature line
//! is hand-derived from canonical `GCodeWriter::set_temperature` (`<code> S<t>`
//! then ` T<n>` / ` P<n>` only with multiple extruders, then
//! ` ; set nozzle temperature`) and `GCodeWriter::set_bed_temperature`
//! (`M140 S<t> ; set bed temperature`, suppressed when equal to the writer's
//! last bed temperature). No golden G-code.

#![allow(missing_docs)]

use machine_gcode_emit::MachineGcodeEmit;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, GCodeCommand};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::test_support::{install_log_capture, take_log_messages};
use slicer_sdk::host::LogLevel;
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::GcodeOutputCommand;
use slicer_sdk::traits::PostpassModule;
use toml::Value;

// ---------------------------------------------------------------------------
// Manifest helpers (AC-1)
// ---------------------------------------------------------------------------

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("machine-gcode-emit.toml");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        panic!(
            "machine-gcode-emit.toml must be readable at {}: {e}",
            path.display()
        )
    });
    text.parse::<Value>()
        .expect("machine-gcode-emit.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|c| c.get("schema"))
        .and_then(|s| s.get(key))
        .unwrap_or_else(|| panic!("machine-gcode-emit.toml is missing [config.schema.{key}]"))
}

// ---------------------------------------------------------------------------
// Run helpers (shape copied from machine_gcode_emit_tdd.rs)
// ---------------------------------------------------------------------------

/// Required declared keys seeded at their manifest defaults when a test config
/// omits them, mirroring production `seed_registry_defaults`.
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

fn run(config_pairs: &[(&str, ConfigValue)], commands: &[GCodeCommand]) -> GcodeOutputBuilder {
    let (result, output) = try_run(config_pairs, commands);
    result.expect("run_gcode_postprocess must succeed");
    output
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

/// Every output command, unwrapped to its `GCodeCommand`.
fn out_commands(output: &GcodeOutputBuilder) -> Vec<GCodeCommand> {
    output
        .commands()
        .iter()
        .filter_map(|c| match c {
            GcodeOutputCommand::Command(cmd) => Some(cmd.clone()),
            _ => None,
        })
        .collect()
}

fn s(text: &str) -> ConfigValue {
    ConfigValue::String(text.to_string())
}

fn raw(text: &str) -> GCodeCommand {
    GCodeCommand::Raw {
        text: text.to_string(),
    }
}

fn extrude() -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(1.0),
        y: Some(1.0),
        z: None,
        e: Some(0.1),
        f: None,
        role: ExtrusionRole::OuterWall,
    }
}

/// The emitter's boundary Z-only lift.
fn lift() -> GCodeCommand {
    GCodeCommand::Move {
        x: None,
        y: None,
        z: Some(5.0),
        e: None,
        f: None,
        role: ExtrusionRole::OuterWall,
    }
}

/// The emitter's boundary XY travel to the incoming instance.
fn travel() -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(110.0),
        y: Some(10.0),
        z: None,
        e: None,
        f: None,
        role: ExtrusionRole::OuterWall,
    }
}

/// One emitted instance: its `;OBJECT:` marker, then one marker triple plus
/// one extrusion per layer.
fn instance(id: &str, layer_zs: &[&str]) -> Vec<GCodeCommand> {
    let mut cmds = vec![raw(&format!(";OBJECT:{id}"))];
    for z in layer_zs {
        cmds.push(raw(";LAYER_CHANGE"));
        cmds.push(raw(&format!(";Z:{z}")));
        cmds.push(raw(";HEIGHT:0.2"));
        cmds.push(extrude());
    }
    cmds
}

/// The emitter's motion half of a transition: optional boundary toolchange,
/// lift, travel.
fn boundary(toolchange_to: Option<u32>) -> Vec<GCodeCommand> {
    let mut cmds = Vec::new();
    if let Some(to) = toolchange_to {
        cmds.push(GCodeCommand::ToolChange {
            after_entity_index: 0,
            from: 0,
            to,
        });
    }
    cmds.push(lift());
    cmds.push(travel());
    cmds
}

/// Two single-layer instances `a` and `b` with a boundary between them.
fn two_instances(toolchange_to: Option<u32>) -> Vec<GCodeCommand> {
    let mut cmds = instance("a", &["0.2"]);
    cmds.extend(boundary(toolchange_to));
    cmds.extend(instance("b", &["0.2"]));
    cmds
}

/// Three single-layer instances `a`, `b`, `c`.
fn three_instances() -> Vec<GCodeCommand> {
    let mut cmds = instance("a", &["0.2"]);
    cmds.extend(boundary(None));
    cmds.extend(instance("b", &["0.2"]));
    cmds.extend(boundary(None));
    cmds.extend(instance("c", &["0.2"]));
    cmds
}

fn marker_index(cmds: &[GCodeCommand], id: &str) -> usize {
    let marker = raw(&format!(";OBJECT:{id}"));
    let hits: Vec<usize> = cmds
        .iter()
        .enumerate()
        .filter(|(_, c)| **c == marker)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(
        hits.len(),
        1,
        "marker ;OBJECT:{id} must be re-emitted exactly once: {cmds:?}"
    );
    hits[0]
}

const M104_200: &str = "M104 S200 ; set nozzle temperature";
const G10_200: &str = "G10 S200 ; set nozzle temperature";
const M140_60: &str = "M140 S60 ; set bed temperature";

// ---------------------------------------------------------------------------
// AC-1
// ---------------------------------------------------------------------------

/// AC-1: both transition keys are declared, and `gcode_flavor` stays
/// host-owned (`type = "string"`, no `default`).
#[test]
fn manifest_declares_by_object_keys() {
    let m = manifest();

    let by_object = schema_entry(&m, "printing_by_object_gcode");
    assert_eq!(
        by_object.get("type").and_then(Value::as_str),
        Some("string"),
        "canonical `printing_by_object_gcode` is `coString`"
    );
    assert_eq!(
        by_object.get("default").and_then(Value::as_str),
        Some(""),
        "canonical `printing_by_object_gcode` default is the empty string"
    );
    assert_eq!(
        by_object.get("advanced").and_then(Value::as_bool),
        Some(true),
        "canonical `printing_by_object_gcode` is `comAdvanced`"
    );
    assert_eq!(
        by_object.get("display").and_then(Value::as_str),
        Some("Between Object G-code"),
        "canonical `printing_by_object_gcode` label"
    );
    assert_eq!(
        by_object.get("group").and_then(Value::as_str),
        Some("Machine G-code"),
        "the transition key belongs to the machine G-code group"
    );

    let flavor = schema_entry(&m, "gcode_flavor");
    assert_eq!(
        flavor.get("type").and_then(Value::as_str),
        Some("string"),
        "module `gcode_flavor` must match the host row's `string` type"
    );
    assert!(
        flavor.get("default").is_none(),
        "a module default for `gcode_flavor` raises \
         `RegistryWarning::ModuleDefaultForHostKey` and never wins; got {:?}",
        flavor.get("default")
    );
}

// ---------------------------------------------------------------------------
// AC-2: placement and order
// ---------------------------------------------------------------------------

/// AC-2. Canonical `GCode::_do_export`'s `finished_objects > 0` block writes
/// travel, then `_print_first_layer_bed_temperature`, then
/// `_print_first_layer_extruder_temperatures`, then the resolved
/// `printing_by_object_gcode` — all before the incoming object's first layer.
#[test]
fn transition_splices_before_incoming_marker() {
    let output = run(
        &[(
            "printing_by_object_gcode",
            s("M117 obj [current_object_idx]"),
        )],
        &two_instances(None),
    );
    let cmds = out_commands(&output);
    let b = marker_index(&cmds, "b");
    assert_eq!(
        &cmds[b - 3..=b],
        &[travel(), raw(M104_200), raw("M117 obj 1"), raw(";OBJECT:b")],
        "travel, nozzle, template, marker must be contiguous: {cmds:?}"
    );
    // Nothing is spliced before the first marker.
    assert_eq!(
        cmds[0],
        raw(";OBJECT:a"),
        "the first instance gets no transition: {cmds:?}"
    );
    assert_eq!(
        raw_texts(&output)
            .iter()
            .filter(|t| t.starts_with("M117 obj") || t.starts_with("M104"))
            .count(),
        2,
        "exactly one transition is spliced for two instances: {cmds:?}"
    );

    // An empty or whitespace-only template still gets canonical's automatic
    // nozzle line, and no blank Raw.
    for template in ["", "  \n\t "] {
        let output = run(
            &[("printing_by_object_gcode", s(template))],
            &two_instances(None),
        );
        let cmds = out_commands(&output);
        let b = marker_index(&cmds, "b");
        assert_eq!(
            &cmds[b - 2..=b],
            &[travel(), raw(M104_200), raw(";OBJECT:b")],
            "blank template {template:?}: nozzle line only, then the marker: {cmds:?}"
        );
        assert!(
            raw_texts(&output).iter().all(|t| !t.trim().is_empty()),
            "blank template {template:?} must emit no blank Raw: {cmds:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-3: current_object_idx is persistent parser state
// ---------------------------------------------------------------------------

/// AC-3. Canonical `GCode::_do_export` sets `current_object_idx = 0` at export
/// start and `int(finished_objects)` at each transition through the persistent
/// `placeholder_parser().set`, so every later template (layer, toolchange,
/// end) sees the latest value.
#[test]
fn current_object_idx_is_persistent() {
    let mut stream = three_instances();
    // A toolchange inside the third instance: its filament-start site must
    // see the third instance's index.
    stream.push(GCodeCommand::ToolChange {
        after_entity_index: 0,
        from: 0,
        to: 1,
    });
    let pairs = [
        ("machine_start_gcode", s("S[current_object_idx]")),
        ("layer_change_gcode", s("L[current_object_idx]")),
        ("filament_start_gcode", s("FS[current_object_idx]")),
        ("printing_by_object_gcode", s("obj [current_object_idx]")),
        ("machine_end_gcode", s("E[current_object_idx]")),
    ];
    let templated = |output: &GcodeOutputBuilder| -> Vec<String> {
        raw_texts(output)
            .into_iter()
            .filter(|t| {
                t.starts_with("obj ")
                    || ["S", "L", "FS", "E"].iter().any(|p| {
                        t.strip_prefix(p)
                            .is_some_and(|rest| rest.chars().all(|c| c.is_ascii_digit()))
                    })
            })
            .collect()
    };
    let expected = ["S0", "L0", "obj 1", "L1", "obj 2", "L2", "FS2", "E2"];
    let output = run(&pairs, &stream);
    assert_eq!(templated(&output), expected, "{:?}", raw_texts(&output));

    // A config key named `current_object_idx` cannot shadow the walk value.
    let mut shadowed = pairs.to_vec();
    shadowed.push(("current_object_idx", ConfigValue::Int(99)));
    let output = run(&shadowed, &stream);
    assert_eq!(
        templated(&output),
        expected,
        "a config key must not shadow the walk value: {:?}",
        raw_texts(&output)
    );
}

// ---------------------------------------------------------------------------
// AC-4: nozzle spelling
// ---------------------------------------------------------------------------

/// AC-4. `GCodeWriter::set_temperature(temp, wait = false, tool)` forces
/// `tool = -1` unless `multiple_extruders`; the flavour overload spells RRF as
/// `G10 S<t> P<n>` and every other flavour as `M104 S<t> T<n>`.
#[test]
fn nozzle_temperature_spelling() {
    let cases: [(Option<&str>, Option<u32>, &str); 4] = [
        (None, None, M104_200),
        (Some("reprapfirmware"), None, G10_200),
        (None, Some(1), "M104 S200 T1 ; set nozzle temperature"),
        (
            Some("reprapfirmware"),
            Some(1),
            "G10 S200 P1 ; set nozzle temperature",
        ),
    ];
    for (flavor, toolchange_to, expected) in cases {
        let mut pairs = vec![];
        if let Some(flavor) = flavor {
            pairs.push(("gcode_flavor", s(flavor)));
        }
        let output = run(&pairs, &two_instances(toolchange_to));
        let cmds = out_commands(&output);
        let b = marker_index(&cmds, "b");
        assert_eq!(
            &cmds[b - 2..=b],
            &[travel(), raw(expected), raw(";OBJECT:b")],
            "flavor {flavor:?}, boundary toolchange {toolchange_to:?}: {cmds:?}"
        );
    }

    // `_print_first_layer_extruder_temperatures` writes only when `temp > 0`.
    let output = run(
        &[("nozzle_temperature_initial_layer", ConfigValue::Int(0))],
        &two_instances(None),
    );
    let cmds = out_commands(&output);
    let b = marker_index(&cmds, "b");
    assert_eq!(
        cmds[b - 1],
        travel(),
        "a zero nozzle temperature writes no line: {cmds:?}"
    );
    assert!(
        raw_texts(&output)
            .iter()
            .all(|t| !t.starts_with("M104") && !t.starts_with("G10")),
        "a zero nozzle temperature writes no line: {cmds:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-5: bed writer state under Klipper
// ---------------------------------------------------------------------------

/// AC-5. Under Klipper `GCode::_do_export` skips the start-time
/// `_print_first_layer_bed_temperature`, so writer state stays at the
/// `GCodeWriter` constructor's 0. The first transition's
/// `GCodeWriter::set_bed_temperature(60)` therefore writes; the second is
/// de-duped by the equality check.
#[test]
fn klipper_bed_temperature_emits_once() {
    let output = run(&[("gcode_flavor", s("klipper"))], &three_instances());
    let cmds = out_commands(&output);
    let texts = raw_texts(&output);
    assert_eq!(
        texts.iter().filter(|t| t.as_str() == M140_60).count(),
        1,
        "exactly one bed line: {texts:?}"
    );
    let b = marker_index(&cmds, "b");
    assert_eq!(
        &cmds[b - 3..=b],
        &[travel(), raw(M140_60), raw(M104_200), raw(";OBJECT:b")],
        "bed precedes nozzle at the first transition: {cmds:?}"
    );
    let c = marker_index(&cmds, "c");
    assert_eq!(
        &cmds[c - 2..=c],
        &[travel(), raw(M104_200), raw(";OBJECT:c")],
        "the second transition's bed line is de-duped: {cmds:?}"
    );
}

// ---------------------------------------------------------------------------
// AC-N1: nozzle suppression
// ---------------------------------------------------------------------------

/// AC-N1. Canonical `custom_gcode_sets_temperature(gcode, 104, 109,
/// include_g10 = flavor == RepRapFirmware)`: a line-leading `M104` / `M109`
/// counts with or without `S`; `G10` counts only under RRF and only with a
/// parsed `S<int>`. When it counts, `_print_first_layer_extruder_temperatures`
/// writes nothing.
#[test]
fn nozzle_suppression_matches_canonical_scan() {
    let suppressed: [(Option<&str>, &str); 5] = [
        (None, "M109 S230"),
        (None, "  M104 S230"),
        (None, "M104"),
        (Some("reprapfirmware"), "G10 S230"),
        (None, "G1 X0\nM104 S230"),
    ];
    for (flavor, template) in suppressed {
        let mut pairs = vec![("printing_by_object_gcode", s(template))];
        if let Some(flavor) = flavor {
            pairs.push(("gcode_flavor", s(flavor)));
        }
        let output = run(&pairs, &two_instances(None));
        let cmds = out_commands(&output);
        let b = marker_index(&cmds, "b");
        assert_eq!(
            &cmds[b - 2..=b],
            &[travel(), raw(template), raw(";OBJECT:b")],
            "template {template:?} (flavor {flavor:?}) sets the nozzle: no automatic line: {cmds:?}"
        );
    }

    let kept: [(Option<&str>, &str, &str); 5] = [
        (None, "; M104 S230", M104_200),
        (None, "M1040 S1", M104_200),
        (None, "m104 S230", M104_200),
        (Some("reprapfirmware"), "G10 P0", G10_200),
        (None, "G10 S230", M104_200),
    ];
    for (flavor, template, automatic) in kept {
        let mut pairs = vec![("printing_by_object_gcode", s(template))];
        if let Some(flavor) = flavor {
            pairs.push(("gcode_flavor", s(flavor)));
        }
        let output = run(&pairs, &two_instances(None));
        let cmds = out_commands(&output);
        let b = marker_index(&cmds, "b");
        assert_eq!(
            &cmds[b - 3..=b],
            &[travel(), raw(automatic), raw(template), raw(";OBJECT:b")],
            "template {template:?} (flavor {flavor:?}) does not set the nozzle: {cmds:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-N2: bed de-dupe controls
// ---------------------------------------------------------------------------

/// AC-N2. `GCodeWriter::set_bed_temperature` returns `""` when the target
/// equals writer state. Writer state is synced by the non-Klipper start call,
/// by `GCode::process_layer`'s second-layer transition, and by every boundary
/// `_print_first_layer_bed_temperature` — including one whose template sets
/// the bed (`M140`/`M190`), which suppresses the line but still syncs state to
/// the computed value, not the template's `S` (`#if 0`).
#[test]
fn bed_dedupe_and_suppression() {
    let no_m140 = |output: &GcodeOutputBuilder, case: &str| {
        let texts = raw_texts(output);
        assert!(
            texts.iter().all(|t| !t.starts_with("M140")),
            "{case}: no M140 expected: {texts:?}"
        );
    };

    // Absent flavour: the start sync already holds 60.
    let output = run(&[], &three_instances());
    no_m140(&output, "absent flavour");

    // Klipper, first instance prints two layers: the second-layer transition
    // syncs state before the boundary.
    let mut stream = instance("a", &["0.2", "0.4"]);
    stream.extend(boundary(None));
    stream.extend(instance("b", &["0.2"]));
    let output = run(&[("gcode_flavor", s("klipper"))], &stream);
    no_m140(&output, "klipper, two-layer first instance");

    // Klipper, single-layer instances, template sets the bed.
    let output = run(
        &[
            ("gcode_flavor", s("klipper")),
            ("printing_by_object_gcode", s("M190 S70")),
        ],
        &three_instances(),
    );
    no_m140(&output, "klipper, M190 template");
    let cmds = out_commands(&output);
    for id in ["b", "c"] {
        let at = marker_index(&cmds, id);
        assert_eq!(
            &cmds[at - 3..=at],
            &[
                travel(),
                raw(M104_200),
                raw("M190 S70"),
                raw(&format!(";OBJECT:{id}"))
            ],
            "transition before {id}: template emitted, no automatic bed: {cmds:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-N3: no transition without a second marker
// ---------------------------------------------------------------------------

/// AC-N3. Canonical writes the block only for `finished_objects > 0`; a
/// by-layer stream (no marker) and a single-object stream (one marker) never
/// reach it.
#[test]
fn no_transition_without_second_marker() {
    let mut no_marker = Vec::new();
    for z in ["0.2", "0.4"] {
        no_marker.push(raw(";LAYER_CHANGE"));
        no_marker.push(raw(&format!(";Z:{z}")));
        no_marker.push(raw(";HEIGHT:0.2"));
        no_marker.push(extrude());
    }
    let one_marker = instance("a", &["0.2", "0.4"]);

    for (label, stream) in [("no marker", no_marker), ("one marker", one_marker)] {
        let output = run(
            &[
                // Klipper would emit M140 at a transition (AC-5), so its
                // absence here is meaningful.
                ("gcode_flavor", s("klipper")),
                (
                    "printing_by_object_gcode",
                    s("M117 obj [current_object_idx]"),
                ),
                ("machine_start_gcode", s("START")),
                ("machine_end_gcode", s("END")),
                ("layer_change_gcode", s("L[current_object_idx]")),
            ],
            &stream,
        );
        let texts = raw_texts(&output);
        assert!(
            texts.iter().all(|t| !t.starts_with("M104")
                && !t.starts_with("G10")
                && !t.starts_with("M140")
                && !t.starts_with("M117 obj")),
            "{label}: no transition lines expected: {texts:?}"
        );
        let input_raws = stream
            .iter()
            .filter(|c| matches!(c, GCodeCommand::Raw { .. }))
            .count();
        // start + end + one layer_change_gcode per layer (two layers).
        assert_eq!(
            texts.len(),
            input_raws + 2 + 2,
            "{label}: only start, end and layer templates are added: {texts:?}"
        );
        let layer_lines: Vec<&String> = texts.iter().filter(|t| t.starts_with('L')).collect();
        assert_eq!(
            layer_lines,
            vec!["L0", "L0"],
            "{label}: current_object_idx is 0 throughout: {texts:?}"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-N4: unresolved placeholders
// ---------------------------------------------------------------------------

/// AC-N4. An unknown `[key]` in `printing_by_object_gcode` passes through
/// verbatim and joins the single aggregated warn-and-pass, named by its
/// registry label.
#[test]
fn unresolved_by_object_placeholder_warns() {
    install_log_capture();
    let (result, output) = try_run(
        &[("printing_by_object_gcode", s("M117 [no_such_key]"))],
        &two_instances(None),
    );
    let logs = take_log_messages();

    result.expect("an unresolved by-object placeholder must not fail the slice");
    let cmds = out_commands(&output);
    let b = marker_index(&cmds, "b");
    assert_eq!(
        cmds[b - 1],
        raw("M117 [no_such_key]"),
        "the unresolved template passes through verbatim before the marker: {cmds:?}"
    );
    let warnings: Vec<&str> = logs
        .iter()
        .filter(|(level, _)| *level == LogLevel::Warn)
        .map(|(_, message)| message.as_str())
        .collect();
    assert_eq!(
        warnings.len(),
        1,
        "exactly one aggregated warning: {logs:?}"
    );
    assert!(
        warnings[0].contains("[no_such_key]")
            && warnings[0].contains("printing_by_object_gcode (ByObjectTransition)"),
        "the warning names the key and the registry label: {warnings:?}"
    );
}

/// AC-5 (packet `orca-feature-gaps_70`): with plate keys present and
/// `hot_plate_temp_initial_layer = 70`, `hot_plate_temp = 60`, object 1's
/// second layer syncs the module's writer state to the other-layers 60 (the
/// emitter's layer-2 `M140 S60`), so the inter-object transition before
/// `;OBJECT:b` emits `M140 S70` under both Marlin and Klipper, and updates
/// writer state to 70 (`GCode::_do_export`'s `_print_first_layer_bed_temperature`
/// at `wait = false`). Non-Klipper also synthesizes the start-time `M190 S70`
/// (the start template is absent here); Klipper skips it.
#[test]
fn plate_selected_bed_temperature_transitions_per_object() {
    for flavor in [None, Some("klipper")] {
        let mut pairs = vec![
            ("curr_bed_type", s("High Temp Plate")),
            ("hot_plate_temp_initial_layer", ConfigValue::Int(70)),
            ("hot_plate_temp", ConfigValue::Int(60)),
        ];
        if let Some(flavor) = flavor {
            pairs.push(("gcode_flavor", s(flavor)));
        }
        let mut stream = instance("a", &["0.2", "0.4"]);
        stream.extend(boundary(None));
        stream.extend(instance("b", &["0.2", "0.4"]));
        let output = run(&pairs, &stream);
        let cmds = out_commands(&output);
        let texts = raw_texts(&output);

        let m190: Vec<&String> = texts
            .iter()
            .filter(|text| text.starts_with("M190"))
            .collect();
        if flavor.is_none() {
            assert_eq!(
                m190,
                vec![&"M190 S70 ; set bed temperature and wait for it to be reached".to_string()],
                "non-Klipper PrintStart synthesizes M190 from the initial-layer plate temp: {texts:?}"
            );
        } else {
            assert!(
                m190.is_empty(),
                "Klipper skips the start-time bed sync: {texts:?}"
            );
        }

        let b = marker_index(&cmds, "b");
        assert_eq!(
            &cmds[b - 3..=b],
            &[
                travel(),
                raw("M140 S70 ; set bed temperature"),
                raw(M104_200),
                raw(";OBJECT:b")
            ],
            "flavor {flavor:?}: the transition must emit the initial-layer plate temp after object 1's layer-2 sync set 60: {cmds:?}"
        );
        assert_eq!(
            texts
                .iter()
                .filter(|text| *text == "M140 S70 ; set bed temperature")
                .count(),
            1,
            "flavor {flavor:?}: exactly one transition M140: {texts:?}"
        );
    }
}
