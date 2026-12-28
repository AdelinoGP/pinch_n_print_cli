//! Packet orca-feature-gaps_24: G-code output modes, object labels/firmware
//! exclusion markers, verbose extrusion diagnostics, and config-block skip.
//!
//! Canonical references (`OrcaSlicerDocumented`):
//! - `GCode.cpp` `GCode::set_object_info` / `GCode::process_layer` / `GCode::_do_export`
//! - `GCodeWriter.cpp` object start/end label emission and `full_gcode_comment`
//! - `PrintConfig.cpp` `PrintConfigDef::init_fff_params`

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_gcode::{
    DefaultGCodeEmitter, DefaultGCodeSerializer, GCodeEmitter, GCodeSerializer, GcodeFlavor,
    ThumbnailAwareSerializer,
};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR, LayerCollectionIR,
    Point3WithWidth, PrintEntity, PrintMetadata, RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

// ============================================================================
// Fixtures
// ============================================================================

fn pt(x: f32, y: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn entity(object: &str, entity_id: u64, x: f32, role: ExtrusionRole) -> PrintEntity {
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![pt(x, 0.2), pt(x + 1.0, 0.2)],
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: object.to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn layer(entities: Vec<PrintEntity>) -> LayerCollectionIR {
    LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: entities,
        ..LayerCollectionIR::default()
    }
}

/// Three runs in one layer: part-a, part-b, part-a.
fn three_run_layer() -> LayerCollectionIR {
    layer(vec![
        entity("part-a", 1, 10.0, ExtrusionRole::OuterWall),
        entity("part-b", 2, 20.0, ExtrusionRole::OuterWall),
        entity("part-a", 3, 30.0, ExtrusionRole::OuterWall),
    ])
}

fn resolved_config(entries: &[(&str, ConfigValue)]) -> ResolvedConfig {
    let mut config = ResolvedConfig::default();
    for (key, value) in entries {
        config.extensions.insert((*key).to_string(), value.clone());
    }
    config
}

fn emitter_with_flavor(
    flavor: GcodeFlavor,
    entries: &[(&str, ConfigValue)],
) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new("gcode-output-modes-tdd".to_string())
        .with_resolved_config(resolved_config(entries))
        .with_flavor(flavor)
}

fn raw_texts(commands: &[GCodeCommand]) -> Vec<&str> {
    commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

fn index_of_raw(commands: &[GCodeCommand], text: &str) -> usize {
    commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Raw { text: raw } if raw == text))
        .unwrap_or_else(|| panic!("command stream must contain the raw line {text:?}"))
}

// ============================================================================
// AC-1 — Klipper object runs
// ============================================================================

