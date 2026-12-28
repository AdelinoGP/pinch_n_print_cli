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

fn empty_config() -> ConfigView {
    // Declared keys (wipe-tower.toml) seeded at their manifest defaults,
    // mirroring the production `seed_registry_defaults` step; the empty-map
    // probe now behaves like a bound view.
    ConfigView::from_map(HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(false)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        ("prime_tower_width".to_string(), ConfigValue::Float(60.0)),
        ("prime_volume".to_string(), ConfigValue::Float(10.0)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        ("retract_length".to_string(), ConfigValue::Float(2.0)),
    ]))
}

fn enabled_config() -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    fields.insert("wipe_tower_x".to_string(), ConfigValue::Float(10.0));
    fields.insert("wipe_tower_y".to_string(), ConfigValue::Float(10.0));
    fields.insert("prime_tower_width".to_string(), ConfigValue::Float(60.0));
    fields.insert("prime_volume".to_string(), ConfigValue::Float(10.0));
    fields.insert("line_width".to_string(), ConfigValue::Float(0.4));
    fields.insert("retract_length".to_string(), ConfigValue::Float(2.0));
    ConfigView::from_map(fields)
}

fn custom_config(x: f32, y: f32, width: f32, purge_vol: f32, line_w: f32) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    fields.insert("wipe_tower_x".to_string(), ConfigValue::Float(x as f64));
    fields.insert("wipe_tower_y".to_string(), ConfigValue::Float(y as f64));
    fields.insert(
        "prime_tower_width".to_string(),
        ConfigValue::Float(width as f64),
    );
    fields.insert(
        "prime_volume".to_string(),
        ConfigValue::Float(purge_vol as f64),
    );
    fields.insert("line_width".to_string(), ConfigValue::Float(line_w as f64));
    fields.insert("retract_length".to_string(), ConfigValue::Float(2.0));
    ConfigView::from_map(fields)
}

type WipeInsert = (u32, u32, ExtrusionPath3D, u32, RegionKey);

/// Drive the live finalization seam and capture wipe-tower inserts before
/// `apply_to` consumes the builder. Post-merge assertions use cloned layers.
fn run_live(
    wt: &WipeTower,
    layers: &[LayerCollectionIR],
    cfg: &ConfigView,
) -> (Vec<WipeInsert>, Vec<LayerCollectionIR>) {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    let inserts = output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                layer,
                position,
                path,
                tool_index,
                region_key,
            } if matches!(path.role, ExtrusionRole::WipeTower) => Some((
                *layer,
                *position,
                path.clone(),
                *tool_index,
                region_key.clone(),
            )),
            _ => None,
        })
        .collect();
    let mut merged = layers.to_vec();
    output
        .apply_to(&mut merged)
        .expect("finalization output must apply");
    (inserts, merged)
}

// ---- Tests ----

#[test]
fn from_config_defaults() {
    let wt = WipeTower::from_config(&empty_config()).unwrap();
    assert!(!wt.enabled());
    // The registry delivers the manifest defaults (10.0/10.0); the old
    // in-code 0.0 literals were divergent dead fallbacks and are gone.
    assert!((wt.tower_x() - 10.0).abs() < 0.001);
    assert!((wt.tower_y() - 10.0).abs() < 0.001);
    assert!((wt.tower_width() - 60.0).abs() < 0.001);
    // A bound view carries the manifest default; this fixture seeds the
    // `prime_volume` default at its (older) 10.0 probe value, and the module
    // reads the seeded value verbatim. The unseeded manifest default is 45.0
    // (ticket 100 aligned it to OrcaSlicer's `prime_volume` default).
    assert!((wt.purge_volume() - 10.0).abs() < 0.001);
}

#[test]
fn from_config_custom() {
    let cfg = custom_config(100.0, 200.0, 40.0, 140.0, 0.5);
    let wt = WipeTower::from_config(&cfg).unwrap();
    assert!(wt.enabled());
    assert!((wt.tower_x() - 100.0).abs() < 0.001);
    assert!((wt.tower_y() - 200.0).abs() < 0.001);
    assert!((wt.tower_width() - 40.0).abs() < 0.001);
    assert!((wt.purge_volume() - 140.0).abs() < 0.001);
    assert!((wt.line_width() - 0.5).abs() < 0.001);
}

