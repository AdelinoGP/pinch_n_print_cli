//! Unit and property verification for canonical organic [`TreeModelVolumes`] (AC-3).

use slicer_ir::slice_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::coords::mm_to_units;
use tree_support_planner::organic::settings::{
    OrganicConfig, OrganicMeshGroupSettings, OrganicTreeSettings,
};
use tree_support_planner::organic::volumes::{
    AvoidanceType, TreeModelVolumes, TreeModelVolumesConfig,
    SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS,
};

fn rect_expoly(min_x_mm: f32, min_y_mm: f32, max_x_mm: f32, max_y_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(min_x_mm, min_y_mm),
                Point2::from_mm(max_x_mm, min_y_mm),
                Point2::from_mm(max_x_mm, max_y_mm),
                Point2::from_mm(min_x_mm, max_y_mm),
            ],
        },
        holes: Vec::new(),
    }
}

fn contains_pt_mm(polys: &[ExPolygon], x_mm: f32, y_mm: f32) -> bool {
    let px = mm_to_units(x_mm) as f64;
    let py = mm_to_units(y_mm) as f64;
    let ring_contains = |pts: &[Point2]| -> bool {
        let n = pts.len();
        if n < 3 {
            return false;
        }
        let mut inside = false;
        let mut j = n - 1;
        for i in 0..n {
            let (ix, iy) = (pts[i].x as f64, pts[i].y as f64);
            let (jx, jy) = (pts[j].x as f64, pts[j].y as f64);
            if (iy > py) != (jy > py) {
                let x_hit = (jx - ix) * (py - iy) / (jy - iy) + ix;
                if px < x_hit {
                    inside = !inside;
                }
            }
            j = i;
        }
        inside
    };
    polys.iter().any(|ex| {
        ring_contains(&ex.contour.points) && !ex.holes.iter().any(|h| ring_contains(&h.points))
    })
}

fn total_area_mm2(polys: &[ExPolygon]) -> f64 {
    polys
        .iter()
        .map(slicer_core::polygon_ops::expolygon_area)
        .sum::<f64>()
        / 1e8
}

#[test]
fn ceil_radius_linear_below_1_5mm_and_exponential_above() {
    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        radius_0_units: mm_to_units(0.2),
        xy_min_distance_units: mm_to_units(0.2),
        xy_distance_units: mm_to_units(0.5),
        ..TreeModelVolumesConfig::default()
    });

    assert_eq!(volumes.ceil_radius(0, true), 0);
    assert_eq!(volumes.ceil_radius(0, false), mm_to_units(0.3));
    assert_eq!(volumes.ceil_radius_1arg(mm_to_units(0.2)), mm_to_units(0.2));

    // Canonical `TreeModelVolumes::ceilRadius` with `radius_0 = 0.2 mm`:
    // `initial_radius_delta = 1.3 mm`, `num_steps = ceil(1.3 / 1.5) = 1`, `stepsize = 1.3 mm`.
    // Every radius in (0.2, 1.5] mm rounds to 1.5 mm; the loop then advances one more step
    // to 2.8 mm, after which buckets grow exponentially by 1.5x (4.2 mm, 6.3 mm, ...).
    assert_eq!(
        volumes.ceil_radius_1arg(mm_to_units(0.2) + 1),
        mm_to_units(1.5)
    );
    assert_eq!(volumes.ceil_radius_1arg(mm_to_units(0.7)), mm_to_units(1.5));
    assert_eq!(
        volumes.ceil_radius_1arg(SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS),
        SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS
    );
    let exp_0 = volumes.ceil_radius_1arg(SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS + 1);
    assert_eq!(exp_0, mm_to_units(2.8));
    let exp_1 = volumes.ceil_radius_1arg(exp_0 + 1);
    let exp_2 = volumes.ceil_radius_1arg(exp_1 + 1);
    assert_eq!(exp_1, mm_to_units(4.2));
    assert_eq!(exp_2, mm_to_units(6.3));

    // `get_radius_next_ceil` is the inverse bound matching `ceil_radius`.
    let r = mm_to_units(0.7);
    let max_same = volumes.get_radius_next_ceil(r, false);
    assert_eq!(
        volumes.ceil_radius(r, false),
        volumes.ceil_radius(max_same, false)
    );
}

