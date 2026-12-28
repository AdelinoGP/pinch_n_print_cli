#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey, ToolChange,
};
use slicer_sdk::test_prelude::{print_entity, tool_change, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{
    FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};
use wipe_tower::WipeTower;

/// Standard 250×250 bed-shape ConfigValue used by every test below.
///
/// Packet 58 made `printable_area` a config key consulted for tower-corner
/// containment; packet 04 Step 5 made `WipeTower::from_config` its only reader
/// (parsed at construction, consumed once per whole print), so
/// `run_finalization` no longer re-parses the key. Tests that omit it fall back
/// to the constructor's default polygon, but supplying it explicitly keeps the
/// fixture honest and guards against future tightening of the fallback path.
fn printable_area_250() -> ConfigValue {
    ConfigValue::List(vec![
        ConfigValue::Float(0.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
    ])
}

/// Count insert-entity records targeting `layer_index` with role `WipeTower`.
///
/// Packet 58 migrated wipe-tower from `push_entity_with_priority` (which feeds
/// the legacy `entity_pushes()` slice) to `insert_entity_at` (which records
/// `MergeOp::InsertEntityAt` instead). These tests count the new records.
fn wipe_tower_inserts_for_layer(
    output: &FinalizationOutputBuilder,
    layer_index: u32,
) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                layer,
                path,
                region_key,
                ..
            } if *layer == layer_index && matches!(path.role, ExtrusionRole::WipeTower) => {
                Some((*layer, path.clone(), region_key.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Count wipe-tower inserts across every layer.
fn wipe_tower_inserts_total(output: &FinalizationOutputBuilder) -> Vec<u32> {
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt { layer, path, .. }
                if matches!(path.role, ExtrusionRole::WipeTower) =>
            {
                Some(*layer)
            }
            _ => None,
        })
        .collect()
}

// ---- Helpers ----

fn dummy_entity(z: f32, index: u32) -> PrintEntity {
    print_entity(
        1,
        ExtrusionRole::OuterWall,
        vec![Point3WithWidth {
            x: 10.0,
            y: 10.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            overhang_quartile: None,
            dist_to_top_mm: 0.0,
            ..Default::default()
        }],
        RegionKey {
            global_layer_index: index,
            object_id: "obj1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        0,
    )
}

fn make_layer(index: u32, z: f32, tool_changes: Vec<ToolChange>) -> LayerCollectionIR {
    tool_changes
        .into_iter()
        .fold(
            LayerCollectionFixtureBuilder::new()
                .global_layer_index(index)
                .z(z)
                .add_entity(dummy_entity(z, index)),
            |b, tc| b.add_tool_change(tc),
        )
        .build()
}

fn config_with(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map = HashMap::new();
    // Declared keys (wipe-tower.toml) seeded at their manifest defaults,
    // mirroring the production `seed_registry_defaults` step; per-test pairs
    // remain the only overrides.
    map.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    map.insert("wipe_tower_x".to_string(), ConfigValue::Float(10.0));
    map.insert("wipe_tower_y".to_string(), ConfigValue::Float(10.0));
    map.insert("prime_tower_width".to_string(), ConfigValue::Float(60.0));
    map.insert("prime_volume".to_string(), ConfigValue::Float(10.0));
    map.insert("line_width".to_string(), ConfigValue::Float(0.4));
    map.insert("retract_length".to_string(), ConfigValue::Float(2.0));
    for (k, v) in pairs {
        map.insert(k.to_string(), v.clone());
    }
    ConfigView::from_map(map)
}

fn wipe_tower_from(pairs: &[(&str, ConfigValue)]) -> WipeTower {
    WipeTower::from_config(&config_with(pairs)).expect("config should be valid")
}

// ─── AC-1: run_finalization pushes wipe-tower entities for tool-change layers ─

#[test]
fn run_finalization_pushes_wipe_tower_entities_for_tool_change_layers() {
    let wt = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("prime_volume", ConfigValue::Float(70.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("printable_area", printable_area_250()),
    ]);

    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let inserts = wipe_tower_inserts_for_layer(&output, 0);
    assert!(
        !inserts.is_empty(),
        "expected non-empty wipe-tower inserts for a tool-change layer"
    );
    for (layer_index, path, _region_key) in inserts {
        assert_eq!(layer_index, 0, "all inserts must target layer index 0");
        assert_eq!(
            path.role,
            ExtrusionRole::WipeTower,
            "path role must be WipeTower"
        );
    }
}

// ─── Regression: purge entities carry the destination tool (tc.to_tool) ──────

/// The wipe tower flushes the OLD filament by extruding the INCOMING one, so a
/// purge inserted for a tool change `from_tool → to_tool` must carry
/// `tool_index == to_tool` — NOT 0, and NOT the region_id (D-125 invariant).
/// Uses `to_tool = 3` (distinct from the base tool 0 and `from_tool = 0`) so a
/// regression to either the old hardcoded `0` or a `region_id`-derived value is
/// caught.
#[test]
fn purge_entities_carry_destination_tool_index() {
    let wt = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("prime_volume", ConfigValue::Float(70.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("printable_area", printable_area_250()),
    ]);

    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 3)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let purge_tools: Vec<u32> = output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                path, tool_index, ..
            } if matches!(path.role, ExtrusionRole::WipeTower) => Some(*tool_index),
            _ => None,
        })
        .collect();

    assert!(
        !purge_tools.is_empty(),
        "expected at least one wipe-tower purge insert"
    );
    assert!(
        purge_tools.iter().all(|&t| t == 3),
        "every purge entity must carry the destination tool (to_tool = 3); got {purge_tools:?}"
    );
}

