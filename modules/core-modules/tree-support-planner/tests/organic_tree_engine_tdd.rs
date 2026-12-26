//! Unit and contract tests for canonical organic tree planning modules
//! (`initial_areas`, `pathing`, and `draw`).

use std::collections::HashMap;

use slicer_core::polygon_ops::{expolygon_area, intersection_ex};
use slicer_core::slice_mesh_ex;
use slicer_ir::slice_ir::{
    ConfigKey, ConfigValue, ConfigView, ExPolygon, Point2, Polygon, SupportPlanDeclineReason,
    SupportPlanRole,
};
use slicer_sdk::coords::{mm_to_units, units_to_mm};
use slicer_sdk::prelude::PrepassModule;
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    DiagnosticSeverity, LayerPlanView, LayerPlanViewEntry, MeshObjectView, RegionSegmentationView,
    RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisCandidate,
    SupportAnalysisGeometryEntry, SupportAnalysisView, SupportFamilyAssignment,
    SupportGeometryView,
};
use tree_support_planner::organic::draw::{
    extract_trees, extrude_branch, organic_draw_branches, organic_smooth_branches_avoid_collisions,
    recover_pending_branch_roofs, region_needs_extra_wall, OrganicInterfaceParams,
};
use tree_support_planner::organic::initial_areas::{
    generate_initial_areas, InterfacePlacer, MoveBounds, PlacementState, RoofRecovery,
    SupportElement, SupportElementState, BASE_CIRCLE_RADIUS_UNITS, BASE_CIRCLE_SEGMENTS,
};
use tree_support_planner::organic::pathing::{create_layer_pathing, create_nodes_from_area};
use tree_support_planner::organic::settings::{
    OrganicConfig, OrganicMeshGroupSettings, OrganicTreeSettings,
};
use tree_support_planner::organic::volumes::{TreeModelVolumes, TreeModelVolumesConfig};
use tree_support_planner::SupportPlanner;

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

#[test]
fn initial_areas_sampling_density_follows_top_rate() {
    let build_tips = |top_rate_percent: f64| -> usize {
        let organic = OrganicConfig {
            branch_distance_organic_mm: 1.0,
            tip_diameter_mm: 0.8,
            top_rate_percent,
            ..OrganicConfig::default()
        };
        let mesh_settings = OrganicMeshGroupSettings::new(
            0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
        );
        let settings = OrganicTreeSettings::new(mesh_settings.clone());
        let layer_count = 8usize;
        let outlines = vec![Vec::new(); layer_count];
        let mut volumes = TreeModelVolumes::from_settings(
            &settings,
            &mesh_settings,
            outlines,
            vec![Vec::new(); layer_count],
            vec![Vec::new(); layer_count],
            None,
            &vec![0.2; layer_count],
            mm_to_units(0.35),
        );
        volumes.precalculate(&settings, layer_count - 1);

        let mut overhangs = vec![Vec::new(); layer_count];
        overhangs[6].push((
            rect_expoly(10.0, 10.0, 30.0, 30.0),
            vec!["d-broad".to_string()],
        ));

        let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
        let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
        generate_initial_areas(
            &volumes,
            &settings,
            &overhangs,
            0,
            layer_count,
            &mut placer,
            &mut move_bounds,
        );
        let tip_layer = 6 - (settings.z_distance_top_layers + 1);
        move_bounds[tip_layer].len()
    };

    let low_rate_tips = build_tips(15.0);
    let high_rate_tips = build_tips(60.0);
    assert!(
        high_rate_tips > low_rate_tips && low_rate_tips > 0,
        "higher top_rate ({high_rate_tips}) must seed strictly more tips than low top_rate ({low_rate_tips})"
    );
}

