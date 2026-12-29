#![allow(missing_docs)]

//! Packet `orca-feature-gaps_29_printer-timing-emitter` (P49): printer timing
//! and cost keys drive host-side print-time estimation and footer statistics.
//!
//! Canonical references (read-only, OrcaSlicerDocumented):
//! - `PrintConfig.cpp` `PrintConfigDef::init_fff_params`: four scalar `coFloat`
//!   declarations, default `0.0` (`machine_load_filament_time`,
//!   `machine_unload_filament_time`, `machine_tool_change_time`, `time_cost`).
//! - `GCodeProcessor.cpp` `GCodeProcessor::process_filament_change`: per-change
//!   `filament_load_time` / `filament_unload_time` / `tool_change_time`
//!   composition collapsed to the plain `load + unload + tool_change` sum
//!   (DEV-260(a)).
//! - `GCode.cpp` `GCode::update_print_estimated_stats`:
//!   `time_cost * (normal_print_time / 3600.0)` (DEV-260(b)).

use std::collections::BTreeMap;

use slicer_gcode::estimator::estimate_print_with_elapsed;
use slicer_gcode::{
    config_block_padding_rows, estimate_print, filament_stats_comment_block,
    filament_stats_comment_block_with_time_cost, take_last_emit_estimate, DefaultGCodeEmitter,
    EstimatorLimits, GCodeEmitError, GCodeEmitter, PrintEstimate, PRINTER_TIMING_NEGATIVE,
};
use slicer_ir::resolved_config::{SCOPE_PRINTER, WHOLE_PRINT_ONLY_SCOPES};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, FeedrateConfig, GCodeCommand, GCodeIR,
    LayerCollectionIR, Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig, VectorScope,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const TIMING_KEYS: [&str; 3] = [
    "machine_load_filament_time",
    "machine_unload_filament_time",
    "machine_tool_change_time",
];
const ALL_KEYS: [&str; 4] = [
    "machine_load_filament_time",
    "machine_unload_filament_time",
    "machine_tool_change_time",
    "time_cost",
];

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn timing_field(cfg: &ResolvedConfig, key: &str) -> Option<f32> {
    match key {
        "machine_load_filament_time" => cfg.machine_load_filament_time,
        "machine_unload_filament_time" => cfg.machine_unload_filament_time,
        "machine_tool_change_time" => cfg.machine_tool_change_time,
        "time_cost" => cfg.time_cost,
        other => panic!("unknown timing key {other}"),
    }
}

fn configured(values: &[(&str, f32)]) -> ResolvedConfig {
    let mut cfg = ResolvedConfig::default();
    for (key, value) in values {
        let applied = cfg
            .apply_cli_key(key, &ConfigValue::Float(f64::from(*value)))
            .expect("finite float must type-check");
        assert!(applied, "{key} must be a recognized typed field");
    }
    cfg
}

fn point(x: f32, y: f32, z: f32) -> Point3WithWidth {
    Point3WithWidth {
        x,
        y,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    }
}