// ─── AC-2: purge_volume controls entity-push count ───────────────────────────

#[test]
fn purge_volume_controls_finalization_push_count() {
    let wt_small = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("prime_volume", ConfigValue::Float(70.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("printable_area", printable_area_250()),
    ]);
    let wt_large = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("prime_volume", ConfigValue::Float(140.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("printable_area", printable_area_250()),
    ]);

    let layer_small = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let layer_large = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);

    let views_small = vec![LayerCollectionView::new(layer_small)];
    let views_large = vec![LayerCollectionView::new(layer_large)];
    let config = config_with(&[("printable_area", printable_area_250())]);

    let mut out_small = FinalizationOutputBuilder::new();
    wt_small
        .run_finalization(&views_small, &mut out_small, &config)
        .expect("run_finalization must succeed");

    let mut out_large = FinalizationOutputBuilder::new();
    wt_large
        .run_finalization(&views_large, &mut out_large, &config)
        .expect("run_finalization must succeed");

    let smaller_inserts = wipe_tower_inserts_for_layer(&out_small, 0);
    let larger_inserts = wipe_tower_inserts_for_layer(&out_large, 0);
    assert!(
        larger_inserts.len() > smaller_inserts.len(),
        "larger purge volume ({}) should produce more wipe-tower inserts than smaller ({})",
        larger_inserts.len(),
        smaller_inserts.len()
    );
}

// ─── AC-3: only layers with tool changes are targeted ────────────────────────

#[test]
fn run_finalization_targets_only_layers_with_tool_changes() {
    let wt = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("printable_area", printable_area_250()),
    ]);

    // layer 0: no tool changes; layer 1: one tool change
    let layer0 = make_layer(0, 0.2, vec![]);
    let layer1 = make_layer(1, 0.4, vec![tool_change(0, 0, 1)]);
    let views = vec![
        LayerCollectionView::new(layer0),
        LayerCollectionView::new(layer1),
    ];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let targets = wipe_tower_inserts_total(&output);

    assert!(
        !targets.contains(&0),
        "layer 0 has no tool changes and must not be targeted"
    );
    assert!(
        targets.contains(&1),
        "layer 1 has a tool change and must be targeted"
    );
}

// ─── AC-Neg: disabled or no tool changes → zero pushes ───────────────────────

