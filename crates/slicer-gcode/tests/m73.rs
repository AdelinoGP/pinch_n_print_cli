#![allow(missing_docs)]

use std::collections::BTreeMap;

use slicer_gcode::{filament_stats_comment_block, inject_m73, PrintEstimate};
use slicer_ir::{ExtrusionRole, GCodeCommand, GCodeIR};

fn move_command(x: f32, speed: f32) -> GCodeCommand {
    GCodeCommand::Move {
        x: Some(x),
        y: Some(0.0),
        z: None,
        e: None,
        f: Some(speed),
        role: ExtrusionRole::OuterWall,
    }
}

fn layer_change() -> GCodeCommand {
    GCodeCommand::Raw {
        text: ";LAYER_CHANGE".to_string(),
    }
}

fn test_ir() -> GCodeIR {
    GCodeIR {
        commands: vec![
            layer_change(),
            move_command(10.0, 1200.0),
            move_command(20.0, 1800.0),
            layer_change(),
            move_command(30.0, 2400.0),
            layer_change(),
            move_command(40.0, 900.0),
        ],
        ..Default::default()
    }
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

fn m73_lines(ir: &GCodeIR) -> Vec<&str> {
    raw_lines(ir)
        .into_iter()
        .filter(|line| line.starts_with("M73 "))
        .collect()
}

#[test]
fn layer_boundary_p_r_monotonic_first_last() {
    let mut ir = test_ir();
    inject_m73(&mut ir, &[0.0, 20.0, 45.0, 120.0, 210.0, 300.0, 600.0]);

    let lines = m73_lines(&ir);
    assert!(lines[0].starts_with("M73 P0 R"));
    assert_eq!(
        lines.iter().rev().find(|line| line.starts_with("M73 P")),
        Some(&"M73 P100 R0")
    );
    assert_eq!(
        lines
            .iter()
            .filter(|line| line.starts_with("M73 P"))
            .count(),
        4
    );

    let percentages = lines
        .iter()
        .filter_map(|line| line.strip_prefix("M73 P"))
        .map(|line| line.split(' ').next().unwrap().parse::<u8>().unwrap())
        .collect::<Vec<_>>();
    assert!(percentages.windows(2).all(|pair| pair[0] <= pair[1]));
}

#[test]
fn stealth_q_s_mirrors_p_r() {
    let mut ir = test_ir();
    inject_m73(&mut ir, &[0.0, 20.0, 45.0, 120.0, 210.0, 300.0, 600.0]);

    let lines = m73_lines(&ir);
    for pair in lines.as_chunks::<2>().0 {
        let p = pair[0].strip_prefix("M73 P").unwrap();
        let q = pair[1].strip_prefix("M73 Q").unwrap();
        let (pct, remaining) = p.split_once(" R").unwrap();
        assert_eq!(q, format!("{pct} S{remaining}"));
    }
}

fn two_tool_estimate() -> PrintEstimate {
    PrintEstimate {
        total_time_s: 3725.0,
        filament_length_mm: BTreeMap::from([(0, 1000.0), (1, 500.0)]),
        extruded_volume_mm3: BTreeMap::from([(0, 2405.28), (1, 1202.64)]),
        toolchange_count: 0,
    }
}

fn raw_texts(commands: &[GCodeCommand]) -> Vec<&str> {
    commands
        .iter()
        .map(|command| match command {
            GCodeCommand::Raw { text } => text.as_str(),
            _ => panic!("comment block must contain only Raw commands"),
        })
        .collect()
}

/// `filament_density` is Orca `coFloats` — one entry per filament, read as
/// `filament_density.get_at(m_id)` by canonical `Extruder::filament_density`.
/// Each tool must therefore be priced with its own filament's density, not
/// with a single global one.
#[test]
fn filament_stats_block_prices_each_tool_with_its_own_density() {
    let estimate = two_tool_estimate();
    // Tool 0 keeps 1.24 g/cm³; tool 1 uses a deliberately distinct 4.0 so a
    // regression back to "first density for everything" is visible.
    let commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[]);
    let lines = raw_texts(&commands);
    assert!(
        lines.contains(&"; filament used [g] = 2.98, 4.81"),
        "each tool must use its own density: {lines:?}"
    );
}

/// A shorter list than the tool count falls back to the first entry, so a
/// single-filament config still prices every tool instead of dropping it.
#[test]
fn filament_stats_block_falls_back_to_first_density_for_missing_tools() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[1.24], &[]);
    let lines = raw_texts(&commands);
    assert!(
        lines.contains(&"; filament used [g] = 2.98, 1.49"),
        "tool 1 must fall back to filament 0's density: {lines:?}"
    );
}