#[test]
fn collision_respects_z_windows_tapered_top_and_isolated_anti_overhang() {
    // 5 layers: layer 2 has an object square [10, 20]^2; layer 3 has an anti_overhang square [40, 44]^2.
    let mut outlines = vec![Vec::new(); 5];
    outlines[2].push(rect_expoly(10.0, 10.0, 20.0, 20.0));

    let mut anti_overhang = vec![Vec::new(); 5];
    anti_overhang[3].push(rect_expoly(40.0, 40.0, 44.0, 44.0));

    // xy_distance = 1.0 mm, z_distance_top = 2 layers (i=1 -> req_x = 0.5 mm, i=2 -> 0.0 mm),
    // z_distance_bottom = 1 layer (i=-1 -> full xy_distance 1.0 mm on layer 3).
    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        outlines,
        anti_overhang,
        radius_0_units: mm_to_units(0.2),
        xy_min_distance_units: mm_to_units(1.0),
        xy_distance_units: mm_to_units(1.0),
        z_distance_bottom_layers: 1,
        z_distance_top_layers: 2,
        min_resolution_units: mm_to_units(0.05),
        support_rests_on_model: false,
        ..TreeModelVolumesConfig::default()
    });

    // Layer 0: i = layer_idx + 2 == 2 -> required_range_x = 0.0 mm => only interior of [10, 20]^2, NOT outside xy_distance 10 - 0.5.
    let c0 = volumes.get_collision(0, 0, true);
    assert!(contains_pt_mm(&c0, 15.0, 15.0));
    assert!(!contains_pt_mm(&c0, 9.75, 15.0));

    // Layer 1: i = 1 -> required_range_x = 0.5 mm => reaches 9.75 mm (0.25 inside 0.5 mm taper), NOT 9.25 mm.
    let c1 = volumes.get_collision(0, 1, true);
    assert!(contains_pt_mm(&c1, 9.75, 15.0));
    assert!(!contains_pt_mm(&c1, 9.25, 15.0));

    // Layer 3: bottom window i = -1 from layer 2 => full xy_distance 1.0 mm => reaches 9.25 mm.
    let c3 = volumes.get_collision(0, 3, true);
    assert!(contains_pt_mm(&c3, 9.25, 15.0));
    assert!(!contains_pt_mm(&c3, 8.75, 15.0));

    // `anti_overhang` on layer 3 is radius-only (no xy_distance 1.0 mm) and does NOT bleed into layer 2 or layer 4.
    // Canonical `ceilRadius` puts every radius in (0.2, 1.5] mm into the 1.5 mm bucket, so a
    // 0.4 mm query resolves to the same 1.5 mm collision as an explicit 1.5 mm query.
    let c3_r04 = volumes.get_collision(mm_to_units(0.4), 3, true);
    let c3_r15 = volumes.get_collision(mm_to_units(1.5), 3, true);
    assert_eq!(c3_r04, c3_r15);
    assert!(contains_pt_mm(&c3_r15, 38.6, 42.0)); // offset by 1.5 mm (40 - 1.5 = 38.5)
    assert!(!contains_pt_mm(&c3_r15, 38.0, 42.0)); // no xy_distance expansion (would reach 37.5)!
    let c2_r15 = volumes.get_collision(mm_to_units(1.5), 2, true);
    let c4_r15 = volumes.get_collision(mm_to_units(1.5), 4, true);
    assert!(!contains_pt_mm(&c2_r15, 42.0, 42.0));
    assert!(!contains_pt_mm(&c4_r15, 42.0, 42.0));
}

#[test]
fn holefree_collision_seals_narrow_interior_channel_while_fast_keeps_hole() {
    // Two walls separated by a 1.6 mm gap at x in [10, 14] and [15.6, 20], y in [10, 20],
    // sealed at ends [10, 20]x[10, 12] and [10, 20]x[18, 20], forming a narrow interior hole [14, 15.6] x [12, 18].
    let mut outlines = vec![Vec::new(); 4];
    let u = vec![
        rect_expoly(10.0, 10.0, 14.0, 20.0),
        rect_expoly(15.6, 10.0, 20.0, 20.0),
        rect_expoly(10.0, 10.0, 20.0, 12.0),
        rect_expoly(10.0, 18.0, 20.0, 20.0),
    ];
    for layer in 0..4 {
        outlines[layer] = u.clone();
    }

    // With xy_min_distance = 0.2, at radius 0.2 the gap shrinks by 0.8 mm total -> 0.8 mm hole remains open in regular collision.
    // At increase_until_radius = 1.0, total inflation = 1.2 mm per side -> 2.4 mm > 1.6 mm gap -> hole closes completely!
    // Erode back to radius 0.2 preserves filled interior (no re-opening).
    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        outlines,
        radius_0_units: mm_to_units(0.2),
        increase_until_radius_units: mm_to_units(1.0),
        xy_min_distance_units: mm_to_units(0.2),
        xy_distance_units: mm_to_units(0.2),
        z_distance_bottom_layers: 0,
        z_distance_top_layers: 0,
        min_resolution_units: mm_to_units(0.05),
        support_rests_on_model: false,
        max_move_units: mm_to_units(0.0),
        max_move_slow_units: mm_to_units(0.0),
        ..TreeModelVolumesConfig::default()
    });

    // Regular collision leaves center of narrow channel (14.8, 15.0) open at radius 0.2.
    let reg = volumes.get_collision(mm_to_units(0.2), 2, true);
    assert!(!contains_pt_mm(&reg, 14.8, 15.0));

    // FastSafe avoidance on layer 2 uses holefree collision -> channel (14.8, 15.0) stays sealed/avoided.
    let safe_avo = volumes.get_avoidance(mm_to_units(0.2), 2, AvoidanceType::FastSafe, false, true);
    assert!(contains_pt_mm(&safe_avo, 14.8, 15.0));

    // Fast avoidance uses regular collision -> channel remains open.
    let fast_avo = volumes.get_avoidance(mm_to_units(0.2), 2, AvoidanceType::Fast, false, true);
    assert!(!contains_pt_mm(&fast_avo, 14.8, 15.0));
}

