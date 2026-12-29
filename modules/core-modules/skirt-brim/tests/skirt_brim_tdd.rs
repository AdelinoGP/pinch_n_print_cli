#![allow(missing_docs)]

use std::collections::HashMap;

use skirt_brim::SkirtBrim;
use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey,
};
use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

// ---- Helpers ----

/// A closed square wall loop of half-extent `half` around `(x, y)`.
///
/// The module derives its footprint from real closed outer-wall loops, so the
/// fixtures must be loops, not single points: a single point has no polygon and
/// correctly produces no brim and a degenerate (skipped) hull.
fn make_loop_at(x: f32, y: f32, half: f32, z: f32) -> PrintEntity {
    let pt = |px: f32, py: f32| Point3WithWidth {
        x: px,
        y: py,
        z,
        width: 0.4,
        ..Default::default()
    };
    let points = vec![
        pt(x - half, y - half),
        pt(x + half, y - half),
        pt(x + half, y + half),
        pt(x - half, y + half),
        pt(x - half, y - half),
    ];
    print_entity(
        1,
        ExtrusionRole::OuterWall,
        points,
        RegionKey {
            global_layer_index: 0,
            object_id: "obj1".to_string(),
            region_id: 1,
            variant_chain: Vec::new(),
        },
        0,
    )
}

/// A closed square wall loop, `half` mm on each side, around `(x, y)`.
fn make_entity_at(x: f32, y: f32, z: f32) -> PrintEntity {
    make_loop_at(x, y, 1.0, z)
}

fn make_layer_with_entities(index: u32, z: f32, entities: Vec<PrintEntity>) -> LayerCollectionIR {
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

fn empty_config() -> ConfigView {
    // Declared keys (skirt-brim.toml) seeded at their manifest defaults,
    // mirroring the production `seed_registry_defaults` step; the empty-map
    // probe now behaves like a bound view.
    ConfigView::from_map(HashMap::from([
        ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
        ("skirt_loops".to_string(), ConfigValue::Int(6)),
        ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
        ("skirt_height".to_string(), ConfigValue::Int(1)),
        ("brim_width".to_string(), ConfigValue::Float(8.0)),
        ("brim_object_gap".to_string(), ConfigValue::Float(0.0)),
        (
            "brim_type".to_string(),
            ConfigValue::String("auto_brim".to_string()),
        ),
        ("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0)),
        (
            "brim_ears_detection_length".to_string(),
            ConfigValue::Float(1.0),
        ),
        ("min_skirt_length".to_string(), ConfigValue::Float(0.0)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
    ]))
}

fn custom_config(
    loops: u32,
    distance: f32,
    height: u32,
    brim: f32,
    line_w: f32,
    enabled: bool,
) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert("skirt_brim_enabled".to_string(), ConfigValue::Bool(enabled));
    fields.insert("skirt_loops".to_string(), ConfigValue::Int(loops as i64));
    fields.insert(
        "skirt_distance".to_string(),
        ConfigValue::Float(distance as f64),
    );
    fields.insert("skirt_height".to_string(), ConfigValue::Int(height as i64));
    fields.insert("brim_width".to_string(), ConfigValue::Float(brim as f64));
    fields.insert("brim_object_gap".to_string(), ConfigValue::Float(0.0));
    fields.insert(
        "brim_type".to_string(),
        ConfigValue::String("auto_brim".to_string()),
    );
    fields.insert("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0));
    fields.insert(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(1.0),
    );
    fields.insert("min_skirt_length".to_string(), ConfigValue::Float(0.0));
    fields.insert("line_width".to_string(), ConfigValue::Float(line_w as f64));
    ConfigView::from_map(fields)
}

fn config_with_pairs(
    loops: u32,
    distance: f32,
    height: u32,
    brim: f32,
    line_w: f32,
    pairs: &[(&str, ConfigValue)],
) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert("skirt_brim_enabled".to_string(), ConfigValue::Bool(true));
    fields.insert("skirt_loops".to_string(), ConfigValue::Int(loops as i64));
    fields.insert(
        "skirt_distance".to_string(),
        ConfigValue::Float(distance as f64),
    );
    fields.insert("skirt_height".to_string(), ConfigValue::Int(height as i64));
    fields.insert("brim_width".to_string(), ConfigValue::Float(brim as f64));
    fields.insert("brim_object_gap".to_string(), ConfigValue::Float(0.1));
    fields.insert(
        "brim_type".to_string(),
        ConfigValue::String("auto_brim".to_string()),
    );
    fields.insert("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0));
    fields.insert(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(1.0),
    );
    fields.insert("line_width".to_string(), ConfigValue::Float(line_w as f64));
    for (key, value) in pairs {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn make_loop_for(x: f32, y: f32, half: f32, z: f32, object_id: &str) -> PrintEntity {
    let mut entity = make_loop_at(x, y, half, z);
    entity.region_key.object_id = object_id.to_string();
    entity
}

fn push_fingerprint(pushes: &[EntityPush]) -> String {
    let mut fingerprint = String::new();
    for (layer, path, rk) in pushes {
        let pts: Vec<String> = path
            .points
            .iter()
            .map(|p| format!("{:?},{:?},{:?},{:?}", p.x, p.y, p.z, p.width))
            .collect();
        fingerprint.push_str(&format!(
            "{layer}|{:?}|{}|{}|{}|{}\n",
            path.role,
            path.speed_factor,
            rk.object_id,
            rk.region_id,
            pts.join(";")
        ));
    }
    fingerprint
}

fn skirt_pushes(pushes: &[EntityPush]) -> Vec<&(u32, ExtrusionPath3D, RegionKey)> {
    pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .collect()
}

fn path_bbox(push: &EntityPush) -> (f32, f32, f32, f32) {
    let (_, path, _) = push;
    let mut bbox = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    for point in &path.points {
        bbox.0 = bbox.0.min(point.x);
        bbox.1 = bbox.1.min(point.y);
        bbox.2 = bbox.2.max(point.x);
        bbox.3 = bbox.3.max(point.y);
    }
    bbox
}

type EntityPush = (u32, ExtrusionPath3D, RegionKey);

/// Drive the live finalization seam, preserving its records before `apply_to`
/// consumes the builder. Post-merge assertions use a cloned layer fixture.
fn run_live(
    sb: &SkirtBrim,
    layers: &[LayerCollectionIR],
    cfg: &ConfigView,
) -> (Vec<EntityPush>, Vec<LayerCollectionIR>) {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    let pushes = output.entity_pushes().to_vec();
    let mut merged = layers.to_vec();
    output
        .apply_to(&mut merged)
        .expect("finalization output must apply");
    (pushes, merged)
}

// ---- Tests ----

#[test]
fn from_config_defaults() {
    let sb = SkirtBrim::from_config(&empty_config()).unwrap();
    assert!(sb.enabled());
    assert_eq!(sb.skirt_loops(), 6);
    assert!((sb.skirt_distance() - 3.0).abs() < 0.001);
    assert_eq!(sb.skirt_height(), 1);
    assert!((sb.brim_width() - 8.0).abs() < 0.001);
    assert!((sb.brim_object_gap() - 0.0).abs() < 0.001);
    assert_eq!(sb.brim_type(), "auto_brim");
    assert!((sb.min_skirt_length() - 0.0).abs() < 0.001);
    assert!((sb.line_width() - 0.4).abs() < 0.001);
    assert_eq!(sb.skirt_type(), "combined");
    assert!((sb.skirt_start_angle() + 135.0).abs() < 0.001);
    assert!(!sb.draft_shield_enabled());
    assert!(!sb.single_loop_draft_shield());
    assert!((sb.layer_height() - 0.2).abs() < 0.001);
    assert!((sb.filament_diameter() - 1.75).abs() < 0.001);
}

#[test]
fn from_config_custom() {
    let cfg = custom_config(3, 10.0, 5, 4.0, 0.5, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    assert!(sb.enabled());
    assert_eq!(sb.skirt_loops(), 3);
    assert!((sb.skirt_distance() - 10.0).abs() < 0.001);
    assert_eq!(sb.skirt_height(), 5);
    assert!((sb.brim_width() - 4.0).abs() < 0.001);
    assert!((sb.line_width() - 0.5).abs() < 0.001);
}

#[test]
fn disabled_no_changes() {
    let cfg = custom_config(1, 6.0, 1, 0.0, 0.4, false);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_entity_at(10.0, 10.0, 0.2)],
    )];
    let orig = layers.clone();
    let (pushes, merged) = run_live(&sb, &layers, &cfg);
    assert!(pushes.is_empty());
    assert_eq!(merged, orig);
}

#[test]
fn empty_layers_no_output() {
    let cfg = empty_config();
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers: Vec<LayerCollectionIR> = vec![];
    let (pushes, merged) = run_live(&sb, &layers, &cfg);
    assert!(pushes.is_empty());
    assert!(merged.is_empty());
}

#[test]
fn single_skirt_loop() {
    let cfg = custom_config(1, 6.0, 1, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_entity_at(50.0, 50.0, 0.2)],
    )];
    let (pushes, merged) = run_live(&sb, &layers, &cfg);

    let skirt_count = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .count();
    assert_eq!(skirt_count, 1, "expected 1 skirt entity, got {skirt_count}");
    // Regression input: priority-0 skirt pushes sort ahead of the input walls.
    assert_eq!(merged[0].ordered_entities[0].role, ExtrusionRole::Skirt);
}

#[test]
fn skirt_has_correct_role() {
    let cfg = empty_config();
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_entity_at(50.0, 50.0, 0.2)],
    )];
    let (pushes, merged) = run_live(&sb, &layers, &cfg);

    let mut skirt_identities = 0;
    for (_, path, region_key) in &pushes {
        if region_key.object_id == "__skirt__" {
            skirt_identities += 1;
            assert_eq!(path.role, ExtrusionRole::Skirt);
        }
    }
    assert!(
        skirt_identities > 0,
        "skirt identity regression input is present"
    );
    for entity in &merged[0].ordered_entities {
        if entity.region_key.object_id == "__skirt__" {
            assert_eq!(entity.role, ExtrusionRole::Skirt);
            assert_eq!(entity.path.role, ExtrusionRole::Skirt);
        }
    }
}

