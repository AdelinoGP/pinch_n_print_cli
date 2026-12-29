#![allow(missing_docs)]

use std::collections::{BTreeSet, HashMap};

use skirt_brim::SkirtBrim;
use slicer_ir::{
    point_in_polygon_winding, ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole,
    LayerCollectionIR, Point2, Point3WithWidth, Polygon, PrintEntity, RegionKey,
};
use slicer_sdk::host::test_support::{install_log_capture, take_log_messages};
use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

const LINE_WIDTH: f32 = 0.4;
const WALL_WIDTH: f32 = 0.4;
const Z: f32 = 0.2;

fn base_config(brim_type: &str, brim_width: f32, skirt_loops: u32) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert("skirt_brim_enabled".to_string(), ConfigValue::Bool(true));
    fields.insert(
        "skirt_loops".to_string(),
        ConfigValue::Int(i64::from(skirt_loops)),
    );
    fields.insert("skirt_distance".to_string(), ConfigValue::Float(3.0));
    fields.insert("skirt_height".to_string(), ConfigValue::Int(1));
    fields.insert(
        "brim_width".to_string(),
        ConfigValue::Float(f64::from(brim_width)),
    );
    fields.insert("brim_object_gap".to_string(), ConfigValue::Float(0.0));
    fields.insert(
        "brim_type".to_string(),
        ConfigValue::String(brim_type.to_string()),
    );
    fields.insert("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0));
    fields.insert(
        "brim_ears_detection_length".to_string(),
        ConfigValue::Float(1.0),
    );
    fields.insert("min_skirt_length".to_string(), ConfigValue::Float(0.0));
    fields.insert(
        "line_width".to_string(),
        ConfigValue::Float(f64::from(LINE_WIDTH)),
    );
    ConfigView::from_map(fields)
}

fn region_config(brim_type: &str) -> ConfigView {
    ConfigView::from_map(HashMap::from([(
        "brim_type".to_string(),
        ConfigValue::String(brim_type.to_string()),
    )]))
}

fn region_key(object_id: &str, region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: object_id.to_string(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn make_loop_entity(
    entity_id: u64,
    object_id: &str,
    region_id: u64,
    role: ExtrusionRole,
    points: &[(f32, f32)],
) -> PrintEntity {
    let mut path_points: Vec<Point3WithWidth> = points
        .iter()
        .map(|&(x, y)| Point3WithWidth {
            x,
            y,
            z: Z,
            width: WALL_WIDTH,
            flow_factor: 1.0,
            ..Default::default()
        })
        .collect();
    if let (Some(first), Some(last)) = (path_points.first().copied(), path_points.last().copied()) {
        if (first.x - last.x).abs() > 1e-6 || (first.y - last.y).abs() > 1e-6 {
            path_points.push(first);
        }
    }
    print_entity(
        entity_id,
        role,
        path_points,
        region_key(object_id, region_id),
        0,
    )
}

/// Counter-clockwise square perimeter loop centred at `(cx, cy)`.
fn square_ccw(cx: f32, cy: f32, half: f32) -> Vec<(f32, f32)> {
    vec![
        (cx - half, cy - half),
        (cx + half, cy - half),
        (cx + half, cy + half),
        (cx - half, cy + half),
    ]
}

/// Clockwise square loop (a hole perimeter), centred at `(cx, cy)`.
fn square_cw(cx: f32, cy: f32, half: f32) -> Vec<(f32, f32)> {
    vec![
        (cx - half, cy + half),
        (cx + half, cy + half),
        (cx + half, cy - half),
        (cx - half, cy - half),
    ]
}

fn make_layer(entities: Vec<PrintEntity>) -> LayerCollectionIR {
    entities
        .into_iter()
        .fold(
            LayerCollectionFixtureBuilder::new()
                .global_layer_index(0)
                .z(Z),
            |b, e| b.add_entity(e),
        )
        .build()
}

fn run_live(
    sb: &SkirtBrim,
    layers: &[LayerCollectionIR],
    cfg: &ConfigView,
) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    output.entity_pushes().to_vec()
}

fn run_live_with_region_configs(
    sb: &SkirtBrim,
    layers: &[LayerCollectionIR],
    cfg: &ConfigView,
    region_configs: HashMap<RegionKey, ConfigView>,
) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    let views: Vec<_> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new()
        .with_region_config_resolver(move |key| region_configs.get(key).cloned());
    sb.run_finalization(&views, &mut output, cfg)
        .expect("run_finalization must succeed");
    output.entity_pushes().to_vec()
}