#[test]
fn disabled_no_changes() {
    let cfg = empty_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let orig = layers.clone();
    let (inserts, merged) = run_live(&wt, &layers, &cfg);
    assert!(inserts.is_empty());
    assert_eq!(merged, orig);
}

#[test]
fn no_tool_changes_no_output() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(0, 0.2, vec![])];
    let orig = layers.clone();
    let (inserts, merged) = run_live(&wt, &layers, &cfg);
    assert!(inserts.is_empty());
    assert_eq!(merged, orig);
}

#[test]
fn single_tool_change_inserts_paths() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let entity_count_before = layers[0].ordered_entities.len();
    let (inserts, merged) = run_live(&wt, &layers, &cfg);
    assert!(!inserts.is_empty());
    assert!(
        merged[0].ordered_entities.len() > entity_count_before,
        "entities should be added after tool change"
    );
}

#[test]
fn paths_have_wipe_tower_role() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let (inserts, merged) = run_live(&wt, &layers, &cfg);

    assert!(!inserts.is_empty());
    for entity in merged[0]
        .ordered_entities
        .iter()
        .filter(|entity| entity.role == ExtrusionRole::WipeTower)
    {
        assert_eq!(entity.role, ExtrusionRole::WipeTower);
        assert_eq!(entity.path.role, ExtrusionRole::WipeTower);
    }
}

#[test]
fn tower_at_configured_position() {
    let cfg = custom_config(100.0, 200.0, 60.0, 70.0, 0.4);
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let (inserts, _) = run_live(&wt, &layers, &cfg);

    assert!(!inserts.is_empty());
    for (_, _, path, _, _) in &inserts {
        for pt in &path.points {
            assert!(
                pt.x >= 100.0 - 0.01 && pt.x <= 160.0 + 0.01,
                "x={} out of tower range [100, 160]",
                pt.x
            );
            assert!(pt.y >= 200.0 - 0.01, "y={} below tower_y=200", pt.y);
        }
    }
}

#[test]
fn purge_volume_affects_paths() {
    // (10, 10) keeps the default 3.0 mm first-layer brim inside the default
    // 250 x 250 mm printable bed now that the bed check includes brim extent.
    let cfg_small = custom_config(10.0, 10.0, 60.0, 70.0, 0.4);
    let cfg_large = custom_config(10.0, 10.0, 60.0, 140.0, 0.4);
    let wt_small = WipeTower::from_config(&cfg_small).unwrap();
    let wt_large = WipeTower::from_config(&cfg_large).unwrap();

    let layers_small = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let layers_large = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];

    let (inserts_small, _) = run_live(&wt_small, &layers_small, &cfg_small);
    let (inserts_large, _) = run_live(&wt_large, &layers_large, &cfg_large);

    let count_small = inserts_small.len();
    let count_large = inserts_large.len();

    assert!(
        count_large > count_small,
        "larger purge volume ({count_large}) should produce more paths than smaller ({count_small})"
    );
}

#[test]
fn multiple_tool_changes_per_layer() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 0, 1), tool_change(0, 1, 2)],
    )];
    let entity_count_before = layers[0].ordered_entities.len();
    let (inserts, merged) = run_live(&wt, &layers, &cfg);

    let wipe_count = inserts.len();
    // Each tool change should produce at least one wipe entity
    assert!(
        wipe_count >= 2,
        "expected at least 2 wipe entities for 2 tool changes, got {wipe_count}"
    );
    assert!(merged[0].ordered_entities.len() > entity_count_before);
}

#[test]
fn multi_layer_tool_changes() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers = vec![
        make_layer(0, 0.2, vec![tool_change(0, 0, 1)]),
        make_layer(1, 0.4, vec![tool_change(0, 1, 0)]),
    ];
    let (inserts, merged) = run_live(&wt, &layers, &cfg);
    assert!(!inserts.is_empty());

    for (i, layer) in merged.iter().enumerate() {
        let has_wipe = layer
            .ordered_entities
            .iter()
            .any(|e| e.role == ExtrusionRole::WipeTower);
        assert!(has_wipe, "layer {i} should have wipe tower entities");
    }
}

