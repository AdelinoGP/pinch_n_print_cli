//! Packet 04 acceptance tests: wipe-tower wall shapes (`rectangle` / `cone` /
//! `rib`), rib width/extension/taper/fillet, footprint rotation, and belt
//! clipping.
//!
//! Oracles: `WipeTower2::generate_support_cone_wall`,
//! `WipeTower2::get_wipe_tower_cone_base`, `WipeTower2::generate_rib_polygon`,
//! `WipeTower2::generate_support_rib_wall`, `rounding_polygon`,
//! `GCode.cpp::WipeTowerIntegration::transform_wt_pt`, and the packet-04
//! acceptance criteria in `docs/spec_packets/orca-feature-gaps_04_wipe-tower-geometry-keys/packet.spec.md`.

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey, ToolChange,
};
use slicer_sdk::test_prelude::print_entity;
use slicer_sdk::traits::{
    FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};
use wipe_tower::WipeTower;

fn printable_area() -> ConfigValue {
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

fn base_map() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(true)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        ("prime_tower_width".to_string(), ConfigValue::Float(60.0)),
        ("prime_volume".to_string(), ConfigValue::Float(45.0)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        ("retract_length".to_string(), ConfigValue::Float(2.0)),
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        ("printable_area".to_string(), printable_area()),
        // Wall shape tests inspect closed rings; gap-corridor opening is a
        // packet-20 behavior covered in `wipe_tower_body_tdd.rs`.
        (
            "prime_tower_skip_points".to_string(),
            ConfigValue::Bool(false),
        ),
    ])
}

fn config_with(extras: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map = base_map();
    for (key, value) in extras {
        map.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(map)
}

fn tower_for(extras: &[(&str, ConfigValue)]) -> (WipeTower, ConfigView) {
    let config = config_with(extras);
    let tower = WipeTower::from_config(&config).expect("fixture config must be valid");
    (tower, config)
}

fn make_layer(layer_index: u32, z: f32, tool_changes: Vec<ToolChange>) -> LayerCollectionIR {
    let entity: PrintEntity = print_entity(
        u64::from(layer_index) * 10 + 1,
        ExtrusionRole::OuterWall,
        vec![Point3WithWidth {
            x: 5.0,
            y: 5.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        }],
        RegionKey {
            global_layer_index: layer_index,
            object_id: "part".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        0,
    );
    let mut layer = LayerCollectionIR {
        global_layer_index: layer_index,
        z,
        ordered_entities: vec![entity],
        tool_changes,
        ..Default::default()
    };
    if layer.tool_changes.is_empty() {
        layer.tool_changes = vec![ToolChange {
            after_entity_index: 0,
            from_tool: 0,
            to_tool: 1,
        }];
    }
    layer
}

#[derive(Debug, Clone)]
struct BodyPush {
    layer: u32,
    path: ExtrusionPath3D,
}

#[derive(Debug, Clone)]
struct PurgeInsert {
    path: ExtrusionPath3D,
}

fn run_finalization(
    tower: &WipeTower,
    config: &ConfigView,
    layers: &[LayerCollectionIR],
) -> (Vec<BodyPush>, Vec<PurgeInsert>) {
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    tower
        .run_finalization(&views, &mut output, config)
        .expect("run_finalization must succeed");
    let body: Vec<BodyPush> = output
        .priority_pushes()
        .filter(|(_, path, ..)| matches!(path.role, ExtrusionRole::WipeTower))
        .map(|(layer, path, ..)| BodyPush {
            layer,
            path: path.clone(),
        })
        .collect();
    let purges: Vec<PurgeInsert> = output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt { path, .. }
                if matches!(path.role, ExtrusionRole::WipeTower)
                    || matches!(path.role, ExtrusionRole::Ironing) =>
            {
                Some(PurgeInsert { path: path.clone() })
            }
            _ => None,
        })
        .collect();
    (body, purges)
}