#[test]
fn disabled_or_no_tool_changes_emit_no_finalization_pushes() {
    let config = config_with(&[("printable_area", printable_area_250())]);

    // Case A: enable_prime_tower=false with a layer that has a ToolChange
    let wt_disabled = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(false)),
        ("printable_area", printable_area_250()),
    ]);
    let layer_with_tc = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views_a = vec![LayerCollectionView::new(layer_with_tc)];
    let mut out_a = FinalizationOutputBuilder::new();
    wt_disabled
        .run_finalization(&views_a, &mut out_a, &config)
        .expect("must not error when disabled");
    assert!(
        out_a.entity_pushes().is_empty() && wipe_tower_inserts_total(&out_a).is_empty(),
        "disabled wipe tower must emit no entity pushes or inserts"
    );

    // Case B: enable_prime_tower=true but layer has NO tool_changes
    let wt_enabled = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("printable_area", printable_area_250()),
    ]);
    let layer_no_tc = make_layer(0, 0.2, vec![]);
    let views_b = vec![LayerCollectionView::new(layer_no_tc)];
    let mut out_b = FinalizationOutputBuilder::new();
    wt_enabled
        .run_finalization(&views_b, &mut out_b, &config)
        .expect("must not error when no tool changes");
    assert!(
        out_b.entity_pushes().is_empty() && wipe_tower_inserts_total(&out_b).is_empty(),
        "enabled wipe tower with no tool changes must emit no entity pushes or inserts"
    );
}

// ─── Packet 04 (wipe-tower-purge-parity) Step 1: failing-first tests ────────
//
// These pin the corrected contract — one `effective_purge_volume` per tool
// change, emitted as `rows = trunc(volume / cross_section) + 1` full-width scan
// rows of `line_width` pitch plus a single zero-flow travel pair, with no
// second volume source — against the live `run_finalization` seam BEFORE the
// production fix lands. Step 1 expects the volume and row-count tests RED on
// the pre-fix extent (36 rows / 177.6 mm³ on the default fixture; 43.2 mm³ on
// the flush-into fixture) and only `zero_cross_section_emits_no_purge_geometry`
// green, since a zero cross-section returns before any changed arithmetic.

/// Sum the extruded volume (mm³) of every positive-flow segment in `inserts`:
/// `len * mean(width) * layer_height * flow_factor` per segment whose end point
/// carries `flow_factor > 0.0`.
///
/// Independent oracle (packet-04 gotcha 3): pure arithmetic on the fixture's
/// own inputs, never a call to `WipeTower::generate_purge_paths`.
fn purge_volume_mm3(inserts: &[(u32, ExtrusionPath3D, RegionKey)], layer_height: f32) -> f32 {
    let mut total = 0.0f32;
    for (_, path, _) in inserts {
        for pair in path.points.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            if b.flow_factor <= 0.0 {
                continue;
            }
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let dz = b.z - a.z;
            let len = (dx * dx + dy * dy + dz * dz).sqrt();
            total += len * ((a.width + b.width) / 2.0) * layer_height * b.flow_factor;
        }
    }
    total
}

/// Two-point positive-flow inserts — the scan rows. The zero-flow travel pair
/// is excluded and so is the packet-03 ramming zigzag (canonical default-on
/// `enable_filament_ramming`, a four-point boustrophedon path); a pre-fix
/// two-point positive-flow prime segment is counted, which is what makes the
/// row-count assertions discriminate.
fn positive_flow_inserts<'a>(
    inserts: &'a [(u32, ExtrusionPath3D, RegionKey)],
) -> Vec<&'a (u32, ExtrusionPath3D, RegionKey)> {
    inserts
        .iter()
        .filter(|(_, path, _)| {
            path.points.len() == 2 && path.points.windows(2).any(|w| w[1].flow_factor > 0.0)
        })
        .collect()
}