#[test]
fn empty_layers_no_output() {
    let cfg = enabled_config();
    let wt = WipeTower::from_config(&cfg).unwrap();
    let layers: Vec<LayerCollectionIR> = vec![];
    let (inserts, merged) = run_live(&wt, &layers, &cfg);
    assert!(inserts.is_empty());
    assert!(merged.is_empty());
}

fn make_extrusion_entity(
    tool_index: u32,
    role: ExtrusionRole,
    length_mm: f32,
) -> slicer_ir::PrintEntity {
    use slicer_ir::{ExtrusionPath3D, Point3WithWidth, PrintEntity, RegionKey};
    let base = slicer_sdk::test_support::fixtures::print_entity_base(role);
    PrintEntity {
        path: ExtrusionPath3D {
            points: vec![
                // exhaustive: helper fixture pins every field of the polyline point
                Point3WithWidth {
                    z: 0.2,
                    width: 0.4,
                    ..Default::default()
                },
                // exhaustive: helper fixture pins every field of the polyline point
                Point3WithWidth {
                    x: length_mm,
                    z: 0.2,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                },
            ],
            tool_index: Some(tool_index),
            ..base.path
        },
        tool_index,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: "part".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        ..base
    }
}

/// One tool change (0 -> 1) at z 0.2 on a 20 mm wide tower with 0.4 mm lines,
/// followed by 200 mm of incoming-tool extrusion (16 mm^3) in `role`. Returns
/// the number of tower entities: one travel plus the scan rows.
fn tower_entities_after_one_change(
    role: ExtrusionRole,
    flag: Option<&str>,
    prime_volume: f64,
    minimal_purge: Option<&[f64]>,
) -> usize {
    let mut map = HashMap::new();
    map.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    map.insert("wipe_tower_x".to_string(), ConfigValue::Float(100.0));
    map.insert("wipe_tower_y".to_string(), ConfigValue::Float(100.0));
    map.insert("prime_tower_width".to_string(), ConfigValue::Float(20.0));
    map.insert("prime_volume".to_string(), ConfigValue::Float(prime_volume));
    map.insert("line_width".to_string(), ConfigValue::Float(0.4));
    map.insert("retract_length".to_string(), ConfigValue::Float(2.0));
    if let Some(flag) = flag {
        map.insert(flag.to_string(), ConfigValue::Bool(true));
    }
    if let Some(values) = minimal_purge {
        map.insert(
            "filament_minimal_purge_on_wipe_tower".to_string(),
            ConfigValue::List(values.iter().map(|v| ConfigValue::Float(*v)).collect()),
        );
    }
    let cfg = ConfigView::from_declared(&map, map.keys().map(|k| k.as_str()));
    let wt = WipeTower::from_config(&cfg).unwrap();

    let mut layer = make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    layer.ordered_entities = vec![
        make_extrusion_entity(0, ExtrusionRole::OuterWall, 10.0),
        make_extrusion_entity(1, role, 200.0),
    ];
    let layers = vec![layer];
    let (inserts, _) = run_live(&wt, &layers, &cfg);
    inserts.len()
}

// Row form (packet 04): `cross_section = 0.4 * 0.2 * 20` mm^3 per full-width
// row, so the scan box is `rows * 0.4` mm deep with
// `rows = (volume / cross_section).trunc() + 1`. Measured in f32
// (cross_section = 1.6000001): 15 mm^3 -> 9.374999 -> 10 rows, 4 mm^3 ->
// 2.4999998 -> 3 rows, 54 mm^3 -> 33.749996 -> 34 rows. Each total below adds
// the travel only.

/// Flush-into never absorbs the minimum purge: the tool change still visits the
/// tower with `filament_minimal_purge_on_wipe_tower` (canonical default 15).
#[test]
fn flush_into_leaves_the_minimal_purge_on_the_tower() {
    for (flag, role) in [
        ("flush_into_infill", ExtrusionRole::SparseInfill),
        ("flush_into_support", ExtrusionRole::SupportMaterial),
        ("flush_into_objects", ExtrusionRole::OuterWall),
    ] {
        assert_eq!(
            tower_entities_after_one_change(role, Some(flag), 10.0, None),
            11,
            "{flag}: 16 mm^3 absorbs the 10 mm^3 purge down to the 15 mm^3 minimum -> 10 rows + travel"
        );
    }
}