#[test]
fn exclude_object_klipper_runs() {
    let rows = vec![three_run_layer()];
    let enabled = emitter_with_flavor(
        GcodeFlavor::Klipper,
        &[("exclude_object", ConfigValue::Bool(true))],
    )
    .emit_gcode(&rows)
    .expect("emit with exclude_object=true");
    let texts = raw_texts(&enabled.commands);

    // Hand-derived hex of the raw IDs (`pnp_` + lowercase UTF-8 bytes).
    let token_a = "pnp_706172742d61";
    let token_b = "pnp_706172742d62";
    assert_eq!(
        texts
            .iter()
            .filter(|text| **text == format!("EXCLUDE_OBJECT_DEFINE NAME={token_a}"))
            .count(),
        1,
        "exactly one sorted EXCLUDE_OBJECT_DEFINE for part-a; texts: {texts:#?}"
    );
    assert_eq!(
        texts
            .iter()
            .filter(|text| **text == format!("EXCLUDE_OBJECT_DEFINE NAME={token_b}"))
            .count(),
        1,
        "exactly one sorted EXCLUDE_OBJECT_DEFINE for part-b; texts: {texts:#?}"
    );
    let define_a = texts
        .iter()
        .position(|text| *text == format!("EXCLUDE_OBJECT_DEFINE NAME={token_a}"))
        .unwrap();
    let define_b = texts
        .iter()
        .position(|text| *text == format!("EXCLUDE_OBJECT_DEFINE NAME={token_b}"))
        .unwrap();
    assert!(
        define_a < define_b,
        "definitions must be sorted by raw ID (part-a before part-b)"
    );

    let starts: Vec<(usize, &str)> = texts
        .iter()
        .enumerate()
        .filter_map(|(index, text)| {
            text.strip_prefix("EXCLUDE_OBJECT_START NAME=")
                .map(|name| (index, name))
        })
        .collect();
    let ends: Vec<(usize, &str)> = texts
        .iter()
        .enumerate()
        .filter_map(|(index, text)| {
            text.strip_prefix("EXCLUDE_OBJECT_END NAME=")
                .map(|name| (index, name))
        })
        .collect();
    assert_eq!(
        starts.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
        vec![token_a, token_b, token_a],
        "three runs part-a, part-b, part-a must open in run order"
    );
    assert_eq!(
        ends.iter().map(|(_, name)| *name).collect::<Vec<_>>(),
        vec![token_a, token_b, token_a],
        "three runs part-a, part-b, part-a must close in run order"
    );
    for ((start_index, start_name), (end_index, end_name)) in starts.iter().zip(ends.iter()) {
        assert_eq!(start_name, end_name);
        assert!(
            start_index < end_index,
            "run {start_name} must close after it opens"
        );
    }
    assert!(
        starts[0].0 < ends[0].0 && ends[0].0 < starts[1].0 && starts[1].0 < ends[1].0,
        "runs must be bracketed sequentially, not nested"
    );
    assert!(
        !texts.iter().any(|text| text.starts_with("M486")),
        "Klipper must not emit M486 lines"
    );

    // Default exclude_object = false: zero firmware exclusion lines.
    let default = emitter_with_flavor(GcodeFlavor::Klipper, &[])
        .emit_gcode(&rows)
        .expect("emit with default exclude_object");
    let default_texts = raw_texts(&default.commands);
    assert!(
        default_texts
            .iter()
            .all(|text| !text.starts_with("EXCLUDE_OBJECT_") && !text.starts_with("M486")),
        "default exclude_object=false must emit zero EXCLUDE_OBJECT_/M486 lines; got {default_texts:#?}"
    );
}

// ============================================================================
// AC-2 — firmware marker matrix
// ============================================================================

#[test]
fn exclude_object_firmware_matrix() {
    let rows = vec![three_run_layer()];
    let expected_tokens = ["pnp_706172742d61", "pnp_706172742d62"];

    for flavor in [
        GcodeFlavor::Marlin,
        GcodeFlavor::Marlin2,
        GcodeFlavor::RepRapFirmware,
    ] {
        let gcode = emitter_with_flavor(flavor, &[("exclude_object", ConfigValue::Bool(true))])
            .emit_gcode(&rows)
            .expect("emit firmware exclusion matrix");
        let texts = raw_texts(&gcode.commands);
        assert!(
            texts
                .iter()
                .all(|text| !text.starts_with("EXCLUDE_OBJECT_")),
            "{flavor:?} must emit zero EXCLUDE_OBJECT_* lines; got {texts:#?}"
        );

        // Sorted raw IDs → 0-based ordinals part-a=0, part-b=1.
        let layer_change = index_of_raw(&gcode.commands, ";LAYER_CHANGE");
        let run_markers: Vec<&str> = raw_texts(&gcode.commands[layer_change..])
            .into_iter()
            .filter(|text| text.starts_with("M486 S"))
            .collect();
        assert_eq!(
            run_markers,
            vec!["M486 S0", "M486 S-1", "M486 S1", "M486 S-1", "M486 S0", "M486 S-1"],
            "{flavor:?} must bracket runs with sorted-ordinal M486 S<n> / M486 S-1"
        );

        // Leading definition block matches GCode::set_object_info's shape
        // (before the first layer marker).
        let definition_texts = raw_texts(&gcode.commands[..layer_change]);
        for token in expected_tokens {
            assert!(
                definition_texts.iter().any(|text| text.contains(token)),
                "{flavor:?} leading definition block must name {token}; got {definition_texts:#?}"
            );
        }
    }

    // Repetier: no exclusion commands in either positions.
    let repetier = emitter_with_flavor(
        GcodeFlavor::Repetier,
        &[("exclude_object", ConfigValue::Bool(true))],
    )
    .emit_gcode(&rows)
    .expect("emit Repetier exclude_object");
    let texts = raw_texts(&repetier.commands);
    assert!(
        texts
            .iter()
            .all(|text| !text.starts_with("M486") && !text.starts_with("EXCLUDE_OBJECT_")),
        "Repetier must emit zero M486 or EXCLUDE_OBJECT_ lines; got {texts:#?}"
    );
}