#[test]
fn initial_areas_roof_stack_vs_non_roof_tips() {
    let organic = OrganicConfig {
        branch_distance_organic_mm: 1.0,
        tip_diameter_mm: 0.8,
        top_rate_percent: 30.0,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 2, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 10usize;
    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    // Layer 8 has BOTH a large flat roof ([10, 20]^2 = 100 mm^2 >= 1 mm^2)
    // and a tiny micro-overhang ([40, 40.6]^2 = 0.36 mm^2 < minimum_roof_area 1 mm^2).
    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[8].push((
        rect_expoly(10.0, 10.0, 20.0, 20.0),
        vec!["d-roof".to_string()],
    ));
    overhangs[8].push((
        rect_expoly(40.0, 40.0, 40.6, 40.6),
        vec!["d-tiny".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 2, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );

    // Top overhang at layer 8 with top_z_gap=1 layer places roof start at layer 6 (dtt=0 -> top_contacts[6])
    // and interface at layer 5 (dtt=1 -> top_interfaces[5]), with tips seeded at layer 4 (`supports_roof = true`).
    assert!(
        !placer.top_contacts[6].is_empty(),
        "expected top contact at layer 6"
    );
    assert!(
        !placer.top_interfaces[5].is_empty(),
        "expected top interface at layer 5"
    );
    assert!(
        move_bounds[4].iter().any(|e| e.state.supports_roof),
        "expected roof-supporting tips at layer 4"
    );
    assert!(
        move_bounds[6].iter().any(|e| !e.state.supports_roof),
        "micro overhang < minimum_roof_area should fall back to non-roof tips at layer 6"
    );

    // Verify 45-vertex 0.01 mm base circle invariant and populated result_on_layer on seeded tips.
    let sample = &move_bounds[6][0];
    assert_eq!(
        sample.influence_area[0].contour.points.len(),
        BASE_CIRCLE_SEGMENTS
    );
    assert!(sample.state.result_on_layer.is_some());
    let p0 = sample.influence_area[0].contour.points[0];
    let c = sample.state.result_on_layer.expect("tip center set");
    assert!(((p0.x - c.x).abs() - BASE_CIRCLE_RADIUS_UNITS).abs() <= 2);
}

#[test]
fn initial_areas_buildplate_only_skips_overhangs_blocked_from_buildplate() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 20.0,
        tip_diameter_mm: 0.8,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, true, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 6usize;

    // Layer 1..3 has a solid wide pedestal [0, 60]^2 blocking buildplate access to interior [25, 35]^2 at layer 5.
    let mut outlines = vec![Vec::new(); layer_count];
    for l in 0..4 {
        outlines[l].push(rect_expoly(0.0, 0.0, 60.0, 60.0));
    }
    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[5].push((
        rect_expoly(25.0, 25.0, 35.0, 35.0),
        vec!["d-sealed".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );

    let total_tips: usize = move_bounds.iter().map(Vec::len).sum();
    assert_eq!(
        total_tips, 0,
        "buildplate_only must emit 0 tips for overhangs sealed above a wide plate"
    );
}

#[test]
fn initial_areas_z_distance_top_layers_and_anti_overhang_suppression() {
    let organic = OrganicConfig {
        branch_distance_organic_mm: 1.0,
        tip_diameter_mm: 0.8,
        top_rate_percent: 30.0,
        ..OrganicConfig::default()
    };
    // top_z_distance = 0.4 mm at 0.2 mm layers => z_distance_top_layers = 2 (delta = 3).
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.4, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    assert_eq!(settings.z_distance_top_layers, 2);

    let layer_count = 8usize;
    let mut anti_overhang = vec![Vec::new(); layer_count];
    // Overhang on layer 7 cascades down 3 layers -> tip layer 4. Block right half [20..35] on layer 4.
    anti_overhang[4].push(rect_expoly(19.0, 8.0, 36.0, 22.0));

    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        vec![Vec::new(); layer_count],
        anti_overhang,
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[7].push((
        rect_expoly(10.0, 10.0, 30.0, 20.0),
        vec!["d-half".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );

    // Must land on layer 4 (`7 - (2 + 1)`), NOT layers 5 or 6 (2 empty gap layers).
    assert!(move_bounds[5].is_empty() && move_bounds[6].is_empty());
    assert!(!move_bounds[4].is_empty());
    // Every tip on layer 4 must stay clear of blocked right half [19..36].
    for elem in &move_bounds[4] {
        assert!(
            elem.state.target_position.x < mm_to_units(19.0),
            "tip {:?} landed inside anti_overhang blocker!",
            elem.state.target_position
        );
        assert_eq!(elem.demand_ids, vec!["d-half".to_string()]);
    }
}

#[test]
fn initial_areas_handles_zero_top_gap_and_empty_inputs() {
    let organic = OrganicConfig::default();
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.0, 5.0, 1, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    assert!(settings.zero_top_z_gap);
    assert_eq!(settings.z_distance_top_layers, 0);

    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig::default());
    let mut placer = InterfacePlacer::default();
    let mut move_bounds: MoveBounds = Vec::new();
    generate_initial_areas(
        &volumes,
        &settings,
        &[],
        0,
        0,
        &mut placer,
        &mut move_bounds,
    );
    assert!(move_bounds.is_empty());
}

fn contains_point_mm(polys: &[ExPolygon], pt_units: Point2) -> bool {
    let px = pt_units.x as f64;
    let py = pt_units.y as f64;
    let in_ring = |pts: &[Point2]| -> bool {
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
    polys
        .iter()
        .any(|ex| in_ring(&ex.contour.points) && !ex.holes.iter().any(|h| in_ring(&h.points)))
}

#[test]
fn pathing_merges_nearby_tips_and_widens_trunk_to_buildplate() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 45.0,
        angle_slow_deg: 30.0,
        branch_diameter_organic_mm: 2.0,
        branch_distance_organic_mm: 1.0,
        tip_diameter_mm: 0.8,
        top_rate_percent: 40.0,
        ..OrganicConfig::default()
    };
    // Tall enough (~60 layers = 12 mm) for merges AND layer_start_bp_radius trunk widening near z=0.
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 64usize;
    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[62].push((
        rect_expoly(20.0, 20.0, 26.0, 26.0),
        vec!["d-merge".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    let tip_count = move_bounds[60].len();
    assert!(
        tip_count >= 2,
        "expected multiple tips to test merging, got {tip_count}"
    );

    let stats = create_layer_pathing(&volumes, &settings, &mut move_bounds, 0);
    assert!(stats.dropped_by_layer.is_empty());
    create_nodes_from_area(&volumes, &settings, &mut move_bounds);

    assert!(
        !move_bounds[0].is_empty() && move_bounds[0].len() < tip_count,
        "nearby tips ({tip_count}) should merge into fewer trunks at layer 0 (got {})",
        move_bounds[0].len()
    );
    for (layer_idx, layer) in move_bounds.iter().enumerate() {
        for el in layer {
            assert!(
                el.state.result_on_layer.is_some(),
                "missing result_on_layer at layer {layer_idx}"
            );
        }
    }
    let trunk_r = move_bounds[0][0].state.element_radius(&settings);
    let mid_r = move_bounds[30][0].state.element_radius(&settings);
    assert!(
        trunk_r > mid_r,
        "buildplate trunk radius ({trunk_r}) must widen above mid-height radius ({mid_r})"
    );
}

#[test]
fn pathing_routes_around_mid_height_obstacle() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 45.0,
        angle_slow_deg: 25.0,
        branch_diameter_organic_mm: 2.0,
        tip_diameter_mm: 0.8,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, true, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 26usize;
    let mut outlines = vec![Vec::new(); layer_count];
    // Mid-height obstacle beam [18.5, 21.5] x [18.5, 21.5] on layers 4..=6 directly under overhang at layer 24.
    for l in 4..=6 {
        outlines[l].push(rect_expoly(18.5, 18.5, 21.5, 21.5));
    }

    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[24].push((
        rect_expoly(19.0, 19.0, 21.0, 21.0),
        vec!["d-detour".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    create_layer_pathing(&volumes, &settings, &mut move_bounds, 0);
    create_nodes_from_area(&volumes, &settings, &mut move_bounds);

    assert!(
        !move_bounds[0].is_empty(),
        "detour branch must reach buildplate"
    );
    for (layer_idx, layer) in move_bounds.iter().enumerate() {
        let col0 = volumes.get_collision(0, layer_idx, true);
        for el in layer {
            let pt = el.state.result_on_layer.expect("node resolved");
            assert!(
                !contains_point_mm(&col0, pt),
                "node center {:?} on layer {layer_idx} fell inside collision(0)",
                pt
            );
        }
    }
}

#[test]
fn pathing_respects_min_dtt_to_model_and_gracious_model_landing() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 35.0,
        angle_slow_deg: 20.0,
        branch_diameter_organic_mm: 2.0,
        tip_diameter_mm: 0.8,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    assert!(settings.min_dtt_to_model > 0);
    let layer_count = 20usize;

    // Wide lower shelf [0, 50]^2 on layers 0..=5 -> overhang at [22, 28]^2 on layer 17 lands on shelf above layer 5.
    let mut outlines = vec![Vec::new(); layer_count];
    for l in 0..=5 {
        outlines[l].push(rect_expoly(0.0, 0.0, 50.0, 50.0));
    }

    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[17].push((
        rect_expoly(22.0, 22.0, 28.0, 28.0),
        vec!["d-shelf".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    create_layer_pathing(&volumes, &settings, &mut move_bounds, 0);
    create_nodes_from_area(&volumes, &settings, &mut move_bounds);

    assert!(
        move_bounds[0].is_empty(),
        "sealed above [0,50]^2 plate must not pierce buildplate"
    );
    let non_empty_layers: Vec<usize> = (0..layer_count)
        .filter(|&l| !move_bounds[l].is_empty())
        .collect();
    assert!(
        !non_empty_layers.is_empty(),
        "expected elevated tree standing on model shelf"
    );
    let root_layer = non_empty_layers[0];
    assert!(
        root_layer > 5,
        "branch root (layer {root_layer}) must land above shelf top (layer 5)"
    );
    for el in &move_bounds[root_layer] {
        assert!(el.state.result_on_layer.is_some());
    }
}

#[test]
fn negative_constraints_max_branches_per_layer_caps_and_records_drops() {
    let organic = OrganicConfig {
        branch_distance_organic_mm: 1.0,
        tip_diameter_mm: 0.8,
        top_rate_percent: 60.0,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 10usize;
    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[8].push((
        rect_expoly(10.0, 10.0, 30.0, 30.0),
        vec!["d-cap".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    let before = move_bounds[6].len();
    assert!(before > 2, "test requires > 2 un-capped tips, got {before}");

    let stats = create_layer_pathing(&volumes, &settings, &mut move_bounds, 2);
    for (idx, layer) in move_bounds.iter().enumerate() {
        assert!(
            layer.len() <= 2,
            "layer {idx} exceeded max_branches_per_layer=2 ({})",
            layer.len()
        );
    }
    let total_dropped: usize = stats.dropped_by_layer.values().sum();
    assert!(
        total_dropped > 0,
        "expected positive dropped count in PathingStats"
    );
}

#[test]
fn negative_constraints_buildplate_only_never_lands_on_model() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 45.0,
        angle_slow_deg: 25.0,
        branch_diameter_organic_mm: 2.0,
        tip_diameter_mm: 0.8,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, true, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 14usize;

    // Shelf at [10, 20]x[10, 20] on layers 0..=4; overhang extends past edge to [18, 25]x[10, 20] on layer 12.
    let mut outlines = vec![Vec::new(); layer_count];
    for l in 0..=4 {
        outlines[l].push(rect_expoly(10.0, 10.0, 20.0, 20.0));
    }

    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[12].push((
        rect_expoly(18.0, 10.0, 25.0, 20.0),
        vec!["d-bponly".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 0, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    create_layer_pathing(&volumes, &settings, &mut move_bounds, 0);
    create_nodes_from_area(&volumes, &settings, &mut move_bounds);

    assert!(
        !move_bounds[0].is_empty(),
        "outer tips must reach build plate at layer 0"
    );
    // Verify NO non-buildplate element exists without a descendant below it (every surviving tree connects to layer 0).
    let mut reachable: Vec<Vec<bool>> = move_bounds.iter().map(|l| vec![false; l.len()]).collect();
    for flag in &mut reachable[0] {
        *flag = true;
    }
    for l in 0..(layer_count - 1) {
        for idx in 0..move_bounds[l].len() {
            if reachable[l][idx] {
                for &p in &move_bounds[l][idx].parents {
                    reachable[l + 1][p] = true;
                }
            }
        }
    }
    for l in 1..layer_count {
        for (idx, flag) in reachable[l].iter().enumerate() {
            assert!(
                *flag,
                "found elevated root at layer {l} idx {idx} despite buildplate_only=true"
            );
        }
    }
}

fn disc_expoly(cx_mm: f32, cy_mm: f32, radius_mm: f32, segs: usize) -> ExPolygon {
    let mut pts = Vec::with_capacity(segs);
    for i in 0..segs {
        let a = (i as f32 / segs as f32) * std::f32::consts::TAU;
        pts.push(Point2::from_mm(
            cx_mm + radius_mm * a.cos(),
            cy_mm + radius_mm * a.sin(),
        ));
    }
    ExPolygon {
        contour: Polygon { points: pts },
        holes: Vec::new(),
    }
}

#[test]
fn draw_extrude_branch_slices_to_positive_ccw_area_and_flat_foot() {
    let organic = OrganicConfig {
        branch_diameter_organic_mm: 2.4,
        tip_diameter_mm: 2.0,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings);
    let layer_zs = vec![0.2_f32, 0.4, 0.6, 0.8, 1.0, 1.2];
    let center = Point2::from_mm(20.0, 20.0);

    let move_bounds: MoveBounds = (0..6)
        .map(|l| {
            vec![SupportElement {
                state: SupportElementState {
                    layer_idx: l,
                    distance_to_top: 5 - l,
                    effective_radius_height: 5 - l,
                    result_on_layer: Some(center),
                    next_position: center,
                    to_buildplate: true,
                    ..SupportElementState::default()
                },
                parents: if l < 5 { vec![0] } else { Vec::new() },
                ..SupportElement::default()
            }]
        })
        .collect();

    let trees = extract_trees(&move_bounds);
    assert_eq!(trees.len(), 1);
    assert_eq!(trees[0].branches.len(), 1);
    let branch = &trees[0].branches[0];
    assert!(branch.has_root && branch.has_tip);

    let (mesh, (zmin, zmax)) = extrude_branch(
        &branch.path,
        &move_bounds,
        &settings,
        &layer_zs,
        branch.has_root,
    );
    assert_eq!(zmin, 0.0, "buildplate root must start flush at z = 0.0");
    assert!(zmax > 1.2, "top hemisphere must extend above top node Z");
    assert!(!mesh.indices.is_empty());

    let slice_zs = vec![0.1_f32, 0.3, 0.5, 0.7, 0.9, 1.1];
    let slices = slice_mesh_ex(&mesh, &slice_zs);
    for (idx, polys) in slices.iter().enumerate() {
        assert!(!polys.is_empty(), "branch slice {idx} must be non-empty");
        let area_mm2 = polys.iter().map(expolygon_area).sum::<f64>() / 1e8;
        let expected_r_mm = units_to_mm(move_bounds[idx][0].state.element_radius(&settings));
        let expected_area = std::f64::consts::PI * (expected_r_mm as f64).powi(2);
        assert!(
            area_mm2 > expected_area * 0.65 && area_mm2 < expected_area * 1.35,
            "layer {idx} area {area_mm2:.3} mm^2 drifted from expected {expected_area:.3} mm^2"
        );
    }
}

/// AC-6/AC-6b (X-SM-02): tree extraction is a read of the resolved tree and
/// carries no scratch flag on the element. Both calls go through an immutable
/// borrow and neither leaves any element out of `PlacementState::Unreached`.
#[test]
fn extract_trees_is_a_read_that_repeats() {
    let center = Point2::from_mm(20.0, 20.0);

    let move_bounds: MoveBounds = (0..6)
        .map(|l| {
            vec![SupportElement {
                state: SupportElementState {
                    layer_idx: l,
                    distance_to_top: 5 - l,
                    effective_radius_height: 5 - l,
                    result_on_layer: Some(center),
                    next_position: center,
                    to_buildplate: true,
                    ..SupportElementState::default()
                },
                parents: if l < 5 { vec![0] } else { Vec::new() },
                ..SupportElement::default()
            }]
        })
        .collect();

    let first = extract_trees(&move_bounds);
    for layer in &move_bounds {
        for el in layer {
            assert_eq!(
                el.state.placement,
                PlacementState::Unreached,
                "extract_trees must not touch placement state"
            );
        }
    }
    let second = extract_trees(&move_bounds);
    for layer in &move_bounds {
        for el in layer {
            assert_eq!(
                el.state.placement,
                PlacementState::Unreached,
                "extract_trees must not touch placement state"
            );
        }
    }

    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_eq!(first[0].branches.len(), 1);
    assert_eq!(second[0].branches.len(), 1);
    assert_eq!(first[0].branches[0].path, second[0].branches[0].path);
    assert_eq!(
        first[0].branches[0].has_root,
        second[0].branches[0].has_root
    );
    assert_eq!(first[0].branches[0].has_tip, second[0].branches[0].has_tip);
    assert!(first[0].branches[0].has_root && first[0].branches[0].has_tip);
}

#[test]
fn draw_collision_smoothing_pushes_away_from_both_lower_and_upper_layers() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 45.0,
        angle_slow_deg: 40.0,
        branch_diameter_organic_mm: 2.0,
        tip_diameter_mm: 2.0,
        ..OrganicConfig::default()
    };
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.2, 0.2, 0.0, 0, 0, 0, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());

    // Place collision obstacle ONLY on layer 1 (BELOW mid-node at layer 2!) so unsigned dz
    // underflow in upstream C++ would have failed to detect layer 1 completely.
    // Wall edge sits at x = 10.0 mm; node radius = 1.0 mm + xy_min_distance = 0.2 mm -> obstacle col edge = 10.2 mm.
    // Put initial mid-node at layer 2 (z = 0.6) at x = 10.85 mm (`dist = 0.65 mm`, sqrt(r^2 - dz^2) = sqrt(1.0^2 - 0.2^2) = 0.9798 mm,
    // penetration = 0.3298 mm => linear nudge = min(0.4298, 0.5) = 0.4298 mm, whereas buggy nudge^2 was 0.1847 mm!).
    let mut outlines = vec![Vec::new(); 5];
    outlines[1].push(rect_expoly(0.0, 5.0, 10.0, 25.0));

    let volumes = TreeModelVolumes::new(TreeModelVolumesConfig {
        outlines,
        radius_0_units: mm_to_units(1.0),
        xy_min_distance_units: mm_to_units(0.2),
        xy_distance_units: mm_to_units(0.2),
        z_distance_bottom_layers: 0,
        z_distance_top_layers: 0,
        min_resolution_units: mm_to_units(0.05),
        support_rests_on_model: false,
        max_move_units: mm_to_units(0.6),
        max_move_slow_units: mm_to_units(0.6),
        ..TreeModelVolumesConfig::default()
    });
    // Populate radius-0 collision cache so `get_collision_lower_bound_area` finds layer 1.
    let _ = volumes.get_collision(0, 1, true);

    let layer_zs = vec![0.2_f32, 0.4, 0.6, 0.8, 1.0];
    let mut move_bounds: MoveBounds = (0..5)
        .map(|l| {
            let x = if l == 2 { 10.85 } else { 11.4 };
            let pt = Point2::from_mm(x, 15.0);
            vec![SupportElement {
                state: SupportElementState {
                    layer_idx: l,
                    distance_to_top: 4 - l,
                    effective_radius_height: 4 - l,
                    result_on_layer: Some(pt),
                    next_position: pt,
                    to_buildplate: true,
                    ..SupportElementState::default()
                },
                parents: if l < 4 { vec![0] } else { Vec::new() },
                ..SupportElement::default()
            }]
        })
        .collect();

    organic_smooth_branches_avoid_collisions(&volumes, &settings, &layer_zs, &mut move_bounds);
    let smoothed_x_mm = units_to_mm(move_bounds[2][0].state.result_on_layer.unwrap().x);
    assert!(
        smoothed_x_mm > 11.15,
        "node must be pushed away from lower layer 1 collision to x > 11.15 mm (got {smoothed_x_mm:.4})"
    );
}

#[test]
fn draw_recovers_pending_roofs_and_projects_bottom_interfaces_without_off_by_one() {
    let organic = OrganicConfig {
        branch_angle_organic_deg: 35.0,
        angle_slow_deg: 20.0,
        branch_diameter_organic_mm: 2.4,
        tip_diameter_mm: 0.8,
        top_rate_percent: 40.0,
        bottom_z_distance_mm: 0.2,
        interface_spacing_mm: 0.4,
        ..OrganicConfig::default()
    };
    // 2 bottom interface layers, 2 top interface layers, buildplate_only = false.
    let mesh_settings = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 5.0, 2, 0, 2, false, 0, &organic,
    );
    let settings = OrganicTreeSettings::new(mesh_settings.clone());
    let layer_count = 20usize;
    let layer_zs: Vec<f32> = (0..layer_count).map(|i| (i + 1) as f32 * 0.2).collect();
    let bottom_zs: Vec<f32> = (0..layer_count).map(|i| i as f32 * 0.2).collect();

    // Shelf at layers 0..=4; broad flat roof overhang at layer 18 resting on shelf.
    let mut outlines = vec![Vec::new(); layer_count];
    for outline in outlines.iter_mut().take(5) {
        outline.push(rect_expoly(0.0, 0.0, 50.0, 50.0));
    }

    let mut volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh_settings,
        outlines,
        vec![Vec::new(); layer_count],
        vec![Vec::new(); layer_count],
        None,
        &vec![0.2; layer_count],
        mm_to_units(0.35),
    );
    volumes.precalculate(&settings, layer_count - 1);

    let mut overhangs = vec![Vec::new(); layer_count];
    overhangs[18].push((
        rect_expoly(20.0, 20.0, 30.0, 30.0),
        vec!["d-roof".to_string()],
    ));

    let mut placer = InterfacePlacer::new(layer_count, 2, 0, false);
    let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
    generate_initial_areas(
        &volumes,
        &settings,
        &overhangs,
        0,
        layer_count,
        &mut placer,
        &mut move_bounds,
    );
    create_layer_pathing(&volumes, &settings, &mut move_bounds, 0);
    create_nodes_from_area(&volumes, &settings, &mut move_bounds);
    organic_smooth_branches_avoid_collisions(&volumes, &settings, &layer_zs, &mut move_bounds);

    // Explicitly verify bottom_interface_spacing = 4.0 keeps bottom interfaces non-empty (AC-5(d)).
    let interface_params = OrganicInterfaceParams {
        num_top_interface_layers: 2,
        num_top_base_interface_layers: 0,
        num_bottom_interface_layers: 2,
        num_bottom_base_interface_layers: 0,
        top_interface_spacing_mm: 0.4,
        bottom_interface_spacing_mm: 4.0,
        interface_line_width_mm: 0.4,
        zero_top_z_gap: false,
    };

    let draw_out = organic_draw_branches(
        &volumes,
        &settings,
        &layer_zs,
        &bottom_zs,
        None,
        &interface_params,
        &mut placer,
        &mut move_bounds,
    );

    let bot_seed_layers: Vec<usize> = (0..layer_count)
        .filter(|&l| !draw_out.bottom_contacts[l].is_empty())
        .collect();
    assert!(
        !bot_seed_layers.is_empty(),
        "expected bottom contact seed on shelf landing"
    );
    let bot_if_layers: Vec<usize> = (0..layer_count)
        .filter(|&l| !draw_out.bottom_interfaces[l].is_empty())
        .collect();
    assert_eq!(
        bot_if_layers.len(),
        2,
        "support_interface_bottom_layers = 2 must emit 2 projected BottomInterface layers (no off-by-one decrement!), got {bot_if_layers:?}"
    );
    let top_if_or_contact_layers: Vec<usize> = (0..layer_count)
        .filter(|&l| !draw_out.top_contacts[l].is_empty() || !draw_out.top_interfaces[l].is_empty())
        .collect();
    assert!(
        top_if_or_contact_layers.len() >= 2,
        "expected >= 2 top interface/contact layers, got {top_if_or_contact_layers:?}"
    );
}

/// AC-3 (M-07): `recover_pending_branch_roofs` moves a pending slice into the
/// placer at its own depth and stops at the first element that is not pending.
#[test]
fn recover_pending_branch_roofs_stops_at_the_first_element_without_pending_recovery() {
    let mut placer = InterfacePlacer::new(4, 2, 0, false);
    let move_bounds: MoveBounds = (0..4)
        .map(|l| {
            vec![SupportElement {
                state: SupportElementState {
                    layer_idx: l,
                    roof_recovery: if l == 3 {
                        RoofRecovery::pending(2, 1)
                    } else {
                        RoofRecovery::Inactive
                    },
                    ..SupportElementState::default()
                },
                ..SupportElement::default()
            }]
        })
        .collect();

    let layer2_polygon = rect_expoly(1.0, 1.0, 2.0, 2.0);
    let layer3_polygon = rect_expoly(3.0, 3.0, 4.0, 4.0);
    let mut slices = vec![vec![layer2_polygon.clone()], vec![layer3_polygon.clone()]];

    recover_pending_branch_roofs(&mut placer, &[(2, 0), (3, 0)], &move_bounds, 2, &mut slices);

    // Layer 3 was pending: its slice moved into the placer at depth 1.
    assert!(
        slices[1].is_empty(),
        "layer 3 slice must be taken: {slices:?}"
    );
    assert_eq!(placer.top_interfaces[3], vec![layer3_polygon]);
    assert!(placer.top_contacts[3].is_empty());
    assert!(placer.top_base_interfaces[3].is_empty());

    // Layer 2 was Inactive: the walk broke there, leaving its slice untouched.
    assert_eq!(
        slices[0],
        vec![layer2_polygon],
        "layer 2 slice must stay: the walk broke at the first non-pending element"
    );
    assert!(placer.top_interfaces[2].is_empty());
}

#[test]
fn draw_double_wall_threshold_and_tall_tree_override() {
    let small_disc = disc_expoly(25.0, 25.0, 2.0, 32); // area ~ 12.57 < 19.635 mm^2
    let wide_disc = disc_expoly(25.0, 25.0, 3.0, 32); // area ~ 28.27 > 19.635 mm^2

    assert!(!region_needs_extra_wall(&small_disc, 0, 10.0, 9.8));
    assert!(region_needs_extra_wall(&wide_disc, 0, 10.0, 9.8));
    assert!(region_needs_extra_wall(&small_disc, 0, 101.0, 100.8));
    assert!(!region_needs_extra_wall(&small_disc, 0, 101.0, 0.0)); // first layer flange excluded

    // Canonical `generate_support_toolpaths` organic branch: `print_z > 100 mm` forces the
    // double wall even for an explicit single wall; wall_count == 1 otherwise never doubles.
    assert!(region_needs_extra_wall(&small_disc, 1, 101.0, 100.8));
    assert!(!region_needs_extra_wall(&wide_disc, 1, 10.0, 9.8));
    assert!(!region_needs_extra_wall(&wide_disc, 1, 101.0, 0.0));
    assert!(!region_needs_extra_wall(&small_disc, 2, 1.0, 0.8));
    assert!(!region_needs_extra_wall(&wide_disc, 2, 101.0, 100.8));
}

#[test]
fn negative_config_clamps_and_empty() {
    let extreme = OrganicConfig {
        branch_angle_organic_deg: 95.0,
        angle_slow_deg: 99.0,
        branch_diameter_organic_mm: 0.01,
        branch_distance_organic_mm: 0.0,
        tip_diameter_mm: 99.0,
        top_rate_percent: 0.0,
        bottom_z_distance_mm: -1.0,
        interface_spacing_mm: -5.0,
    };
    let mesh = OrganicMeshGroupSettings::new(
        0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 120.0, -3, -1, -2, false, 0, &extreme,
    );
    let settings = OrganicTreeSettings::new(mesh.clone());
    assert!(mesh.support_tree_angle < std::f64::consts::FRAC_PI_2);
    assert!(mesh.support_tree_angle_slow < mesh.support_tree_angle);
    assert!(settings.min_radius <= settings.branch_radius);

    let volumes = TreeModelVolumes::from_settings(
        &settings,
        &mesh,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        None,
        &[],
        0,
    );
    let mut placer = InterfacePlacer::default();
    let mut move_bounds = MoveBounds::new();
    let out = organic_draw_branches(
        &volumes,
        &settings,
        &[],
        &[],
        None,
        &OrganicInterfaceParams::default(),
        &mut placer,
        &mut move_bounds,
    );
    assert!(out.support_body.is_empty());

    // AC-N3 planner boundary checks: enable_support=false -> 0 entries;
    // overhang-free box on z=0 -> 0 entries; max_branches_per_layer=1 -> code-1001.
    let obj_overhang = box_mesh_object(
        "ac-n3-oh",
        &[
            [0.0, 0.0, 0.0, 2.0, 2.0, 2.4],
            [10.0, 10.0, 1.8, 26.0, 14.0, 2.2],
        ],
    );
    let obj_grounded = box_mesh_object("ac-n3-ground", &[[0.0, 0.0, 0.0, 10.0, 10.0, 2.0]]);

    let disabled_cfg = organic_planner_config(&[("enable_support", ConfigValue::Bool(false))]);
    let disabled_out = run_organic_planner(&obj_overhang, 12, None, &disabled_cfg);
    assert!(
        disabled_out.entries().is_empty(),
        "enable_support=false must emit zero SupportPlanEntry rows"
    );

    let enabled_cfg = organic_planner_config(&[]);
    let ground_out = run_organic_planner(&obj_grounded, 10, None, &enabled_cfg);
    assert!(
        ground_out.entries().is_empty(),
        "overhang-free mesh resting on build plate must emit zero SupportPlanEntry rows"
    );

    let cap_cfg = organic_planner_config(&[
        ("support_max_branches_per_layer", ConfigValue::Int(1)),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(1.0),
        ),
    ]);
    let cap_out = run_organic_planner(&obj_overhang, 12, None, &cap_cfg);
    assert!(
        cap_out
            .diagnostics()
            .iter()
            .any(|d| d.code == 1001 && matches!(d.severity, DiagnosticSeverity::Warn)),
        "exceeding support_max_branches_per_layer must emit code-1001 warn; got {:?}",
        cap_out.diagnostics()
    );

    // AC-N3 on real geometry: the extreme (out-of-range) organic overrides run through the
    // full planner on a genuine overhang without panicking, still emit support, and never
    // produce a zero/negative-area region. Branch distance uses the manifest/canonical
    // minimum (1.0 mm) and the angles use the manifest maxima (60 / 85 deg, still
    // `angle_slow >= angle`): beyond those bounds the internal clamps only inflate tip
    // density / per-layer reach, and the manifest keeps such values out of live runs.
    let extreme_cfg = organic_planner_config(&[
        (
            "tree_support_branch_angle_organic",
            ConfigValue::Float(60.0),
        ),
        ("tree_support_angle_slow", ConfigValue::Float(85.0)),
        (
            "tree_support_branch_diameter_organic",
            ConfigValue::Float(0.01),
        ),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(1.0),
        ),
        ("tree_support_tip_diameter", ConfigValue::Float(99.0)),
        ("tree_support_top_rate", ConfigValue::Float(0.0)),
    ]);
    let extreme_out = run_organic_planner(&obj_overhang, 12, None, &extreme_cfg);
    let extreme_active: Vec<_> = extreme_out
        .entries()
        .iter()
        .filter(|e| e.decline_reason.is_none() && !e.roles.is_empty())
        .collect();
    assert!(
        !extreme_active.is_empty(),
        "extreme organic config on a real overhang must still emit support rows"
    );
    for e in extreme_active {
        for role in &e.roles {
            for region in &role.regions {
                let area = expolygon_area(region);
                assert!(
                    area > 0.0,
                    "extreme config emitted non-positive-area region (area {area}) at layer {} role {:?}",
                    e.global_layer_index,
                    role.role
                );
            }
        }
    }
}

fn organic_planner_config(overrides: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    map.insert("enable_support".into(), ConfigValue::Bool(true));
    map.insert(
        "support_type".into(),
        ConfigValue::String("tree(auto)".into()),
    );
    map.insert(
        "support_style".into(),
        ConfigValue::String("organic".into()),
    );
    map.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
    map.insert("layer_height".into(), ConfigValue::Float(0.2));
    map.insert(
        "independent_support_layer_height".into(),
        ConfigValue::Bool(true),
    );
    // Contract-required (packet 65): canonical brim keys at manifest defaults.
    // The organic engine never reads them; they are seeded only so
    // `SupportPlanner::from_config`'s contract-required reads succeed.
    map.insert("tree_support_auto_brim".into(), ConfigValue::Bool(true));
    map.insert("tree_support_brim_width".into(), ConfigValue::Float(3.0));
    map.insert("support_interface_top_layers".into(), ConfigValue::Int(0));
    map.insert(
        "support_interface_bottom_layers".into(),
        ConfigValue::Int(0),
    );
    for (k, v) in overrides {
        map.insert((*k).to_string(), v.clone());
    }
    ConfigView::from_map(map)
}

fn box_mesh_object(object_id: &str, boxes: &[[f32; 6]]) -> MeshObjectView {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for &[x0, y0, z0, x1, y1, z1] in boxes {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&[
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ]);
        let cube_tris = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        for [a, b, c] in cube_tris {
            triangles.push([base + a, base + b, base + c]);
        }
    }
    MeshObjectView {
        object_id: object_id.to_string(),
        vertices,
        triangles,
        paint_layers: Vec::new(),
    }
}

fn run_organic_planner(
    obj: &MeshObjectView,
    layer_count: u32,
    custom_analysis: Option<SupportAnalysisView>,
    cfg: &ConfigView,
) -> SupportGeometryOutput {
    run_organic_planner_with_height(obj, layer_count, 0.2, custom_analysis, cfg)
}

fn run_organic_planner_with_height(
    obj: &MeshObjectView,
    layer_count: u32,
    layer_height_mm: f32,
    custom_analysis: Option<SupportAnalysisView>,
    cfg: &ConfigView,
) -> SupportGeometryOutput {
    let layer_plan = LayerPlanView {
        layers: (0..layer_count)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: (i as f32 + 1.0) * layer_height_mm,
                effective_layer_height: layer_height_mm,
            })
            .collect(),
    };
    let segmentation = RegionSegmentationView {
        entries: (0..layer_count)
            .map(|i| RegionSegmentationViewEntry {
                object_id: obj.object_id.clone(),
                layer_index: i,
                region_origins: vec![RegionSourceOrigin {
                    region_id: "0".to_string(),
                    variant_chain: Vec::new(),
                }],
            })
            .collect(),
        region_support_configs: Vec::new(),
    };
    let analysis = custom_analysis.unwrap_or_else(|| SupportAnalysisView {
        family_assignments: vec![SupportFamilyAssignment {
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            variant_chain: Vec::new(),
            family_id: "tree".to_string(),
        }],
        ..Default::default()
    });
    let planner = SupportPlanner::from_config(cfg).expect("organic SupportPlanner config");
    let mut output = SupportGeometryOutput::new();
    planner
        .run_support_geometry_with_analysis(
            std::slice::from_ref(obj),
            &layer_plan,
            &segmentation,
            &analysis,
            &SupportGeometryView::default(),
            &mut output,
            cfg,
        )
        .expect("run_support_geometry");
    output
}

/// Default tree-family analysis plus per-layer `model_occupancy` rectangles for axis-aligned
/// `boxes` (`[x0, y0, z0, x1, y1, z1]`) on the 0.2 mm test layer grid (`z = (i + 1) * 0.2`),
/// so `TreeModelVolumes` sees the boxes as collision volumes.
fn box_occupancy_analysis(
    obj: &MeshObjectView,
    boxes: &[[f32; 6]],
    layer_count: u32,
) -> SupportAnalysisView {
    let mut model_occupancy = Vec::new();
    for l in 0..layer_count {
        let z = (l as f32 + 1.0) * 0.2;
        let polygons: Vec<ExPolygon> = boxes
            .iter()
            .filter(|b| b[2] < z - 1e-4 && z <= b[5] + 1e-4)
            .map(|b| rect_expoly(b[0], b[1], b[3], b[4]))
            .collect();
        if polygons.is_empty() {
            continue;
        }
        // exhaustive: occupancy fixture sets all five SupportAnalysisGeometryEntry fields
        model_occupancy.push(SupportAnalysisGeometryEntry {
            global_support_layer_index: l,
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            variant_chain: Vec::new(),
            polygons,
        });
    }
    SupportAnalysisView {
        family_assignments: vec![SupportFamilyAssignment {
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            variant_chain: Vec::new(),
            family_id: "tree".to_string(),
        }],
        model_occupancy,
        ..Default::default()
    }
}

fn layer_role_area_mm2(out: &SupportGeometryOutput, layer: u32, role: SupportPlanRole) -> f64 {
    out.entries()
        .iter()
        .filter(|e| e.decline_reason.is_none() && e.global_layer_index == layer as i32)
        .flat_map(|e| e.roles.iter())
        .filter(|r| r.role == role)
        .flat_map(|r| r.regions.iter())
        .map(expolygon_area)
        .sum::<f64>()
        / 1e8
}

#[test]
fn organic_keys_drive_distinct_measurable_branch_geometry() {
    // Elevated bridge [10,26]x[12,18]x[4.6,5.0] above a centered mid-air block
    // [15,21]x[12,18]x[2.0,3.2], with buildplate-only active so trunks detour
    // around the mid obstacle to x < 15 / x > 21. The angle checks below feed the
    // boxes' per-layer `model_occupancy` so the obstacle is a real collision volume
    // (without it the planner has no outlines and the block never constrains routing).
    let key_boxes = [
        [10.0, 12.0, 4.6, 26.0, 18.0, 5.0],
        [15.0, 12.0, 2.0, 21.0, 18.0, 3.2],
    ];
    let obj = box_mesh_object("ac4-keys", &key_boxes);
    let layers = 25u32;

    // 1. Determinism check across repeated identical planner runs.
    let base_cfg =
        organic_planner_config(&[("support_on_build_plate_only", ConfigValue::Bool(true))]);
    let run1 = run_organic_planner(&obj, layers, None, &base_cfg);
    let run2 = run_organic_planner(&obj, layers, None, &base_cfg);
    assert!(
        !run1.entries().is_empty(),
        "baseline organic run must plan entries"
    );
    assert_eq!(
        run1.entries(),
        run2.entries(),
        "AC-4: repeated organic SupportPlanner runs must be deterministic"
    );

    // 2. Tip-to-branch radius ramping: single sub-roof tip transitions from
    // min_radius near overhang down to branch_radius well above bp_radius.
    let single_tip_obj = box_mesh_object(
        "ac4-ramp",
        &[
            [2.0, 12.0, 0.0, 6.0, 16.0, 9.4],
            [12.0, 12.0, 9.0, 12.8, 12.8, 9.4],
        ],
    );
    let ramp_cfg = organic_planner_config(&[
        (
            "tree_support_branch_diameter_organic",
            ConfigValue::Float(3.0),
        ),
        ("tree_support_tip_diameter", ConfigValue::Float(0.6)),
        (
            "tree_support_branch_diameter_angle",
            ConfigValue::Float(0.0),
        ),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(5.0),
        ),
    ]);
    let ramp_out = run_organic_planner(&single_tip_obj, 47, None, &ramp_cfg);
    let sum_area = |out: &SupportGeometryOutput, range: std::ops::RangeInclusive<u32>| -> f64 {
        range
            .map(|l| layer_role_area_mm2(out, l, SupportPlanRole::SupportBody))
            .sum()
    };
    let lower_ramp = sum_area(&ramp_out, 24..=26);
    let upper_ramp = sum_area(&ramp_out, 41..=43);
    assert!(
        lower_ramp > upper_ramp * 1.4,
        "AC-4: organic branch cross-section must ramp from tip ({upper_ramp:.2} mm^2) to branch ({lower_ramp:.2} mm^2)"
    );

    // 3. tree_support_branch_angle_organic + tree_support_angle_slow both alter lower-layer reach.
    let narrow_angle = run_organic_planner(
        &obj,
        layers,
        Some(box_occupancy_analysis(&obj, &key_boxes, layers)),
        &organic_planner_config(&[
            ("support_on_build_plate_only", ConfigValue::Bool(true)),
            (
                "tree_support_branch_angle_organic",
                ConfigValue::Float(25.0),
            ),
            ("tree_support_angle_slow", ConfigValue::Float(10.0)),
        ]),
    );
    let wide_angle = run_organic_planner(
        &obj,
        layers,
        Some(box_occupancy_analysis(&obj, &key_boxes, layers)),
        &organic_planner_config(&[
            ("support_on_build_plate_only", ConfigValue::Bool(true)),
            (
                "tree_support_branch_angle_organic",
                ConfigValue::Float(58.0),
            ),
            ("tree_support_angle_slow", ConfigValue::Float(10.0)),
        ]),
    );
    let fast_slow = run_organic_planner(
        &obj,
        layers,
        Some(box_occupancy_analysis(&obj, &key_boxes, layers)),
        &organic_planner_config(&[
            ("support_on_build_plate_only", ConfigValue::Bool(true)),
            (
                "tree_support_branch_angle_organic",
                ConfigValue::Float(58.0),
            ),
            ("tree_support_angle_slow", ConfigValue::Float(42.0)),
        ]),
    );
    assert_ne!(
        narrow_angle.entries(),
        wide_angle.entries(),
        "tree_support_branch_angle_organic must produce distinct branch geometry"
    );
    assert_ne!(
        wide_angle.entries(),
        fast_slow.entries(),
        "tree_support_angle_slow must produce distinct collision-avoidance geometry"
    );

    // 4. tree_support_branch_diameter_organic drives trunk area above the bp_radius foot.
    let small_diam = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_organic",
                ConfigValue::Float(1.4),
            ),
            (
                "tree_support_branch_diameter_angle",
                ConfigValue::Float(0.0),
            ),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let big_diam = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_organic",
                ConfigValue::Float(4.8),
            ),
            (
                "tree_support_branch_diameter_angle",
                ConfigValue::Float(0.0),
            ),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let small_diam_area = sum_area(&small_diam, 24..=28);
    let big_diam_area = sum_area(&big_diam, 24..=28);
    assert!(
        big_diam_area > small_diam_area * 1.5,
        "tree_support_branch_diameter_organic must increase trunk cross-sectional area (small={small_diam_area:.2}, big={big_diam_area:.2})"
    );

    // 5. tree_support_tip_diameter drives upper tip area.
    let thin_tip = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_organic",
                ConfigValue::Float(3.0),
            ),
            ("tree_support_tip_diameter", ConfigValue::Float(0.4)),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let thick_tip = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_organic",
                ConfigValue::Float(3.0),
            ),
            ("tree_support_tip_diameter", ConfigValue::Float(2.0)),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let thin_tip_area = sum_area(&thin_tip, 41..=43);
    let thick_tip_area = sum_area(&thick_tip, 41..=43);
    assert!(
        thick_tip_area > thin_tip_area * 1.5,
        "tree_support_tip_diameter must increase upper tip cross-sectional area (thin={thin_tip_area:.2}, thick={thick_tip_area:.2})"
    );

    // 6. tree_support_branch_distance_organic and tree_support_top_rate drive distinct tip coverage.
    let plate = box_mesh_object(
        "ac4-plate",
        &[
            [0.0, 0.0, 0.0, 2.0, 2.0, 3.4],
            [8.0, 8.0, 3.0, 28.0, 28.0, 3.4],
        ],
    );
    let dense_dist = run_organic_planner(
        &plate,
        17,
        None,
        &organic_planner_config(&[(
            "tree_support_branch_distance_organic",
            ConfigValue::Float(0.6),
        )]),
    );
    let sparse_dist = run_organic_planner(
        &plate,
        17,
        None,
        &organic_planner_config(&[(
            "tree_support_branch_distance_organic",
            ConfigValue::Float(5.0),
        )]),
    );
    assert!(
        sum_area(&dense_dist, 12..=14) > sum_area(&sparse_dist, 12..=14) * 1.2,
        "tree_support_branch_distance_organic must alter upper support density"
    );

    let low_rate = run_organic_planner(
        &plate,
        17,
        None,
        &organic_planner_config(&[("tree_support_top_rate", ConfigValue::Percent(10.0))]),
    );
    let high_rate = run_organic_planner(
        &plate,
        17,
        None,
        &organic_planner_config(&[("tree_support_top_rate", ConfigValue::Percent(70.0))]),
    );
    assert_ne!(
        low_rate.entries(),
        high_rate.entries(),
        "tree_support_top_rate must drive distinct sampled branch geometry"
    );

    // 7. tree_support_branch_diameter_angle drives trunk flare above the bp_radius zone.
    let zero_flare = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_angle",
                ConfigValue::Float(0.0),
            ),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let steep_flare = run_organic_planner(
        &single_tip_obj,
        47,
        None,
        &organic_planner_config(&[
            (
                "tree_support_branch_diameter_angle",
                ConfigValue::Float(12.0),
            ),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(5.0),
            ),
        ]),
    );
    let zero_flare_area = sum_area(&zero_flare, 20..=26);
    let steep_flare_area = sum_area(&steep_flare, 20..=26);
    assert!(
        steep_flare_area > zero_flare_area * 1.3,
        "tree_support_branch_diameter_angle must widen lower trunk cross-section (zero={zero_flare_area:.2}, steep={steep_flare_area:.2})"
    );
}