fn holed_object_entities(cx: f32, cy: f32) -> Vec<PrintEntity> {
    vec![
        make_loop_entity(
            1,
            "holed",
            1,
            ExtrusionRole::OuterWall,
            &square_ccw(cx, cy, 10.0),
        ),
        make_loop_entity(
            2,
            "holed",
            2,
            ExtrusionRole::OuterWall,
            &square_cw(cx, cy, 3.0),
        ),
    ]
}

fn brim_pushes(
    pushes: &[(u32, ExtrusionPath3D, RegionKey)],
) -> Vec<&(u32, ExtrusionPath3D, RegionKey)> {
    pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .collect()
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct LoopKey(Vec<(u32, u32)>);

fn loop_key(path: &ExtrusionPath3D) -> LoopKey {
    LoopKey(
        path.points
            .iter()
            .map(|p| (p.x.to_bits(), p.y.to_bits()))
            .collect(),
    )
}

fn loop_set(pushes: &[(u32, ExtrusionPath3D, RegionKey)]) -> BTreeSet<LoopKey> {
    brim_pushes(pushes)
        .into_iter()
        .map(|(_, path, _)| loop_key(path))
        .collect()
}

/// Step 1 / DIV-2: a holed square derives one contour plus one hole, and an
/// object with no outer-wall loop yields an empty contour plus a diagnostic.
#[test]
fn contour_derivation() {
    install_log_capture();

    let cfg = base_config("inner_only", 2.0, 0);
    let sb = SkirtBrim::from_config(&cfg).expect("config valid");
    let mut entities = holed_object_entities(20.0, 20.0);
    // Object with only a sparse-infill loop: no outer-wall loop at all.
    entities.push(make_loop_entity(
        3,
        "no_wall",
        1,
        ExtrusionRole::SparseInfill,
        &square_ccw(50.0, 20.0, 3.0),
    ));
    let layers = vec![make_layer(entities)];
    let pushes = run_live(&sb, &layers, &cfg);

    let brims = brim_pushes(&pushes);
    assert!(!brims.is_empty(), "the holed object must emit inner brim");
    for (_, path, key) in &brims {
        assert_eq!(key.object_id, "holed");
        for p in &path.points {
            // Slice hole boundary is the wall centerline (half 3.0) shrunk by
            // half the outer-wall width (0.2).
            assert!(
                (p.x - 20.0).abs() <= 2.8 + 1e-3 && (p.y - 20.0).abs() <= 2.8 + 1e-3,
                "inner brim point ({}, {}) escaped the derived hole",
                p.x,
                p.y
            );
        }
    }
    assert!(
        pushes.iter().all(|(_, _, key)| key.object_id != "no_wall"),
        "object with no outer-wall loop must emit nothing"
    );
    let logs = take_log_messages();
    assert!(
        logs.iter()
            .any(|(_, message)| message.contains("no_wall") && message.contains("outer-wall")),
        "missing DIV-2 diagnostic; logs: {logs:?}"
    );
}

#[test]
fn no_brim_emits_no_brim_entities() {
    let layers = vec![make_layer(vec![make_loop_entity(
        1,
        "obj1",
        1,
        ExtrusionRole::OuterWall,
        &square_ccw(20.0, 20.0, 5.0),
    )])];

    let auto_cfg = base_config("auto_brim", 5.0, 2);
    let auto_sb = SkirtBrim::from_config(&auto_cfg).expect("config valid");
    let auto_pushes = run_live(&auto_sb, &layers, &auto_cfg);
    let baseline_brims = brim_pushes(&auto_pushes).len();
    let baseline_skirts = auto_pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .count();
    assert!(baseline_brims > 0, "control: auto_brim must emit brim");
    assert!(baseline_skirts > 0, "control: skirt must be emitted");

    let cfg = base_config("no_brim", 5.0, 2);
    let sb = SkirtBrim::from_config(&cfg).expect("config valid");
    let pushes = run_live(&sb, &layers, &cfg);
    assert_eq!(
        brim_pushes(&pushes).len(),
        0,
        "no_brim must emit zero Brim-role entities"
    );
    let skirts = pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Skirt)
        .count();
    assert_eq!(
        skirts, baseline_skirts,
        "no_brim must not change the skirt entity count"
    );
}