// ============================================================================
// AC-3 — human labels and injection guard
// ============================================================================

#[test]
fn human_object_labels_and_injection_guard() {
    let rows = vec![three_run_layer()];
    let default = emitter_with_flavor(GcodeFlavor::Marlin, &[])
        .emit_gcode(&rows)
        .expect("emit default labels");
    let texts = raw_texts(&default.commands);
    let label_lines: Vec<&str> = texts
        .iter()
        .copied()
        .filter(|text| text.starts_with("; OBJECT_"))
        .collect();
    assert_eq!(
        label_lines,
        vec![
            "; OBJECT_START id=part-a",
            "; OBJECT_END id=part-a",
            "; OBJECT_START id=part-b",
            "; OBJECT_END id=part-b",
            "; OBJECT_START id=part-a",
            "; OBJECT_END id=part-a",
        ],
        "default gcode_label_objects=true must bracket every run in run order"
    );

    // gcode_label_objects=false removes the comments without suppressing
    // exclude_object firmware markers.
    let firmware_only = emitter_with_flavor(
        GcodeFlavor::Klipper,
        &[
            ("gcode_label_objects", ConfigValue::Bool(false)),
            ("exclude_object", ConfigValue::Bool(true)),
        ],
    )
    .emit_gcode(&rows)
    .expect("emit labels off + markers on");
    let firmware_texts = raw_texts(&firmware_only.commands);
    assert!(
        firmware_texts
            .iter()
            .all(|text| !text.starts_with("; OBJECT_")),
        "gcode_label_objects=false must remove human labels; got {firmware_texts:#?}"
    );
    assert_eq!(
        firmware_texts
            .iter()
            .filter(|text| text.starts_with("EXCLUDE_OBJECT_START NAME="))
            .count(),
        3,
        "firmware markers must remain intact when human labels are disabled"
    );

    // Injection guard: CR/LF in an object ID must not create a new G-code line.
    let hostile_id = "bad\r\nG1 X99";
    let hostile_rows = vec![layer(vec![
        entity(hostile_id, 1, 10.0, ExtrusionRole::OuterWall),
        entity("safe", 2, 20.0, ExtrusionRole::OuterWall),
    ])];
    let hostile = emitter_with_flavor(
        GcodeFlavor::Klipper,
        &[
            ("exclude_object", ConfigValue::Bool(true)),
            ("gcode_label_objects", ConfigValue::Bool(true)),
        ],
    )
    .emit_gcode(&hostile_rows)
    .expect("emit hostile object id");
    let hostile_texts = raw_texts(&hostile.commands);
    assert!(
        hostile_texts
            .iter()
            .all(|text| !text.contains('\n') && !text.contains('\r')),
        "no raw command may carry an injected newline; got {hostile_texts:#?}"
    );
    // Each `\r` and `\n` becomes `_`, so CRLF renders as two underscores.
    assert!(
        hostile_texts.contains(&"; OBJECT_START id=bad__G1 X99"),
        "comment ID must escape CR/LF to `_`; got {hostile_texts:#?}"
    );
    assert!(
        hostile_texts.contains(&"; OBJECT_END id=bad__G1 X99"),
        "comment end ID must escape CR/LF to `_`; got {hostile_texts:#?}"
    );
    // Hex of UTF-8 bytes: "bad\r\nG1 X99".
    let hostile_token = "pnp_6261640d0a473120583939";
    assert!(
        hostile_texts.contains(&format!("EXCLUDE_OBJECT_DEFINE NAME={hostile_token}").as_str()),
        "firmware token must hex-encode the raw ID bytes; got {hostile_texts:#?}"
    );
    assert!(
        hostile_texts.contains(&format!("EXCLUDE_OBJECT_START NAME={hostile_token}").as_str()),
        "firmware start marker must use the hex token; got {hostile_texts:#?}"
    );

    // Serialized output: the hostile ID must never appear as an executable line.
    let text = DefaultGCodeSerializer::new()
        .serialize_gcode(&hostile)
        .expect("serialize hostile stream");
    assert!(
        !text.lines().any(|line| line.trim() == "G1 X99"),
        "an object ID must never inject an executable G1 line"
    );
    assert!(
        text.lines()
            .any(|line| line == "; OBJECT_START id=bad__G1 X99"),
        "serialized output must carry the escaped label line"
    );
}