/// The wall path is the second non-grid body path for a layer: inner
/// perimeter (5 points) -> grid lines (2 points) -> wall -> brim loops.
fn wall_path_for_layer(body: &[BodyPush], layer: u32) -> ExtrusionPath3D {
    let non_grid: Vec<&ExtrusionPath3D> = body
        .iter()
        .filter(|push| push.layer == layer && push.path.points.len() != 2)
        .map(|push| &push.path)
        .collect();
    assert!(
        non_grid.len() >= 2,
        "layer {layer} must carry an inner perimeter and a wall path, got {}",
        non_grid.len()
    );
    non_grid[1].clone()
}

fn plan_layer_depths(tower: &WipeTower, layers: &[LayerCollectionIR]) -> Vec<f32> {
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    tower
        .plan_tower_depths(&views)
        .expect("plan_tower_depths must succeed")
        .layer_depths
}

fn points_close(actual: (f32, f32), expected: (f32, f32), tol: f32) -> bool {
    (actual.0 - expected.0).abs() <= tol && (actual.1 - expected.1).abs() <= tol
}

fn assert_corner_ring(path: &ExtrusionPath3D, x: f32, y: f32, w: f32, d: f32) {
    let expected = [(x, y), (x + w, y), (x + w, y + d), (x, y + d), (x, y)];
    assert_eq!(
        path.points.len(),
        expected.len(),
        "rectangle ring must be the 4 corners plus the closing repeat"
    );
    for (index, (point, want)) in path.points.iter().zip(expected.iter()).enumerate() {
        assert!(
            points_close((point.x, point.y), *want, 1e-3),
            "corner {index}: expected ({}, {}), got ({}, {})",
            want.0,
            want.1,
            point.x,
            point.y
        );
    }
}

/// AC-2: `wipe_tower_wall_type = "rectangle"` emits one closed WipeTower loop
/// matching the four footprint corners plus closing repeat; `fillet_wall`
/// true/false is vertex-identical (rectangle never rounds,
/// `generate_support_rib_wall`'s rib-only branch).
#[test]
fn ac2_rectangle_wall_emits_closed_footprint_ring_without_fillet() {
    let layers = vec![make_layer(0, 0.2, vec![])];
    let mut surfaces = Vec::new();
    for fillet in [true, false] {
        let (tower, config) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("rectangle".to_string()),
            ),
            ("wipe_tower_fillet_wall", ConfigValue::Bool(fillet)),
        ]);
        let depths = plan_layer_depths(&tower, &layers);
        let expected_depth = depths[0];
        // Wipe rows: 45 mm^3 at 4.8 mm^3/row -> 10 rows x 0.6 pitch = 6.0 mm.
        // Packet 67 reserves the canonical ramming depth (default SEMM
        // parameters at 60 mm x 0.4 mm x 0.2 mm): 4 rows * 0.48 = 1.92 mm, so
        // the planned layer depth is 6.0 + 1.92 = 7.92 mm.
        assert!(
            (expected_depth - 7.92).abs() < 1e-3,
            "fixture hand check: 6.0 wipe + 1.92 ramming = 7.92 mm planned depth"
        );
        let (body, _) = run_finalization(&tower, &config, &layers);
        let wall = wall_path_for_layer(&body, 0);
        assert_corner_ring(&wall, 10.0, 10.0, 60.0, expected_depth);
        surfaces.push(wall);
    }
    assert_eq!(
        surfaces[0].points.len(),
        surfaces[1].points.len(),
        "rectangle fillet=true and false must have the same vertex count"
    );
    for (a, b) in surfaces[0].points.iter().zip(&surfaces[1].points) {
        assert_eq!(
            (a.x, a.y),
            (b.x, b.y),
            "rectangle fillet=true and false must be vertex-identical"
        );
    }
}