#[test]
fn filament_stats_block_two_tools_with_density() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[1.24], &[]);
    let lines = raw_texts(&commands);

    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 1000.00, 500.00",
            "; filament used [cm3] = 2.41, 1.20",
            "; filament used [g] = 2.98, 1.49",
            "; estimated printing time (normal mode) = 1h 2m 5s",
        ]
    );
}

#[test]
fn filament_g_line_omitted_without_density() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[], &[]);
    let lines = raw_texts(&commands);

    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 1000.00, 500.00",
            "; filament used [cm3] = 2.41, 1.20",
            "; estimated printing time (normal mode) = 1h 2m 5s",
        ]
    );
    assert!(!lines.iter().any(|line| line.contains("filament used [g]")));
}

// ── `filament_cost` footer (ticket 179) ──────────────────────────────────────
//
// Expected values are hand-derived from canonical
// `DoExport::update_print_stats_and_format_filament_stats` (`GCode.cpp`):
// `filament_weight = extruded_volume * filament_density * 0.001` [g],
// `filament_cost = filament_weight * filament_cost * 0.001` [money], appended
// only under `filament_weight > 0. && filament_cost > 0.`, joined `", "` at
// `%.2lf`, with `; total filament cost = ` accumulating the unrounded values.
// two_tool_estimate(): tool 0 = 2405.28 mm³, tool 1 = 1202.64 mm³.

/// Distinct per-tool costs price each tool separately and the total sums the
/// unrounded values (2.9825472 g × 25/kg × 0.001 = 0.07456368 → "0.07";
/// 4.81056 g × 40/kg × 0.001 = 0.1924224 → "0.19"; total 0.26698608 → "0.27").
#[test]
fn filament_cost_line_prices_each_tool_and_sums_unrounded_total() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[25.0, 40.0]);
    let lines = raw_texts(&commands);

    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 1000.00, 500.00",
            "; filament used [cm3] = 2.41, 1.20",
            "; filament used [g] = 2.98, 4.81",
            "; filament cost = 0.07, 0.19",
            "; total filament cost = 0.27",
            "; estimated printing time (normal mode) = 1h 2m 5s",
        ]
    );
}

/// A zero-cost tool keeps its slot as `0.00` (canonical `append`'s zero gap
/// fill keeps tool ids aligned) and contributes nothing to the total.
#[test]
fn zero_cost_tool_keeps_zero_slot_and_line_stays() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[25.0, 0.0]);
    let lines = raw_texts(&commands);

    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 1000.00, 500.00",
            "; filament used [cm3] = 2.41, 1.20",
            "; filament used [g] = 2.98, 4.81",
            "; filament cost = 0.07, 0.00",
            "; total filament cost = 0.07",
            "; estimated printing time (normal mode) = 1h 2m 5s",
        ]
    );
}

/// Canonical's nested guard: when every tool's cost is zero (the unauthored
/// default `coFloats { 0. }`), both cost lines are omitted — the block is
/// byte-identical to the unconfigured one.
#[test]
fn cost_lines_omitted_when_all_costs_zero() {
    let estimate = two_tool_estimate();
    let unconfigured_commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[]);
    let unconfigured = raw_texts(&unconfigured_commands);
    let zero_cost_commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[0.0, 0.0]);
    let zero_cost = raw_texts(&zero_cost_commands);

    assert_eq!(zero_cost, unconfigured);
    assert!(
        !zero_cost.iter().any(|line| line.contains("filament cost")),
        "zero costs must omit both cost lines: {zero_cost:?}"
    );
}

/// No density means no grams, so the nested `filament_weight > 0.` guard fails
/// and the cost lines are omitted even at a configured price (canonical:
/// `filament_density` default `0.` yields `filament_weight = 0`).
#[test]
fn cost_lines_omitted_without_density() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[], &[25.0]);
    let lines = raw_texts(&commands);

    assert!(
        !lines.iter().any(|line| line.contains("filament cost")),
        "zero weight must suppress the cost lines: {lines:?}"
    );
}

/// A short cost list falls back to the first entry, mirroring the density rule
/// (tool 1: 4.81056 g × 25/kg × 0.001 = 0.120264 → "0.12"; total
/// 0.19482768 → "0.19").
#[test]
fn filament_cost_falls_back_to_first_entry_for_missing_tools() {
    let estimate = two_tool_estimate();
    let commands = filament_stats_comment_block(&estimate, &[1.24, 4.0], &[25.0]);
    let lines = raw_texts(&commands);

    assert_eq!(
        lines,
        vec![
            "; filament used [mm] = 1000.00, 500.00",
            "; filament used [cm3] = 2.41, 1.20",
            "; filament used [g] = 2.98, 4.81",
            "; filament cost = 0.07, 0.12",
            "; total filament cost = 0.19",
            "; estimated printing time (normal mode) = 1h 2m 5s",
        ]
    );
}