fn outer_wall_entity(entity_id: u64) -> PrintEntity {
    let role = ExtrusionRole::OuterWall;
    PrintEntity {
        entity_id,
        path: ExtrusionPath3D {
            points: vec![point(0.0, 0.0, 0.2), point(10.0, 0.0, 0.2)],
            ..extrusion_path3d_base(role.clone())
        },
        tool_index: 0,
        region_key: RegionKey {
            region_id: entity_id,
            global_layer_index: 0,
            object_id: "obj".to_string(),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(role)
    }
}

fn single_layer() -> Vec<LayerCollectionIR> {
    vec![LayerCollectionIR {
        global_layer_index: 0,
        z: 0.2,
        ordered_entities: vec![outer_wall_entity(1)],
        ..Default::default()
    }]
}

fn emitter_with(cfg: ResolvedConfig) -> DefaultGCodeEmitter {
    DefaultGCodeEmitter::new_with_config("pkt29-test".to_string(), FeedrateConfig::default())
        .with_resolved_config(cfg)
}

fn raw_lines(ir: &GCodeIR) -> Vec<&str> {
    ir.commands
        .iter()
        .filter_map(|command| match command {
            GCodeCommand::Raw { text } => Some(text.as_str()),
            _ => None,
        })
        .collect()
}

/// A simple two-tool stream with exactly one `ToolChange`.
fn one_toolchange_ir() -> GCodeIR {
    let travel = ExtrusionRole::Custom("Travel".to_string());
    GCodeIR {
        commands: vec![
            GCodeCommand::Move {
                x: Some(0.0),
                y: Some(0.0),
                z: Some(0.2),
                e: None,
                f: Some(3000.0),
                role: travel.clone(),
            },
            GCodeCommand::Move {
                x: Some(20.0),
                y: Some(0.0),
                z: Some(0.2),
                e: Some(0.5),
                f: Some(1800.0),
                role: ExtrusionRole::OuterWall,
            },
            GCodeCommand::ToolChange {
                after_entity_index: 0,
                from: 0,
                to: 1,
            },
            GCodeCommand::Move {
                x: Some(20.0),
                y: Some(20.0),
                z: Some(0.2),
                e: Some(1.0),
                f: Some(1800.0),
                role: ExtrusionRole::OuterWall,
            },
        ],
        ..Default::default()
    }
}

// ---------------------------------------------------------------------------
// AC-1: schema
// ---------------------------------------------------------------------------

#[test]
fn schema_declares_four_keys() {
    let default = ResolvedConfig::default();
    let schema = ResolvedConfig::host_config_keys();
    for key in ALL_KEYS {
        let row = schema
            .iter()
            .find(|row| row.key == key)
            .unwrap_or_else(|| panic!("{key} must be declared as a host schema key"));
        assert_eq!(row.field_type, "float", "{key} must be a scalar float");
        assert_eq!(row.scope, SCOPE_PRINTER, "{key} must carry @printer scope");
        assert_eq!(
            row.vector_scope,
            VectorScope::None,
            "{key} must be scalar-global, never a vector"
        );
        assert_eq!(
            row.denied_scopes, WHOLE_PRINT_ONLY_SCOPES,
            "{key} must deny every sub-print scope in canonical order"
        );
        assert_eq!(
            timing_field(&default, key),
            None,
            "{key} must default to unset (omitted) so CONFIG_BLOCK stays byte-stable"
        );
        assert_eq!(
            timing_field(&default, key).unwrap_or(0.0),
            0.0,
            "{key} effective default must be canonical 0.0"
        );
        assert!(
            !default.to_config_map().contains_key(key),
            "{key} must be omitted from the resolved config map when unset"
        );
    }

    let mut cfg = ResolvedConfig::default();
    for (index, key) in ALL_KEYS.iter().enumerate() {
        let value = 1.0 + index as f32;
        let applied = cfg
            .apply_cli_key(key, &ConfigValue::Float(f64::from(value)))
            .expect("finite float must type-check");
        assert!(applied, "{key} must be a CLI-bound typed field");
        assert_eq!(timing_field(&cfg, key), Some(value));
        assert_eq!(
            cfg.to_config_map().get(*key),
            Some(&ConfigValue::Float(f64::from(value))),
            "{key} must round-trip into the resolved config map"
        );
    }
}

// ---------------------------------------------------------------------------
// AC-2: default path identity
// ---------------------------------------------------------------------------

#[test]
fn default_path_is_identity() {
    let ir = one_toolchange_ir();
    let diameters = BTreeMap::from([(0u32, 1.75f32), (1u32, 1.75f32)]);
    let baseline = estimate_print(&ir, &EstimatorLimits::default(), &diameters);
    let baseline_limits = EstimatorLimits::from_config(&ResolvedConfig::default());
    let baseline_elapsed =
        estimate_print_with_elapsed(&ir, &EstimatorLimits::default(), &diameters);
    let default_estimate = estimate_print(&ir, &baseline_limits, &diameters);
    let default_elapsed = estimate_print_with_elapsed(&ir, &baseline_limits, &diameters);

    assert_eq!(
        default_estimate, baseline,
        "unset timing keys must leave total_time_s and toolchange_count byte-identical"
    );
    assert_eq!(
        default_elapsed, baseline_elapsed,
        "unset timing keys must leave the per-command elapsed timeline byte-identical"
    );
    assert_eq!(baseline_limits.toolchange_time_s, 0.0);

    // Footer and CONFIG_BLOCK contributions of the four keys must be absent at
    // defaults: no cost line, no resolved-map entries, no padding twins.
    let _ = take_last_emit_estimate();
    let emitted = emitter_with(ResolvedConfig::default())
        .emit_gcode(&single_layer())
        .expect("default emission must succeed");
    assert!(
        !raw_lines(&emitted)
            .iter()
            .any(|line| line.contains("printer cost")),
        "default emission must not emit a printer cost footer line"
    );
    let map = ResolvedConfig::default().to_config_map();
    for key in ALL_KEYS {
        assert!(!map.contains_key(key), "{key} must be absent from the map");
    }
}

// ---------------------------------------------------------------------------
// AC-3: ToolChange charges load + unload + tool_change
// ---------------------------------------------------------------------------

#[test]
fn toolchange_adds_configured_sum() {
    let cfg = configured(&[
        ("machine_load_filament_time", 2.0),
        ("machine_unload_filament_time", 3.0),
        ("machine_tool_change_time", 5.0),
    ]);
    let ir = one_toolchange_ir();
    let diameters = BTreeMap::new();
    let baseline = estimate_print(
        &ir,
        &EstimatorLimits::from_config(&ResolvedConfig::default()),
        &diameters,
    );
    let limits = EstimatorLimits::from_config(&cfg);
    assert_eq!(
        limits.toolchange_time_s, 10.0,
        "the three timing keys compose into one plain sum"
    );
    let timed = estimate_print(&ir, &limits, &diameters);

    assert_eq!(timed.toolchange_count, 1);
    assert_eq!(
        timed.total_time_s,
        baseline.total_time_s + 10.0,
        "one ToolChange must add exactly load + unload + tool_change = 10.0 s"
    );
    assert_eq!(timed.filament_length_mm, baseline.filament_length_mm);
    assert_eq!(timed.extruded_volume_mm3, baseline.extruded_volume_mm3);
}

// ---------------------------------------------------------------------------
// AC-4: elapsed timeline shifts from the ToolChange index onward
// ---------------------------------------------------------------------------

#[test]
fn elapsed_shifts_after_toolchange() {
    let cfg = configured(&[
        ("machine_load_filament_time", 2.0),
        ("machine_unload_filament_time", 3.0),
        ("machine_tool_change_time", 5.0),
    ]);
    let ir = one_toolchange_ir();
    let toolchange_index = ir
        .commands
        .iter()
        .position(|command| matches!(command, GCodeCommand::ToolChange { .. }))
        .expect("fixture must contain one ToolChange");
    let diameters = BTreeMap::new();
    let (baseline_estimate, baseline_elapsed) = estimate_print_with_elapsed(
        &ir,
        &EstimatorLimits::from_config(&ResolvedConfig::default()),
        &diameters,
    );
    let (timed_estimate, timed_elapsed) =
        estimate_print_with_elapsed(&ir, &EstimatorLimits::from_config(&cfg), &diameters);

    assert_eq!(timed_elapsed.len(), baseline_elapsed.len());
    for (index, (before, after)) in baseline_elapsed.iter().zip(&timed_elapsed).enumerate() {
        if index < toolchange_index {
            assert_eq!(
                before, after,
                "command {index} before the ToolChange must not move"
            );
        } else {
            assert!(
                (*after - *before - 10.0).abs() <= 1e-9,
                "command {index} at/after the ToolChange must shift by 10.0 s: \
                 before={before}, after={after}"
            );
        }
    }
    assert_eq!(
        timed_estimate.total_time_s,
        baseline_estimate.total_time_s + 10.0,
        "timed total must carry the same 10.0 s shift as the elapsed timeline"
    );
    assert!(
        (timed_elapsed.last().copied().unwrap_or(0.0) - timed_estimate.total_time_s).abs() <= 1e-9
    );
}

// ---------------------------------------------------------------------------
// AC-5: printer cost footer line
// ---------------------------------------------------------------------------

#[test]
fn printer_cost_line_value() {
    // Direct footer arithmetic: 3600 s at 36.00 money/h is exactly 36.00.
    let exact_estimate = PrintEstimate {
        total_time_s: 3600.0,
        ..Default::default()
    };
    let exact = filament_stats_comment_block_with_time_cost(&exact_estimate, &[], &[], 36.0);
    assert!(
        raw_lines_from_commands(&exact).contains(&"; printer cost = 36.00"),
        "time_cost=36.0 over 3600 s must price 36.00: {:?}",
        raw_lines_from_commands(&exact)
    );

    // Real emitter path: the footer value is computed from the estimated total
    // (including any ToolChange charges) with the canonical formula.
    let cfg = configured(&[("time_cost", 36.0)]);
    let _ = take_last_emit_estimate();
    let emitted = emitter_with(cfg)
        .emit_gcode(&single_layer())
        .expect("emission with time_cost must succeed");
    let (estimate, _, _) =
        take_last_emit_estimate().expect("emitter must stash the computed estimate");
    let expected = format!(
        "; printer cost = {:.2}",
        36.0 * (estimate.total_time_s / 3600.0)
    );
    let cost_lines: Vec<&str> = raw_lines(&emitted)
        .into_iter()
        .filter(|line| line.starts_with("; printer cost = "))
        .collect();
    assert_eq!(
        cost_lines,
        vec![expected.as_str()],
        "footer must carry exactly one printer cost line at the canonical formula value"
    );
}

fn raw_lines_from_commands(commands: &[GCodeCommand]) -> Vec<&str> {
    commands
        .iter()
        .map(|command| match command {
            GCodeCommand::Raw { text } => text.as_str(),
            _ => panic!("footer stats block must contain only Raw commands"),
        })
        .collect()
}

// ---------------------------------------------------------------------------
// AC-6: no cost line at default
// ---------------------------------------------------------------------------

#[test]
fn no_cost_line_at_default() {
    let estimate = PrintEstimate {
        total_time_s: 3725.0,
        ..Default::default()
    };
    let default_block = filament_stats_comment_block(&estimate, &[], &[]);
    let zero_cost_block = filament_stats_comment_block_with_time_cost(&estimate, &[], &[], 0.0);
    assert_eq!(
        zero_cost_block, default_block,
        "time_cost=0.0 must be byte-identical to the pre-packet footer block"
    );
    assert!(
        !raw_lines_from_commands(&default_block)
            .iter()
            .any(|line| line.contains("printer cost")),
        "default footer block must contain no cost line"
    );

    let _ = take_last_emit_estimate();
    let emitted = emitter_with(ResolvedConfig::default())
        .emit_gcode(&single_layer())
        .expect("default emission must succeed");
    assert!(
        !raw_lines(&emitted)
            .iter()
            .any(|line| line.contains("printer cost")),
        "unset time_cost must emit no printer cost footer line"
    );
}

// ---------------------------------------------------------------------------
// AC-N1 / AC-N2: negative values reject through the real emitter error
// ---------------------------------------------------------------------------

#[test]
fn negative_time_rejected() {
    for key in TIMING_KEYS {
        let cfg = configured(&[(key, -1.0)]);
        let error = emitter_with(cfg)
            .emit_gcode(&single_layer())
            .expect_err("negative timing key must reject the slice");
        match error {
            GCodeEmitError::Config(message) => {
                assert!(
                    message.starts_with(PRINTER_TIMING_NEGATIVE),
                    "error must carry the stable validation code: {message}"
                );
                assert!(
                    message.contains(key),
                    "error must name the offending key {key}: {message}"
                );
            }
            other => panic!("expected GCodeEmitError::Config, got {other:?}"),
        }
    }
}

#[test]
fn negative_time_cost_rejected() {
    let cfg = configured(&[("time_cost", -5.0)]);
    let error = emitter_with(cfg)
        .emit_gcode(&single_layer())
        .expect_err("negative time_cost must reject the slice");
    match error {
        GCodeEmitError::Config(message) => {
            assert!(
                message.starts_with(PRINTER_TIMING_NEGATIVE),
                "error must carry the stable validation code: {message}"
            );
            assert!(
                message.contains("time_cost"),
                "error must name the offending key time_cost: {message}"
            );
        }
        other => panic!("expected GCodeEmitError::Config, got {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// AC-N3: honest absence from ORCA_CONFIG_PADDING
// ---------------------------------------------------------------------------

#[test]
fn padding_has_no_timing_or_cost_entries() {
    let rows = config_block_padding_rows();
    assert!(
        !rows.is_empty(),
        "orca-compat padding table must be populated"
    );
    for key in ALL_KEYS {
        assert!(
            !rows.iter().any(|(padding_key, _)| *padding_key == key),
            "{key} must not gain an ORCA_CONFIG_PADDING twin"
        );
    }
}