/// AC-3: cone wall emits two symmetric 40-segment arcs (41 points each along
/// trending top ru->lu and mirrored bottom ld->rd) when
/// `r = tan(angle/2) * (tower_top_z - z) > 0.5 * d + 0.01`; 60 deg gives a
/// larger radius than 30 deg; angle 0 and z == tower_top_z degenerate to the
/// rectangle ring.
#[test]
fn ac3_cone_wall_emits_two_symmetric_40_segment_arcs() {
    let layers_with_top = vec![make_layer(0, 0.2, vec![]), make_layer(1, 50.0, vec![])];

    let run_cone = |angle: f64, layers: &[LayerCollectionIR]| -> ExtrusionPath3D {
        let (tower, config) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("cone".to_string()),
            ),
            ("wipe_tower_cone_angle", ConfigValue::Float(angle)),
            // Room for the cone's y extent on the 250 mm bed.
            ("wipe_tower_y", ConfigValue::Float(40.0)),
        ]);
        let (body, _) = run_finalization(&tower, &config, layers);
        wall_path_for_layer(&body, 0)
    };

    let wall_60 = run_cone(60.0, &layers_with_top);
    let wall_30 = run_cone(30.0, &layers_with_top);

    // Hand formula: planned depth d = 6.0 wipe rows + 1.92 packet-67 ramming
    // reservation = 7.92 mm; tower at (10, 40), top = 50.0, z = 0.2, so the
    // cone centre is (10 + 60/2, 40 + d/2) = (40.0, 43.96).
    let d = 7.92_f32;
    let center = (40.0_f32, 43.96_f32);
    let r = |angle_deg: f32| (angle_deg / 2.0).to_radians().tan() * (50.0 - 0.2);
    for (wall, angle) in [(&wall_60, 60.0_f32), (&wall_30, 30.0_f32)] {
        assert!(
            r(angle) > 0.5 * d + 0.01,
            "fixture precondition: cone radius {} must exceed half depth + 0.01",
            r(angle)
        );
        assert_eq!(
            wall.points.len(),
            87,
            "angle {angle}: ru + 41 top arc + lu + ld + 41 mirrored arc + rd + closing repeat"
        );
        let first = wall.points.first().expect("non-empty wall");
        let last = wall.points.last().expect("non-empty wall");
        assert_eq!(
            (first.x, first.y),
            (last.x, last.y),
            "cone ring must be closed"
        );
        let max_y = wall
            .points
            .iter()
            .map(|point| point.y)
            .fold(f32::NEG_INFINITY, f32::max);
        let min_y = wall
            .points
            .iter()
            .map(|point| point.y)
            .fold(f32::INFINITY, f32::min);
        assert!(
            (max_y - (center.1 + r(angle))).abs() < 1e-2,
            "angle {angle}: arc apex max y must be center.y + r = {}, got {max_y}",
            center.1 + r(angle)
        );
        assert!(
            (min_y - (center.1 - r(angle))).abs() < 1e-2,
            "angle {angle}: mirrored arc apex min y must be center.y - r = {}, got {min_y}",
            center.1 - r(angle)
        );
        // Symmetry across y = center.y: every vertex has a mirrored partner.
        for point in &wall.points {
            let mirror = (point.x, 2.0 * center.1 - point.y);
            assert!(
                wall.points
                    .iter()
                    .any(|other| points_close((other.x, other.y), mirror, 1e-2)),
                "angle {angle}: vertex ({}, {}) lacks its mirror across y = {}",
                point.x,
                point.y,
                center.1
            );
        }
    }
    let max_y_60 = wall_60
        .points
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    let max_y_30 = wall_30
        .points
        .iter()
        .map(|point| point.y)
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(
        max_y_60 > max_y_30 + 1.0,
        "60 deg cone wall must be wider than 30 deg: {max_y_60} vs {max_y_30}"
    );

    // angle 0 degenerates to the rectangle ring.
    let wall_zero = run_cone(0.0, &layers_with_top);
    assert_corner_ring(&wall_zero, 10.0, 40.0, 60.0, d);

    // z == tower_top_z (single-layer tower) also degenerates to the rectangle.
    let single_top = vec![make_layer(0, 0.2, vec![])];
    let wall_top = run_cone(60.0, &single_top);
    assert_corner_ring(&wall_top, 10.0, 40.0, 60.0, d);
}