#[test]
fn negative_constraints_blocked_candidates_and_foreign_territory_keepout() {
    let layers = 14u32;
    let obj = box_mesh_object("ac-n2", &[[10.0, 10.0, 2.2, 22.0, 18.0, 2.6]]);

    // Part A: blocked candidate emits SupportPlanDeclineReason::Blocked with zero support polygons.
    let blocked_analysis = SupportAnalysisView {
        candidates: vec![SupportAnalysisCandidate {
            id: 77,
            geometry: vec![rect_expoly(10.0, 10.0, 22.0, 18.0)],
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            global_layer_index: 10,
            z_units: mm_to_units(2.2),
            blocked: true,
            ..Default::default()
        }],
        family_assignments: vec![SupportFamilyAssignment {
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            variant_chain: Vec::new(),
            family_id: "tree".to_string(),
        }],
        ..Default::default()
    };
    let cfg = organic_planner_config(&[]);
    let blocked_out = run_organic_planner(&obj, layers, Some(blocked_analysis), &cfg);
    assert!(
        blocked_out.entries().iter().any(|e| {
            e.decline_reason == Some(SupportPlanDeclineReason::Blocked) && e.roles.is_empty()
        }),
        "blocked candidate must emit SupportPlanDeclineReason::Blocked with empty roles; got {:?}",
        blocked_out.entries()
    );
    assert!(
        blocked_out
            .entries()
            .iter()
            .filter(|e| e.decline_reason.is_none())
            .all(|e| e.roles.iter().all(|r| r.regions.is_empty())),
        "blocked candidate must not emit active organic support geometry"
    );

    // Part B: foreign non-tree support_territory is never overlapped by emitted organic roles.
    let foreign_zone = rect_expoly(10.0, 10.0, 16.0, 18.0);
    let foreign_chain = vec![(
        "support_type".to_string(),
        slicer_ir::slice_ir::PaintValue::Custom("normal".into()),
    )];
    let mut territory_entries = Vec::new();
    for l in 0..layers {
        // exhaustive: foreign-territory test fixture sets all five SupportAnalysisGeometryEntry fields
        territory_entries.push(SupportAnalysisGeometryEntry {
            global_support_layer_index: l,
            object_id: obj.object_id.clone(),
            region_id: "1".to_string(),
            variant_chain: foreign_chain.clone(),
            polygons: vec![foreign_zone.clone()],
        });
    }
    let territory_analysis = SupportAnalysisView {
        candidates: vec![SupportAnalysisCandidate {
            id: 78,
            geometry: vec![rect_expoly(10.0, 10.0, 22.0, 18.0)],
            object_id: obj.object_id.clone(),
            region_id: "0".to_string(),
            global_layer_index: 10,
            z_units: mm_to_units(2.2),
            ..Default::default()
        }],
        family_assignments: vec![
            SupportFamilyAssignment {
                object_id: obj.object_id.clone(),
                region_id: "0".to_string(),
                variant_chain: Vec::new(),
                family_id: "tree".to_string(),
            },
            SupportFamilyAssignment {
                object_id: obj.object_id.clone(),
                region_id: "1".to_string(),
                variant_chain: foreign_chain,
                family_id: "traditional-support".to_string(),
            },
        ],
        support_territory: territory_entries,
        ..Default::default()
    };
    let territory_out = run_organic_planner(&obj, layers, Some(territory_analysis), &cfg);
    let has_active_body = territory_out
        .entries()
        .iter()
        .any(|e| e.decline_reason.is_none() && e.roles.iter().any(|r| !r.regions.is_empty()));
    assert!(
        has_active_body,
        "unblocked region outside foreign territory must still plan organic support"
    );
    let foreign_slice = std::slice::from_ref(&foreign_zone);
    for entry in territory_out
        .entries()
        .iter()
        .filter(|e| e.decline_reason.is_none())
    {
        for role_reg in &entry.roles {
            let overlap = intersection_ex(&role_reg.regions, foreign_slice);
            let overlap_area: f64 = overlap.iter().map(expolygon_area).sum();
            assert!(
                overlap_area < 1e3,
                "AC-N2: organic role {:?} at layer {} overlapped foreign territory (area={overlap_area})",
                role_reg.role,
                entry.global_layer_index
            );
        }
    }
}

