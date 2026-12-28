#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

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
/// the number of tower entities: one travel, one default-on packet-03 ramming
/// zigzag, plus the scan rows.
fn tower_entities_after_one_change(
    role: ExtrusionRole,
    flag: Option<&str>,
    prime_volume: f64,
    minimal_purge: Option<f64>,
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
    if let Some(value) = minimal_purge {
        map.insert(
            "filament_minimal_purge_on_wipe_tower".to_string(),
            ConfigValue::Float(value),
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
            12,
            "{flag}: 16 mm^3 absorbs the 10 mm^3 purge down to the 15 mm^3 minimum -> 10 rows + travel + ramming"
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
        36
    );
}

/// AC-12: the migrated scalar `filament_minimal_purge_on_wipe_tower` is
/// per-tool (ADR-0075 `vector_scope = "tool"`). With `tool_views[0] = 5.0` and
/// `tool_views[1] = 25.0`, flush-into floors incoming tool 0 at 5.0 mm^3
/// (4 rows) and incoming tool 1 at 25.0 mm^3 (16 rows); when absent both
/// default to 15.0 mm^3 (10 rows). A root scalar still covers every tool, and
/// a zero minimum still visits the tower with one zero-budget floor row.
#[test]
fn minimal_purge_is_read_for_the_incoming_tool() {
    let infill = || ExtrusionRole::SparseInfill;
    let flush = Some("flush_into_infill");
    assert_eq!(
        tower_entities_after_one_change(infill(), flush, 10.0, Some(4.0)),
        5,
        "root scalar 4 mm^3: max(10 - 16, 4) = 4 -> 3 rows + travel + ramming"
    );
    assert_eq!(
        tower_entities_after_one_change(infill(), None, 10.0, None),
        12,
        "the default minimum raises a 10 mm^3 purge without flush-into: 15 mm^3 -> 10 rows + travel + ramming"
    );
    assert_eq!(
        tower_entities_after_one_change(infill(), flush, 10.0, Some(0.0)),
        3,
        "a zero minimum still visits the tower: travel + ramming + one zero-budget floor row"
    );

    // Scoped tool views: tool 0 floor 5.0, tool 1 floor 25.0.
    let tool_floor_case = |incoming_tool: u32, floors: Option<(f64, f64)>| -> usize {
        let mut map = HashMap::new();
        map.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
        map.insert("wipe_tower_x".to_string(), ConfigValue::Float(100.0));
        map.insert("wipe_tower_y".to_string(), ConfigValue::Float(100.0));
        map.insert("prime_tower_width".to_string(), ConfigValue::Float(20.0));
        map.insert("prime_volume".to_string(), ConfigValue::Float(10.0));
        map.insert("line_width".to_string(), ConfigValue::Float(0.4));
        map.insert("retract_length".to_string(), ConfigValue::Float(2.0));
        map.insert("flush_into_infill".to_string(), ConfigValue::Bool(true));
        let tool_views = match floors {
            Some((floor0, floor1)) => BTreeMap::from([
                (
                    0u32,
                    ConfigView::from_map(HashMap::from([(
                        "filament_minimal_purge_on_wipe_tower".to_string(),
                        ConfigValue::Float(floor0),
                    )])),
                ),
                (
                    1u32,
                    ConfigView::from_map(HashMap::from([(
                        "filament_minimal_purge_on_wipe_tower".to_string(),
                        ConfigValue::Float(floor1),
                    )])),
                ),
            ]),
            None => BTreeMap::new(),
        };
        let cfg = ConfigView::from_map(map).with_scoped_views(tool_views, BTreeMap::new());
        let wt = WipeTower::from_config(&cfg).unwrap();
        let mut layer = make_layer(
            0,
            0.2,
            vec![tool_change(0, 1 - incoming_tool, incoming_tool)],
        );
        layer.ordered_entities = vec![
            make_extrusion_entity(1 - incoming_tool, ExtrusionRole::OuterWall, 10.0),
            make_extrusion_entity(incoming_tool, ExtrusionRole::SparseInfill, 200.0),
        ];
        let (inserts, _) = run_live(&wt, &[layer], &cfg);
        inserts.len()
    };

    // tool 1: floor 25 -> trunc(25 / 1.6) + 1 = 16 rows + travel + ramming = 18.
    assert_eq!(
        tool_floor_case(1, Some((5.0, 25.0))),
        18,
        "incoming tool 1 reads tool_views[1] = 25 mm^3 -> 16 rows"
    );
    // tool 0: floor 5 -> trunc(5 / 1.6) + 1 = 4 rows + travel + ramming = 6.
    assert_eq!(
        tool_floor_case(0, Some((5.0, 25.0))),
        6,
        "incoming tool 0 reads tool_views[0] = 5 mm^3 -> 4 rows"
    );
    // Absent values default to 15 -> 10 rows + travel + ramming = 12 for both.
    assert_eq!(
        tool_floor_case(1, None),
        12,
        "absent minimal purge defaults to 15 mm^3 for tool 1 -> 10 rows"
    );
    assert_eq!(
        tool_floor_case(0, None),
        12,
        "absent minimal purge defaults to 15 mm^3 for tool 0 -> 10 rows"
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
        // Isolate packet-20 brim/body counts from packet 04's canonical
        // default `rib` wall shape.
        (
            "wipe_tower_wall_type".to_string(),
            ConfigValue::String("rectangle".to_string()),
        ),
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
    // Two-point positive-flow rows only: the leading travel is flow 0.0 and the
    // packet-03 ramming zigzag (default on) is a four-point boustrophedon path.
    inserts
        .iter()
        .filter(|(_, _, path, _, _)| {
            path.points.len() == 2 && path.points.iter().any(|p| p.flow_factor > 0.0)
        })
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
    // volume 20 / (0.4*0.2*60) = 4.166 -> 5 rows per block; pitch 0.4 -> 2.0 mm
    // wipe depth; packet 67 reserves the canonical 1.92 mm ramming depth ahead
    // of those rows, so each block spans 3.92 mm from its y_min.
    assert_eq!(rows.len(), 15, "3 blocks x 5 rows");
    let block_depth = 2.0 + 1.92;
    for block in 0..3usize {
        let block_start = 10.0 + block as f32 * block_depth;
        let block_end = block_start + block_depth;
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
    // wipe depth 20 -> 5 rows*0.4 = 2.0; volume 45 -> 10 rows*0.4 = 4.0;
    // volume 30 -> 7 rows*0.4 = 2.8. Each block adds the packet-67 1.92 mm
    // ramming reservation: spans [10,13.92), [13.92,19.84), [19.84,24.56).
    let spans = [
        (10.0_f32, 13.92_f32, 5usize),
        (13.92, 19.84, 10),
        (19.84, 24.56, 7),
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
    // Volume 45 at default 150% pitch -> 10 rows * 0.6 = 6.0 mm wipe depth;
    // packet 67 reserves 1.92 mm ramming depth, so the body depth is 7.92 mm.
    let depth = 7.92_f32;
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

// ── Packet 03: interface block, pre-extrusion, ramming, and flat ironing ───

fn list_floats(values: &[f64]) -> ConfigValue {
    ConfigValue::List(values.iter().map(|v| ConfigValue::Float(*v)).collect())
}

fn packet03_base_map(extras: &[(&str, ConfigValue)]) -> HashMap<String, ConfigValue> {
    let mut fields = HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(true)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        ("prime_tower_width".to_string(), ConfigValue::Float(60.0)),
        ("prime_volume".to_string(), ConfigValue::Float(20.0)),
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
    fields
}

fn packet03_config(extras: &[(&str, ConfigValue)]) -> ConfigView {
    ConfigView::from_map(packet03_base_map(extras))
}

fn plan_for_layers(tower: &WipeTower, layers: &[LayerCollectionIR]) -> wipe_tower::TowerPlan {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    tower
        .plan_tower_depths(&views)
        .expect("plan_tower_depths must succeed")
}

/// Like [`run_live`], but captures inserts of every extrusion role (including
/// `ExtrusionRole::Ironing`) in module emission order per block.
fn run_live_all(wt: &WipeTower, layers: &[LayerCollectionIR], cfg: &ConfigView) -> Vec<WipeInsert> {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                layer,
                position,
                path,
                tool_index,
                region_key,
            } => Some((
                *layer,
                *position,
                path.clone(),
                *tool_index,
                region_key.clone(),
            )),
            _ => None,
        })
        .collect()
}

fn block_inserts_for_tool<'a>(inserts: &'a [WipeInsert], tool: u32) -> Vec<&'a ExtrusionPath3D> {
    inserts
        .iter()
        .filter(|(_, _, _, tool_index, _)| *tool_index == tool)
        .map(|(_, _, path, _, _)| path)
        .collect()
}