/// AC-4: rib arm half-width scales with `wipe_tower_rib_width` below the clamp
/// and clamps to `min(d, w) / 2` total width so arms stay attached.
#[test]
fn ac4_rib_width_scales_and_clamps_to_half_min_side() {
    let half_width_for = |rib_width: f64| -> f32 {
        let (tower, _) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("rib".to_string()),
            ),
            ("wipe_tower_rib_width", ConfigValue::Float(rib_width)),
            ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
        ]);
        let wall = tower.wall_loop(0.0, 60.0, 60.0);
        let p1 = (10.0_f32, 10.0_f32);
        wall.iter()
            .filter(|&&(x, y)| (x - p1.0).hypot(y - p1.1) <= 20.0)
            .map(|&(x, y)| ((y - p1.1) - (x - p1.0)).abs() / 2.0_f32.sqrt())
            .fold(0.0_f32, f32::max)
    };
    let half_8 = half_width_for(8.0);
    let half_16 = half_width_for(16.0);
    let half_200 = half_width_for(200.0);
    assert!(
        (half_8 - 4.0).abs() < 1e-2,
        "rib_width 8 -> half-width 4.0 mm, got {half_8}"
    );
    assert!(
        (half_16 - 8.0).abs() < 1e-2,
        "rib_width 16 -> half-width 8.0 mm, got {half_16}"
    );
    assert!(
        (half_16 - 2.0 * half_8).abs() < 1e-2,
        "16 mm arms must be exactly 2x the 8 mm arms: {half_16} vs {half_8}"
    );
    assert!(
        (half_200 - 15.0).abs() < 1e-2,
        "rib_width 200 clamps to min(60, 60) / 2 = 30 mm total -> 15 mm half-width, got {half_200}"
    );
    // Arms stay attached: the footprint centre and every box corner still lie
    // on or inside the rib ring with the oversized width.
    let (tower, _) = tower_for(&[
        (
            "wipe_tower_wall_type",
            ConfigValue::String("rib".to_string()),
        ),
        ("wipe_tower_rib_width", ConfigValue::Float(200.0)),
        ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
    ]);
    let wall = tower.wall_loop(0.0, 60.0, 60.0);
    for point in [
        (40.0_f32, 40.0_f32),
        (10.0, 10.0),
        (70.0, 10.0),
        (70.0, 70.0),
        (10.0, 70.0),
    ] {
        assert!(
            point_in_polygon(point.0, point.1, &wall),
            "oversized rib wall must stay attached to the footprint; point {point:?} fell outside"
        );
    }
}

/// AC-5: `wipe_tower_extra_rib_length` extends the diagonal arms beyond the
/// footprint by `(rib_length - diagonal) / 2`, tapered by
/// `abs(tower_top_z - z) / tower_top_z`; a negative value re-clamps to the
/// diagonal (identical to 0.0).
#[test]
fn ac5_extra_rib_length_extends_and_tapers_and_negative_clamps() {
    let arm_extension = |extra: f64, z: f32, top: f32| -> f32 {
        let (tower, _) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("rib".to_string()),
            ),
            ("wipe_tower_extra_rib_length", ConfigValue::Float(extra)),
            ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
        ]);
        let wall = tower.wall_loop(z, 60.0, top);
        let p1 = (10.0_f32, 10.0_f32);
        let u = std::f32::consts::FRAC_1_SQRT_2;
        wall.iter()
            .map(|&(x, y)| (x - p1.0) * u + (y - p1.1) * u)
            .fold(f32::INFINITY, f32::min)
    };
    let ext_20 = arm_extension(20.0, 0.0, 60.0);
    let ext_20_half = arm_extension(20.0, 30.0, 60.0);
    let ext_20_top = arm_extension(20.0, 60.0, 60.0);
    let ext_0 = arm_extension(0.0, 0.0, 60.0);
    let ext_neg = arm_extension(-50.0, 0.0, 60.0);
    assert!(
        (ext_20 - -10.0).abs() < 1e-2,
        "extra 20 mm -> 10 mm extension past each diagonal end at full taper, got {ext_20}"
    );
    assert!(
        (ext_20_half - -5.0).abs() < 1e-2,
        "at mid-height the 10 mm extension must taper linearly to 5 mm, got {ext_20_half}"
    );
    assert!(
        (ext_20_top - 0.0).abs() < 1e-2,
        "at z == tower_top_z the extension must vanish, got {ext_20_top}"
    );
    assert!(
        (ext_0 - 0.0).abs() < 1e-2,
        "extra 0 leaves the arms at the diagonal, got {ext_0}"
    );
    assert!(
        (ext_neg - ext_0).abs() < 1e-4,
        "negative extra_rib_length re-clamps to diagonal: -50 gave {ext_neg}, 0 gave {ext_0}"
    );
    // Exact ring identity between 0.0 and -50.0.
    let (tower_zero, _) = tower_for(&[
        (
            "wipe_tower_wall_type",
            ConfigValue::String("rib".to_string()),
        ),
        ("wipe_tower_extra_rib_length", ConfigValue::Float(0.0)),
        ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
    ]);
    let (tower_neg, _) = tower_for(&[
        (
            "wipe_tower_wall_type",
            ConfigValue::String("rib".to_string()),
        ),
        ("wipe_tower_extra_rib_length", ConfigValue::Float(-50.0)),
        ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
    ]);
    assert_eq!(
        tower_zero.wall_loop(0.0, 60.0, 60.0),
        tower_neg.wall_loop(0.0, 60.0, 60.0),
        "-50 extra length must produce the exact same ring as 0"
    );
}