/// Flush-into subtracts from the planned purge, then the minimum applies:
/// `max(15, 70 - 16) = 54` mm^3 -> trunc(54 / 1.6) + 1 = 34 rows + travel.
#[test]
fn flush_into_subtracts_before_the_minimum_applies() {
    assert_eq!(
        tower_entities_after_one_change(
            ExtrusionRole::SparseInfill,
            Some("flush_into_infill"),
            70.0,
            None
        ),
        35
    );
}

/// The minimum is per filament, indexed by the incoming tool, and a short list
/// falls back to its first entry (canonical `ConfigOptionVector::get_at`). It
/// applies with or without flush-into, and a zero minimum still visits the
/// tower with a travel and one zero-budget floor row
/// (rows = trunc(0 / 1.6) + 1 = 1).
#[test]
fn minimal_purge_is_read_for_the_incoming_tool() {
    let infill = || ExtrusionRole::SparseInfill;
    let flush = Some("flush_into_infill");
    assert_eq!(
        tower_entities_after_one_change(infill(), flush, 10.0, Some(&[100.0, 4.0])),
        4,
        "tool 1 reads the second entry: max(10 - 16, 4) = 4 mm^3 -> 3 rows + travel"
    );
    assert_eq!(
        tower_entities_after_one_change(infill(), flush, 10.0, Some(&[4.0])),
        4,
        "a one-entry list covers every tool: 4 mm^3 -> 3 rows + travel"
    );
    assert_eq!(
        tower_entities_after_one_change(infill(), None, 10.0, None),
        11,
        "the default minimum raises a 10 mm^3 purge without flush-into: 15 mm^3 -> 10 rows + travel"
    );
    assert_eq!(
        tower_entities_after_one_change(infill(), flush, 10.0, Some(&[0.0])),
        2,
        "a zero minimum still visits the tower: travel + one zero-budget floor row"
    );
}

// ── Packet 20: pitch, tiling, brim, and per-tool filament prime volume ──────