fn polyline_length(path: &ExtrusionPath3D) -> f32 {
    path.points
        .windows(2)
        .map(|pair| {
            let dx = pair[1].x - pair[0].x;
            let dy = pair[1].y - pair[0].y;
            let dz = pair[1].z - pair[0].z;
            (dx * dx + dy * dy + dz * dz).sqrt()
        })
        .sum()
}

fn scan_rows_for_tool(paths: &[&ExtrusionPath3D], tool_section: &str) -> usize {
    let rows = paths
        .iter()
        .filter(|path| {
            matches!(path.role, ExtrusionRole::WipeTower)
                && path.points.len() == 2
                && path.points.iter().all(|p| p.flow_factor > 0.0)
        })
        .count();
    assert!(
        rows > 0,
        "{tool_section}: expected at least one two-point positive-flow scan row"
    );
    rows
}

/// AC-3: with `enable_tower_interface_features` on, each incoming tool's block
/// depth is computed from its own `filament_tower_interface_purge_volume`
/// (`WipeTower2::set_extruder` / `WipeTower2::tool_change`); with the gate off
/// both blocks use `prime_volume`.
#[test]
fn interface_features_select_per_tool_purge_volume() {
    // 0 -> 1 change after entity 0 (incoming tool 1), then 1 -> 0 after entity 1
    // (incoming tool 0). Two incoming tools on one layer.
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 1, 0), tool_change(1, 0, 1)],
    )];
    // Hand arithmetic: cross_section = 0.4 * 0.2 * 60 = 4.8 mm^3/row,
    // pitch = 150% * 0.4 = 0.6 mm; each block adds the canonical 1.92 mm
    // ramming reservation (default SEMM parameters, packet 67).
    //   volume 20 -> trunc(20/4.8)+1 = 5 rows -> 3.0 wipe + 1.92 = 4.92 mm
    //   volume 40 -> trunc(40/4.8)+1 = 9 rows -> 5.4 wipe + 1.92 = 7.32 mm
    //   volume 60 -> trunc(60/4.8)+1 = 13 rows -> 7.8 wipe + 1.92 = 9.72 mm
    let off_cfg = packet03_config(&[]);
    let off_tower = WipeTower::from_config(&off_cfg).expect("gate-off config");
    let off_plan = plan_for_layers(&off_tower, &layers);
    assert!((off_plan.tool_change_depths[0][0] - 4.92).abs() < 1e-3);
    assert!((off_plan.tool_change_depths[0][1] - 4.92).abs() < 1e-3);

    let on_extras = [
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_purge_volume",
            list_floats(&[40.0, 60.0]),
        ),
    ];
    let on_cfg = packet03_config(&on_extras);
    let on_tower = WipeTower::from_config(&on_cfg).expect("gate-on config");
    let on_plan = plan_for_layers(&on_tower, &layers);
    assert!(
        (on_plan.tool_change_depths[0][0] - 7.32).abs() < 1e-3,
        "incoming tool 0 reads 40 mm^3 -> 9 rows * 0.6 + 1.92 ramming = 7.32 mm; got {:?}",
        on_plan.tool_change_depths[0]
    );
    assert!(
        (on_plan.tool_change_depths[0][1] - 9.72).abs() < 1e-3,
        "incoming tool 1 reads 60 mm^3 -> 13 rows * 0.6 + 1.92 ramming = 9.72 mm; got {:?}",
        on_plan.tool_change_depths[0]
    );

    let inserts = run_live_all(&on_tower, &layers, &on_cfg);
    let tool0_paths = block_inserts_for_tool(&inserts, 0);
    let tool1_paths = block_inserts_for_tool(&inserts, 1);
    assert_eq!(scan_rows_for_tool(&tool0_paths, "tool 0"), 9);
    assert_eq!(scan_rows_for_tool(&tool1_paths, "tool 1"), 13);
    // The second block starts after the first block's 7.32 mm total depth
    // (5.4 wipe + 1.92 ramming): the ramming band's first point is at
    // tower_y + 7.32 = 17.32, and interface travel sits line_width / 2 higher.
    let tool1_min_y = tool1_paths
        .iter()
        .flat_map(|path| path.points.iter())
        .map(|point| point.y)
        .fold(f32::INFINITY, f32::min);
    assert!(
        (tool1_min_y - 17.32).abs() < 1e-3,
        "tool 1 block must start at tower_y + 7.32 = 17.32; got {tool1_min_y}"
    );
}

/// AC-3 companion: the same four per-tool keys resolve through scoped
/// `for_tool(tool)` child views (ADR-0075), not only root lists.
#[test]
fn interface_volume_reads_scoped_tool_child_views() {
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 1, 0), tool_change(1, 0, 1)],
    )];
    let root = packet03_base_map(&[("enable_tower_interface_features", ConfigValue::Bool(true))]);
    let tool_views = BTreeMap::from([
        (
            0,
            ConfigView::from_map(HashMap::from([(
                "filament_tower_interface_purge_volume".to_string(),
                ConfigValue::Float(40.0),
            )])),
        ),
        (
            1,
            ConfigView::from_map(HashMap::from([(
                "filament_tower_interface_purge_volume".to_string(),
                ConfigValue::Float(60.0),
            )])),
        ),
    ]);
    let cfg = ConfigView::from_map(root).with_scoped_views(tool_views, BTreeMap::new());
    let tower = WipeTower::from_config(&cfg).expect("scoped tool config");
    let plan = plan_for_layers(&tower, &layers);
    assert!((plan.tool_change_depths[0][0] - 7.32).abs() < 1e-3);
    assert!((plan.tool_change_depths[0][1] - 9.72).abs() < 1e-3);
}

/// AC-4: per-tool `filament_tower_interface_pre_extrusion_dist` extends the
/// leading zero-E travel; with the gate off the packet-20 zero-length origin
/// travel is preserved verbatim.
#[test]
fn interface_features_extend_leading_travel_per_tool() {
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 1, 0), tool_change(1, 0, 1)],
    )];
    let cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_dist",
            list_floats(&[25.0, 12.0]),
        ),
    ]);
    let tower = WipeTower::from_config(&cfg).expect("pre-extrusion dist config");
    let inserts = run_live_all(&tower, &layers, &cfg);
    for (tool, expected_len) in [(0u32, 25.0_f32), (1u32, 12.0_f32)] {
        let paths = block_inserts_for_tool(&inserts, tool);
        let travels: Vec<&&ExtrusionPath3D> = paths
            .iter()
            .filter(|path| path.points.iter().all(|p| p.flow_factor == 0.0))
            .collect();
        assert_eq!(
            travels.len(),
            1,
            "tool {tool} must emit exactly one leading zero-E travel"
        );
        let length = polyline_length(travels[0]);
        assert!(
            (length - expected_len).abs() < 1e-3,
            "tool {tool}: travel must span {expected_len} mm, got {length}"
        );
    }

    let off_cfg = packet03_config(&[(
        "filament_tower_interface_pre_extrusion_dist",
        list_floats(&[25.0, 12.0]),
    )]);
    let off_tower = WipeTower::from_config(&off_cfg).expect("gate-off config");
    let off_inserts = run_live_all(&off_tower, &layers, &off_cfg);
    for tool in [0u32, 1u32] {
        let paths = block_inserts_for_tool(&off_inserts, tool);
        let travel = paths
            .iter()
            .find(|path| path.points.iter().all(|p| p.flow_factor == 0.0))
            .expect("packet-20 travel entity");
        assert_eq!(travel.points.len(), 2);
        for point in &travel.points {
            assert!(
                (point.x - 10.0).abs() < 1e-4 && (point.y - 10.0).abs() < 1e-4,
                "gate-off travel must be the packet-20 zero-length origin travel at (10, 10), got ({}, {})",
                point.x,
                point.y
            );
        }
    }
}