/// AC-6: rib-only fillet rounds junctions with `abs(cosangle) < cos(30°)`
/// using radius `min(2.0, ab_len / 2.1, bc_len / 2.1)`, strictly increasing
/// vertex count; cone/rectangle ignore the flag.
#[test]
fn ac6_fillet_rounds_rib_junctions_only() {
    let rib_wall = |fillet: bool| {
        let (tower, _) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("rib".to_string()),
            ),
            ("wipe_tower_rib_width", ConfigValue::Float(8.0)),
            ("wipe_tower_fillet_wall", ConfigValue::Bool(fillet)),
        ]);
        tower.wall_loop(0.0, 60.0, 60.0)
    };
    let sharp = rib_wall(false);
    let rounded = rib_wall(true);
    assert!(
        rounded.len() > sharp.len(),
        "fillet=true must strictly increase rib ring vertex count: {} vs {}",
        rounded.len(),
        sharp.len()
    );
    // Every sharp ring vertex with a qualifying turn gains 20 arc points.
    let mut qualified = 0usize;
    for i in 0..sharp.len() {
        let a = sharp[(i + sharp.len() - 1) % sharp.len()];
        let b = sharp[i];
        let c = sharp[(i + 1) % sharp.len()];
        let ab_len = (b.0 - a.0).hypot(b.1 - a.1);
        let bc_len = (c.0 - b.0).hypot(c.1 - b.1);
        if ab_len <= 1e-6 || bc_len <= 1e-6 {
            continue;
        }
        let ab = ((b.0 - a.0) / ab_len, (b.1 - a.1) / ab_len);
        let bc = ((c.0 - b.0) / bc_len, (c.1 - b.1) / bc_len);
        let cosangle = (ab.0 * bc.0 + ab.1 * bc.1).clamp(-1.0, 1.0);
        if cosangle.abs() < 30.0_f32.to_radians().cos().abs() {
            qualified += 1;
        }
    }
    assert!(
        qualified > 0,
        "fixture must have at least one qualifying rib junction"
    );
    assert!(
        rounded.len() > sharp.len() + qualified,
        "qualifying junctions ({qualified}) must add arc points beyond the sharp ring: rounded {} vs sharp {}",
        rounded.len(),
        sharp.len()
    );

    // Cone wall ignores fillet_wall (rib-only branch).
    let cone = |fillet: bool| {
        let (tower, _) = tower_for(&[
            (
                "wipe_tower_wall_type",
                ConfigValue::String("cone".to_string()),
            ),
            ("wipe_tower_fillet_wall", ConfigValue::Bool(fillet)),
        ]);
        tower.wall_loop(0.2, 6.0, 50.0)
    };
    assert_eq!(
        cone(false),
        cone(true),
        "cone wall must be identical with fillet true/false"
    );
}