#[test]
fn inner_only_emits_only_hole_brim() {
    let layers = vec![make_layer(holed_object_entities(20.0, 20.0))];

    let inner_cfg = base_config("inner_only", 2.0, 0);
    let inner_sb = SkirtBrim::from_config(&inner_cfg).expect("config valid");
    let inner_pushes = run_live(&inner_sb, &layers, &inner_cfg);
    let inner_brims = brim_pushes(&inner_pushes);
    assert!(
        !inner_brims.is_empty(),
        "inner_only must emit brim inside the hole"
    );
    for (_, path, _) in &inner_brims {
        for p in &path.points {
            let dx = (p.x - 20.0).abs();
            let dy = (p.y - 20.0).abs();
            assert!(
                dx <= 2.8 + 1e-3 && dy <= 2.8 + 1e-3,
                "inner_only point ({}, {}) lies outside the hole cavity",
                p.x,
                p.y
            );
        }
    }

    let outer_cfg = base_config("outer_only", 2.0, 0);
    let outer_sb = SkirtBrim::from_config(&outer_cfg).expect("config valid");
    let outer_pushes = run_live(&outer_sb, &layers, &outer_cfg);
    let outer_brims = brim_pushes(&outer_pushes);
    assert!(
        !outer_brims.is_empty(),
        "outer_only must emit brim outside the contour"
    );
    for (_, path, _) in &outer_brims {
        for p in &path.points {
            let dx = (p.x - 20.0).abs();
            let dy = (p.y - 20.0).abs();
            assert!(
                dx.max(dy) > 10.0 + 1e-3,
                "outer_only point ({}, {}) lies inside the object contour",
                p.x,
                p.y
            );
            assert!(
                !(dx < 3.0 && dy < 3.0),
                "outer_only point ({}, {}) entered the hole",
                p.x,
                p.y
            );
        }
    }
}

#[test]
fn outer_and_inner_is_the_union_of_both() {
    let layers = vec![make_layer(holed_object_entities(20.0, 20.0))];

    let run = |mode: &str| {
        let cfg = base_config(mode, 2.0, 0);
        let sb = SkirtBrim::from_config(&cfg).expect("config valid");
        run_live(&sb, &layers, &cfg)
    };
    let outer = run("outer_only");
    let inner = run("inner_only");
    let both = run("outer_and_inner");

    let outer_set = loop_set(&outer);
    let inner_set = loop_set(&inner);
    let both_set = loop_set(&both);
    let expected_union: BTreeSet<LoopKey> = outer_set.union(&inner_set).cloned().collect();

    assert!(!outer_set.is_empty());
    assert!(!inner_set.is_empty());
    assert_eq!(
        both_set, expected_union,
        "outer_and_inner must be exactly the union of outer_only and inner_only"
    );
    assert!(
        both_set.len() > outer_set.len() && both_set.len() > inner_set.len(),
        "outer_and_inner must emit strictly more loops than either mode alone"
    );
}

#[test]
fn brim_type_is_resolved_per_object() {
    let outer_entity = make_loop_entity(
        1,
        "obj_outer",
        1,
        ExtrusionRole::OuterWall,
        &square_ccw(20.0, 20.0, 5.0),
    );
    let no_brim_entity = make_loop_entity(
        2,
        "obj_no_brim",
        1,
        ExtrusionRole::OuterWall,
        &square_ccw(50.0, 20.0, 5.0),
    );
    let outer_key = outer_entity.region_key.clone();
    let no_brim_key = no_brim_entity.region_key.clone();
    let layers = vec![make_layer(vec![outer_entity, no_brim_entity])];

    // Global fallback is no_brim; only obj_outer's per-object view overrides it.
    let cfg = base_config("no_brim", 2.0, 0);
    let sb = SkirtBrim::from_config(&cfg).expect("config valid");
    let overrides = HashMap::from([
        (outer_key, region_config("outer_only")),
        (no_brim_key, region_config("no_brim")),
    ]);
    let pushes = run_live_with_region_configs(&sb, &layers, &cfg, overrides);

    let brims = brim_pushes(&pushes);
    assert!(
        !brims.is_empty(),
        "obj_outer's per-object outer_only must emit brim"
    );
    for (_, path, key) in &brims {
        assert_eq!(
            key.object_id, "obj_outer",
            "only obj_outer may receive brim entities"
        );
        assert_eq!(path.role, ExtrusionRole::Brim);
    }
    assert!(
        pushes
            .iter()
            .all(|(_, _, key)| key.object_id != "obj_no_brim" && key.object_id != "brim"),
        "no_brim object and literal 'brim' must receive no entities"
    );
}