#[test]
fn skirt_surrounds_print() {
    let cfg = custom_config(1, 6.0, 1, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![
            make_entity_at(10.0, 10.0, 0.2),
            make_entity_at(20.0, 20.0, 0.2),
        ],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    // entity bbox is [10, 10] to [20, 20]
    // skirt should be offset by 6.0mm, so skirt bbox should be [4, 4] to [26, 26]
    let skirt_entity = pushes
        .iter()
        .find(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .expect("skirt entity should exist");

    let mut skirt_x_min = f32::MAX;
    let mut skirt_y_min = f32::MAX;
    let mut skirt_x_max = f32::MIN;
    let mut skirt_y_max = f32::MIN;

    for pt in &skirt_entity.1.points {
        skirt_x_min = skirt_x_min.min(pt.x);
        skirt_y_min = skirt_y_min.min(pt.y);
        skirt_x_max = skirt_x_max.max(pt.x);
        skirt_y_max = skirt_y_max.max(pt.y);
    }

    // Skirt should extend at least skirt_distance beyond entity bbox
    assert!(
        skirt_x_min <= 10.0 - 6.0 + 0.01,
        "skirt x_min={skirt_x_min} should be <= 4.0"
    );
    assert!(
        skirt_y_min <= 10.0 - 6.0 + 0.01,
        "skirt y_min={skirt_y_min} should be <= 4.0"
    );
    assert!(
        skirt_x_max >= 20.0 + 6.0 - 0.01,
        "skirt x_max={skirt_x_max} should be >= 26.0"
    );
    assert!(
        skirt_y_max >= 20.0 + 6.0 - 0.01,
        "skirt y_max={skirt_y_max} should be >= 26.0"
    );
}

#[test]
fn multiple_skirt_loops() {
    let cfg = custom_config(3, 6.0, 1, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_entity_at(50.0, 50.0, 0.2)],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let skirt_count = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .count();
    assert_eq!(
        skirt_count, 3,
        "expected 3 skirt entities, got {skirt_count}"
    );
}

#[test]
fn skirt_height_multiple_layers() {
    let cfg = custom_config(1, 6.0, 3, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![
        make_layer_with_entities(0, 0.2, vec![make_entity_at(50.0, 50.0, 0.2)]),
        make_layer_with_entities(1, 0.4, vec![make_entity_at(50.0, 50.0, 0.4)]),
        make_layer_with_entities(2, 0.6, vec![make_entity_at(50.0, 50.0, 0.6)]),
        make_layer_with_entities(3, 0.8, vec![make_entity_at(50.0, 50.0, 0.8)]),
    ];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    // First 3 layers should have skirt
    for i in 0..3 {
        let has_skirt = pushes
            .iter()
            .any(|(layer, path, _)| *layer == i && path.role == ExtrusionRole::Skirt);
        assert!(has_skirt, "layer {i} should have skirt entities");
    }

    // Layer 3 should NOT have skirt
    let has_skirt = pushes
        .iter()
        .any(|(layer, path, _)| *layer == 3 && path.role == ExtrusionRole::Skirt);
    assert!(!has_skirt, "layer 3 should NOT have skirt entities");
}

#[test]
fn brim_generates_paths() {
    let cfg = custom_config(0, 6.0, 1, 3.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![
        make_layer_with_entities(0, 0.2, vec![make_entity_at(50.0, 50.0, 0.2)]),
        make_layer_with_entities(1, 0.4, vec![make_entity_at(50.0, 50.0, 0.4)]),
    ];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    // Layer 0 should have brim entities
    let brim_count = pushes
        .iter()
        .filter(|(layer, path, _)| *layer == 0 && path.role == ExtrusionRole::Brim)
        .count();
    assert!(
        brim_count > 0,
        "layer 0 should have brim entities, got {brim_count}"
    );

    // Canonical quantisation (`make_brim`): brim_width is rounded down to an
    // even number of extrusion spacings. 3.0 mm at 0.4 mm spacing ->
    // floor(3.0/0.4/2) = 3 -> 2.4 mm, and the ring is laid at
    // 2.3, 1.9, 1.5, 1.1, 0.7, 0.3 mm from the footprint = 6 loops.
    assert_eq!(
        brim_count, 6,
        "expected 6 canonically quantised brim loops, got {brim_count}"
    );

    // Layer 1 should NOT have brim entities
    let brim_on_layer1 = pushes
        .iter()
        .any(|(layer, path, _)| *layer == 1 && path.role == ExtrusionRole::Brim);
    assert!(!brim_on_layer1, "layer 1 should NOT have brim entities");
}

#[test]
fn brim_follows_the_contour_not_the_bounding_box() {
    // Two diagonal squares in one object: the union is a concave footprint.
    // A bounding-box brim would be a 5-point rectangle; a contour-following
    // brim traces both squares.
    let cfg = custom_config(0, 6.0, 1, 0.8, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![
            make_loop_at(10.0, 10.0, 1.0, 0.2),
            make_loop_at(20.0, 20.0, 1.0, 0.2),
        ],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let brims: Vec<_> = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .collect();
    assert!(!brims.is_empty(), "expected a brim around the footprint");
    for (_, path, _) in brims {
        assert!(
            path.points.len() > 5,
            "contour-following brim should trace both squares, got {} points",
            path.points.len()
        );
    }
}

#[test]
fn skirt_is_hull_anchored_and_encloses_the_brim() {
    // A 1.0 mm brim plus a 4.0 mm skirt: the outermost skirt loop must clear
    // the brim's outer boundary.
    let cfg = custom_config(2, 4.0, 1, 1.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_loop_at(10.0, 10.0, 1.0, 0.2)],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let bbox = |role: ExtrusionRole| -> (f32, f32) {
        let mut min = f32::MAX;
        let mut max = f32::MIN;
        for (_, path, _) in pushes.iter().filter(|(_, path, _)| path.role == role) {
            for p in &path.points {
                min = min.min(p.x);
                max = max.max(p.x);
            }
        }
        (min, max)
    };
    let (brim_min, brim_max) = bbox(ExtrusionRole::Brim);
    let (skirt_min, skirt_max) = bbox(ExtrusionRole::Skirt);
    // Outermost skirt loop sits at skirt_distance + spacing/2 + (loops-1)*spacing
    // = 4.0 + 0.2 + 0.4 = 4.6 mm outside the (brim-inclusive) hull.
    assert!(
        skirt_min <= brim_min - 4.0,
        "skirt x_min={skirt_min} should clear the brim x_min={brim_min} by >= 4 mm"
    );
    assert!(
        skirt_max >= brim_max + 4.0,
        "skirt x_max={skirt_max} should clear the brim x_max={brim_max} by >= 4 mm"
    );
}

#[test]
fn brim_is_clipped_by_first_layer_supports() {
    // `no_brim_area_support` in canonical `make_brim`: a support pad that
    // reaches the bed removes brim material under it.
    let cfg = custom_config(0, 6.0, 1, 4.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();

    let make = |role: ExtrusionRole, x: f32, y: f32, half: f32| {
        let pt = |px: f32, py: f32| Point3WithWidth {
            x: px,
            y: py,
            z: 0.2,
            width: 0.4,
            ..Default::default()
        };
        let mut entity = make_loop_at(x, y, half, 0.2);
        entity.role = role.clone();
        entity.path.role = role;
        entity.path.points = vec![
            pt(x - half, y - half),
            pt(x + half, y - half),
            pt(x + half, y + half),
            pt(x - half, y + half),
            pt(x - half, y - half),
        ];
        entity
    };

    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![
            make_loop_at(10.0, 10.0, 1.0, 0.2),
            make(ExtrusionRole::SupportMaterial, 12.0, 10.0, 0.5),
        ],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let support_min_x = 11.5;
    let support_max_x = 12.5;
    let support_min_y = 9.5;
    let support_max_y = 10.5;
    let mut inside = 0usize;
    for (_, path, _) in pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
    {
        for p in &path.points {
            if p.x > support_min_x
                && p.x < support_max_x
                && p.y > support_min_y
                && p.y < support_max_y
            {
                inside += 1;
            }
        }
    }
    assert_eq!(
        inside, 0,
        "brim must not print inside a first-layer support pad"
    );
}

#[test]
fn brim_quantises_on_the_canonical_flow_spacing() {
    // `Flow::rounded_rectangle_extrusion_spacing`: 0.4 - 0.2 * (1 - pi/4)
    // = 0.35708 mm. 8 mm then quantises to floor(8/0.35708/2) * 2 * 0.35708
    // = 7.856 mm, and the ring carries 22 lines (11 outer + 11 hole
    // boundaries), each a spacing apart.
    let mut fields = HashMap::new();
    fields.insert("skirt_brim_enabled".to_string(), ConfigValue::Bool(true));
    fields.insert("skirt_loops".to_string(), ConfigValue::Int(0));
    fields.insert("skirt_distance".to_string(), ConfigValue::Float(3.0));
    fields.insert("skirt_height".to_string(), ConfigValue::Int(1));
    fields.insert("brim_width".to_string(), ConfigValue::Float(8.0));
    fields.insert("brim_object_gap".to_string(), ConfigValue::Float(0.1));
    fields.insert(
        "brim_type".to_string(),
        ConfigValue::String("auto_brim".to_string()),
    );
    fields.insert("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0));
    fields.insert(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(1.0),
    );
    fields.insert("min_skirt_length".to_string(), ConfigValue::Float(0.0));
    fields.insert("line_width".to_string(), ConfigValue::Float(0.4));
    fields.insert(
        "initial_layer_print_height".to_string(),
        ConfigValue::Float(0.2),
    );
    let cfg = ConfigView::from_map(fields);

    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_loop_at(10.0, 10.0, 1.0, 0.2)],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let brim_count = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .count();
    assert_eq!(
        brim_count, 22,
        "flow spacing 0.35708 should yield 22 brim lines"
    );

    let spacing = 0.4 - 0.2 * (1.0 - std::f32::consts::FRAC_PI_4);
    let outer = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .map(|(_, path, _)| path.points.iter().map(|p| p.x).fold(f32::MIN, f32::max))
        .fold(f32::MIN, f32::max);
    // Outer boundary at gap + quantised width = 0.1 + 11 * 2 * spacing, less
    // the half-spacing first-line inset. The anchor is the reconstructed
    // contour: the wall centerline (half extent 1.0 mm) grown by half the
    // outer-wall width (0.4 mm), so the outermost line's max x is
    // 10 + 1.2 + (boundary - spacing/2).
    let anchor_half_extent = 1.0 + 0.5 * 0.4;
    let expected = 10.0 + anchor_half_extent + (0.1 + 11.0 * 2.0 * spacing) - spacing * 0.5;
    assert!(
        (outer - expected).abs() < 0.05,
        "outermost brim x={outer} should be {expected}"
    );
}

#[test]
fn brim_anchor_is_the_contour_not_the_wall_centerline() {
    // The IR carries the outer-wall *centerline*; canonical `make_brim`
    // anchors on the slice contour, half a wall width outside it. The entity's
    // own point width (0.8 mm here) is wider than the config line width, so a
    // module that read `line_width` instead would place the brim 0.2 mm too
    // far in; this pins the point-width reconstruction.
    let cfg = custom_config(0, 6.0, 1, 8.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let mut entity = make_loop_at(10.0, 10.0, 1.0, 0.2);
    for point in &mut entity.path.points {
        point.width = 0.8;
    }
    let layers = vec![make_layer_with_entities(0, 0.2, vec![entity])];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    // The innermost brim line is the smallest ring; its left edge sits
    // contour + gap + spacing/2 from the part centre.
    let ring_half_extent = |e: &EntityPush| -> f32 {
        let min = e.1.points.iter().map(|p| p.x).fold(f32::MAX, f32::min);
        let max = e.1.points.iter().map(|p| p.x).fold(f32::MIN, f32::max);
        (max - min) * 0.5
    };
    let inner_ring = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .min_by(|a, b| {
            ring_half_extent(a)
                .partial_cmp(&ring_half_extent(b))
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("expected brim entities");
    let brim_min_x = inner_ring
        .1
        .points
        .iter()
        .map(|p| p.x)
        .fold(f32::MAX, f32::min);

    // Contour half extent: 1.0 (centerline) + 0.5 * 0.8 = 1.4 mm. The first
    // concentric line sits gap (manifest default 0.0) + spacing/2 outside it,
    // and its inner edge is half the *printed* width (0.4) back in.
    let contour_half = 1.4;
    let line_center = 10.0 - brim_min_x;
    let spacing = 0.4; // `custom_config` authors no first_layer_height
    assert!(
        (line_center - (contour_half + spacing * 0.5)).abs() < 0.03,
        "innermost brim line center at {line_center} mm from the part, expected {}",
        contour_half + spacing * 0.5
    );
    assert!(
        line_center - 0.2 > contour_half,
        "the brim bead's inner edge ({}) must stay outside the part outline ({contour_half})",
        line_center - 0.2
    );
}

#[test]
fn skirt_hull_reconstructs_the_contour_on_higher_layers() {
    // `skirt_height = 2`: layer 1 carries wall centerlines only, so its hull
    // is grown by half its outer-wall width before it joins the final hull.
    // Not exercised by the matched job (`skirt_height = 1`); this pins the
    // path so a later change cannot silently drop it.
    let cfg = custom_config(1, 1.0, 2, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![
        make_layer_with_entities(0, 0.2, vec![make_loop_at(10.0, 10.0, 1.0, 0.2)]),
        make_layer_with_entities(1, 0.4, vec![make_loop_at(10.0, 10.0, 2.0, 0.4)]),
    ];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let skirt_max_x = pushes
        .iter()
        .filter(|(layer, path, _)| *layer == 0 && path.role == ExtrusionRole::Skirt)
        .flat_map(|(_, path, _)| path.points.iter())
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);

    // Layer-1 hull half extent 2.0 + 0.5 * 0.4 = 2.2 mm; one skirt loop sits
    // skirt_distance + spacing/2 = 1.0 + 0.2 outside it.
    let expected = 10.0 + 2.2 + 1.2;
    assert!(
        (skirt_max_x - expected).abs() < 0.05,
        "highest-layer skirt loop at x={skirt_max_x}, expected {expected}"
    );
}

#[test]
fn skirt_hull_folds_the_brim_area_contour_not_the_bead_centreline() {
    // Canonical `Print::_make_skirt` folds `m_objectBrimAreasByInstance[...]`
    // `area.contour.points` into the skirt hull — the brim *area's* outer
    // boundary. Folding the emitted beads' centreline instead sits half a flow
    // spacing inside it, so the whole skirt ring lands half a spacing too far
    // in (measured at 0.1786 mm on the matched job, t146; fixed by t151).
    //
    // Square footprint half extent 1.0 mm, outer-wall width 0.4 mm, no
    // `first_layer_height` so the spacing is the 0.4 mm line width:
    //   contour half extent      = 1.0 + 0.4/2           = 1.2
    //   brim area outer boundary = 1.2 + gap 0.0 + 8.0   = 9.2
    //   outermost skirt loop     = hull + 3.0 + 0.4/2    = hull + 3.2
    // so the loop's max x is 10.0 + 9.2 + 3.2 = 22.4. A centreline hull reads
    // 9.0 and lands at 22.2 — 0.2 mm short, four times this test's tolerance.
    let cfg = custom_config(1, 3.0, 1, 8.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_loop_at(10.0, 10.0, 1.0, 0.2)],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let skirt_max_x = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .flat_map(|(_, path, _)| path.points.iter())
        .map(|p| p.x)
        .fold(f32::MIN, f32::max);
    let expected = 10.0 + 9.2 + 3.2;
    assert!(
        (skirt_max_x - expected).abs() < 0.05,
        "outermost skirt x={skirt_max_x} should be {expected} (the brim area's \
         contour, not the bead centreline at {})",
        10.0 + 9.0 + 3.2
    );
}

fn expected_min_length_ring_count(
    loops: u32,
    bbox_width: f64,
    bbox_height: f64,
    skirt_distance: f64,
    line_width: f64,
    layer_height: f64,
    filament_diameter: f64,
    target_mm: f64,
) -> u32 {
    let e_per_mm = ((line_width - layer_height) * layer_height
        + std::f64::consts::PI * (layer_height * 0.5).powi(2))
        / (std::f64::consts::PI * (filament_diameter * 0.5).powi(2));
    let mut count = loops.min(skirt_brim::MAX_MIN_LENGTH_LOOPS);
    let mut accumulated = 0.0_f64;
    let ring_filament = |ring: u32| -> f64 {
        let offset = skirt_distance + f64::from(ring) * line_width;
        2.0 * ((bbox_width + 2.0 * offset) + (bbox_height + 2.0 * offset)) * e_per_mm
    };
    for ring in 0..count {
        accumulated += ring_filament(ring);
    }
    while accumulated < target_mm && count < skirt_brim::MAX_MIN_LENGTH_LOOPS {
        accumulated += ring_filament(count);
        count += 1;
    }
    count
}

#[test]
fn min_skirt_length_expands_outward_until_target_met() {
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_loop_at(50.0, 50.0, 1.0, 0.2)],
    )];
    let cfg = config_with_pairs(
        1,
        3.0,
        1,
        0.0,
        0.4,
        &[
            ("min_skirt_length", ConfigValue::Float(20.0)),
            ("layer_height", ConfigValue::Float(0.2)),
            ("filament_diameter", ConfigValue::Float(1.75)),
        ],
    );
    let sb = SkirtBrim::from_config(&cfg).expect("min_skirt_length > 0 must be supported");
    let (pushes, _) = run_live(&sb, &layers, &cfg);
    let skirts = skirt_pushes(&pushes);
    let expected_count = expected_min_length_ring_count(1, 2.0, 2.0, 3.0, 0.4, 0.2, 1.75, 20.0);
    assert!(
        expected_count > 1 && expected_count < skirt_brim::MAX_MIN_LENGTH_LOOPS,
        "fixture must exercise expansion below the cap, got {expected_count}"
    );
    assert_eq!(
        skirts.len(),
        expected_count as usize,
        "emitted ring count must be the smallest n reaching 20 mm of extruded filament"
    );

    let spacing = (0.4_f64 - 0.2_f64 * (1.0 - std::f64::consts::FRAC_PI_4)) as f32;
    let mut previous_bbox: Option<(f32, f32, f32, f32)> = None;
    for (emission_index, ring) in skirts.iter().enumerate() {
        let ring_index = expected_count - 1 - emission_index as u32;
        let distance = 3.0 + spacing * 0.5 + ring_index as f32 * 0.4;
        let expected = (
            49.0 - distance,
            49.0 - distance,
            51.0 + distance,
            51.0 + distance,
        );
        let actual = path_bbox(ring);
        assert!(
            (actual.0 - expected.0).abs() < 0.03
                && (actual.1 - expected.1).abs() < 0.03
                && (actual.2 - expected.2).abs() < 0.03
                && (actual.3 - expected.3).abs() < 0.03,
            "ring {emission_index} bbox {actual:?} must match {expected:?}"
        );
        if let Some(previous) = previous_bbox {
            let step = (previous.0 - actual.0).abs();
            assert!(
                (step - 0.4).abs() < 0.01,
                "successive rings must step outward by one line_width (0.4 mm), got step {step} (previous {previous:?}, actual {actual:?})"
            );
        }
        previous_bbox = Some(actual);
    }

    let zero_cfg = config_with_pairs(
        1,
        3.0,
        1,
        0.0,
        0.4,
        &[
            ("min_skirt_length", ConfigValue::Float(0.0)),
            ("layer_height", ConfigValue::Float(0.2)),
            ("filament_diameter", ConfigValue::Float(1.75)),
        ],
    );
    let zero_sb = SkirtBrim::from_config(&zero_cfg).unwrap();
    let (zero_pushes, _) = run_live(&zero_sb, &layers, &zero_cfg);
    assert_eq!(
        skirt_pushes(&zero_pushes).len(),
        1,
        "min_skirt_length = 0 must emit exactly skirt_loops rings"
    );
}

#[test]
fn unreachable_min_skirt_length_terminates_at_cap() {
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_loop_at(50.0, 50.0, 1.0, 0.2)],
    )];
    let cfg = config_with_pairs(
        1,
        3.0,
        1,
        0.0,
        0.4,
        &[
            ("min_skirt_length", ConfigValue::Float(1.0e9)),
            ("layer_height", ConfigValue::Float(0.2)),
            ("filament_diameter", ConfigValue::Float(1.75)),
        ],
    );
    let sb = SkirtBrim::from_config(&cfg).expect("unreachable target must not error");
    let (pushes, _) = run_live(&sb, &layers, &cfg);
    assert_eq!(
        skirt_pushes(&pushes).len(),
        skirt_brim::MAX_MIN_LENGTH_LOOPS as usize,
        "1.0e9 min_skirt_length must terminate at the MAX_MIN_LENGTH_LOOPS cap"
    );
}

// Pre-packet baseline captured from `master` before the five skirt keys were
// wired. `AC-N1`: with every one of the five keys absent from the config map,
// `run_finalization` must emit exactly this entity sequence (count, order,
// every vertex).
const DEFAULT_PATH_BASELINE: &str = concat!(
    "0|Skirt|1|__skirt__|0|11.8731,5.5075,0.2,0.4;31.8731,10.5075,0.2,0.4;33.367,11.2875,0.2,0.4;34.3421,12.662,0.2,0.4;34.6,14.0,0.2,0.4;34.6,16.0,0.2,0.4;34.2056,17.6384,0.2,0.4;33.1087,18.9178,0.2,0.4;31.5497,19.5578,0.2,0.4;31.0,19.6,0.2,0.4;29.0,19.6,0.2,0.4;28.1269,19.4925,0.2,0.4;8.1269,14.4925,0.2,0.4;6.633,13.7125,0.2,0.4;5.6579,12.338,0.2,0.4;5.4,11.0,0.2,0.4;5.4,9.0,0.2,0.4;5.7944,7.3616,0.2,0.4;6.8913,6.0822,0.2,0.4;8.4503,5.4422,0.2,0.4;9.0,5.4,0.2,0.4;11.0,5.4,0.2,0.4;11.8731,5.5075,0.2,0.4\n",
    "0|Skirt|1|__skirt__|0|11.7761,5.8955,0.2,0.4;31.7761,10.8955,0.2,0.4;33.1725,11.6505,0.2,0.4;34.0343,12.9837,0.2,0.4;34.2,14.0,0.2,0.4;34.2,16.0,0.2,0.4;33.8063,17.5378,0.2,0.4;32.7219,18.6972,0.2,0.4;31.2138,19.1928,0.2,0.4;31.0,19.2,0.2,0.4;29.0,19.2,0.2,0.4;28.2239,19.1045,0.2,0.4;8.2239,14.1045,0.2,0.4;6.8275,13.3495,0.2,0.4;5.9657,12.0163,0.2,0.4;5.8,11.0,0.2,0.4;5.8,9.0,0.2,0.4;6.1937,7.4622,0.2,0.4;7.2781,6.3028,0.2,0.4;8.7862,5.8072,0.2,0.4;9.0,5.8,0.2,0.4;11.0,5.8,0.2,0.4;11.7761,5.8955,0.2,0.4\n"
);

fn default_skirt_layers() -> Vec<LayerCollectionIR> {
    vec![
        make_layer_with_entities(
            0,
            0.2,
            vec![
                make_loop_at(10.0, 10.0, 1.0, 0.2),
                make_loop_for(30.0, 15.0, 1.0, 0.2, "obj_b"),
            ],
        ),
        make_layer_with_entities(
            1,
            0.4,
            vec![
                make_loop_at(10.0, 10.0, 1.0, 0.4),
                make_loop_for(30.0, 15.0, 1.0, 0.4, "obj_b"),
            ],
        ),
    ]
}

#[test]
fn default_path_matches_pre_packet_baseline() {
    // Every one of the five skirt keys is absent from this map: the tracker
    // stores only the pre-packet required keys.
    let cfg = ConfigView::from_map(HashMap::from([
        ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
        ("skirt_loops".to_string(), ConfigValue::Int(2)),
        ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
        ("skirt_height".to_string(), ConfigValue::Int(1)),
        ("brim_width".to_string(), ConfigValue::Float(0.0)),
        ("brim_object_gap".to_string(), ConfigValue::Float(0.1)),
        (
            "brim_type".to_string(),
            ConfigValue::String("auto_brim".to_string()),
        ),
        ("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0)),
        (
            "brim_ears_detection_length".to_string(),
            ConfigValue::Float(1.0),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
    ]));
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = default_skirt_layers();
    let (pushes, _) = run_live(&sb, &layers, &cfg);
    assert_eq!(pushes.len(), 2, "default path pushes two skirt rings");
    assert_eq!(
        push_fingerprint(&pushes),
        DEFAULT_PATH_BASELINE,
        "default path must be byte-identical to the pre-packet baseline"
    );
}

fn single_object_layers() -> Vec<LayerCollectionIR> {
    vec![
        make_layer_with_entities(0, 0.2, vec![make_loop_at(50.0, 50.0, 1.0, 0.2)]),
        make_layer_with_entities(1, 0.4, vec![make_loop_at(50.0, 50.0, 1.0, 0.4)]),
    ]
}

#[test]
fn skirt_start_angle_rotates_first_layer_innermost_loop_only() {
    let layers = single_object_layers();
    let default_cfg = config_with_pairs(2, 3.0, 2, 0.0, 0.4, &[]);
    let default_sb = SkirtBrim::from_config(&default_cfg).unwrap();
    let (default_pushes, _) = run_live(&default_sb, &layers, &default_cfg);
    assert_eq!(default_pushes.len(), 4, "2 loops x 2 layers");

    let rotated_cfg = config_with_pairs(
        2,
        3.0,
        2,
        0.0,
        0.4,
        &[("skirt_start_angle", ConfigValue::Float(45.0))],
    );
    let rotated_sb = SkirtBrim::from_config(&rotated_cfg).unwrap();
    let (rotated_pushes, _) = run_live(&rotated_sb, &layers, &rotated_cfg);
    assert_eq!(rotated_pushes.len(), default_pushes.len());

    // Default output order per layer is outermost first, innermost last:
    // layer 0 pushes are [outer, inner], layer 1 pushes are [outer, inner].
    for index in [0usize, 2, 3] {
        assert_eq!(
            push_fingerprint(std::slice::from_ref(&rotated_pushes[index])),
            push_fingerprint(std::slice::from_ref(&default_pushes[index])),
            "push {index} is not the first-layer innermost loop and must not rotate"
        );
    }

    let base_inner = &default_pushes[1].1.points;
    let base_distinct = &base_inner[..base_inner.len() - 1];
    let (x_min, x_max) = base_distinct
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p.x), hi.max(p.x))
        });
    let (y_min, y_max) = base_distinct
        .iter()
        .fold((f32::MAX, f32::MIN), |(lo, hi), p| {
            (lo.min(p.y), hi.max(p.y))
        });
    let center_x = 0.5 * (x_min + x_max);
    let center_y = 0.5 * (y_min + y_max);
    let half_diagonal = 0.5 * ((x_max - x_min).powi(2) + (y_max - y_min).powi(2)).sqrt();
    let radians = 45.0_f32.to_radians();
    let target = (
        center_x + half_diagonal * radians.cos(),
        center_y + half_diagonal * radians.sin(),
    );
    let (expected_index, _) = base_distinct
        .iter()
        .enumerate()
        .min_by(|(_, a), (_, b)| {
            let da = (a.x - target.0).powi(2) + (a.y - target.1).powi(2);
            let db = (b.x - target.0).powi(2) + (b.y - target.1).powi(2);
            da.partial_cmp(&db).unwrap_or(std::cmp::Ordering::Equal)
        })
        .expect("distinct ring vertices");
    let expected_first = (
        base_distinct[expected_index].x,
        base_distinct[expected_index].y,
    );
    // For a 45° target, `bbox_center + half_diagonal * (cos, sin)` is the
    // rect's top-right corner `(x_max, y_max)`.
    assert!((target.0 - x_max).abs() < 1.0e-3 && (target.1 - y_max).abs() < 1.0e-3);

    let rotated_inner = &rotated_pushes[1].1.points;
    assert_eq!(
        rotated_inner.len(),
        base_inner.len(),
        "rotation must preserve the point count"
    );
    let rotated_first = rotated_inner[0];
    let rotated_last = *rotated_inner.last().expect("non-empty");
    assert_eq!(
        (rotated_first.x, rotated_first.y),
        (rotated_last.x, rotated_last.y),
        "rotated loop must stay closed"
    );
    assert_eq!(
        (rotated_first.x, rotated_first.y),
        expected_first,
        "rotated loop must start at the vertex nearest the 45° target"
    );
    assert_ne!(
        (rotated_first.x, rotated_first.y),
        (base_inner[0].x, base_inner[0].y),
        "45° must change the first-layer innermost start vertex"
    );
    let rotated_distinct = &rotated_inner[..rotated_inner.len() - 1];
    assert_eq!(
        rotated_distinct.len(),
        base_distinct.len(),
        "rotation must not insert or drop vertices"
    );

    // Explicit default -135.0 must reproduce the pre-packet sequence exactly.
    let explicit_default_cfg = config_with_pairs(
        2,
        3.0,
        2,
        0.0,
        0.4,
        &[("skirt_start_angle", ConfigValue::Float(-135.0))],
    );
    let explicit_default_sb = SkirtBrim::from_config(&explicit_default_cfg).unwrap();
    let (explicit_default_pushes, _) =
        run_live(&explicit_default_sb, &layers, &explicit_default_cfg);
    assert_eq!(
        push_fingerprint(&explicit_default_pushes),
        push_fingerprint(&default_pushes),
        "default -135° must be byte-identical to the pre-packet output"
    );
}

fn perobject_fixture(obj_b_x: f32) -> Vec<LayerCollectionIR> {
    vec![make_layer_with_entities(
        0,
        0.2,
        vec![
            make_loop_for(10.0, 10.0, 1.0, 0.2, "obj_a"),
            make_loop_for(obj_b_x, 10.0, 1.0, 0.2, "obj_b"),
        ],
    )]
}

#[test]
fn skirt_type_perobject_groups_and_merges_envelopes() {
    let grouping_offset = 3.0_f32 + 2.0 * 0.4;
    let expected_rings = |bbox: (f32, f32, f32, f32)| -> [(f32, f32, f32, f32); 2] {
        let spacing = 0.4_f32;
        // Emission order is outermost first, then innermost.
        [1_u32, 0_u32].map(|i| {
            let distance = 3.0 + spacing * 0.5 + i as f32 * spacing;
            (
                bbox.0 - distance,
                bbox.1 - distance,
                bbox.2 + distance,
                bbox.3 + distance,
            )
        })
    };
    let assert_ring_matches =
        |actual: (f32, f32, f32, f32), expected: (f32, f32, f32, f32), label: &str| {
            assert!(
                (actual.0 - expected.0).abs() < 0.03
                    && (actual.1 - expected.1).abs() < 0.03
                    && (actual.2 - expected.2).abs() < 0.03
                    && (actual.3 - expected.3).abs() < 0.03,
                "{label}: ring bbox {actual:?} must match expected {expected:?}"
            );
        };

    // Far apart: gap 28 mm > 2 * grouping_offset (7.6 mm).
    let far_x = 40.0_f32;
    let far_layers = perobject_fixture(far_x);
    assert!(
        (far_x - 1.0) - (10.0 + 1.0) > 2.0 * grouping_offset,
        "fixture must place far objects outside the grouping offset"
    );
    let perobject_cfg = config_with_pairs(
        2,
        3.0,
        1,
        0.0,
        0.4,
        &[("skirt_type", ConfigValue::String("perobject".to_string()))],
    );
    let perobject_sb = SkirtBrim::from_config(&perobject_cfg).unwrap();
    let (far_pushes, _) = run_live(&perobject_sb, &far_layers, &perobject_cfg);
    let far_skirts = skirt_pushes(&far_pushes);
    assert_eq!(
        far_skirts.len(),
        4,
        "two far objects must receive 2 * skirt_loops rings"
    );
    assert!(
        far_skirts
            .iter()
            .all(|(layer, _, rk)| *layer == 0 && rk.object_id == "__skirt__"),
        "per-object skirts keep the __skirt__ identity and layer 0"
    );
    // Sorted group order: obj_a's two rings first, then obj_b's two rings.
    let obj_a_expected_bbox = (9.0, 9.0, 11.0, 11.0);
    let obj_b_far_expected_bbox = (far_x - 1.0, 9.0, far_x + 1.0, 11.0);
    let obj_a_rings = &far_skirts[0..2];
    let obj_b_rings = &far_skirts[2..4];
    for (index, ring) in obj_a_rings.iter().enumerate() {
        assert_ring_matches(
            path_bbox(ring),
            expected_rings(obj_a_expected_bbox)[index],
            &format!("far obj_a ring {index}"),
        );
    }
    for (index, ring) in obj_b_rings.iter().enumerate() {
        assert_ring_matches(
            path_bbox(ring),
            expected_rings(obj_b_far_expected_bbox)[index],
            &format!("far obj_b ring {index}"),
        );
    }
    for ring in &far_skirts {
        let bbox = path_bbox(ring);
        assert!(
            bbox.2 - bbox.0 < 15.0,
            "a per-object ring must be sized to its own object, not the combined bbox: {bbox:?}"
        );
    }
    // Deterministic order across repeated runs (INV-4).
    let (repeat_pushes, _) = run_live(&perobject_sb, &far_layers, &perobject_cfg);
    assert_eq!(
        push_fingerprint(&far_pushes),
        push_fingerprint(&repeat_pushes),
        "per-object grouping order must be deterministic"
    );

    // Within grouping offset: obj_b at x=15 → bbox gap = 3 mm < 7.6 mm → merge.
    let near_x = 15.0_f32;
    let near_layers = perobject_fixture(near_x);
    assert!(
        (near_x - 1.0) - (10.0 + 1.0) < 2.0 * grouping_offset,
        "fixture must place near objects inside the grouping offset"
    );
    let (near_pushes, _) = run_live(&perobject_sb, &near_layers, &perobject_cfg);
    let near_skirts = skirt_pushes(&near_pushes);
    assert_eq!(
        near_skirts.len(),
        2,
        "near objects merge into one group with exactly skirt_loops rings"
    );
    let merged_bbox = (9.0, 9.0, near_x + 1.0, 11.0);
    for (index, ring) in near_skirts.iter().enumerate() {
        assert_ring_matches(
            path_bbox(ring),
            expected_rings(merged_bbox)[index],
            &format!("merged ring {index}"),
        );
    }

    // Combined mode: exactly skirt_loops rings around the all-object bbox in
    // both the far and near layouts.
    let combined_cfg = config_with_pairs(
        2,
        3.0,
        1,
        0.0,
        0.4,
        &[("skirt_type", ConfigValue::String("combined".to_string()))],
    );
    let combined_sb = SkirtBrim::from_config(&combined_cfg).unwrap();
    let (combined_far_pushes, _) = run_live(&combined_sb, &far_layers, &combined_cfg);
    let combined_far = skirt_pushes(&combined_far_pushes);
    assert_eq!(combined_far.len(), 2, "combined emits skirt_loops rings");
    let combined_far_bbox = (9.0, 9.0, far_x + 1.0, 11.0);
    for (index, ring) in combined_far.iter().enumerate() {
        assert_ring_matches(
            path_bbox(ring),
            expected_rings(combined_far_bbox)[index],
            &format!("combined far ring {index}"),
        );
    }
    let (combined_near_pushes, _) = run_live(&combined_sb, &near_layers, &combined_cfg);
    let combined_near = skirt_pushes(&combined_near_pushes);
    assert_eq!(combined_near.len(), 2, "combined emits skirt_loops rings");
    for (index, ring) in combined_near.iter().enumerate() {
        assert_ring_matches(
            path_bbox(ring),
            expected_rings(merged_bbox)[index],
            &format!("combined near ring {index}"),
        );
    }
}

#[test]
fn skirt_at_correct_z() {
    let cfg = custom_config(1, 6.0, 1, 0.0, 0.4, true);
    let sb = SkirtBrim::from_config(&cfg).unwrap();
    let layers = vec![make_layer_with_entities(
        0,
        0.2,
        vec![make_entity_at(50.0, 50.0, 0.2)],
    )];
    let (pushes, _) = run_live(&sb, &layers, &cfg);

    let skirt_entity = pushes
        .iter()
        .find(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .expect("skirt entity should exist");

    for pt in &skirt_entity.1.points {
        assert!(
            (pt.z - 0.2).abs() < 0.001,
            "skirt point z={} should be 0.2",
            pt.z
        );
    }
}
