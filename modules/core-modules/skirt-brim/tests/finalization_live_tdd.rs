#![allow(missing_docs)]

use std::collections::HashMap;

use skirt_brim::SkirtBrim;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionRole, LayerCollectionIR, Point3WithWidth, PrintEntity,
    RegionKey,
};
use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

// ---- Helpers ----

fn make_entity_at(layer_index: u32, x: f32, y: f32, z: f32) -> PrintEntity {
    // Closed square wall loop (half-extent 1 mm): the module's footprint is
    // derived from real loops, so a bare point would (correctly) emit nothing.
    let mk = |px: f32, py: f32| Point3WithWidth {
        x: px,
        y: py,
        z,
        width: 0.4,
        ..Default::default()
    };
    print_entity(
        1,
        ExtrusionRole::OuterWall,
        vec![
            mk(x - 1.0, y - 1.0),
            mk(x + 1.0, y - 1.0),
            mk(x + 1.0, y + 1.0),
            mk(x - 1.0, y + 1.0),
            mk(x - 1.0, y - 1.0),
        ],
        RegionKey {
            global_layer_index: layer_index,
            object_id: "obj1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        0,
    )
}

fn make_layer(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
    entities
        .into_iter()
        .fold(
            LayerCollectionFixtureBuilder::new()
                .global_layer_index(index)
                .z(z),
            |b, e| b.add_entity(e),
        )
        .build()
}

fn config_with(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map = HashMap::new();
    // Declared keys (skirt-brim.toml) seeded at their manifest defaults,
    // mirroring the production `seed_registry_defaults` step; per-test pairs
    // remain the only overrides.
    map.insert("skirt_brim_enabled".to_string(), ConfigValue::Bool(true));
    map.insert("skirt_loops".to_string(), ConfigValue::Int(6));
    map.insert("skirt_distance".to_string(), ConfigValue::Float(3.0));
    map.insert("skirt_height".to_string(), ConfigValue::Int(1));
    map.insert("brim_width".to_string(), ConfigValue::Float(8.0));
    map.insert("brim_object_gap".to_string(), ConfigValue::Float(0.0));
    map.insert(
        "brim_type".to_string(),
        ConfigValue::String("auto_brim".to_string()),
    );
    map.insert("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0));
    map.insert(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(1.0),
    );
    map.insert("min_skirt_length".to_string(), ConfigValue::Float(0.0));
    map.insert("line_width".to_string(), ConfigValue::Float(0.4));
    for (k, v) in pairs {
        map.insert(k.to_string(), v.clone());
    }
    ConfigView::from_map(map)
}

fn skirt_brim_from(pairs: &[(&str, ConfigValue)]) -> SkirtBrim {
    SkirtBrim::from_config(&config_with(pairs)).expect("config should be valid")
}

// ─── AC-1: skirt pushes on targeted layers ───────────────────────────────────

#[test]
fn run_finalization_pushes_skirt_entities_to_target_layers() {
    let sb = skirt_brim_from(&[
        ("skirt_loops", ConfigValue::Int(2)),
        ("skirt_height", ConfigValue::Int(1)),
        ("brim_width", ConfigValue::Float(0.0)),
    ]);

    let layer = make_layer(
        0,
        0.2,
        vec![
            make_entity_at(0, 10.0, 10.0, 0.2),
            make_entity_at(0, 20.0, 20.0, 0.2),
        ],
    );
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[]);
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let pushes = output.entity_pushes();
    assert_eq!(
        pushes.len(),
        2,
        "expected exactly 2 skirt pushes for skirt_loops=2"
    );
    for (layer_index, path, region_key) in pushes {
        assert_eq!(*layer_index, 0, "skirt must target layer 0");
        assert_eq!(path.role, ExtrusionRole::Skirt, "path role must be Skirt");
        assert_eq!(
            region_key.object_id, "__skirt__",
            "object_id must be '__skirt__'"
        );
    }
}

// ─── AC-2: brim pushes on layer 0 only via push_entity_to_layer ──────────────

#[test]
fn run_finalization_pushes_brim_entities_on_layer_zero_only() {
    let sb = skirt_brim_from(&[
        ("brim_width", ConfigValue::Float(3.0)),
        ("skirt_loops", ConfigValue::Int(0)),
    ]);

    let layer = make_layer(
        0,
        0.2,
        vec![
            make_entity_at(0, 10.0, 10.0, 0.2),
            make_entity_at(0, 20.0, 20.0, 0.2),
        ],
    );
    let views = vec![LayerCollectionView::new(layer)];
    let config = config_with(&[]);
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let pushes = output.entity_pushes();
    assert!(!pushes.is_empty(), "brim pushes must not be empty");
    for (layer_index, path, region_key) in pushes {
        assert_eq!(*layer_index, 0, "brim must target layer 0 only");
        assert_eq!(
            path.role,
            ExtrusionRole::Brim,
            "brim path role must be Brim"
        );
        assert_eq!(
            region_key.object_id, "obj1",
            "brim must carry the owning object's id"
        );
    }
    assert!(
        output.synthetic_layers().is_empty(),
        "brim must not use insert_synthetic_layer"
    );
}

// ─── AC-3: skirt_height restricts layer targeting ────────────────────────────

#[test]
fn run_finalization_respects_skirt_height_layer_targeting() {
    let sb = skirt_brim_from(&[
        ("skirt_height", ConfigValue::Int(3)),
        ("skirt_loops", ConfigValue::Int(1)),
    ]);

    let layers: Vec<LayerCollectionIR> = (0..4u32)
        .map(|i| {
            make_layer(
                i,
                (i as f32 + 1.0) * 0.2,
                vec![make_entity_at(i, 10.0, 10.0, (i as f32 + 1.0) * 0.2)],
            )
        })
        .collect();
    let views: Vec<LayerCollectionView> =
        layers.into_iter().map(LayerCollectionView::new).collect();
    let config = config_with(&[]);
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, &config)
        .expect("run_finalization must succeed");

    let pushes = output.entity_pushes();
    let targeted: Vec<u32> = pushes.iter().map(|(li, _, _)| *li).collect();
    assert!(targeted.contains(&0), "layer 0 must be targeted");
    assert!(targeted.contains(&1), "layer 1 must be targeted");
    assert!(targeted.contains(&2), "layer 2 must be targeted");
    assert!(
        !targeted.contains(&3),
        "layer 3 must not be targeted with skirt_height=3"
    );
}