#[test]
fn avoidance_substeps_propagates_downward_and_to_model_carves_placeable_roof() {
    // 4-layer step/shelf block:
    // layer 0 & 1: wide shelf [0, 30] x [0, 30]
    // layer 2 & 3: narrow tower [10, 20] x [10, 20] (model roof on [0,30]^2 \ [10,20]^2 is exposed!)
    let mut outlines = vec![Vec::new(); 4];
    outlines[0].push(rect_expoly(0.0, 0.0, 30.0, 30.0));
    outlines[1].push(rect_expoly(0.0, 0.0, 30.0, 30.0));
    outlines[2].push(rect_expoly(10.0, 10.0, 20.0, 20.0));
    outlines[3].push(rect_expoly(10.0, 10.0, 20.0, 20.0));

    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        outlines,
        radius_0_units: mm_to_units(0.4),
        increase_until_radius_units: mm_to_units(1.0),
        xy_min_distance_units: mm_to_units(0.2),
        xy_distance_units: mm_to_units(0.2),
        z_distance_bottom_layers: 0,
        z_distance_top_layers: 0,
        min_resolution_units: mm_to_units(0.05),
        support_rests_on_model: true,
        max_move_units: mm_to_units(2.0),
        max_move_slow_units: mm_to_units(0.5),
        ..TreeModelVolumesConfig::default()
    });

    // Placeable areas on layer 2 exist on the shelf ring (e.g. at (3.0, 3.0)), absent over the tower (15, 15).
    let p_r04 = volumes.get_placeable_areas(mm_to_units(0.4), 2);
    assert!(contains_pt_mm(&p_r04, 3.0, 3.0));
    assert!(!contains_pt_mm(&p_r04, 15.0, 15.0));

    // Compare Fast (`max_move = 2.0 mm` per layer) vs Slow (`max_move = 0.5 mm` per layer) to_buildplate avoidance.
    // On layer 1, base obstacle extends to [0..30]. On layer 3 (2 layers above layer 1 -> shrink 4.0 mm Fast vs 1.0 mm Slow):
    // Point (2.5, 2.5) is 2.5 mm inside layer 0..1 plate -> reachable to buildplate in Fast (4.0 mm), still blocked in Slow (1.0 mm).
    let avo_fast_bp = volumes.get_avoidance(mm_to_units(0.4), 3, AvoidanceType::Fast, false, true);
    let avo_slow_bp = volumes.get_avoidance(mm_to_units(0.4), 3, AvoidanceType::Slow, false, true);
    assert!(
        !contains_pt_mm(&avo_fast_bp, 2.5, 2.5),
        "Fast max_move=2mm/layer should clear 2.5mm inward by layer 3"
    );
    assert!(
        contains_pt_mm(&avo_slow_bp, 2.5, 2.5),
        "Slow max_move=0.5mm/layer cannot reach buildplate around 2.5mm shelf by layer 3"
    );

    // With `to_model = true`, shelf area becomes valid -> `(3.0, 3.0)` on layer 2 is subtracted out of avoidance!
    let avo_to_model = volumes.get_avoidance(mm_to_units(0.4), 2, AvoidanceType::Fast, true, true);
    assert!(!contains_pt_mm(&avo_to_model, 3.0, 3.0));
    assert!(total_area_mm2(&avo_to_model) < total_area_mm2(&avo_slow_bp));
}