#[test]
fn organic_skeleton_wall_counts_honor_auto_threshold_tall_override_and_explicit_wall_count() {
    // 1. Auto (`tree_support_wall_count = 0`) with wide trunk (`8.0 mm > 5.0 mm`):
    //    emitted SupportPlanEntry skeletons mark lower wide trunk points with extra wall `1`
    //    and narrow upper tip points with `0`.
    let wide_obj = box_mesh_object(
        "wide-wall-obj",
        &[
            [0.0, 10.0, 0.0, 4.0, 40.0, 12.0],
            [10.0, 10.0, 10.0, 35.0, 40.0, 12.0],
        ],
    );
    let wide_auto_cfg = organic_planner_config(&[
        ("support_on_build_plate_only", ConfigValue::Bool(true)),
        ("support_top_z_distance", ConfigValue::Float(0.2)),
        ("tree_support_wall_count", ConfigValue::Int(0)),
        (
            "tree_support_branch_diameter_organic",
            ConfigValue::Float(8.0),
        ),
        ("tree_support_tip_diameter", ConfigValue::Float(0.8)),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(2.0),
        ),
    ]);
    let wide_auto_out = run_organic_planner(&wide_obj, 62, None, &wide_auto_cfg);
    let active_wide_auto: Vec<_> = wide_auto_out
        .entries()
        .iter()
        .filter(|e| e.decline_reason.is_none() && !e.roles.is_empty())
        .collect();
    assert!(!active_wide_auto.is_empty());
    assert!(
        active_wide_auto.iter().any(|e| {
            e.skeleton
                .as_ref()
                .is_some_and(|s| s.wall_counts.contains(&1))
                && e.provenance.iter().any(|p| p == "tree-branch-extra-wall")
        }),
        "auto wall_count=0 wide trunk must emit skeleton.wall_counts=1 and tree-branch-extra-wall provenance"
    );
    assert!(
        active_wide_auto.iter().any(|e| {
            e.skeleton
                .as_ref()
                .is_some_and(|s| s.wall_counts.iter().all(|&w| w == 0))
        }),
        "auto wall_count=0 narrow upper tips must keep skeleton.wall_counts=0"
    );

    // 2. Explicit `tree_support_wall_count = 1` and `2` on the identical wide fixture must
    //    never add an extra wall (`wall_counts` strictly `0` on every active entry).
    for explicit_count in [1_i64, 2] {
        let explicit_cfg = organic_planner_config(&[
            ("support_on_build_plate_only", ConfigValue::Bool(true)),
            ("support_top_z_distance", ConfigValue::Float(0.2)),
            ("tree_support_wall_count", ConfigValue::Int(explicit_count)),
            (
                "tree_support_branch_diameter_organic",
                ConfigValue::Float(8.0),
            ),
            ("tree_support_tip_diameter", ConfigValue::Float(0.8)),
            (
                "tree_support_branch_distance_organic",
                ConfigValue::Float(2.0),
            ),
        ]);
        let explicit_out = run_organic_planner(&wide_obj, 62, None, &explicit_cfg);
        let active_explicit: Vec<_> = explicit_out
            .entries()
            .iter()
            .filter(|e| e.decline_reason.is_none() && !e.roles.is_empty())
            .collect();
        assert!(!active_explicit.is_empty());
        for e in active_explicit {
            let skel = e.skeleton.as_ref().expect("active entry has skeleton");
            assert!(
                skel.wall_counts.iter().all(|&w| w == 0),
                "explicit wall_count={explicit_count} must emit wall_counts=0 at layer {}, got {:?}",
                e.global_layer_index,
                skel.wall_counts
            );
            assert!(
                !e.provenance.iter().any(|p| p == "tree-branch-extra-wall"),
                "explicit wall_count={explicit_count} must not emit tree-branch-extra-wall provenance at layer {}",
                e.global_layer_index
            );
        }
    }

    // 3. Auto (`tree_support_wall_count = 0`) tall tree (`print_z > 100.0 mm`) with narrow
    //    diameter (`1.6 mm < 5.0 mm`, `branch_diameter_angle = 0.0`): emits `1` above 100 mm
    //    and `0` on narrow mid-height layers below 50 mm.
    let tall_obj = box_mesh_object(
        "tall-wall-obj",
        &[
            [0.0, 10.0, 0.0, 4.0, 30.0, 108.0],
            [10.0, 10.0, 105.0, 22.0, 30.0, 108.0],
        ],
    );
    let tall_cfg = organic_planner_config(&[
        ("layer_height", ConfigValue::Float(1.0)),
        ("support_on_build_plate_only", ConfigValue::Bool(true)),
        ("support_top_z_distance", ConfigValue::Float(1.0)),
        ("tree_support_wall_count", ConfigValue::Int(0)),
        (
            "tree_support_branch_diameter_organic",
            ConfigValue::Float(1.6),
        ),
        (
            "tree_support_branch_diameter_angle",
            ConfigValue::Float(0.0),
        ),
        ("tree_support_tip_diameter", ConfigValue::Float(0.8)),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(2.0),
        ),
    ]);
    let tall_out = run_organic_planner_with_height(&tall_obj, 108, 1.0, None, &tall_cfg);
    let active_tall: Vec<_> = tall_out
        .entries()
        .iter()
        .filter(|e| e.decline_reason.is_none() && !e.roles.is_empty())
        .collect();
    assert!(
        active_tall.iter().any(|e| {
            e.anchor_z > mm_to_units(100.0)
                && e.skeleton
                    .as_ref()
                    .is_some_and(|s| s.wall_counts.contains(&1))
                && e.provenance.iter().any(|p| p == "tree-branch-extra-wall")
        }),
        "auto wall_count=0 tall branches above print_z=100mm must emit skeleton.wall_counts=1"
    );
    assert!(
        active_tall.iter().any(|e| {
            e.anchor_z > mm_to_units(5.0)
                && e.anchor_z < mm_to_units(50.0)
                && e.skeleton
                    .as_ref()
                    .is_some_and(|s| s.wall_counts.iter().all(|&w| w == 0))
        }),
        "narrow auto wall_count=0 branches below 50mm must keep skeleton.wall_counts=0"
    );

    // 4. Explicit `tree_support_wall_count = 1` on the tall fixture: canonical
    //    `generate_support_toolpaths` organic branch forces the double wall above
    //    `print_z = 100 mm` for every wall count, and never below it.
    let tall_one_cfg = organic_planner_config(&[
        ("layer_height", ConfigValue::Float(1.0)),
        ("support_on_build_plate_only", ConfigValue::Bool(true)),
        ("support_top_z_distance", ConfigValue::Float(1.0)),
        ("tree_support_wall_count", ConfigValue::Int(1)),
        (
            "tree_support_branch_diameter_organic",
            ConfigValue::Float(1.6),
        ),
        (
            "tree_support_branch_diameter_angle",
            ConfigValue::Float(0.0),
        ),
        ("tree_support_tip_diameter", ConfigValue::Float(0.8)),
        (
            "tree_support_branch_distance_organic",
            ConfigValue::Float(2.0),
        ),
    ]);
    let tall_one_out = run_organic_planner_with_height(&tall_obj, 108, 1.0, None, &tall_one_cfg);
    let active_tall_one: Vec<_> = tall_one_out
        .entries()
        .iter()
        .filter(|e| e.decline_reason.is_none() && !e.roles.is_empty())
        .collect();
    assert!(
        active_tall_one.iter().any(|e| {
            e.anchor_z > mm_to_units(100.0)
                && e.skeleton
                    .as_ref()
                    .is_some_and(|s| s.wall_counts.contains(&1))
        }),
        "explicit wall_count=1 tall branches above print_z=100mm must emit skeleton.wall_counts=1"
    );
    for e in active_tall_one
        .iter()
        .filter(|e| e.anchor_z <= mm_to_units(100.0))
    {
        let skel = e.skeleton.as_ref().expect("active entry has skeleton");
        assert!(
            skel.wall_counts.iter().all(|&w| w == 0),
            "explicit wall_count=1 must emit wall_counts=0 at or below 100mm (layer {}), got {:?}",
            e.global_layer_index,
            skel.wall_counts
        );
    }
}