// ─── AC-Neg: disabled or empty input emits no pushes ─────────────────────────

// ─── AC-2: draft_shield spans every layer ───────────────────────────────────

#[test]
fn draft_shield_enabled_emits_skirt_on_every_layer() {
    let layers: Vec<LayerCollectionIR> = (0..5u32)
        .map(|i| {
            let z = (i as f32 + 1.0) * 0.2;
            make_layer(i, z, vec![make_entity_at(i, 10.0, 10.0, z)])
        })
        .collect();
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let config = config_with(&[]);

    let shielded = skirt_brim_from(&[
        ("skirt_loops", ConfigValue::Int(2)),
        ("skirt_height", ConfigValue::Int(1)),
        ("draft_shield", ConfigValue::String("enabled".to_string())),
        ("brim_width", ConfigValue::Float(0.0)),
    ]);
    let mut output = FinalizationOutputBuilder::new();
    shielded
        .run_finalization(&views, &mut output, &config)
        .expect("draft shield run_finalization must succeed");
    let pushes = output.entity_pushes();
    assert_eq!(
        pushes.len(),
        10,
        "draft_shield=enabled must emit 2 rings on each of 5 layers"
    );
    for layer_index in 0..5u32 {
        let count = pushes
            .iter()
            .filter(|(layer, path, _)| *layer == layer_index && path.role == ExtrusionRole::Skirt)
            .count();
        assert_eq!(count, 2, "layer {layer_index} must receive 2 skirt rings");
    }
    for (layer_index, path, region_key) in pushes {
        assert!(
            *layer_index < 5,
            "draft shield push out of layer range: {layer_index}"
        );
        assert_eq!(path.role, ExtrusionRole::Skirt);
        assert_eq!(region_key.object_id, "__skirt__");
    }

    let unshielded = skirt_brim_from(&[
        ("skirt_loops", ConfigValue::Int(2)),
        ("skirt_height", ConfigValue::Int(1)),
        ("draft_shield", ConfigValue::String("disabled".to_string())),
        ("brim_width", ConfigValue::Float(0.0)),
    ]);
    let mut output = FinalizationOutputBuilder::new();
    unshielded
        .run_finalization(&views, &mut output, &config)
        .expect("draft_shield=disabled run_finalization must succeed");
    let pushes = output.entity_pushes();
    assert_eq!(
        pushes.len(),
        2,
        "draft_shield=disabled with skirt_height=1 must emit only layer 0's 2 rings"
    );
    assert!(
        pushes.iter().all(|(layer, _, _)| *layer == 0),
        "disabled draft shield must target layer 0 only"
    );
}

// ─── AC-3: single_loop_draft_shield on upper layers ─────────────────────────

fn ring_xy(path: &slicer_ir::ExtrusionPath3D) -> Vec<(f32, f32)> {
    path.points.iter().map(|p| (p.x, p.y)).collect()
}

fn ring_half_extent(path: &slicer_ir::ExtrusionPath3D) -> f32 {
    let min_x = path.points.iter().map(|p| p.x).fold(f32::MAX, f32::min);
    let max_x = path.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
    0.5 * (max_x - min_x)
}

