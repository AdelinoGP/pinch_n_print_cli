#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, LayerCollectionIR, Point3WithWidth, PrintEntity,
    RegionKey, ToolChange,
};
use slicer_sdk::test_prelude::{print_entity, tool_change, LayerCollectionFixtureBuilder};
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
    let wt = WipeTower::from_config(&empty_config()).unwrap();
    let mut layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let orig = layers.clone();
    wt.process(&mut layers).unwrap();
    assert_eq!(layers, orig);
}

#[test]
fn no_tool_changes_no_output() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers = vec![make_layer(0, 0.2, vec![])];
    let orig = layers.clone();
    wt.process(&mut layers).unwrap();
    assert_eq!(layers, orig);
}

#[test]
fn single_tool_change_inserts_paths() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let entity_count_before = layers[0].ordered_entities.len();
    wt.process(&mut layers).unwrap();
    assert!(
        layers[0].ordered_entities.len() > entity_count_before,
        "entities should be added after tool change"
    );
}

#[test]
fn paths_have_wipe_tower_role() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let entity_count_before = layers[0].ordered_entities.len();
    wt.process(&mut layers).unwrap();

    for entity in &layers[0].ordered_entities[entity_count_before..] {
        assert_eq!(entity.role, ExtrusionRole::WipeTower);
        assert_eq!(entity.path.role, ExtrusionRole::WipeTower);
    }
}

#[test]
fn tower_at_configured_position() {
    let cfg = custom_config(100.0, 200.0, 60.0, 70.0, 0.4);
    let wt = WipeTower::from_config(&cfg).unwrap();
    let mut layers = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let entity_count_before = layers[0].ordered_entities.len();
    wt.process(&mut layers).unwrap();

    for entity in &layers[0].ordered_entities[entity_count_before..] {
        for pt in &entity.path.points {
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
    let cfg_small = custom_config(0.0, 0.0, 60.0, 70.0, 0.4);
    let cfg_large = custom_config(0.0, 0.0, 60.0, 140.0, 0.4);
    let wt_small = WipeTower::from_config(&cfg_small).unwrap();
    let wt_large = WipeTower::from_config(&cfg_large).unwrap();

    let mut layers_small = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];
    let mut layers_large = vec![make_layer(0, 0.2, vec![tool_change(0, 0, 1)])];

    wt_small.process(&mut layers_small).unwrap();
    wt_large.process(&mut layers_large).unwrap();

    let count_small: usize = layers_small[0]
        .ordered_entities
        .iter()
        .filter(|e| e.role == ExtrusionRole::WipeTower)
        .count();
    let count_large: usize = layers_large[0]
        .ordered_entities
        .iter()
        .filter(|e| e.role == ExtrusionRole::WipeTower)
        .count();

    assert!(
        count_large > count_small,
        "larger purge volume ({count_large}) should produce more paths than smaller ({count_small})"
    );
}

#[test]
fn multiple_tool_changes_per_layer() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers = vec![make_layer(
        0,
        0.2,
        vec![tool_change(0, 0, 1), tool_change(0, 1, 2)],
    )];
    let entity_count_before = layers[0].ordered_entities.len();
    wt.process(&mut layers).unwrap();

    let wipe_count: usize = layers[0]
        .ordered_entities
        .iter()
        .filter(|e| e.role == ExtrusionRole::WipeTower)
        .count();
    // Each tool change should produce at least one wipe entity
    assert!(
        wipe_count >= 2,
        "expected at least 2 wipe entities for 2 tool changes, got {wipe_count}"
    );
    assert!(layers[0].ordered_entities.len() > entity_count_before);
}

#[test]
fn multi_layer_tool_changes() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers = vec![
        make_layer(0, 0.2, vec![tool_change(0, 0, 1)]),
        make_layer(1, 0.4, vec![tool_change(0, 1, 0)]),
    ];
    wt.process(&mut layers).unwrap();

    for (i, layer) in layers.iter().enumerate() {
        let has_wipe = layer
            .ordered_entities
            .iter()
            .any(|e| e.role == ExtrusionRole::WipeTower);
        assert!(has_wipe, "layer {i} should have wipe tower entities");
    }
}

#[test]
fn empty_layers_no_output() {
    let wt = WipeTower::from_config(&enabled_config()).unwrap();
    let mut layers: Vec<LayerCollectionIR> = vec![];
    wt.process(&mut layers).unwrap();
    assert!(layers.is_empty());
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
    let mut layers = vec![layer];
    wt.process(&mut layers).unwrap();

    layers[0]
        .ordered_entities
        .iter()
        .filter(|e| e.role == ExtrusionRole::WipeTower)
        .count()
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