#[test]
fn brim_follows_concave_contour_not_bounding_box() {
    let l_points = [
        (10.0, 10.0),
        (20.0, 10.0),
        (20.0, 14.0),
        (14.0, 14.0),
        (14.0, 20.0),
        (10.0, 20.0),
    ];
    let l_contour = Polygon {
        points: l_points
            .iter()
            .map(|&(x, y)| Point2::from_mm(x, y))
            .collect(),
    };
    let l_expoly = ExPolygon {
        contour: l_contour,
        holes: Vec::new(),
    };
    let cfg = base_config("outer_only", 2.0, 0);
    let sb = SkirtBrim::from_config(&cfg).expect("config valid");
    let layers = vec![make_layer(vec![make_loop_entity(
        1,
        "l_shape",
        1,
        ExtrusionRole::OuterWall,
        &l_points,
    )])];
    let pushes = run_live(&sb, &layers, &cfg);
    let brims = brim_pushes(&pushes);
    assert!(!brims.is_empty(), "L-shape outer_only must emit brim");

    let mut inside_bbox_outside_contour = 0usize;
    for (_, path, _) in &brims {
        for p in &path.points {
            let inside_bbox = p.x > 10.05 && p.x < 19.95 && p.y > 10.05 && p.y < 19.95;
            let inside_object =
                point_in_polygon_winding(&l_expoly, f64::from(p.x), f64::from(p.y), 0.0);
            if inside_bbox && !inside_object {
                inside_bbox_outside_contour += 1;
            }
        }
    }
    assert!(
        inside_bbox_outside_contour > 0,
        "contour brim must follow the L's concave notch; a bbox rectangle could not"
    );
}

#[test]
fn auto_brim_matches_outer_only_and_is_the_default() {
    let layers = vec![make_layer(vec![make_loop_entity(
        1,
        "obj1",
        1,
        ExtrusionRole::OuterWall,
        &square_ccw(20.0, 20.0, 5.0),
    )])];
    let run = |mode: &str| {
        let cfg = base_config(mode, 2.0, 0);
        let sb = SkirtBrim::from_config(&cfg).expect("config valid");
        run_live(&sb, &layers, &cfg)
    };
    let auto = run("auto_brim");
    let outer = run("outer_only");
    assert_eq!(loop_set(&auto), loop_set(&outer));
    assert!(!render_entities(&auto).is_empty());

    let default_cfg = ConfigView::from_map(HashMap::from([
        ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
        ("skirt_loops".to_string(), ConfigValue::Int(0)),
        ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
        ("skirt_height".to_string(), ConfigValue::Int(1)),
        ("brim_width".to_string(), ConfigValue::Float(2.0)),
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
    ]));
    let default_sb = SkirtBrim::from_config(&default_cfg).expect("config valid");
    assert_eq!(default_sb.brim_type(), "auto_brim");
    assert_eq!(default_sb.brim_object_gap(), 0.0);
}

fn render_entities(pushes: &[(u32, ExtrusionPath3D, RegionKey)]) -> Vec<String> {
    pushes
        .iter()
        .map(|(_, path, _)| format!("{:?}", loop_key(path)))
        .collect()
}

fn from_config_err(cfg: &ConfigView) -> slicer_sdk::error::ModuleError {
    match SkirtBrim::from_config(cfg) {
        Ok(_) => panic!("from_config must reject this config"),
        Err(error) => error,
    }
}

#[test]
fn unknown_brim_type_is_rejected() {
    let cfg = base_config("gyroid", 5.0, 0);
    let err = from_config_err(&cfg);
    assert!(err.fatal, "invalid brim_type must be fatal");
    assert!(
        err.message.contains("brim_type"),
        "error must name the key: {}",
        err.message
    );
    assert!(
        err.message.contains("gyroid"),
        "error must name the offending value: {}",
        err.message
    );
}

#[test]
fn painted_is_rejected_by_name_and_brim_ears_is_accepted() {
    // Packet `orca-feature-gaps_07` ships `brim_ears` as a live generator.
    let ears_cfg = base_config("brim_ears", 5.0, 0);
    let ears_sb = SkirtBrim::from_config(&ears_cfg)
        .expect("brim_ears is shipped by packet orca-feature-gaps_07_brim-ears");
    assert_eq!(ears_sb.brim_type(), "brim_ears");

    let painted_cfg = base_config("painted", 5.0, 0);
    let painted_err = from_config_err(&painted_cfg);
    assert!(painted_err.message.contains("painted"));
    assert!(
        painted_err.message.contains("paint carrier"),
        "painted rejection must name the missing carrier: {}",
        painted_err.message
    );
}