/// AC-7: `wipe_tower_rotation_angle = 45.0` maps every emitted tower point
/// (wall, travel, ramming, scan lines, ironing, brim) through
/// `origin + R(45°) · (p - origin)` with identical point count; `0.0` is
/// bit-identical to the pre-rotation output.
#[test]
fn ac7_rotation_transforms_every_emitted_point_about_tower_origin() {
    let layers = vec![make_layer(0, 0.2, vec![])];
    let run = |rotation: Option<f64>| {
        let mut extras: Vec<(&str, ConfigValue)> = vec![
            (
                "wipe_tower_wall_type",
                ConfigValue::String("rib".to_string()),
            ),
            ("enable_tower_interface_features", ConfigValue::Bool(true)),
            ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
            (
                "filament_tower_interface_pre_extrusion_length",
                ConfigValue::List(vec![ConfigValue::Float(5.0)]),
            ),
            (
                "filament_tower_ironing_area",
                ConfigValue::List(vec![ConfigValue::Float(9.0)]),
            ),
        ];
        if let Some(angle) = rotation {
            extras.push(("wipe_tower_rotation_angle", ConfigValue::Float(angle)));
        }
        let (tower, config) = tower_for(&extras);
        run_finalization(&tower, &config, &layers)
    };
    let (body_0, purge_0) = run(None);
    let (body_explicit_zero, purge_explicit_zero) = run(Some(0.0));
    let (body_45, purge_45) = run(Some(45.0));

    // Bit-identical at 0.0 (explicit vs omitted default).
    assert_eq!(body_0.len(), body_explicit_zero.len());
    for (a, b) in body_0.iter().zip(&body_explicit_zero) {
        assert_eq!(a.path.points.len(), b.path.points.len());
        for (p, q) in a.path.points.iter().zip(&b.path.points) {
            assert_eq!(
                (p.x.to_bits(), p.y.to_bits(), p.z.to_bits()),
                (q.x.to_bits(), q.y.to_bits(), q.z.to_bits()),
                "rotation 0.0 must be bit-identical to pre-rotation output"
            );
        }
    }
    assert_eq!(purge_0.len(), purge_explicit_zero.len());
    for (a, b) in purge_0.iter().zip(&purge_explicit_zero) {
        for (p, q) in a.path.points.iter().zip(&b.path.points) {
            assert_eq!(
                (p.x.to_bits(), p.y.to_bits()),
                (q.x.to_bits(), q.y.to_bits()),
                "purge rotation 0.0 must be bit-identical"
            );
        }
    }

    // Identical point/path counts under 45 degrees.
    assert_eq!(body_0.len(), body_45.len(), "body path count unchanged");
    assert_eq!(purge_0.len(), purge_45.len(), "purge path count unchanged");
    let origin = (10.0_f32, 10.0_f32);
    let theta = 45.0_f32.to_radians();
    let (sin_t, cos_t) = theta.sin_cos();
    let expected = |x: f32, y: f32| -> (f32, f32) {
        let dx = x - origin.0;
        let dy = y - origin.1;
        (
            origin.0 + dx * cos_t - dy * sin_t,
            origin.1 + dx * sin_t + dy * cos_t,
        )
    };
    let all_pairs = body_0
        .iter()
        .zip(&body_45)
        .map(|(a, b)| (&a.path, &b.path))
        .chain(
            purge_0
                .iter()
                .zip(&purge_45)
                .map(|(a, b)| (&a.path, &b.path)),
        );
    let mut checked_points = 0usize;
    for (zero_path, rotated_path) in all_pairs {
        assert_eq!(
            zero_path.points.len(),
            rotated_path.points.len(),
            "rotated path must keep the same point count"
        );
        for (p, q) in zero_path.points.iter().zip(&rotated_path.points) {
            let (ex, ey) = expected(p.x, p.y);
            assert!(
                points_close((q.x, q.y), (ex, ey), 2e-2),
                "rotated point ({}, {}) expected ({ex}, {ey}) from ({}, {})",
                q.x,
                q.y,
                p.x,
                p.y
            );
            checked_points += 1;
        }
    }
    assert!(
        checked_points > 100,
        "fixture must exercise wall, travel, ramming, scan, ironing and brim points; got {checked_points}"
    );
    // Exercise every category explicitly: brim loop, wall, travel, ramming,
    // scan row, ironing row all present.
    assert!(body_45.iter().any(|push| push.path.points.len() == 5));
    assert!(purge_45
        .iter()
        .any(|insert| insert.path.points.iter().all(|p| p.flow_factor == 0.0)));
    assert!(purge_45.iter().any(|insert| insert.path.points.len() == 4));
    assert!(purge_45
        .iter()
        .any(|insert| matches!(insert.path.role, ExtrusionRole::Ironing)));
    assert!(purge_45.iter().any(
        |insert| matches!(insert.path.role, ExtrusionRole::WipeTower)
            && insert.path.points.len() == 2
            && insert.path.points.iter().all(|p| p.flow_factor > 0.0)
    ));
}