#[test]
fn single_loop_draft_shield_emits_innermost_ring_on_upper_layers() {
    let layers: Vec<LayerCollectionIR> = (0..3u32)
        .map(|i| {
            let z = (i as f32 + 1.0) * 0.2;
            make_layer(i, z, vec![make_entity_at(i, 10.0, 10.0, z)])
        })
        .collect();
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let config = config_with(&[]);

    let single = skirt_brim_from(&[
        ("skirt_loops", ConfigValue::Int(3)),
        ("draft_shield", ConfigValue::String("enabled".to_string())),
        ("single_loop_draft_shield", ConfigValue::Bool(true)),
        ("brim_width", ConfigValue::Float(0.0)),
    ]);
    let mut output = FinalizationOutputBuilder::new();
    single
        .run_finalization(&views, &mut output, &config)
        .expect("single_loop_draft_shield run_finalization must succeed");
    let pushes = output.entity_pushes();
    let count_on = |layer_index: u32| {
        pushes
            .iter()
            .filter(|(layer, path, _)| *layer == layer_index && path.role == ExtrusionRole::Skirt)
            .count()
    };
    assert_eq!(count_on(0), 3, "layer 0 keeps all three rings");
    assert_eq!(count_on(1), 1, "layer 1 gets exactly one ring");
    assert_eq!(count_on(2), 1, "layer 2 gets exactly one ring");
    assert_eq!(pushes.len(), 5, "3 + 1 + 1 pushes total");

    let layer_zero: Vec<_> = pushes
        .iter()
        .filter(|(layer, path, _)| *layer == 0 && path.role == ExtrusionRole::Skirt)
        .map(|(_, path, _)| path)
        .collect();
    let innermost = layer_zero
        .iter()
        .min_by(|a, b| {
            ring_half_extent(a)
                .partial_cmp(&ring_half_extent(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .copied()
        .expect("layer 0 innermost ring must exist");
    for upper in 1..=2u32 {
        let (_, path, region_key) = pushes
            .iter()
            .find(|(layer, path, _)| *layer == upper && path.role == ExtrusionRole::Skirt)
            .unwrap_or_else(|| panic!("layer {upper} must carry a skirt push"));
        assert_eq!(region_key.object_id, "__skirt__");
        assert_eq!(
            ring_xy(path),
            ring_xy(innermost),
            "upper layer {upper} must emit the innermost ring geometry"
        );
        assert!(
            ring_half_extent(path) < ring_half_extent(layer_zero[0]),
            "upper layer ring must be the innermost (smallest) ring"
        );
    }

    let multi = skirt_brim_from(&[
        ("skirt_loops", ConfigValue::Int(3)),
        ("draft_shield", ConfigValue::String("enabled".to_string())),
        ("single_loop_draft_shield", ConfigValue::Bool(false)),
        ("brim_width", ConfigValue::Float(0.0)),
    ]);
    let mut output = FinalizationOutputBuilder::new();
    multi
        .run_finalization(&views, &mut output, &config)
        .expect("single_loop_draft_shield=false run_finalization must succeed");
    let pushes = output.entity_pushes();
    for layer_index in 0..3u32 {
        let count = pushes
            .iter()
            .filter(|(layer, path, _)| *layer == layer_index && path.role == ExtrusionRole::Skirt)
            .count();
        assert_eq!(count, 3, "layer {layer_index} must keep all three rings");
    }
    assert_eq!(pushes.len(), 9, "3 rings x 3 layers");
}

#[test]
fn disabled_or_empty_input_emits_no_finalization_pushes() {
    let config = config_with(&[]);

    // Case 1: skirt_brim_enabled=false
    let sb_disabled = skirt_brim_from(&[("skirt_brim_enabled", ConfigValue::Bool(false))]);
    let layer = make_layer(0, 0.2, vec![make_entity_at(0, 10.0, 10.0, 0.2)]);
    let views = vec![LayerCollectionView::new(layer)];
    let mut out1 = FinalizationOutputBuilder::new();
    sb_disabled
        .run_finalization(&views, &mut out1, &config)
        .expect("must not error");
    assert!(
        out1.entity_pushes().is_empty(),
        "disabled: no entity pushes"
    );
    assert!(
        out1.synthetic_layers().is_empty(),
        "disabled: no synthetic layers"
    );

    // Case 2: empty layer set
    let sb = skirt_brim_from(&[]);
    let views_empty: Vec<LayerCollectionView> = vec![];
    let mut out2 = FinalizationOutputBuilder::new();
    sb.run_finalization(&views_empty, &mut out2, &config)
        .expect("must not error");
    assert!(
        out2.entity_pushes().is_empty(),
        "empty input: no entity pushes"
    );
    assert!(
        out2.synthetic_layers().is_empty(),
        "empty input: no synthetic layers"
    );
}