/// AC-5: `filament_tower_interface_pre_extrusion_length` emits one positive-flow
/// lead-in extrusion clamped to `tower_width`; default 0.0 emits none.
#[test]
fn interface_features_emit_clamped_lead_in_extrusion() {
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 1, 0), tool_change(1, 0, 1)],
    )];
    let cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_length",
            list_floats(&[5.0, 120.0]),
        ),
    ]);
    let tower = WipeTower::from_config(&cfg).expect("pre-extrusion length config");
    let inserts = run_live_all(&tower, &layers, &cfg);
    for (tool, expected_len) in [(0u32, 5.0_f32), (1u32, 60.0_f32)] {
        let paths = block_inserts_for_tool(&inserts, tool);
        // Fixed order: [0] travel, [1] lead-in, [2] ramming, [3..] scan rows.
        assert!(
            paths[0].points.iter().all(|p| p.flow_factor == 0.0),
            "tool {tool}: entity 0 is the zero-E travel"
        );
        let lead_in = paths[1];
        assert!(
            matches!(lead_in.role, ExtrusionRole::WipeTower)
                && lead_in.points.len() == 2
                && lead_in.points.iter().all(|p| p.flow_factor == 1.0),
            "tool {tool}: entity 1 must be the lead-in WipeTower extrusion"
        );
        let length = polyline_length(lead_in);
        assert!(
            (length - expected_len).abs() < 1e-3,
            "tool {tool}: lead-in length must be {expected_len} mm, got {length}"
        );
    }

    let default_cfg =
        packet03_config(&[("enable_tower_interface_features", ConfigValue::Bool(true))]);
    let default_tower = WipeTower::from_config(&default_cfg).expect("default lead-in config");
    let default_inserts = run_live_all(&default_tower, &layers, &default_cfg);
    for tool in [0u32, 1u32] {
        let paths = block_inserts_for_tool(&default_inserts, tool);
        assert!(
            paths[0].points.iter().all(|p| p.flow_factor == 0.0),
            "tool {tool}: entity 0 remains travel at default length"
        );
        assert_eq!(
            paths[1].points.len(),
            4,
            "tool {tool}: default pre_extrusion_length=0.0 must omit the lead-in, leaving ramming at entity 1"
        );
    }
}

/// AC-6: trailing `ExtrusionRole::Ironing` pass only when both
/// `enable_tower_interface_features` and `prime_tower_flat_ironing` are on,
/// with per-tool `filament_tower_ironing_area` converted to depth by dividing
/// by `tower_width` and clamped to `block_depth`.
#[test]
fn flat_ironing_requires_both_gates_and_scales_with_per_tool_area() {
    let single_layer = || make_layer(0, 0.2, vec![tool_change(0, 0, 1)]);
    let base_span_cfg = |ironing_area: &[f64]| {
        packet03_config(&[
            ("enable_tower_interface_features", ConfigValue::Bool(true)),
            ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
            ("filament_tower_ironing_area", list_floats(ironing_area)),
        ])
    };

    // 9.0 mm^2 / 60 mm = 0.15 mm depth in the trailing band of a block whose
    // total depth is 1.92 mm ramming + 3.0 mm wipe = 4.92 mm
    // (y_max = tower_y + 4.92 = 14.92), on the block's 0.6 mm scan pitch.
    let cfg = base_span_cfg(&[9.0, 9.0]);
    let tower = WipeTower::from_config(&cfg).expect("flat ironing config");
    let inserts = run_live_all(&tower, &[single_layer()], &cfg);
    let ironing: Vec<&ExtrusionPath3D> = inserts
        .iter()
        .map(|(_, _, path, _, _)| path)
        .filter(|path| matches!(path.role, ExtrusionRole::Ironing))
        .collect();
    assert_eq!(ironing.len(), 1, "0.15 mm span is one pass at 0.6 mm pitch");
    let row = ironing[0];
    assert_eq!(row.points.len(), 2);
    assert!(row.points.iter().all(|p| p.flow_factor == 1.0));
    for point in &row.points {
        assert!(
            (point.y - (14.92 - 0.15)).abs() < 1e-3,
            "ironing row must sit 0.15 mm below block top y=14.92, got y={}",
            point.y
        );
    }
    let xs: Vec<f32> = row.points.iter().map(|p| p.x).collect();
    assert!((xs[0] - 10.0).abs() < 1e-3 && (xs[1] - 70.0).abs() < 1e-3);

    // Either gate off -> zero Ironing entities.
    let flat_off_cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(false)),
        ("filament_tower_ironing_area", list_floats(&[9.0])),
    ]);
    let flat_off_tower = WipeTower::from_config(&flat_off_cfg).expect("flat off config");
    let flat_off = run_live_all(&flat_off_tower, &[single_layer()], &flat_off_cfg);
    assert!(
        flat_off
            .iter()
            .all(|(_, _, path, _, _)| !matches!(path.role, ExtrusionRole::Ironing)),
        "prime_tower_flat_ironing=false must emit zero Ironing entities"
    );

    let interface_off_cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(false)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
        ("filament_tower_ironing_area", list_floats(&[9.0])),
    ]);
    let interface_off_tower =
        WipeTower::from_config(&interface_off_cfg).expect("interface off config");
    let interface_off = run_live_all(&interface_off_tower, &[single_layer()], &interface_off_cfg);
    assert!(
        interface_off
            .iter()
            .all(|(_, _, path, _, _)| !matches!(path.role, ExtrusionRole::Ironing)),
        "enable_tower_interface_features=false must emit zero Ironing entities"
    );

    // Per-tool selection: tool 0 gets 9 mm^2 -> 0.15 mm, tool 1 gets 24 mm^2
    // -> 0.4 mm. Each block is 1.92 ramming + 3.0 wipe = 4.92 mm deep: block 0
    // top is 14.92 mm and block 1 top is 10.0 + 9.84 = 19.84 mm.
    let per_tool_cfg = base_span_cfg(&[9.0, 24.0]);
    let per_tool_tower = WipeTower::from_config(&per_tool_cfg).expect("per-tool ironing config");
    let two_changes = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 1, 0), tool_change(1, 0, 1)],
    )];
    let per_tool_inserts = run_live_all(&per_tool_tower, &two_changes, &per_tool_cfg);
    for (tool, expected_top_offset) in [(0u32, 0.15_f32), (1u32, 0.4_f32)] {
        let ironing: Vec<&ExtrusionPath3D> = per_tool_inserts
            .iter()
            .filter(|(_, _, _, tool_index, _)| *tool_index == tool)
            .map(|(_, _, path, _, _)| path)
            .filter(|path| matches!(path.role, ExtrusionRole::Ironing))
            .collect();
        assert_eq!(ironing.len(), 1, "tool {tool}: one ironing row");
        let expected_y = 14.92 + tool as f32 * 4.92 - expected_top_offset;
        assert!(
            (ironing[0].points[0].y - expected_y).abs() < 1e-3,
            "tool {tool}: expected ironing row at y={expected_y}, got {}",
            ironing[0].points[0].y
        );
    }

    // Clamp: 600 mm^2 / 60 mm = 10 mm > 3.0 mm block depth -> six rows at
    // 0.6 mm pitch filling the whole trailing wipe band [11.92, 14.92] below
    // the 1.92 mm ramming reservation.
    let clamped_cfg = base_span_cfg(&[600.0, 600.0]);
    let clamped_tower = WipeTower::from_config(&clamped_cfg).expect("clamped ironing config");
    let clamped = run_live_all(&clamped_tower, &[single_layer()], &clamped_cfg);
    let clamped_ironing: Vec<&ExtrusionPath3D> = clamped
        .iter()
        .map(|(_, _, path, _, _)| path)
        .filter(|path| matches!(path.role, ExtrusionRole::Ironing))
        .collect();
    assert_eq!(clamped_ironing.len(), 6, "3.0 mm / 0.6 mm + 1 rows");
    let ys: Vec<f32> = clamped_ironing
        .iter()
        .map(|path| path.points[0].y)
        .collect();
    let min_y = ys.iter().copied().fold(f32::INFINITY, f32::min);
    let max_y = ys.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    assert!((min_y - 11.92).abs() < 1e-3 && (max_y - 14.92).abs() < 1e-3);
}