/// AC-N3: belt floor clipping covers wall vertices when
/// `belt_purge_tower_enabled = false`; `belt_purge_tower_enabled = true`
/// returns early with zero entities.
#[test]
fn ac_n3_belt_clips_wall_vertices_and_purge_tower_early_returns() {
    let belt_extras = [
        ("belt_printer", ConfigValue::Bool(true)),
        ("belt_slice_rotation", ConfigValue::String("x".into())),
        ("belt_slice_rotation_angle", ConfigValue::Float(45.0)),
        ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ("belt_z_shift", ConfigValue::Float(-10.1)),
        (
            "wipe_tower_wall_type",
            ConfigValue::String("rectangle".to_string()),
        ),
    ];
    let layers = vec![make_layer(0, 0.2, vec![])];

    let mut early_extras = belt_extras.to_vec();
    early_extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(true)));
    let (early_tower, early_cfg) = tower_for(&early_extras);
    let (early_body, early_purges) = run_finalization(&early_tower, &early_cfg, &layers);
    assert!(
        early_body.is_empty() && early_purges.is_empty(),
        "belt_purge_tower_enabled=true must emit zero entities"
    );

    let mut clipped_extras = belt_extras.to_vec();
    clipped_extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(false)));
    let (clipped_tower, clipped_cfg) = tower_for(&clipped_extras);
    let (body, purges) = run_finalization(&clipped_tower, &clipped_cfg, &layers);
    assert!(
        !body.is_empty() && !purges.is_empty(),
        "above-floor wall/purge geometry must survive clipping"
    );
    // Floor plane y = z + 10.1; layer z = 0.2 => above-floor y <= 10.3.
    let mut wall_max_y = f32::NEG_INFINITY;
    for path in body
        .iter()
        .map(|push| &push.path)
        .chain(purges.iter().map(|p| &p.path))
    {
        for point in &path.points {
            assert!(
                point.z + 1e-3 >= point.y - 10.1,
                "point ({}, {}, {}) below belt floor",
                point.x,
                point.y,
                point.z
            );
            assert!(
                point.y <= 10.3 + 1e-3,
                "clipped point y={} exceeds floor intersection 10.3",
                point.y
            );
        }
        wall_max_y = wall_max_y.max(
            path.points
                .iter()
                .map(|point| point.y)
                .fold(f32::NEG_INFINITY, f32::max),
        );
    }
    // The unclipped 60 mm rectangle top would reach y=16; clipped wall must be
    // truncated at the floor intersection.
    assert!(
        wall_max_y <= 10.3 + 1e-3,
        "unclipped wall would reach y=16.0; clipped max y is {wall_max_y}"
    );
    // The full-height-left wall vertex (10, 16) must be absent.
    assert!(
        body.iter()
            .flat_map(|push| &push.path.points)
            .all(|point| (point.x - 10.0).abs() > 1e-3 || (point.y - 16.0).abs() > 1e-3),
        "wall vertex (10, 16) lies below the belt floor and must be clipped"
    );
}

fn point_in_polygon(px: f32, py: f32, polygon: &[(f32, f32)]) -> bool {
    let n = polygon.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        let on_edge = {
            let cross = (xj - xi) * (py - yi) - (yj - yi) * (px - xi);
            let dot = (px - xi) * (xj - xi) + (py - yi) * (yj - yi);
            let len2 = (xj - xi) * (xj - xi) + (yj - yi) * (yj - yi);
            cross.abs() < 1e-3 && dot >= -1e-3 && dot <= len2 + 1e-3
        };
        if on_edge {
            return true;
        }
        if (yi > py) != (yj > py) {
            let x_at_y = (xj - xi) * (py - yi) / (yj - yi) + xi;
            if px < x_at_y {
                inside = !inside;
            }
        }
        j = i;
    }
    inside
}