// ============================================================================
// AC-5 — verbose extrusion diagnostics
// ============================================================================

#[test]
fn verbose_extrusion_comments_gate() {
    // One two-segment sparse-infill entity, one travel-only entity, and one
    // zero-extrusion entity (duplicate points ⇒ zero distance ⇒ zero E).
    let two_segment = PrintEntity {
        entity_id: 1,
        path: ExtrusionPath3D {
            points: vec![pt(0.0, 0.2), pt(1.0, 0.2), pt(2.0, 0.2)],
            ..extrusion_path3d_base(ExtrusionRole::SparseInfill)
        },
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "part-a".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::SparseInfill)
    };
    let travel_only = entity(
        "part-a",
        2,
        30.0,
        ExtrusionRole::Custom("Travel".to_string()),
    );
    let zero_e = PrintEntity {
        entity_id: 3,
        path: ExtrusionPath3D {
            points: vec![pt(5.0, 5.0), pt(5.0, 5.0)],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "part-a".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    let rows = vec![layer(vec![two_segment, travel_only, zero_e])];

    let verbose = emitter_with_flavor(
        GcodeFlavor::Marlin,
        &[("gcode_comments", ConfigValue::Bool(true))],
    )
    .emit_gcode(&rows)
    .expect("emit with gcode_comments=true");
    let verbose_texts = raw_texts(&verbose.commands);
    let filament_comments: Vec<&str> = verbose_texts
        .iter()
        .copied()
        .filter(|text| text.starts_with("; filament:"))
        .collect();
    assert_eq!(
        filament_comments,
        vec!["; filament: tool=0 role=Sparse infill"],
        "exactly one diagnostic for the single extrusion entity, none for travel-only/zero-E; got {filament_comments:#?}"
    );
    let comment_index = index_of_raw(&verbose.commands, "; filament: tool=0 role=Sparse infill");
    let first_extruding = verbose
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::Move { e: Some(_), .. }))
        .expect("fixture must contain an extruding move");
    assert!(
        comment_index < first_extruding,
        "the diagnostic must precede the entity's first extruding move \
         (comment {comment_index}, first extruding move {first_extruding})"
    );

    let default = emitter_with_flavor(GcodeFlavor::Marlin, &[])
        .emit_gcode(&rows)
        .expect("emit with default gcode_comments");
    let default_texts = raw_texts(&default.commands);
    assert!(
        default_texts
            .iter()
            .all(|text| !text.starts_with("; filament:")),
        "gcode_comments=false must omit the verbose diagnostic; got {default_texts:#?}"
    );
    // Structural preview comments stay unconditional.
    for expected in [
        ";LAYER_CHANGE",
        ";Z:0.2",
        ";HEIGHT:0.2",
        ";TYPE:Sparse infill",
    ] {
        assert!(
            default_texts.contains(&expected),
            "structural preview comment {expected:?} must remain at gcode_comments=false; got {default_texts:#?}"
        );
    }
}