/// AC-7 / packet 67: `enable_filament_ramming` defaults on, emits one
/// boustrophedon zigzag over the leading `ram_y_step = line_width *
/// ramming_line_width_multiplicator * ramming_step_multiplicator` band at flow
/// 1.0, and is omitted when false; the within-block order is
/// `travel -> lead-in -> ramming -> scan lines -> ironing`.
#[test]
fn ramming_zigzag_default_on_spans_ram_y_step_and_fixed_order_holds() {
    let single = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let default_cfg = packet03_config(&[]);
    let default_tower = WipeTower::from_config(&default_cfg).expect("default ramming config");
    let default_inserts = run_live_all(&default_tower, &single, &default_cfg);
    let paths: Vec<&ExtrusionPath3D> = default_inserts
        .iter()
        .map(|(_, _, path, _, _)| path)
        .collect();
    let ramming: Vec<&&ExtrusionPath3D> = paths
        .iter()
        .filter(|path| path.points.len() == 4 && matches!(path.role, ExtrusionRole::WipeTower))
        .collect();
    assert_eq!(
        ramming.len(),
        1,
        "exactly one ramming zigzag per block by default"
    );
    let ramp = ramming[0];
    assert!(
        ramp.points.iter().all(|p| p.flow_factor == 1.0),
        "ramming zigzag must be flow_factor 1.0"
    );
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
    assert!(
        (ramp_min_y - 10.0).abs() < 1e-3,
        "ramming starts at block y_min"
    );
    assert!(
        (ramp_max_y - ramp_min_y - 0.48).abs() < 1e-3,
        "canonical default filament_ramming_parameters 120/100 * 0.4 mm line width -> ram_y_step 0.48 mm, got span {}",
        ramp_max_y - ramp_min_y
    );

    // `filament_ramming_parameters` line-width multiplicator 200 scales the
    // leading band to 0.8 mm (independent of `prime_tower_infill_gap`).
    let scale_cfg = packet03_config(&[(
        "filament_ramming_parameters",
        ConfigValue::String("200 100 6.6 10.0| 0.05 6.6".to_string()),
    )]);
    let scale_tower = WipeTower::from_config(&scale_cfg).expect("200% ramming config");
    let scale_inserts = run_live_all(&scale_tower, &single, &scale_cfg);
    let scale_ramp = scale_inserts
        .iter()
        .map(|(_, _, path, _, _)| path)
        .find(|path| path.points.len() == 4 && matches!(path.role, ExtrusionRole::WipeTower))
        .expect("ramming zigzag at 200% line-width multiplicator");
    let scale_span = scale_ramp
        .points
        .iter()
        .map(|p| p.y)
        .fold(f32::NEG_INFINITY, f32::max)
        - scale_ramp
            .points
            .iter()
            .map(|p| p.y)
            .fold(f32::INFINITY, f32::min);
    assert!(
        (scale_span - 0.8).abs() < 1e-3,
        "200% line-width multiplicator -> ram_y_step 0.8 mm, got {scale_span}"
    );

    // Opt-out removes the ramming entity.
    let off_cfg = packet03_config(&[("enable_filament_ramming", ConfigValue::Bool(false))]);
    let off_tower = WipeTower::from_config(&off_cfg).expect("ramming off config");
    let off_inserts = run_live_all(&off_tower, &single, &off_cfg);
    assert_eq!(
        off_inserts.len(),
        default_inserts.len() - 1,
        "enable_filament_ramming=false must drop exactly the ramming entity"
    );
    assert!(
        off_inserts
            .iter()
            .all(|(_, _, path, _, _)| path.points.len() != 4),
        "enable_filament_ramming=false emits zero ramming zigzags"
    );

    // Fixed order with every stage active: travel -> lead-in -> ramming ->
    // scan lines -> ironing. Volume 20 -> 5 scan rows.
    let order_cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_length",
            list_floats(&[5.0, 5.0]),
        ),
        ("filament_tower_ironing_area", list_floats(&[9.0, 9.0])),
    ]);
    let order_tower = WipeTower::from_config(&order_cfg).expect("ordered stages config");
    let order_inserts = run_live_all(&order_tower, &single, &order_cfg);
    let ordered: Vec<&ExtrusionPath3D> = order_inserts
        .iter()
        .map(|(_, _, path, _, _)| path)
        .collect();
    assert_eq!(
        ordered.len(),
        9,
        "travel + lead-in + ramming + 5 scan rows + 1 ironing row"
    );
    assert!(ordered[0].points.iter().all(|p| p.flow_factor == 0.0));
    assert!(matches!(ordered[1].role, ExtrusionRole::WipeTower) && ordered[1].points.len() == 2);
    assert!(matches!(ordered[2].role, ExtrusionRole::WipeTower) && ordered[2].points.len() == 4);
    assert!(matches!(ordered[3].role, ExtrusionRole::WipeTower) && ordered[3].points.len() == 2);
    assert!(matches!(ordered[4].role, ExtrusionRole::WipeTower) && ordered[4].points.len() == 2);
    assert!(matches!(ordered[8].role, ExtrusionRole::Ironing));
    for path in &ordered[3..8] {
        assert!(
            matches!(path.role, ExtrusionRole::WipeTower),
            "scan lines must precede the trailing ironing pass"
        );
    }
}

/// AC-N3: belt-printer compatibility — `belt_purge_tower_enabled = true`
/// returns early with zero entities, and with it false the new lead-in,
/// ramming, and ironing entities all pass through
/// `belt_floor.clip_polyline_above_floor`.
#[test]
fn belt_printer_early_return_and_clips_new_interface_entities() {
    let belt_extras = [
        ("belt_printer", ConfigValue::Bool(true)),
        ("belt_slice_rotation", ConfigValue::String("x".to_string())),
        ("belt_slice_rotation_angle", ConfigValue::Float(45.0)),
        ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ("belt_z_shift", ConfigValue::Float(-10.1)),
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_length",
            list_floats(&[5.0, 5.0]),
        ),
        ("filament_tower_ironing_area", list_floats(&[9.0, 9.0])),
    ];
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];

    // Early return: belt purge tower replaces the classic tower entirely.
    let mut early_extras = belt_extras.to_vec();
    early_extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(true)));
    let early_cfg = packet03_config(&early_extras);
    let early_tower = WipeTower::from_config(&early_cfg).expect("belt purge config");
    let early_inserts = run_live_all(&early_tower, &layers, &early_cfg);
    assert!(
        early_inserts.is_empty(),
        "belt_purge_tower_enabled=true must emit zero entities, got {}",
        early_inserts.len()
    );

    // Reference (no belt floor): every new stage is present.
    let reference_cfg = packet03_config(&[
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_length",
            list_floats(&[5.0, 5.0]),
        ),
        ("filament_tower_ironing_area", list_floats(&[9.0, 9.0])),
    ]);
    let reference_tower = WipeTower::from_config(&reference_cfg).expect("reference config");
    let reference_inserts = run_live_all(&reference_tower, &layers, &reference_cfg);
    assert!(
        reference_inserts
            .iter()
            .any(|(_, _, path, _, _)| matches!(path.role, ExtrusionRole::Ironing)),
        "reference must carry the ironing pass"
    );
    assert!(
        reference_inserts
            .iter()
            .any(|(_, _, path, _, _)| path.points.len() == 4),
        "reference must carry the ramming zigzag"
    );

    // Belt floor with belt_purge_tower_enabled=false: floor is z_floor = y +
    // belt_z_shift = y - 10.1; at z = 0.2 only y <= 10.3 is above the floor.
    // Travel/lead-in (y = 10.2) stay, the ramming band is clipped at 10.3, and
    // the trailing ironing row (y = 12.85) is dropped by the clipper.
    let mut clipped_extras = belt_extras.to_vec();
    clipped_extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(false)));
    let clipped_cfg = packet03_config(&clipped_extras);
    let clipped_tower = WipeTower::from_config(&clipped_cfg).expect("belt clipped config");
    let clipped_inserts = run_live_all(&clipped_tower, &layers, &clipped_cfg);
    assert!(
        !clipped_inserts.is_empty(),
        "clipping must leave above-floor geometry"
    );
    assert!(
        clipped_inserts.len() < reference_inserts.len(),
        "clipping must drop below-floor geometry: {} vs {}",
        clipped_inserts.len(),
        reference_inserts.len()
    );
    assert!(clipped_inserts.iter().any(|(_, _, path, _, _)| {
        matches!(path.role, ExtrusionRole::WipeTower) && path.points.len() >= 3
    }));
    for (_, _, path, _, _) in &clipped_inserts {
        for point in &path.points {
            assert!(
                point.z + 1e-3 >= point.y - 10.1,
                "clipped point ({}, {}, {}) lies below the belt floor",
                point.x,
                point.y,
                point.z
            );
            assert!(
                point.y <= 10.3 + 1e-3,
                "clipped point y={} exceeds the y=10.3 floor intersection",
                point.y
            );
        }
    }
    // Travel and lead-in (y=10.2) survive at flow 0.0 / 1.0 respectively.
    assert!(
        clipped_inserts
            .iter()
            .any(|(_, _, path, _, _)| path.points.iter().all(|p| p.flow_factor == 0.0)),
        "above-floor travel must survive clipping"
    );
    assert!(
        clipped_inserts.iter().any(|(_, _, path, _, _)| {
            matches!(path.role, ExtrusionRole::WipeTower)
                && path.points.len() == 2
                && path.points.iter().all(|p| p.flow_factor == 1.0)
                && path.points.iter().all(|p| (p.y - 10.2).abs() < 1e-3)
        }),
        "above-floor lead-in extrusion must survive clipping"
    );
    assert!(
        clipped_inserts
            .iter()
            .all(|(_, _, path, _, _)| !matches!(path.role, ExtrusionRole::Ironing)),
        "the below-floor ironing row must be removed by clipping"
    );
}