#[test]
fn wall_restriction_intersects_current_zero_with_previous_radius() {
    let mut outlines = vec![Vec::new(); 3];
    // Thin wall shifted between layer 1 and layer 2 so intersection narrows to overlap zone.
    outlines[1].push(rect_expoly(10.0, 10.0, 12.0, 20.0));
    outlines[2].push(rect_expoly(11.0, 10.0, 14.0, 20.0));

    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        outlines,
        radius_0_units: mm_to_units(0.4),
        increase_until_radius_units: mm_to_units(1.0),
        xy_min_distance_units: mm_to_units(0.2),
        xy_distance_units: mm_to_units(0.5),
        z_distance_bottom_layers: 0,
        z_distance_top_layers: 0,
        min_resolution_units: mm_to_units(0.05),
        support_rests_on_model: false,
        ..TreeModelVolumesConfig::default()
    });

    let wall_full = volumes.get_wall_restriction(mm_to_units(0.4), 2, false);
    let wall_min = volumes.get_wall_restriction(mm_to_units(0.4), 2, true);
    // Overlap inside wall [11.0..12.0] must be present in both.
    assert!(contains_pt_mm(&wall_full, 11.5, 15.0));
    assert!(contains_pt_mm(&wall_min, 11.5, 15.0));
    // Far left on layer 1 only (x = 9.75) is outside layer 2 outline + full/min xy -> absent from intersection.
    assert!(!contains_pt_mm(&wall_full, 9.75, 15.0));
    // Lower bound query returns a valid entry for cached radii <= max_radius.
    let _ = volumes.get_collision(mm_to_units(0.4), 2, true);
    let lb = volumes.get_collision_lower_bound_area(2, mm_to_units(1.0));
    assert!(lb.is_some());
}

#[test]
fn precalculate_populates_caches_and_ignores_unused_intermediate_tip_radii() {
    let mut outlines = vec![Vec::new(); 8];
    for outline in &mut outlines {
        outline.push(rect_expoly(20.0, 20.0, 30.0, 30.0));
    }
    let organic = OrganicConfig {
        branch_angle_organic_deg: 40.0,
        angle_slow_deg: 20.0,
        branch_diameter_organic_mm: 5.0,
        tip_diameter_mm: 0.4,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 2, 0, 2, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); 8],
        vec![Vec::new(); 8],
        None,
        &[0.2; 8],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, 7);

    // Queries at tip and trunk radii hit cached collision and avoidance without panicking.
    let col0 = volumes.get_collision(0, 7, false);
    let avo7 = volumes.get_avoidance(mm_to_units(0.8), 7, AvoidanceType::Slow, true, true);
    assert!(contains_pt_mm(&col0, 25.0, 25.0));
    assert!(contains_pt_mm(&avo7, 25.0, 25.0));
}

#[test]
fn foreign_territory_keepout_blocks_collision_and_subtracts_placeable_areas() {
    // Model shelf on layers 0..=1 (`z_distance_top_layers = 1`, so layer 3 is clear of model collision);
    // layer 2 has model placeables `[10..30, 10..30]` minus `foreign_keepout[2]`.
    let mut outlines = vec![Vec::new(); 5];
    for layer in &mut outlines[..2] {
        layer.push(rect_expoly(10.0, 10.0, 30.0, 30.0));
    }
    let mut foreign_territory = vec![Vec::new(); 5];
    for layer in &mut foreign_territory[..4] {
        layer.push(rect_expoly(12.0, 12.0, 18.0, 18.0));
    }
    let organic = OrganicConfig::default();
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); 5],
        foreign_territory,
        None,
        &[0.2; 5],
        mm_to_units(0.4),
    );

    // 1. foreign_keepout_at inflates foreign territory by territory_clearance_units (0.4 mm).
    let keepout_l2 = volumes.foreign_keepout_at(2);
    assert!(contains_pt_mm(&keepout_l2, 15.0, 15.0));
    assert!(contains_pt_mm(&keepout_l2, 18.2, 15.0));
    assert!(!contains_pt_mm(&keepout_l2, 25.0, 25.0));

    // 2. get_collision at layer 3 (past model top Z-gap) includes foreign territory + radius + clearance.
    let col_l3 = volumes.get_collision(mm_to_units(0.4), 3, false);
    assert!(contains_pt_mm(&col_l3, 15.0, 15.0));
    assert!(contains_pt_mm(&col_l3, 18.6, 15.0));
    assert!(!contains_pt_mm(&col_l3, 25.0, 25.0));

    // 3. get_placeable_areas at layer 2 subtracts foreign keepout while keeping outside model shelf.
    let placeable_l2 = volumes.get_placeable_areas(mm_to_units(0.4), 2);
    assert!(!contains_pt_mm(&placeable_l2, 15.0, 15.0));
    assert!(!contains_pt_mm(&placeable_l2, 18.2, 15.0));
    assert!(contains_pt_mm(&placeable_l2, 25.0, 25.0));
}