/// Hand-derived volume of the ramming zigzag over the leading
/// `ram_y_step = line_width * ramming_line_width_multiplicator *
/// ramming_step_multiplicator` band (default `filament_ramming_parameters`
/// `"120 100 ..."` -> 1.2 * 0.4 = 0.48 mm): two full `tower_width` passes plus
/// the `ram_y_step` turnaround segment at `width * layer_height * flow_factor`.
fn ramming_zigzag_volume(tower_width: f32, line_width: f32, layer_height: f32) -> f32 {
    let ram_y_step = 1.2 * line_width;
    (2.0 * tower_width + ram_y_step) * line_width * layer_height
}

/// Packet 67 canonical reserved ramming depth for the default SEMM fixture
/// (`prime_tower_width = 60`, `line_width = 0.4`, `layer_height = 0.2`):
/// ram_line_width = 1.2 * 0.4 = 0.48, usable_width = 60 - 3 * 0.4 = 58.8,
/// ramming_volume = 0.25 * 86.1 = 21.525, quotient = 21.525 / (0.48 * 0.2 *
/// 58.8) = 3.813 -> (trunc + 1) = 4 rows * 0.48 = 1.92 mm.
const DEFAULT_FIXTURE_RAMMING_DEPTH: f32 = 1.92;

/// AC-1: one tool change emits one zero-flow travel pair plus exactly 15
/// `ExtrusionRole::WipeTower` scan rows at `y = 10.2 + k * 0.6` for
/// `k = 0..=14` (`pitch = 150% * 0.4 = 0.6`), each spanning `x` from 10.0 to
/// 70.0, with no positive-flow segment outside those rows.
///
/// Fixture: `prime_volume = 70.0`, `prime_tower_width = 60.0`,
/// `line_width = 0.4`, tower at `(10, 10)`, one layer at `z = 0.2` (the
/// module's `DEFAULT_LAYER_HEIGHT` supplies the layer height) with one tool
/// change 0 -> 1. Oracle, arithmetic on the fixture's own inputs:
/// `cross_section = 0.4 * 0.2 * 60` mm³ per full-width row, so
/// `rows = trunc(70.0 / 4.8) + 1 = 15` (canonical `get_wipe_depth`'s
/// `int(...) + 1`). Pre-fix the quotient is read as a millimetre extent and
/// divided by the row pitch a second time (36 rows) plus a full-budget prime
/// segment — both caught here.
#[test]
fn purge_depth_is_canonical_row_count_times_row_pitch() {
    let wt = wipe_tower_from(&[
        ("prime_volume", ConfigValue::Float(70.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("printable_area", printable_area_250()),
    ]);
    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let inserts = wipe_tower_inserts_for_layer(&output, 0);

    // Oracle: arithmetic on the fixture's own inputs (never generate_purge_paths).
    let line_width = 0.4f32;
    let layer_height = 0.2f32; // DEFAULT_LAYER_HEIGHT for a single-layer fixture
    let tower_width = 60.0f32;
    let cross_section = line_width * layer_height * tower_width;
    let expected_rows = (70.0f32 / cross_section).trunc() as usize + 1; // = 15 (AC-1)

    // Exactly one zero-flow travel pair.
    let travel_count = inserts
        .iter()
        .filter(|(_, path, _)| path.points.iter().all(|p| p.flow_factor == 0.0))
        .count();
    assert_eq!(
        travel_count, 1,
        "AC-1: expected exactly one zero-flow travel pair, got {travel_count}"
    );

    // Exactly 15 scan rows carrying positive flow.
    let rows = positive_flow_inserts(&inserts);
    assert_eq!(
        rows.len(),
        expected_rows,
        "AC-1: expected 15 scan rows (trunc(70.0 / (0.4*0.2*60)) + 1), got {}",
        rows.len()
    );

    // Row k sits at y = tower_y + ramming_depth + line_width / 2 + k * pitch =
    // 10.0 + 1.92 + 0.2 + k * 0.6 and spans the full tower width (direction
    // alternates, so compare the x extent, not the endpoints).
    let row_pitch = 0.6f32; // (150 / 100) * line_width
    let row_y0 = 10.0f32 + DEFAULT_FIXTURE_RAMMING_DEPTH + 0.2f32;
    for (k, (_, path, _)) in rows.iter().enumerate() {
        let expected_y = row_y0 + k as f32 * row_pitch;
        for p in &path.points {
            assert!(
                (p.y - expected_y).abs() < 1e-3,
                "AC-1: row {k} must sit at y = {expected_y}, got y = {}",
                p.y
            );
        }
        let min_x = path
            .points
            .iter()
            .map(|p| p.x)
            .fold(f32::INFINITY, f32::min);
        let max_x = path
            .points
            .iter()
            .map(|p| p.x)
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(
            (min_x - 10.0f32).abs() < 1e-3 && (max_x - 70.0f32).abs() < 1e-3,
            "AC-1: row {k} must span x 10.0..70.0, got {min_x}..{max_x}"
        );
    }

    // The only other positive-flow entity is the ramming zigzag: one four-point
    // path spanning the leading 0.48 mm `ram_y_step` band.
    let mut non_row_positive: Vec<&ExtrusionPath3D> = inserts
        .iter()
        .filter(|(_, path, _)| path.points.windows(2).any(|w| w[1].flow_factor > 0.0))
        .map(|(_, path, _)| path)
        .filter(|path| path.points.len() != 2)
        .collect();
    assert_eq!(
        non_row_positive.len(),
        1,
        "AC-1: expected only the four-point ramming zigzag outside the 15 scan rows"
    );
    let ramp = non_row_positive.pop().expect("one non-row positive path");
    assert_eq!(ramp.points.len(), 4, "ramming zigzag is a four-point path");
    for point in &ramp.points {
        assert_eq!(point.flow_factor, 1.0, "ramming zigzag flow_factor is 1.0");
    }
    let ramp_min_y = ramp
        .points
        .iter()
        .map(|p| p.y)
        .fold(f32::INFINITY, f32::min);
    let ramp_max_y = ramp
        .points
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!((ramp_min_y - 10.0).abs() < 1e-3);
    let ram_y_step = 1.2f32 * 0.4f32;
    assert!(
        (ramp_max_y - ramp_min_y - ram_y_step).abs() < 1e-3,
        "default ramming parameters 120/100 -> ram_y_step 0.48 mm, got span {}",
        ramp_max_y - ramp_min_y
    );

    // No positive-flow segment outside those rows (or the ramming zigzag) —
    // catches the pre-fix prime segment at y = tower_y and any row-pitch drift.
    for (_, path, _) in &inserts {
        if path.points.len() == 4 {
            continue;
        }
        for pair in path.points.windows(2) {
            if pair[1].flow_factor <= 0.0 {
                continue;
            }
            let y = pair[1].y;
            let on_a_row =
                (0..expected_rows).any(|k| (y - (row_y0 + k as f32 * row_pitch)).abs() < 1e-3);
            assert!(
                on_a_row,
                "AC-1: positive-flow segment at y = {y} lies outside the 15 canonical rows"
            );
        }
    }
}

/// AC-2: the same fixture emits a total purge volume, summed independently as
/// `Σ segments len * mean(width) * layer_height * flow_factor`, of 72.0 mm³
/// within 1e-3 (15 rows of 4.8 mm³, f32 rounding): at or above
/// `WipeTower::effective_purge_volume(0, 1, 0.0)` (70.0) and strictly below
/// that plus one row's cross-section (4.8 = `line_width * layer_height *
/// tower_width`), and therefore below 2 × 70.0. Pre-fix the same fixture
/// emits 177.6 mm³ (36 rows × 4.8 + the 4.8 mm³ prime).
#[test]
fn emitted_purge_volume_matches_effective_purge_volume() {
    let wt = wipe_tower_from(&[
        ("prime_volume", ConfigValue::Float(70.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("printable_area", printable_area_250()),
    ]);
    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let inserts = wipe_tower_inserts_for_layer(&output, 0);
    let layer_height = 0.2f32; // DEFAULT_LAYER_HEIGHT for a single-layer fixture
    let emitted = purge_volume_mm3(&inserts, layer_height);
    // Scan-row contribution only: 15 rows × (60 mm × 0.4 mm × 0.2 mm) = 72.0
    // mm³, f32 rounding within 1e-3. The canonical-default-on ramming zigzag
    // (packet 03) adds (2*60 + 0.6) * 0.4 * 0.2 = 9.648 mm³.
    let scan_rows: Vec<(u32, ExtrusionPath3D, RegionKey)> = positive_flow_inserts(&inserts)
        .into_iter()
        .cloned()
        .collect();
    let scan_volume = purge_volume_mm3(&scan_rows, layer_height);
    assert!(
        (scan_volume - 72.0f32).abs() <= 1e-3,
        "AC-2: scan-row purge volume must be 72.0 mm³ within 1e-3 (15 rows × 4.8), got {scan_volume}"
    );
    let expected_total = 72.0 + ramming_zigzag_volume(60.0, 0.4, 0.2);
    let effective = wt.effective_purge_volume(0, 1, 0.0);
    assert_eq!(
        effective, 70.0,
        "AC-2 fixture: effective_purge_volume(0, 1, 0.0) must be the 70.0 prime_volume"
    );
    assert!(
        scan_volume >= effective,
        "AC-2: scan-row volume {scan_volume} mm³ must be at or above the effective purge volume {effective}"
    );
    // One row's cross-section: line_width * layer_height * tower_width.
    let row_volume = 0.4f32 * 0.2f32 * 60.0f32;
    assert!(
        scan_volume < effective + row_volume,
        "AC-2: scan-row volume {scan_volume} mm³ must be strictly below effective + one row ({}); \
         that bound is itself below 2 * 70.0",
        effective + row_volume
    );
    assert!(
        (emitted - expected_total).abs() <= 1e-3,
        "AC-2: total emitted volume {emitted} mm³ must equal scan rows 72.0 + ramming {:.3}",
        expected_total - 72.0
    );
}

/// AC-3: an exact-integer volume quotient takes canonical's `int(...) + 1`
/// rounding — one row more than its own `ceil`, the rounding a `ceil`-only
/// implementation gets wrong — pinned with a power-of-two cross-section so
/// "exact" is an f32 fact: two layers at `z = 0.5` and `z = 0.75` with the
/// tool change on the second (derived layer height exactly 0.25),
/// `line_width = 0.5`, `prime_tower_width = 4.0` make `cross_section` exactly
/// 0.5, so `prime_volume = 8.0` (quotient exactly 16.0) emits 17 scan rows
/// while `prime_volume = 7.0` (quotient 14.0) emits 15.
///
/// The fixture sets the migrated scalar `filament_minimal_purge_on_wipe_tower =
/// 0.0`: `config_with` seeds no value for that key, so without it `from_config`
/// falls back to `DEFAULT_MINIMAL_PURGE` (15.0) and `effective_purge_volume`'s
/// floor raises both volumes to 15.0 — measuring the floor instead of the
/// rounding. Pre-fix the quotient is read as millimetres: 32 scan rows + prime
/// and 28 scan rows + prime respectively.
#[test]
fn purge_row_count_matches_canonical_get_wipe_depth_rounding() {
    let scan_rows_for = |prime_volume: f64| -> usize {
        let wt = wipe_tower_from(&[
            ("prime_volume", ConfigValue::Float(prime_volume)),
            ("prime_tower_width", ConfigValue::Float(4.0)),
            ("line_width", ConfigValue::Float(0.5)),
            (
                "filament_minimal_purge_on_wipe_tower",
                ConfigValue::Float(0.0),
            ),
            ("printable_area", printable_area_250()),
        ]);
        let layer0 = make_layer(0, 0.5, vec![]);
        let layer1 = make_layer(1, 0.75, vec![tool_change(0, 0, 1)]);
        let views = vec![
            LayerCollectionView::new(layer0),
            LayerCollectionView::new(layer1),
        ];
        let config = config_with(&[("printable_area", printable_area_250())]);
        let mut output = FinalizationOutputBuilder::new();
        wt.run_finalization(&views, &mut output, &config)
            .expect("run_finalization must succeed");
        let inserts = wipe_tower_inserts_for_layer(&output, 1);
        positive_flow_inserts(&inserts).len()
    };

    // cross_section = 0.5 * 0.25 * 4.0 = 0.5 exactly (power-of-two inputs);
    // 8.0 / 0.5 = 16.0 exactly -> int(16.0) + 1 = 17 rows (ceil would give 16).
    assert_eq!(
        scan_rows_for(8.0),
        17,
        "AC-3: quotient exactly 16.0 must take canonical int(...)+1 rounding: 17 rows, not ceil's 16"
    );
    // 7.0 / 0.5 = 14.0 exactly -> int(14.0) + 1 = 15 rows (ceil would give 14).
    assert_eq!(
        scan_rows_for(7.0),
        15,
        "AC-3: quotient exactly 14.0 must take canonical int(...)+1 rounding: 15 rows, not ceil's 14"
    );
}

/// AC-N2: a degenerate cross-section still emits nothing and does not error —
/// `line_width = 0.0` (so `cross_section == 0.0`) with one tool change returns
/// `Ok` and inserts zero `WipeTower` entities. This is the one new test that
/// passes before the fix: a zero cross-section returns before any of the row
/// arithmetic being changed.
#[test]
fn zero_cross_section_emits_no_purge_geometry() {
    let wt = wipe_tower_from(&[
        ("line_width", ConfigValue::Float(0.0)),
        ("printable_area", printable_area_250()),
    ]);
    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("AC-N2: a zero cross-section must not error");
    let inserts = wipe_tower_inserts_total(&output);
    assert!(
        inserts.is_empty(),
        "AC-N2: a zero cross-section must insert zero WipeTower entities, got {inserts:?}"
    );
}

/// AC-N3: the `filament_minimal_purge_on_wipe_tower` floor still governs the
/// emitted volume after the row-count change. `flush_into_objects = true` with
/// a 200 mm `OuterWall` extrusion of the incoming tool (16 mm³ at 0.4 mm wide,
/// 0.2 mm layer, flow 1.0) absorbs more than `purge_volume_for(0, 1)`
/// (`config_with`'s 10.0 mm³ `prime_volume` default), so
/// `effective_purge_volume` sits on the `DEFAULT_MINIMAL_PURGE` floor (15.0 —
/// the key is absent from `config_with` on purpose, unlike AC-3's fixture).
/// The emitted volume must be at or above 15.0 and strictly below
/// 15.0 + 4.8 (one row = `line_width * layer_height * tower_width`), so the
/// tower is neither emptied by flush-into nor over-filled. Pre-fix the floor
/// becomes an 8-row stack (38.4 mm³) plus the 4.8 mm³ prime — 43.2 mm³, above
/// the 19.8 ceiling; the corrected math emits 4 rows × 4.8 = 19.2 mm³.
#[test]
fn flush_into_objects_floor_survives_the_row_count_fix() {
    let wt = wipe_tower_from(&[
        ("flush_into_objects", ConfigValue::Bool(true)),
        ("printable_area", printable_area_250()),
    ]);
    // Fixture precondition: the planned purge is below the 16 mm³ absorbed, so
    // the minimal-purge floor (not the plan) governs the emitted volume.
    assert!(
        wt.purge_volume_for(0, 1) < 16.0,
        "AC-N3 fixture: purge_volume_for(0, 1) = {} must be below the 16 mm³ absorbed",
        wt.purge_volume_for(0, 1)
    );

    // Incoming-tool object extrusion after the tool-change anchor, shaped like
    // `wipe_tower_tdd.rs::make_extrusion_entity` (a local inline copy — the two
    // files are separate test crates): 200 mm → 16 mm³ at 0.4 mm × 0.2 mm.
    let mut absorbing = print_entity(
        2,
        ExtrusionRole::OuterWall,
        vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 0.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 200.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        RegionKey {
            global_layer_index: 0,
            object_id: "obj1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        0,
    );
    // `absorbed_flush_volume` only reads entities of the incoming tool.
    absorbing.tool_index = 1;

    let layer = LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(0.2)
        .add_entity(dummy_entity(0.2, 0))
        .add_entity(absorbing)
        .add_tool_change(tool_change(0, 0, 1))
        .build();
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[("printable_area", printable_area_250())]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let inserts = wipe_tower_inserts_for_layer(&output, 0);
    let layer_height = 0.2f32; // DEFAULT_LAYER_HEIGHT for a single-layer fixture
    let scan_rows: Vec<(u32, ExtrusionPath3D, RegionKey)> = positive_flow_inserts(&inserts)
        .into_iter()
        .cloned()
        .collect();
    let emitted = purge_volume_mm3(&scan_rows, layer_height);

    // The floor (DEFAULT_MINIMAL_PURGE = 15.0) governs the scan-row volume;
    // one row is line_width * layer_height * tower_width = 0.4 * 0.2 * 60 =
    // 4.8 mm³. (The packet-03 ramming zigzag is a separate non-row entity.)
    let row_volume = 0.4f32 * 0.2f32 * 60.0f32;
    assert!(
        emitted >= 15.0,
        "AC-N3: scan-row volume {emitted} mm³ must be at or above the 15.0 minimal-purge floor"
    );
    assert!(
        emitted < 15.0 + row_volume,
        "AC-N3: scan-row volume {emitted} mm³ must be strictly below floor + one row ({})",
        15.0 + row_volume
    );
    let total = purge_volume_mm3(&inserts, layer_height);
    let expected_total = emitted + ramming_zigzag_volume(60.0, 0.4, 0.2);
    assert!(
        (total - expected_total).abs() <= 1e-3,
        "AC-N3: total {total} mm³ must equal scan rows {emitted} + ramming {:.3}",
        expected_total - emitted
    );
}

/// Packet 04 AC-N2: with `enable_prime_tower = false` and all seven geometry
/// keys at non-default values, `run_finalization` emits zero entities and
/// raises zero bed errors (the enable gate returns before planning/validation).
#[test]
fn p04_enable_gate_silences_all_geometry_keys_and_bed_errors() {
    let tiny_bed = ConfigValue::List(vec![
        ConfigValue::Float(0.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(50.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(50.0),
        ConfigValue::Float(50.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(50.0),
    ]);
    let wt = wipe_tower_from(&[
        ("enable_prime_tower", ConfigValue::Bool(false)),
        ("wipe_tower_x", ConfigValue::Float(300.0)),
        ("wipe_tower_y", ConfigValue::Float(300.0)),
        (
            "wipe_tower_wall_type",
            ConfigValue::String("cone".to_string()),
        ),
        ("wipe_tower_cone_angle", ConfigValue::Float(75.0)),
        ("wipe_tower_rib_width", ConfigValue::Float(40.0)),
        ("wipe_tower_extra_rib_length", ConfigValue::Float(100.0)),
        ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
        ("wipe_tower_rotation_angle", ConfigValue::Float(45.0)),
        (
            "wipe_tower_extra_flow",
            ConfigValue::String("250%".to_string()),
        ),
        ("printable_area", tiny_bed),
    ]);
    let layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[]);
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, &config)
        .expect("disabled tower must not raise bed or geometry errors");
    assert_eq!(
        output.priority_pushes().count(),
        0,
        "disabled tower must emit zero body pushes"
    );
    assert!(
        wipe_tower_inserts_total(&output).is_empty(),
        "disabled tower must emit zero purge inserts"
    );
    assert_eq!(
        output
            .merge_ops()
            .filter(|op| matches!(op, MergeOp::InsertEntityAt { .. }))
            .count(),
        0,
        "disabled tower must emit zero merge-op inserts"
    );
}