/// Packet 04 AC-9: `wipe_tower_extra_flow = "200%"` makes scan-line points
/// carry `width = 2.0 * line_width` and `flow_factor = 2.0`, halves the scan
/// row count for a fixed purge volume (`75 mm^3 -> 16 rows at 100%`, `8 rows
/// at 200%`), doubles the scan pitch, leaves travel `flow_factor = 0.0`, and
/// keeps `rows * effective_width` constant (`16 * 0.4 == 8 * 0.8`), matching
/// canonical `WipeTower2::get_wipe_depth` / `toolchange_Wipe`.
#[test]
fn extra_flow_scales_width_flow_pitch_and_halves_row_count() {
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let run_with_flow = |flow: &str| -> Vec<(u32, u32, ExtrusionPath3D, u32, RegionKey)> {
        let cfg = packet03_config(&[
            ("prime_volume", ConfigValue::Float(75.0)),
            (
                "wipe_tower_extra_flow",
                ConfigValue::String(flow.to_string()),
            ),
        ]);
        let tower = WipeTower::from_config(&cfg).expect("extra flow config");
        run_live_all(&tower, &layers, &cfg)
    };
    let inserts_100 = run_with_flow("100%");
    let inserts_200 = run_with_flow("200%");

    let rows_for =
        |inserts: &[(u32, u32, ExtrusionPath3D, u32, RegionKey)]| -> Vec<ExtrusionPath3D> {
            inserts
                .iter()
                .filter(|(_, _, path, _, _)| {
                    matches!(path.role, ExtrusionRole::WipeTower)
                        && path.points.len() == 2
                        && path.points.iter().all(|p| p.flow_factor > 0.0)
                })
                .map(|(_, _, path, _, _)| path.clone())
                .collect()
        };
    let rows_100 = rows_for(&inserts_100);
    let rows_200 = rows_for(&inserts_200);
    // Hand arithmetic: cross_section = width * 0.2 * 60.
    //   100%: 0.4 * 0.2 * 60 = 4.8 -> trunc(75 / 4.8) + 1 = 16 rows
    //   200%: 0.8 * 0.2 * 60 = 9.6 -> trunc(75 / 9.6) + 1 = 8 rows
    assert_eq!(rows_100.len(), 16, "100% flow: 75 mm^3 -> 16 scan rows");
    assert_eq!(
        rows_200.len(),
        8,
        "200% flow halves the scan-row count: 8 rows"
    );

    for point in rows_200.iter().flat_map(|row| &row.points) {
        assert!(
            (point.width - 0.8).abs() < 1e-5,
            "200% scan point width must be 2.0 * 0.4 = 0.8, got {}",
            point.width
        );
        assert!(
            (point.flow_factor - 2.0).abs() < 1e-5,
            "200% scan point flow_factor must be 2.0, got {}",
            point.flow_factor
        );
    }
    for point in rows_100.iter().flat_map(|row| &row.points) {
        assert!((point.width - 0.4).abs() < 1e-5);
        assert!((point.flow_factor - 1.0).abs() < 1e-5);
    }

    // Travel remains zero-flow at both settings.
    for inserts in [&inserts_100, &inserts_200] {
        let travels: Vec<&ExtrusionPath3D> = inserts
            .iter()
            .map(|(_, _, path, _, _)| path)
            .filter(|path| path.points.iter().all(|p| p.flow_factor == 0.0))
            .collect();
        assert!(
            !travels.is_empty(),
            "each purge block must retain its zero-flow travel entity"
        );
    }

    // Pitch doubles with effective width: row spacing 0.6 vs 1.2 mm.
    let spacing = |rows: &[ExtrusionPath3D]| -> f32 {
        let mut ys: Vec<f32> = rows.iter().map(|row| row.points[0].y).collect();
        ys.sort_by(|a, b| a.partial_cmp(b).unwrap());
        ys[1] - ys[0]
    };
    assert!((spacing(&rows_100) - 0.6).abs() < 1e-3, "100% pitch 0.6 mm");
    assert!((spacing(&rows_200) - 1.2).abs() < 1e-3, "200% pitch 1.2 mm");

    // Scan-line count x effective width is invariant under extra flow.
    let width_100 = rows_100[0].points[0].width;
    let width_200 = rows_200[0].points[0].width;
    let span_100 = rows_100.len() as f32 * width_100;
    let span_200 = rows_200.len() as f32 * width_200;
    assert!(
        (span_100 - span_200).abs() < 1e-4,
        "rows x width must be conserved: {span_100} vs {span_200}"
    );
}

// ── Packet 67: ramming parameters & multi-tool ramming ─────────────────────

fn ramming_base_map() -> HashMap<String, ConfigValue> {
    HashMap::from([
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
    ])
}