fn packet20_config(extras: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(true)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        ("prime_tower_width".to_string(), ConfigValue::Float(60.0)),
        ("prime_volume".to_string(), ConfigValue::Float(45.0)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        ("retract_length".to_string(), ConfigValue::Float(2.0)),
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        (
            "printable_area".to_string(),
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
            ]),
        ),
    ]);
    for (key, value) in extras {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

/// Priority-channel body pushes `(layer, path, tool_index, region_key, priority)`.
fn run_body_pushes(
    wt: &WipeTower,
    layers: &[LayerCollectionIR],
    cfg: &ConfigView,
) -> Vec<(u32, ExtrusionPath3D, u32, RegionKey, u32)> {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    output
        .priority_pushes()
        .filter(|(_, path, ..)| matches!(path.role, ExtrusionRole::WipeTower))
        .map(|(layer, path, tool, key, priority)| {
            (layer, path.clone(), tool, key.clone(), priority)
        })
        .collect()
}

fn positive_flow_rows(inserts: &[WipeInsert]) -> Vec<&ExtrusionPath3D> {
    inserts
        .iter()
        .filter(|(_, _, path, _, _)| path.points.iter().any(|p| p.flow_factor > 0.0))
        .map(|(_, _, path, _, _)| path)
        .collect()
}

/// AC-2: `prime_tower_infill_gap` sets the scan-line pitch
/// `(gap / 100) * line_width` (`WipeTower.cpp` ctor's `m_extra_spacing` and
/// `WipeTower2::get_wipe_depth`'s `perimeter_width * extra_spacing`).
/// Default 150% at 0.4 mm line width = 0.6 mm; 100% = 0.4 mm; 200% = 0.8 mm.
/// Canonical depth scales with the pitch, so a fixed-volume block keeps its
/// row count (15 here) while its line density per millimetre halves at 200%
/// relative to 100%.
#[test]
fn prime_tower_infill_gap_sets_scan_pitch() {
    let default_tower = WipeTower::from_config(&packet20_config(&[])).expect("default config");
    assert!((default_tower.scan_pitch() - 0.6).abs() < 1e-4);

    let pitches = [("100%", 0.4_f32), ("200%", 0.8_f32)];
    let mut measured = Vec::new();
    for (label, expected_pitch) in pitches {
        let cfg = packet20_config(&[
            ("prime_volume", ConfigValue::Float(70.0)),
            (
                "prime_tower_infill_gap",
                ConfigValue::String(label.to_string()),
            ),
        ]);
        let tower = WipeTower::from_config(&cfg).expect("pitch config");
        assert!(
            (tower.scan_pitch() - expected_pitch).abs() < 1e-4,
            "prime_tower_infill_gap={label}: pitch expected {expected_pitch}, got {}",
            tower.scan_pitch()
        );
        let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
        let (inserts, _) = run_live(&tower, &layers, &cfg);
        let rows = positive_flow_rows(&inserts);
        assert_eq!(
            rows.len(),
            15,
            "volume 70 / (0.4*0.2*60) truncates to 14 + 1 rows at any pitch"
        );
        let mut ys: Vec<f32> = rows.iter().map(|path| path.points[0].y).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let spacing = ys[1] - ys[0];
        assert!(
            (spacing - expected_pitch).abs() < 1e-3,
            "gap {label}: scan rows must be spaced {expected_pitch} mm, got {spacing}"
        );
        measured.push((expected_pitch, spacing));
    }
    // 200% pitch is twice the 100% pitch, so lines per millimetre are half.
    let density_100 = 1.0 / measured[0].1;
    let density_200 = 1.0 / measured[1].1;
    assert!(
        (density_200 - 0.5 * density_100).abs() < 1e-3,
        "200% gap must halve scan-line density vs 100%: {density_100} vs {density_200}"
    );
}

/// AC-2: three tool changes on one layer tile disjointly; block k spans
/// `[tower_y + k * block_depth, tower_y + (k + 1) * block_depth)` computed in
/// ascending `after_entity_index` order before the reverse insertion pass.
#[test]
fn multiple_tool_changes_tile_disjoint_blocks() {
    let cfg = packet20_config(&[
        ("prime_tower_infill_gap", ConfigValue::String("100%".into())),
        ("prime_volume", ConfigValue::Float(20.0)),
    ]);
    let tower = WipeTower::from_config(&cfg).expect("tiling config");
    let layers = vec![make_layer(
        0,
        0.2,
        vec![
            tool_change(0, 0, 1),
            tool_change(1, 1, 2),
            tool_change(2, 2, 1),
        ],
    )];
    let (inserts, merged) = run_live(&tower, &layers, &cfg);
    let rows = positive_flow_rows(&inserts);
    // volume 20 / (0.4*0.2*60) = 4.166 -> 5 rows per block; pitch 0.4 -> 2.0 mm.
    assert_eq!(rows.len(), 15, "3 blocks x 5 rows");
    for block in 0..3usize {
        let block_start = 10.0 + block as f32 * 2.0;
        let block_end = block_start + 2.0;
        let in_block: Vec<&ExtrusionPath3D> = rows
            .iter()
            .copied()
            .filter(|path| {
                let y = path.points[0].y;
                y >= block_start && y < block_end
            })
            .collect();
        assert_eq!(
            in_block.len(),
            5,
            "block {block} must contain exactly its 5 scan rows in [{block_start}, {block_end})"
        );
        let mut ys: Vec<f32> = in_block.iter().map(|path| path.points[0].y).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        for pair in ys.windows(2) {
            assert!(
                (pair[1] - pair[0] - 0.4).abs() < 1e-3,
                "block {block} scan rows must sit 0.4 mm apart, got {pair:?}"
            );
        }
    }
    assert!(
        merged[0].ordered_entities.len() > 3 + inserts.len(),
        "reverse-order insertion must apply every purge entity plus pushed body entities \
         to the 3-entity layer; got {} entities for {} inserts",
        merged[0].ordered_entities.len(),
        inserts.len()
    );
}

/// Regression: unequal block depths must accumulate their Y offsets, not use
/// `k * own_depth`, which overlapped whenever volumes differed.
#[test]
fn unequal_block_depths_accumulate_offsets_without_overlap() {
    let cfg = packet20_config(&[
        ("prime_tower_infill_gap", ConfigValue::String("100%".into())),
        (
            "filament_prime_volume",
            ConfigValue::List(vec![
                ConfigValue::Float(20.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(45.0),
                ConfigValue::Float(30.0),
            ]),
        ),
    ]);
    let tower = WipeTower::from_config(&cfg).expect("unequal tiling config");
    let layers = vec![make_layer(
        0,
        0.2,
        vec![
            tool_change(0, 0, 1),
            tool_change(1, 1, 2),
            tool_change(2, 2, 3),
        ],
    )];
    let (inserts, _) = run_live(&tower, &layers, &cfg);
    let rows = positive_flow_rows(&inserts);
    // depth 20 -> 5 rows*0.4 = 2.0; volume 45 -> 10 rows*0.4 = 4.0;
    // volume 30 -> 7 rows*0.4 = 2.8. Spans [10,12), [12,16), [16,18.8).
    let spans = [
        (10.0_f32, 12.0_f32, 5usize),
        (12.0, 16.0, 10),
        (16.0, 18.8, 7),
    ];
    let mut all_y: Vec<f32> = Vec::new();
    for (start, end, count) in spans {
        let in_block: Vec<f32> = rows
            .iter()
            .map(|path| path.points[0].y)
            .filter(|y| *y >= start && *y < end)
            .collect();
        assert_eq!(
            in_block.len(),
            count,
            "block span [{start}, {end}) must hold {count} rows, got {in_block:?}"
        );
        all_y.extend(in_block);
    }
    assert_eq!(
        all_y.len(),
        rows.len(),
        "every row belongs to exactly one tiling span"
    );
}

fn off_tower_paths(
    pushes: &[(u32, ExtrusionPath3D, u32, RegionKey, u32)],
    layer: u32,
) -> Vec<&ExtrusionPath3D> {
    pushes
        .iter()
        .filter(|(push_layer, path, ..)| {
            *push_layer == layer
                && path
                    .points
                    .iter()
                    .any(|point| point.x < 10.0 - 1e-4 || point.x > 70.0 + 1e-4)
        })
        .map(|(_, path, ..)| path)
        .collect()
}

/// AC-2b: first-layer brim emits `floor((width + spacing / 2) / spacing)`
/// outward-offset rectangle loops at `spacing = line_width - layer_height *
/// (1 - PI / 4)` (`WipeTower2::finish_layer`), on the first tower layer only;
/// `prime_tower_brim_width = 0.0` emits none.
#[test]
fn first_layer_brim_emits_outward_offset_rectangle_loops() {
    let cfg = packet20_config(&[("prime_tower_brim_width", ConfigValue::Float(6.0))]);
    let tower = WipeTower::from_config(&cfg).expect("brim config");
    let layers = vec![
        make_layer(0, 0.2, vec![tool_change(0, 0, 1)]),
        make_layer(1, 0.4, vec![tool_change(0, 0, 1)]),
    ];
    let pushes = run_body_pushes(&tower, &layers, &cfg);
    let line_width = 0.4_f32;
    let layer_height = 0.2_f32;
    let spacing = line_width - layer_height * (1.0 - std::f32::consts::FRAC_PI_4);
    let loops = ((6.0 + spacing / 2.0) / spacing).floor() as usize;
    assert_eq!(loops, 17, "hand check: floor((6 + s/2)/s) at s=0.35708");

    let brim = off_tower_paths(&pushes, 0);
    assert_eq!(
        brim.len(),
        loops,
        "first tower layer must emit {loops} outward brim loops"
    );
    // Volume 45 at default 150% pitch -> 10 rows * 0.6 = 6.0 mm tower depth.
    let depth = 6.0_f32;
    for (index, path) in brim.iter().enumerate() {
        let offset = (index + 1) as f32 * spacing;
        let xs: Vec<f32> = path.points.iter().map(|point| point.x).collect();
        let ys: Vec<f32> = path.points.iter().map(|point| point.y).collect();
        let min_x = xs.iter().copied().fold(f32::INFINITY, f32::min);
        let max_x = xs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
        let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        assert!((min_x - (10.0 - offset)).abs() < 1e-3);
        assert!((max_x - (70.0 + offset)).abs() < 1e-3);
        assert!((min_y - (10.0 - offset)).abs() < 1e-3);
        assert!((max_y - (10.0 + depth + offset)).abs() < 1e-3);
    }
    assert!(
        off_tower_paths(&pushes, 1).is_empty(),
        "brim must not be emitted on later tower layers"
    );

    let zero_cfg = packet20_config(&[("prime_tower_brim_width", ConfigValue::Float(0.0))]);
    let zero_tower = WipeTower::from_config(&zero_cfg).expect("zero brim config");
    let single = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let zero_pushes = run_body_pushes(&zero_tower, &single, &zero_cfg);
    assert!(
        off_tower_paths(&zero_pushes, 0).is_empty(),
        "prime_tower_brim_width = 0.0 must emit zero brim loops"
    );
}

/// AC-2c: `prime_tower_brim_width = -1.0` selects canonical
/// `WipeTower::get_auto_brim_by_height`: `top_z < 100 ? top_z/100*8 : 8`.
#[test]
fn auto_brim_height_formula_resolves_to_4_and_8_mm() {
    assert!((WipeTower::auto_brim_width(50.0) - 4.0).abs() < 1e-4);
    assert!((WipeTower::auto_brim_width(150.0) - 8.0).abs() < 1e-4);
    assert!((WipeTower::auto_brim_width(100.0) - 8.0).abs() < 1e-4);

    let cfg = packet20_config(&[("prime_tower_brim_width", ConfigValue::Float(-1.0))]);
    let tower = WipeTower::from_config(&cfg).expect("auto brim config");
    assert!((tower.effective_brim_width(50.0) - 4.0).abs() < 1e-4);
    assert!((tower.effective_brim_width(150.0) - 8.0).abs() < 1e-4);

    let spacing = 0.4_f32 - 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    for (top_z, width) in [(50.0_f32, 4.0_f32), (150.0_f32, 8.0_f32)] {
        let layers = vec![make_layer(0, top_z, vec![tool_change(0, 0, 1)])];
        let pushes = run_body_pushes(&tower, &layers, &cfg);
        let expected = ((width + spacing / 2.0) / spacing).floor() as usize;
        assert_eq!(
            off_tower_paths(&pushes, 0).len(),
            expected,
            "top_z={top_z}: auto brim width {width} must emit {expected} loops"
        );
    }
}

/// AC-16: per-tool `filament_prime_volume` overrides the flat `prime_volume`
/// fallback for the incoming tool (`Print.cpp::_make_wipe_tower`); without it
/// both tools fall back to `prime_volume`.
#[test]
fn filament_prime_volume_overrides_primary_purge_per_incoming_tool() {
    let cfg = packet20_config(&[
        ("prime_volume", ConfigValue::Float(45.0)),
        (
            "filament_prime_volume",
            ConfigValue::List(vec![ConfigValue::Float(30.0), ConfigValue::Float(90.0)]),
        ),
    ]);
    let tower = WipeTower::from_config(&cfg).expect("filament_prime_volume config");
    assert_eq!(tower.filament_prime_volume_for(0), Some(30.0));
    assert_eq!(tower.filament_prime_volume_for(1), Some(90.0));
    // purge_volume_for(from, to): the incoming tool selects the override.
    assert_eq!(tower.purge_volume_for(1, 0), 30.0);
    assert_eq!(tower.purge_volume_for(0, 1), 90.0);
    assert_eq!(tower.effective_purge_volume(1, 0, 0.0), 30.0);
    assert_eq!(tower.effective_purge_volume(0, 1, 0.0), 90.0);

    let fallback_cfg = packet20_config(&[("prime_volume", ConfigValue::Float(70.0))]);
    let fallback = WipeTower::from_config(&fallback_cfg).expect("fallback config");
    assert_eq!(fallback.filament_prime_volume_for(0), None);
    assert_eq!(fallback.purge_volume_for(1, 0), 70.0);
    assert_eq!(fallback.purge_volume_for(0, 1), 70.0);
}