// ============================================================================
// AC-6 — gcode_skip_config_block
// ============================================================================

fn sample_ir() -> GCodeIR {
    GCodeIR {
        commands: vec![
            GCodeCommand::Move {
                x: Some(1.0),
                y: Some(2.0),
                z: Some(0.2),
                e: None,
                f: Some(6000.0),
                role: ExtrusionRole::Custom("Travel".to_string()),
            },
            GCodeCommand::Move {
                x: Some(2.0),
                y: Some(2.0),
                z: Some(0.2),
                e: Some(0.05),
                f: Some(3600.0),
                role: ExtrusionRole::OuterWall,
            },
        ],
        metadata: PrintMetadata {
            layer_count: 1,
            filament_used_mm: vec![12.0],
            slicer_version: "gcode-output-modes-tdd".to_string(),
            ..Default::default()
        },
        ..Default::default()
    }
}

fn serialize_with_skip(entries: Vec<(&str, ConfigValue)>) -> String {
    let raw_config: HashMap<String, ConfigValue> = entries
        .into_iter()
        .map(|(key, value)| (key.to_string(), value))
        .collect();
    let serializer =
        ThumbnailAwareSerializer::new(Box::new(DefaultGCodeSerializer::new()), None, raw_config);
    serializer
        .serialize_gcode(&sample_ir())
        .expect("serialize with ThumbnailAwareSerializer")
}

#[test]
fn skip_config_block_gate() {
    let default_output = serialize_with_skip(Vec::new());
    assert!(
        default_output.contains("; CONFIG_BLOCK_START")
            && default_output.contains("; CONFIG_BLOCK_END"),
        "default (absent key) output must carry the CONFIG_BLOCK"
    );
    let default_prefix = &default_output[..default_output
        .find("; CONFIG_BLOCK_START")
        .expect("default output carries CONFIG_BLOCK_START")];

    let explicit_false =
        serialize_with_skip(vec![("gcode_skip_config_block", ConfigValue::Bool(false))]);
    assert!(
        explicit_false.contains("; CONFIG_BLOCK_START")
            && explicit_false.contains("; CONFIG_BLOCK_END"),
        "gcode_skip_config_block=false must emit the CONFIG_BLOCK"
    );
    let false_prefix = &explicit_false[..explicit_false
        .find("; CONFIG_BLOCK_START")
        .expect("explicit-false output carries CONFIG_BLOCK_START")];
    assert_eq!(
        default_prefix, false_prefix,
        "header and executable body must be byte-identical at false / absent"
    );
    // Re-serializing the same input at default is deterministic (byte-identical).
    assert_eq!(default_output, serialize_with_skip(Vec::new()));

    let skipped = serialize_with_skip(vec![("gcode_skip_config_block", ConfigValue::Bool(true))]);
    assert!(
        !skipped.contains("; CONFIG_BLOCK_START") && !skipped.contains("; CONFIG_BLOCK_END"),
        "gcode_skip_config_block=true must omit the ENTIRE config block; got tail: {:?}",
        &skipped[skipped.len().saturating_sub(400)..]
    );
    assert_eq!(
        skipped, default_prefix,
        "skipping the config block must preserve the header and executable body byte-for-byte"
    );
    assert!(skipped.contains("; HEADER_BLOCK_START"));
    assert!(skipped.contains("G1 X2 Y2 Z0.2 E0.05000 F3600"));
}