/// AC-9: `filament_ramming_parameters` parsing (`WipeTower2::set_extruder` /
/// `set_toolchange`). With `single_extruder_multi_material = true` and tool 0
/// set to `"120 100 6.6 10.0| 0.05 6.6"`, `ramming_line_width_multiplicator =
/// 1.2`, `ramming_step_multiplicator = 1.0`, `ramming_volume = 0.25 * 16.6 =
/// 4.15` mm^3; doubling the speed sum doubles `ramming_depth` and leaves
/// `tool_views[1]` independent.
#[test]
fn ac9_filament_ramming_parameters_parse_and_tool_views_independent() {
    let tool0_params = |raw: &str| {
        BTreeMap::from([
            (
                0u32,
                ConfigView::from_map(HashMap::from([(
                    "filament_ramming_parameters".to_string(),
                    ConfigValue::String(raw.to_string()),
                )])),
            ),
            (
                1u32,
                ConfigView::from_map(HashMap::from([(
                    "filament_ramming_parameters".to_string(),
                    ConfigValue::String("100 50 10.0| 0.05 6.6".to_string()),
                )])),
            ),
        ])
    };
    let base = ramming_base_map();
    let layer = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];

    let cfg_a = ConfigView::from_map(base.clone())
        .with_scoped_views(tool0_params("120 100 6.6 10.0| 0.05 6.6"), BTreeMap::new());
    let tower_a = WipeTower::from_config(&cfg_a).expect("ramming config A");
    assert!(tower_a.single_extruder_multi_material());
    assert!((tower_a.ramming_line_width_multiplicator(0) - 1.2).abs() < 1e-4);
    assert!((tower_a.ramming_step_multiplicator(0) - 1.0).abs() < 1e-4);
    assert!(
        (tower_a.ramming_volume_for(0) - 0.25 * (6.6 + 10.0)).abs() < 1e-4,
        "0.25 s * (6.6 + 10.0) = 4.15 mm^3, got {}",
        tower_a.ramming_volume_for(0)
    );
    // ram_line_width = 1.2 * 0.4 = 0.48; ram_y_step = 0.48 * 1.0 = 0.48;
    // usable_width = 60 - 3 * 0.4 = 58.8; 4.15 / (0.48 * 0.2 * 58.8) = 0.735
    // -> (trunc + 1) = 1 row -> ramming_depth = 0.48 mm.
    assert!(
        (tower_a.ramming_depth_for(0, 0.2) - 0.48).abs() < 1e-4,
        "tool 0 ramming depth expected 0.48, got {}",
        tower_a.ramming_depth_for(0, 0.2)
    );
    // Tool 1: "100 50 10.0" -> line mult 1.0, step mult 0.5, volume 2.5,
    // ram_line_width 0.4, ram_y_step 0.2, quotient 2.5 / (0.4*0.2*58.8) =
    // 0.531 -> 1 row -> depth 0.2 mm.
    assert!((tower_a.ramming_line_width_multiplicator(1) - 1.0).abs() < 1e-4);
    assert!((tower_a.ramming_step_multiplicator(1) - 0.5).abs() < 1e-4);
    assert!((tower_a.ramming_volume_for(1) - 2.5).abs() < 1e-4);
    assert!(
        (tower_a.ramming_depth_for(1, 0.2) - 0.2).abs() < 1e-4,
        "tool 1 ramming depth expected 0.2, got {}",
        tower_a.ramming_depth_for(1, 0.2)
    );

    // Double tool 0's ramming speed sum -> 33.2 -> volume 8.3; quotient
    // 8.3 / (0.48 * 0.2 * 58.8) = 1.47 -> (trunc + 1) = 2 rows -> 0.96 mm.
    let cfg_b = ConfigView::from_map(base)
        .with_scoped_views(tool0_params("120 100 13.2 20.0| 0.05 6.6"), BTreeMap::new());
    let tower_b = WipeTower::from_config(&cfg_b).expect("ramming config B");
    assert!((tower_b.ramming_volume_for(0) - 8.3).abs() < 1e-4);
    assert!(
        (tower_b.ramming_depth_for(0, 0.2) - 0.96).abs() < 1e-4,
        "doubling ramming_speed must double ramming_depth 0.48 -> 0.96, got {}",
        tower_b.ramming_depth_for(0, 0.2)
    );
    assert!((tower_b.ramming_volume_for(1) - 2.5).abs() < 1e-4);
    assert!((tower_b.ramming_depth_for(1, 0.2) - 0.2).abs() < 1e-4);

    // plan_tower_depths reserves the ramming depth ahead of the 6.0 mm wipe
    // rows (45 mm^3 -> 10 rows * 0.6): 6.48 vs 6.96.
    let plan_a = plan_for_layers(&tower_a, &layer);
    let plan_b = plan_for_layers(&tower_b, &layer);
    assert!(
        (plan_a.tool_change_depths[0][0] - 6.48).abs() < 1e-3,
        "baseline block depth = 6.0 wipe + 0.48 ramming; got {:?}",
        plan_a.tool_change_depths[0]
    );
    assert!(
        (plan_b.tool_change_depths[0][0] - 6.96).abs() < 1e-3,
        "doubled-speed block depth = 6.0 wipe + 0.96 ramming; got {:?}",
        plan_b.tool_change_depths[0]
    );
}

/// AC-10: multi-tool ramming (`!m_semm`). With `single_extruder_multi_material
/// = false`, tool 0 `filament_multitool_ramming = true`, volume 12.0, flow 6.0,
/// tool 1 disabled: tool 0 reserves `ramming_volume = 12.0` mm^3
/// (`multitool_ramming_time = 2.0` s, `line_width_multiplicator = 2.0`) and
/// tool 1 reserves 0.0.
#[test]
fn ac10_multitool_ramming_reserves_tool0_only() {
    let mut map = ramming_base_map();
    map.insert(
        "single_extruder_multi_material".to_string(),
        ConfigValue::Bool(false),
    );
    let tool_views = BTreeMap::from([
        (
            0u32,
            ConfigView::from_map(HashMap::from([
                (
                    "filament_multitool_ramming".to_string(),
                    ConfigValue::Bool(true),
                ),
                (
                    "filament_multitool_ramming_volume".to_string(),
                    ConfigValue::Float(12.0),
                ),
                (
                    "filament_multitool_ramming_flow".to_string(),
                    ConfigValue::Float(6.0),
                ),
            ])),
        ),
        (
            1u32,
            ConfigView::from_map(HashMap::from([
                (
                    "filament_multitool_ramming".to_string(),
                    ConfigValue::Bool(false),
                ),
                (
                    "filament_multitool_ramming_volume".to_string(),
                    ConfigValue::Float(10.0),
                ),
                (
                    "filament_multitool_ramming_flow".to_string(),
                    ConfigValue::Float(10.0),
                ),
            ])),
        ),
    ]);
    let cfg = ConfigView::from_map(map).with_scoped_views(tool_views, BTreeMap::new());
    let tower = WipeTower::from_config(&cfg).expect("multitool ramming config");
    assert!(!tower.single_extruder_multi_material());
    assert!(tower.tool_ramming_enabled(0));
    assert!(!tower.tool_ramming_enabled(1));
    assert!((tower.ramming_line_width_multiplicator(0) - 2.0).abs() < 1e-4);
    assert!((tower.ramming_step_multiplicator(0) - 1.0).abs() < 1e-4);
    assert!((tower.multitool_ramming_time(0) - 2.0).abs() < 1e-4);
    assert!(
        (tower.ramming_volume_for(0) - 12.0).abs() < 1e-4,
        "multitool volume = 2.0 s * 6.0 mm^3/s = 12.0, got {}",
        tower.ramming_volume_for(0)
    );
    // ram_line_width = 0.4 * 2.0 = 0.8, y_step = 0.8 * 1.0 = 0.8,
    // quotient 12.0 / (0.8 * 0.2 * 58.8) = 1.276 -> (trunc + 1) = 2 rows ->
    // 1.6 mm reserved on tool 0; tool 1 is disabled -> 0.0.
    assert!(
        (tower.ramming_depth_for(0, 0.2) - 1.6).abs() < 1e-4,
        "tool 0 multitool ramming depth expected 1.6, got {}",
        tower.ramming_depth_for(0, 0.2)
    );
    assert_eq!(tower.ramming_depth_for(1, 0.2), 0.0);

    // Two tool changes on one layer: block 0 old tool 0 (reserves 1.6),
    // block 1 old tool 1 (reserves 0.0); each wipe depth is 6.0 mm.
    let layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 0, 1), tool_change(1, 1, 0)],
    )];
    let plan = plan_for_layers(&tower, &layers);
    assert!(
        (plan.tool_change_depths[0][0] - 7.6).abs() < 1e-3,
        "block 0 = 6.0 wipe + 1.6 multitool ramming; got {:?}",
        plan.tool_change_depths[0]
    );
    assert!(
        (plan.tool_change_depths[0][1] - 6.0).abs() < 1e-3,
        "block 1 (old tool 1 disabled) = 6.0 wipe only; got {:?}",
        plan.tool_change_depths[0]
    );

    // Geometry: only the block whose OLD tool is 0 emits a ramming zigzag.
    let (inserts, _) = run_live(&tower, &layers, &cfg);
    let tool1_paths = block_inserts_for_tool(&inserts, 1);
    let tool0_paths = block_inserts_for_tool(&inserts, 0);
    assert_eq!(
        tool1_paths
            .iter()
            .filter(|path| path.points.len() == 4)
            .count(),
        1,
        "old tool 0 block (inserted for incoming tool 1) carries the ramming zigzag"
    );
    assert_eq!(
        tool0_paths
            .iter()
            .filter(|path| path.points.len() == 4)
            .count(),
        0,
        "old tool 1 block must carry zero ramming entities"
    );
}

// ── Packet 72: fast-purge / prime_volume_mode ───────────────────────────────

fn mode_config(mode: &str, extras: &[(&str, ConfigValue)]) -> ConfigView {
    let mut all = vec![
        ("prime_volume_mode", ConfigValue::String(mode.to_string())),
        ("enable_filament_ramming", ConfigValue::Bool(false)),
    ];
    all.extend_from_slice(extras);
    packet20_config(&all)
}

/// AC-2: `Saving` caps the prime-volume fallback at canonical `15.0` mm^3
/// (`Print.cpp::Print::_make_wipe_tower` `pvmSaving`; also
/// `GCode/WipeTowerEstimate.cpp::estimate_wipe_tower_footprint`), without
/// changing the matrix `flush_multiplier` path.
#[test]
fn prime_volume_mode_saving_caps_prime_volume_and_keeps_matrix_multiplier() {
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];

    // No matrix: hand arithmetic cross_section = 0.4 * 0.2 * 60 = 4.8,
    //   Default 45 mm^3 -> trunc(45 / 4.8) + 1 = 10 rows * 0.6 = 6.0 mm
    //   Saving  15 mm^3 -> trunc(15 / 4.8) + 1 = 4 rows * 0.6 = 2.4 mm
    let default_cfg = mode_config("Default", &[("prime_volume", ConfigValue::Float(45.0))]);
    let default_tower = WipeTower::from_config(&default_cfg).expect("default mode config");
    assert_eq!(default_tower.purge_volume_for(0, 1), 45.0);
    let default_plan = plan_for_layers(&default_tower, &layers);
    assert!(
        (default_plan.tool_change_depths[0][0] - 6.0).abs() < 1e-3,
        "Default 45 mm^3 must plan 10 rows * 0.6 = 6.0 mm, got {:?}",
        default_plan.tool_change_depths[0]
    );

    let saving_cfg = mode_config("Saving", &[("prime_volume", ConfigValue::Float(45.0))]);
    let saving_tower = WipeTower::from_config(&saving_cfg).expect("saving mode config");
    assert_eq!(saving_tower.purge_volume_for(0, 1), 15.0);
    let saving_plan = plan_for_layers(&saving_tower, &layers);
    assert!(
        (saving_plan.tool_change_depths[0][0] - 2.4).abs() < 1e-3,
        "Saving 15 mm^3 must plan 4 rows * 0.6 = 2.4 mm, got {:?}",
        saving_plan.tool_change_depths[0]
    );

    // `filament_prime_volume` is overridden too: Saving ignores the 90 mm^3
    // per-filament override in favour of the 15.0 mm^3 cap.
    let override_cfg = mode_config(
        "Saving",
        &[
            ("prime_volume", ConfigValue::Float(45.0)),
            (
                "filament_prime_volume",
                ConfigValue::List(vec![ConfigValue::Float(30.0), ConfigValue::Float(90.0)]),
            ),
        ],
    );
    let override_tower = WipeTower::from_config(&override_cfg).expect("saving override config");
    assert_eq!(override_tower.purge_volume_for(0, 1), 15.0);
    let default_override_cfg = mode_config(
        "Default",
        &[
            ("prime_volume", ConfigValue::Float(45.0)),
            (
                "filament_prime_volume",
                ConfigValue::List(vec![ConfigValue::Float(30.0), ConfigValue::Float(90.0)]),
            ),
        ],
    );
    let default_override_tower =
        WipeTower::from_config(&default_override_cfg).expect("default override config");
    assert_eq!(default_override_tower.purge_volume_for(0, 1), 90.0);

    // Matrix present: Saving keeps matrix * flush_multiplier (200 * 0.3 = 60).
    let matrix = list_floats(&[0.0, 200.0, 200.0, 0.0]);
    let matrix_default_cfg = mode_config(
        "Default",
        &[
            ("flush_volumes_matrix", matrix.clone()),
            ("flush_multiplier", ConfigValue::Float(0.3)),
        ],
    );
    let matrix_saving_cfg = mode_config(
        "Saving",
        &[
            ("flush_volumes_matrix", matrix),
            ("flush_multiplier", ConfigValue::Float(0.3)),
        ],
    );
    let matrix_default = WipeTower::from_config(&matrix_default_cfg).expect("matrix default");
    let matrix_saving = WipeTower::from_config(&matrix_saving_cfg).expect("matrix saving");
    assert!((matrix_default.purge_volume_for(0, 1) - 60.0).abs() < 1e-3);
    assert!((matrix_saving.purge_volume_for(0, 1) - 60.0).abs() < 1e-3);

    // grab_length subtracts 1.0 * 2.4 = 2.4 from the 15.0 mm^3 Saving base:
    // purge_volume_for = 12.6; the default 15.0 mm^3 minimal purge floors the
    // effective volume back to 15.0, while a 5.0 mm^3 floor keeps 12.6.
    let grab_cfg = mode_config(
        "Saving",
        &[
            ("prime_volume", ConfigValue::Float(45.0)),
            ("grab_length", ConfigValue::Float(1.0)),
        ],
    );
    let grab_tower = WipeTower::from_config(&grab_cfg).expect("saving grab config");
    assert!(
        (grab_tower.purge_volume_for(0, 1) - 12.6).abs() < 1e-4,
        "grab_length = 1.0 must reduce 15.0 by 2.4, got {}",
        grab_tower.purge_volume_for(0, 1)
    );
    assert_eq!(grab_tower.effective_purge_volume(0, 1, 0.0), 15.0);

    let low_min_cfg = mode_config(
        "Saving",
        &[
            ("prime_volume", ConfigValue::Float(45.0)),
            ("grab_length", ConfigValue::Float(1.0)),
            (
                "filament_minimal_purge_on_wipe_tower",
                ConfigValue::Float(5.0),
            ),
        ],
    );
    let low_min_tower = WipeTower::from_config(&low_min_cfg).expect("saving low min config");
    assert!(
        (low_min_tower.effective_purge_volume(0, 1, 0.0) - 12.6).abs() < 1e-4,
        "with minimal_purge = 5.0 the 12.6 mm^3 volume survives"
    );
}

/// AC-3 + AC-N3: `Fast` selects `flush_multiplier_fast` (default 1.2) on
/// matrix entries (`Print.cpp::Print::_make_wipe_tower`,
/// `ToolOrdering.cpp::prepare_flush_matrices`), leaves the prime-volume
/// fallback unchanged, and a zero fast multiplier yields a zero planned purge.
#[test]
fn prime_volume_mode_fast_scales_matrix_with_flush_multiplier_fast() {
    let layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let matrix = list_floats(&[0.0, 200.0, 200.0, 0.0]);

    // Hand arithmetic: cross_section 4.8, pitch 0.6.
    //   Default: 200 * 0.3 = 60 -> 13 rows * 0.6 = 7.8 mm
    //   Fast 1.2: 200 * 1.2 = 240 -> 51 rows * 0.6 = 30.6 mm
    //   Fast 1.5: 200 * 1.5 = 300 -> 63 rows * 0.6 = 37.8 mm
    let default_cfg = mode_config(
        "Default",
        &[
            ("flush_volumes_matrix", matrix.clone()),
            ("flush_multiplier", ConfigValue::Float(0.3)),
        ],
    );
    let fast_default_mult_cfg = mode_config(
        "Fast",
        &[
            ("flush_volumes_matrix", matrix.clone()),
            ("flush_multiplier", ConfigValue::Float(0.3)),
        ],
    );
    let fast_15_cfg = mode_config(
        "Fast",
        &[
            ("flush_volumes_matrix", matrix),
            ("flush_multiplier", ConfigValue::Float(0.3)),
            ("flush_multiplier_fast", ConfigValue::Float(1.5)),
        ],
    );
    let default_tower = WipeTower::from_config(&default_cfg).expect("default config");
    let fast_default_mult =
        WipeTower::from_config(&fast_default_mult_cfg).expect("fast default config");
    let fast_15 = WipeTower::from_config(&fast_15_cfg).expect("fast 1.5 config");

    assert!((default_tower.purge_volume_for(0, 1) - 60.0).abs() < 1e-3);
    assert!(
        (fast_default_mult.purge_volume_for(0, 1) - 240.0).abs() < 1e-3,
        "Fast default multiplier 1.2 -> 240 mm^3, got {}",
        fast_default_mult.purge_volume_for(0, 1)
    );
    assert!(
        (fast_15.purge_volume_for(0, 1) - 300.0).abs() < 1e-3,
        "Fast multiplier 1.5 -> 300 mm^3, got {}",
        fast_15.purge_volume_for(0, 1)
    );

    let default_depth = plan_for_layers(&default_tower, &layers).tool_change_depths[0][0];
    let fast_depth = plan_for_layers(&fast_default_mult, &layers).tool_change_depths[0][0];
    let fast_15_depth = plan_for_layers(&fast_15, &layers).tool_change_depths[0][0];
    assert!((default_depth - 7.8).abs() < 1e-3, "60 -> 13 rows * 0.6");
    assert!((fast_depth - 30.6).abs() < 1e-3, "240 -> 51 rows * 0.6");
    assert!((fast_15_depth - 37.8).abs() < 1e-3, "300 -> 63 rows * 0.6");

    // No matrix: Fast leaves the prime-volume fallback equal to Default.
    let no_matrix_default = mode_config("Default", &[("prime_volume", ConfigValue::Float(45.0))]);
    let no_matrix_fast = mode_config("Fast", &[("prime_volume", ConfigValue::Float(45.0))]);
    assert_eq!(
        WipeTower::from_config(&no_matrix_default)
            .expect("default")
            .purge_volume_for(0, 1),
        45.0
    );
    assert_eq!(
        WipeTower::from_config(&no_matrix_fast)
            .expect("fast")
            .purge_volume_for(0, 1),
        45.0
    );

    // AC-N3: fast multiplier 0.0 yields a 0.0 planned purge (floored by the
    // minimal purge inside effective_purge_volume).
    let zero_cfg = mode_config(
        "Fast",
        &[
            (
                "flush_volumes_matrix",
                list_floats(&[0.0, 200.0, 200.0, 0.0]),
            ),
            ("flush_multiplier", ConfigValue::Float(0.3)),
            ("flush_multiplier_fast", ConfigValue::Float(0.0)),
        ],
    );
    let zero_tower = WipeTower::from_config(&zero_cfg).expect("fast zero config");
    assert_eq!(zero_tower.purge_volume_for(0, 1), 0.0);
    assert_eq!(zero_tower.effective_purge_volume(0, 1, 0.0), 15.0);

    // Composition: grab_length subtracts 2.4 before the minimal-purge floor.
    let grab_cfg = mode_config(
        "Fast",
        &[
            (
                "flush_volumes_matrix",
                list_floats(&[0.0, 200.0, 200.0, 0.0]),
            ),
            ("flush_multiplier_fast", ConfigValue::Float(1.2)),
            ("grab_length", ConfigValue::Float(1.0)),
        ],
    );
    let grab_tower = WipeTower::from_config(&grab_cfg).expect("fast grab config");
    assert!(
        (grab_tower.purge_volume_for(0, 1) - 237.6).abs() < 1e-2,
        "240 - 2.4 = 237.6, got {}",
        grab_tower.purge_volume_for(0, 1)
    );
    assert!(
        (grab_tower.effective_purge_volume(0, 1, 0.0) - 237.6).abs() < 1e-2,
        "237.6 stays above the default 15.0 floor"
    );
}

/// AC-4: `flush_multiplier_fast` is per-extruder; incoming tool `to_tool`
/// resolves its physical extruder via `extruder_for_tool` (matching
/// `Print.cpp::Print::_make_wipe_tower`'s `flush_multiplier_fast.get_at(extruder_id)`).
#[test]
fn flush_multiplier_fast_indexes_by_extruder() {
    use slicer_sdk::host::{with_tool_topology, ToolTopology};

    // 3 tools on 2 extruders, filament_map [0, 0, 1]. Row 0 of the 3x3 matrix
    // carries 100 mm^3 into tool 1 and tool 2.
    let dual_matrix = list_floats(&[0.0, 100.0, 100.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0]);
    let mut root = HashMap::new();
    root.insert("enable_prime_tower".to_string(), ConfigValue::Bool(true));
    root.insert("wipe_tower_x".to_string(), ConfigValue::Float(10.0));
    root.insert("wipe_tower_y".to_string(), ConfigValue::Float(10.0));
    root.insert("prime_tower_width".to_string(), ConfigValue::Float(60.0));
    root.insert("prime_volume".to_string(), ConfigValue::Float(45.0));
    root.insert("line_width".to_string(), ConfigValue::Float(0.4));
    root.insert("retract_length".to_string(), ConfigValue::Float(2.0));
    root.insert("layer_height".to_string(), ConfigValue::Float(0.2));
    root.insert(
        "prime_volume_mode".to_string(),
        ConfigValue::String("Fast".to_string()),
    );
    root.insert("flush_volumes_matrix".to_string(), dual_matrix);
    let extruder_views = BTreeMap::from([
        (
            0,
            ConfigView::from_map(HashMap::from([(
                "flush_multiplier_fast".to_string(),
                ConfigValue::Float(1.0),
            )])),
        ),
        (
            1,
            ConfigView::from_map(HashMap::from([(
                "flush_multiplier_fast".to_string(),
                ConfigValue::Float(1.5),
            )])),
        ),
    ]);
    let cfg = ConfigView::from_map(root).with_scoped_views(BTreeMap::new(), extruder_views);
    with_tool_topology(
        ToolTopology {
            tool_count: 3,
            extruder_count: 2,
            filament_map: vec![0, 0, 1],
        },
        || {
            let tower = WipeTower::from_config(&cfg).expect("dual-extruder fast config");
            // Tool 1 maps to extruder 0 (multiplier 1.0): 100 * 1.0 = 100.
            assert!(
                (tower.purge_volume_for(0, 1) - 100.0).abs() < 1e-4,
                "tool 1 maps to extruder 0 (1.0) -> 100, got {}",
                tower.purge_volume_for(0, 1)
            );
            // Tool 2 maps to extruder 1 (multiplier 1.5): 100 * 1.5 = 150.
            assert!(
                (tower.purge_volume_for(0, 2) - 150.0).abs() < 1e-4,
                "tool 2 maps to extruder 1 (1.5) -> 150, got {}",
                tower.purge_volume_for(0, 2)
            );
        },
    );

    // Single extruder, two tools: both tools share extruder 0's multiplier
    // (root scalar fallback 1.5); matrix 100 * 1.5 = 150 for either tool.
    let single_cfg = mode_config(
        "Fast",
        &[
            (
                "flush_volumes_matrix",
                list_floats(&[0.0, 100.0, 100.0, 0.0]),
            ),
            ("flush_multiplier_fast", ConfigValue::Float(1.5)),
        ],
    );
    with_tool_topology(
        ToolTopology {
            tool_count: 2,
            extruder_count: 1,
            filament_map: vec![0, 0],
        },
        || {
            let tower = WipeTower::from_config(&single_cfg).expect("single-extruder config");
            assert!(
                (tower.purge_volume_for(0, 1) - 150.0).abs() < 1e-4,
                "tool 1 shares extruder 0's 1.5 multiplier -> 150"
            );
            assert!(
                (tower.purge_volume_for(1, 0) - 150.0).abs() < 1e-4,
                "tool 0 shares extruder 0's 1.5 multiplier -> 150"
            );
        },
    );
}

/// AC-N2: an unknown `prime_volume_mode` string is rejected fatally by
/// `WipeTower::from_config` naming `prime_volume_mode`.
#[test]
fn invalid_prime_volume_mode_errors() {
    let cfg = mode_config("Turbo", &[("prime_volume", ConfigValue::Float(45.0))]);
    let err = WipeTower::from_config(&cfg)
        .err()
        .expect("unknown prime_volume_mode must be a fatal config error");
    assert!(
        err.message.contains("prime_volume_mode"),
        "error must name prime_volume_mode, got {}",
        err.message
    );
}
