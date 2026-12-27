//! AC-4, AC-5 and AC-N3: canonical `smipGrid` interface geometry for
//! `traditional-support-interface-grid`.

#![allow(missing_docs)]

use std::sync::Arc;

use slicer_core::polygon_ops::{offset_polylines, OffsetJoinType};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, SupportPlanIR,
    SupportPlanRole, SupportPlanRoleRegion, UNITS_PER_MM,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;
use traditional_support_interface_grid::TraditionalSupportInterfaceGrid;

const FIXTURE_Z_MM: f32 = 0.3;
const INTERFACE_WIDTH_MM: f32 = 0.4;

fn config(angle: f64, loop_pattern: bool) -> ConfigView {
    config_with(&[
        ("enable_support", ConfigValue::Bool(true)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
        ("support_base_pattern_spacing", ConfigValue::Float(2.5)),
        ("support_angle", ConfigValue::Float(angle)),
        ("line_width", ConfigValue::Float(0.4)),
        ("support_interface_flow", ConfigValue::Percent(100.0)),
        ("support_interface_spacing", ConfigValue::Float(0.4)),
        ("support_bottom_interface_spacing", ConfigValue::Float(0.4)),
        ("support_style", ConfigValue::String("default".to_string())),
        (
            "support_interface_loop_pattern",
            ConfigValue::Bool(loop_pattern),
        ),
    ])
}

fn region(polygons: Vec<ExPolygon>) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .z(FIXTURE_Z_MM);
    for polygon in polygons {
        builder = builder.add_polygon(polygon);
    }
    builder.build()
}

fn roles_for(role: SupportPlanRole, polygons: Vec<ExPolygon>) -> Vec<SupportPlanRoleRegion> {
    vec![SupportPlanRoleRegion {
        role,
        regions: polygons,
    }]
}

fn plan(
    layer_index: u32,
    roles: Vec<SupportPlanRoleRegion>,
    top_contact: bool,
) -> PaintRegionLayerView {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl
    let entry = slicer_ir::SupportPlanEntry {
        global_layer_index: layer_index as i32,
        object_id: "obj1".into(),
        region_id: 1,
        family_id: "traditional".into(),
        roles,
        demand_ids: vec!["test-demand".into()],
        body_ids: vec!["test-body".into()],
        anchor_layer_index: layer_index,
        anchor_z: slicer_ir::mm_to_units(FIXTURE_Z_MM),
        skeleton: None,
        capabilities: if top_contact {
            vec!["support-top-contact".into()]
        } else {
            vec![]
        },
        provenance: vec!["test".into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    };
    PaintRegionLayerView::new(layer_index).with_support_plan(Arc::new(SupportPlanIR {
        entries: vec![entry],
        ..Default::default()
    }))
}

fn run(
    config: &ConfigView,
    layer_index: u32,
    roles: Vec<SupportPlanRoleRegion>,
    top_contact: bool,
) -> SupportOutputBuilder {
    let module = TraditionalSupportInterfaceGrid::from_config(config).unwrap();
    let mut output = SupportOutputBuilder::new();
    module
        .run_support(
            layer_index,
            &[region(vec![square_polygon(0.0, 0.0, 10.0)])],
            &plan(layer_index, roles, top_contact),
            &mut output,
            &mut slicer_sdk::LayerCollectionBuilder::new(),
            config,
        )
        .unwrap();
    output
}

fn segment_directions(path: &ExtrusionPath3D) -> Vec<f64> {
    path.points
        .windows(2)
        .filter_map(|window| {
            let dx = f64::from(window[1].x - window[0].x);
            let dy = f64::from(window[1].y - window[0].y);
            if dx == 0.0 && dy == 0.0 {
                return None;
            }
            Some(((dy.atan2(dx).to_degrees() % 180.0) + 180.0) % 180.0)
        })
        .collect()
}

fn angle_delta(a: f64, b: f64) -> f64 {
    let delta = (a - b).abs();
    delta.min(180.0 - delta)
}

fn has_direction(paths: &[(ExtrusionPath3D, bool)], target: f64) -> bool {
    paths.iter().any(|(path, _)| {
        let directions = segment_directions(path);
        !directions.is_empty()
            && directions
                .iter()
                .all(|direction| angle_delta(*direction, target) < 0.5)
    })
}

/// Independent oracle for the default holder's single-family path count on
/// the same fixture: regularize exactly as both holders do, then run one
/// family at `support_angle + 90°` at the canonical interface pitch.
fn default_holder_path_count(angle: f64) -> usize {
    let polygon = square_polygon(0.0, 0.0, 10.0);
    let roles = vec![SupportPlanRoleRegion {
        role: SupportPlanRole::TopInterface,
        regions: vec![polygon.clone()],
    }];
    let pitches =
        slicer_core::support_fill::support_pitches(0.4, 100.0, 2.5, 0.4, 0.4, 0.2).unwrap();
    let rendered = slicer_core::support_regularize::regularize_entry_roles(
        &roles,
        pitches.interface_flow_spacing_mm,
        pitches.top_pitch_mm,
        pitches.bottom_pitch_mm,
        false,
    )
    .unwrap_or_else(|| vec![(SupportPlanRole::TopInterface, vec![polygon])]);
    let spacing = slicer_ir::mm_to_units(pitches.top_pitch_mm);
    let angle_rad = (angle + 90.0).to_radians();
    let mut count = 0;
    for (role, regions) in &rendered {
        if *role != SupportPlanRole::TopInterface {
            continue;
        }
        for expoly in regions {
            count += slicer_core::support_fill::fill_rectilinear(
                expoly,
                spacing,
                angle_rad.cos(),
                angle_rad.sin(),
                FIXTURE_Z_MM,
                1.0,
                true,
                INTERFACE_WIDTH_MM,
            )
            .len();
        }
    }
    count
}

#[test]
fn grid_emits_two_families_on_every_layer_without_rotation() {
    let angle = 30.0;
    let config = config(angle, false);
    let roles = roles_for(
        SupportPlanRole::TopInterface,
        vec![square_polygon(0.0, 0.0, 10.0)],
    );
    let default_count = default_holder_path_count(angle);
    let mut direction_sets: Vec<Vec<f64>> = Vec::new();
    for layer_index in 0..4u32 {
        let output = run(&config, layer_index, roles.clone(), false);
        let paths = output.interface_paths();
        assert!(
            paths.len() > default_count,
            "layer {layer_index}: grid must emit strictly more paths than the default holder \
             (grid={}, default={default_count})",
            paths.len()
        );
        assert!(
            has_direction(paths, angle),
            "layer {layer_index}: support_angle family {angle} missing"
        );
        assert!(
            has_direction(paths, angle + 90.0),
            "layer {layer_index}: support_angle+90 family {} missing",
            angle + 90.0
        );
        let mut directions: Vec<f64> = paths
            .iter()
            .flat_map(|(path, _)| segment_directions(path))
            .map(|direction| (direction * 1000.0).round() / 1000.0)
            .collect();
        directions.sort_by(|a, b| a.total_cmp(b));
        directions.dedup_by(|a, b| angle_delta(*a, *b) < 0.01);
        for direction in &directions {
            assert!(
                angle_delta(*direction, angle) < 0.5 || angle_delta(*direction, angle + 90.0) < 0.5,
                "layer {layer_index}: unexpected fill direction {direction}"
            );
        }
        assert_eq!(
            directions.len(),
            2,
            "layer {layer_index}: expected exactly two line families, got {directions:?}"
        );
        direction_sets.push(directions);
    }
    for pair in direction_sets.windows(2) {
        assert_eq!(
            pair[0], pair[1],
            "grid must not rotate between layers: {direction_sets:?}"
        );
    }
}

#[test]
fn grid_pitch_matches_canonical_interface_pitch_on_both_families() {
    let config = config(0.0, false);
    let roles = roles_for(
        SupportPlanRole::TopInterface,
        vec![square_polygon(0.0, 0.0, 10.0)],
    );
    let output = run(&config, 0, roles, false);
    let pitches =
        slicer_core::support_fill::support_pitches(0.4, 100.0, 2.5, 0.4, 0.4, 0.2).unwrap();
    let expected_pitch = pitches.top_pitch_mm;
    assert!(
        (expected_pitch - 0.757).abs() < 0.005,
        "oracle pitch sanity: {expected_pitch}"
    );

    let mut horizontal_y: Vec<f32> = Vec::new();
    let mut vertical_x: Vec<f32> = Vec::new();
    for (path, _) in output.interface_paths() {
        assert_eq!(
            path.points.len(),
            2,
            "non-loop fill path must have 2 points"
        );
        let dx = path.points[1].x - path.points[0].x;
        let dy = path.points[1].y - path.points[0].y;
        if dy.abs() < 1e-4 {
            horizontal_y.push(path.points[0].y);
        } else if dx.abs() < 1e-4 {
            vertical_x.push(path.points[0].x);
        } else {
            panic!("unexpected sloped grid segment ({dx}, {dy}) at support_angle 0");
        }
        for point in &path.points {
            assert_eq!(point.width, INTERFACE_WIDTH_MM);
            assert_eq!(point.z, FIXTURE_Z_MM);
        }
    }
    horizontal_y.sort_by(|a, b| a.total_cmp(b));
    vertical_x.sort_by(|a, b| a.total_cmp(b));
    assert!(horizontal_y.len() >= 2 && vertical_x.len() >= 2);
    for values in [&horizontal_y, &vertical_x] {
        for pair in values.windows(2) {
            let delta = pair[1] - pair[0];
            assert!(
                (delta - expected_pitch).abs() < 0.01,
                "line pitch {delta} must equal canonical interface pitch {expected_pitch}"
            );
        }
    }
}

fn is_closed_multipoint(path: &ExtrusionPath3D) -> bool {
    path.points.len() > 2
        && path.points.first().map(|p| (p.x, p.y)) == path.points.last().map(|p| (p.x, p.y))
}

fn point_strictly_inside_expolygons(
    point_mm: (f32, f32),
    polys: &[ExPolygon],
    boundary_tol_units: f64,
) -> bool {
    let px = point_mm.0 as f64 * UNITS_PER_MM;
    let py = point_mm.1 as f64 * UNITS_PER_MM;
    let ring_contains = |ring: &[Point2]| -> bool {
        let n = ring.len();
        let mut inside = false;
        for i in 0..n {
            let a = ring[i];
            let b = ring[(i + 1) % n];
            let ax = a.x as f64;
            let ay = a.y as f64;
            let bx = b.x as f64;
            let by = b.y as f64;
            if (ay > py) != (by > py) {
                let x_int = ax + (py - ay) * (bx - ax) / (by - ay);
                if px < x_int {
                    inside = !inside;
                }
            }
        }
        inside
    };
    polys.iter().any(|expoly| {
        let on_boundary = |ring: &[Point2]| -> bool {
            let n = ring.len();
            (0..n).any(|i| {
                let a = ring[i];
                let b = ring[(i + 1) % n];
                let ax = a.x as f64;
                let ay = a.y as f64;
                let bx = b.x as f64;
                let by = b.y as f64;
                let dx = bx - ax;
                let dy = by - ay;
                let cross = (px - ax) * dy - (py - ay) * dx;
                let seg_len = dx.hypot(dy).max(1.0);
                cross.abs() <= boundary_tol_units * seg_len
                    && px >= ax.min(bx) - boundary_tol_units
                    && px <= ax.max(bx) + boundary_tol_units
                    && py >= ay.min(by) - boundary_tol_units
                    && py <= ay.max(by) + boundary_tol_units
            })
        };
        if on_boundary(&expoly.contour.points)
            || expoly.holes.iter().any(|hole| on_boundary(&hole.points))
        {
            return false;
        }
        if !ring_contains(&expoly.contour.points) {
            return false;
        }
        !expoly.holes.iter().any(|hole| ring_contains(&hole.points))
    })
}

#[test]
fn grid_honours_contact_loops_and_trims_its_fill() {
    let polygons = vec![
        square_polygon(0.0, 0.0, 10.0),
        square_polygon(20.0, 0.0, 10.0),
    ];
    let roles = roles_for(SupportPlanRole::TopInterface, polygons.clone());
    let config_false = config(0.0, false);
    let config_true = config(0.0, true);
    let run_with = |config: &ConfigView| {
        let module = TraditionalSupportInterfaceGrid::from_config(config).unwrap();
        let mut output = SupportOutputBuilder::new();
        module
            .run_support(
                0,
                &[region(polygons.clone())],
                &plan(0, roles.clone(), true),
                &mut output,
                &mut slicer_sdk::LayerCollectionBuilder::new(),
                config,
            )
            .unwrap();
        output
    };
    let output_false = run_with(&config_false);
    let output_true = run_with(&config_true);

    assert!(
        output_false
            .interface_paths()
            .iter()
            .all(|(path, _)| !is_closed_multipoint(path)),
        "loop key false must not emit loop paths"
    );
    let loops: Vec<&ExtrusionPath3D> = output_true
        .interface_paths()
        .iter()
        .filter(|(path, is_top)| *is_top && is_closed_multipoint(path))
        .map(|(path, _)| path)
        .collect();
    assert!(
        !loops.is_empty(),
        "loop key true must emit at least one closed contact loop"
    );
    for path in &loops {
        assert_eq!(path.role, ExtrusionRole::SupportInterface);
        assert_eq!(path.speed_factor, 1.0);
        for point in &path.points {
            assert_eq!(point.width, INTERFACE_WIDTH_MM);
            assert_eq!(point.z, FIXTURE_Z_MM);
        }
    }
    // One contact loop per top-interface island: loops must cover both islands.
    assert!(
        loops
            .iter()
            .any(|path| path.points.iter().any(|point| point.x < 10.0)),
        "first island must carry a contact loop"
    );
    assert!(
        loops
            .iter()
            .any(|path| path.points.iter().any(|point| point.x > 20.0)),
        "second island must carry a contact loop"
    );

    let scan_of = |output: &SupportOutputBuilder| -> Vec<ExtrusionPath3D> {
        output
            .interface_paths()
            .iter()
            .filter(|(path, is_top)| *is_top && !is_closed_multipoint(path))
            .map(|(path, _)| path.clone())
            .collect()
    };
    let scan_false = scan_of(&output_false);
    let scan_true = scan_of(&output_true);
    assert!(!scan_false.is_empty() && !scan_true.is_empty());
    for path in &scan_true {
        assert_ne!(path.role, ExtrusionRole::SupportMaterial);
    }
    let path_length = |paths: &[ExtrusionPath3D]| -> f64 {
        paths
            .iter()
            .flat_map(|path| path.points.windows(2))
            .map(|pair| f64::from(pair[1].x - pair[0].x).hypot(f64::from(pair[1].y - pair[0].y)))
            .sum()
    };
    let length_false = path_length(&scan_false);
    let length_true = path_length(&scan_true);
    assert!(
        length_true < 0.95 * length_false,
        "loop trim must shorten the grid fill: true={length_true} false={length_false}"
    );

    let loop_lines: Vec<Vec<Point2>> = loops
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|point| Point2::from_mm(point.x, point.y))
                .collect()
        })
        .collect();
    let trim = offset_polylines(&loop_lines, 0.6 * 1.1, OffsetJoinType::Square);
    assert!(!trim.is_empty());
    for path in &scan_true {
        for point in &path.points {
            assert!(
                !point_strictly_inside_expolygons((point.x, point.y), &trim, 2.0),
                "grid scan-fill vertex ({}, {}) lies strictly inside the loop trim band",
                point.x,
                point.y
            );
        }
    }
}

#[test]
fn role_stamps_match_the_default_holder_table() {
    let config = config(0.0, false);
    let polygons = vec![square_polygon(0.0, 0.0, 10.0)];

    // TopInterface -> SupportInterface, is_top = true.
    let top = run(
        &config,
        0,
        roles_for(SupportPlanRole::TopInterface, polygons.clone()),
        false,
    );
    assert!(!top.interface_paths().is_empty());
    assert!(top.support_paths().is_empty() && top.raft_paths().is_empty());
    for (path, is_top) in top.interface_paths() {
        assert_eq!(path.role, ExtrusionRole::SupportInterface);
        assert!(*is_top);
        assert_ne!(path.role, ExtrusionRole::SupportMaterial);
    }

    // BottomInterface -> SupportInterface, is_top = false.
    let bottom = run(
        &config,
        0,
        roles_for(SupportPlanRole::BottomInterface, polygons.clone()),
        false,
    );
    assert!(!bottom.interface_paths().is_empty());
    assert!(bottom.support_paths().is_empty() && bottom.raft_paths().is_empty());
    for (path, is_top) in bottom.interface_paths() {
        assert_eq!(path.role, ExtrusionRole::SupportInterface);
        assert!(!*is_top);
        assert_ne!(path.role, ExtrusionRole::SupportBaseInterface);
        assert_ne!(path.role, ExtrusionRole::SupportMaterial);
    }

    // BaseInterface -> SupportBaseInterface, is_top = true.
    let base = run(
        &config,
        0,
        roles_for(SupportPlanRole::BaseInterface, polygons.clone()),
        false,
    );
    assert!(!base.interface_paths().is_empty());
    assert!(base.support_paths().is_empty() && base.raft_paths().is_empty());
    for (path, is_top) in base.interface_paths() {
        assert_eq!(path.role, ExtrusionRole::SupportBaseInterface);
        assert!(*is_top);
        assert_ne!(path.role, ExtrusionRole::SupportMaterial);
    }

    // AC-N3: no body or raft emission from the interface-grid holder.
    for role in [SupportPlanRole::SupportBody, SupportPlanRole::RaftRelated] {
        let output = run(&config, 0, roles_for(role, polygons.clone()), false);
        assert!(
            output.interface_paths().is_empty(),
            "{role:?} must emit no interface paths"
        );
        assert!(
            output.support_paths().is_empty(),
            "{role:?} must emit no SupportMaterial paths"
        );
        assert!(
            output.raft_paths().is_empty(),
            "{role:?} must emit no raft paths"
        );
    }

    // Mixed plan: only interface roles, never SupportMaterial, never
    // SupportBaseInterface for a top/bottom region.
    let mixed = run(
        &config,
        0,
        vec![
            SupportPlanRoleRegion {
                role: SupportPlanRole::SupportBody,
                regions: vec![square_polygon(15.0, 0.0, 8.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::RaftRelated,
                regions: vec![square_polygon(15.0, 15.0, 8.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::TopInterface,
                regions: vec![square_polygon(0.0, 0.0, 8.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::BottomInterface,
                regions: vec![square_polygon(25.0, 0.0, 8.0)],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::BaseInterface,
                regions: vec![square_polygon(0.0, 25.0, 8.0)],
            },
        ],
        false,
    );
    assert!(mixed.support_paths().is_empty());
    assert!(mixed.raft_paths().is_empty());
    assert!(!mixed.interface_paths().is_empty());
    assert!(mixed.interface_paths().iter().all(|(path, _)| {
        matches!(
            path.role,
            ExtrusionRole::SupportInterface | ExtrusionRole::SupportBaseInterface
        )
    }));
    // is_top=false entries are BottomInterface only -> SupportInterface.
    for (path, is_top) in mixed.interface_paths() {
        if !*is_top {
            assert_eq!(path.role, ExtrusionRole::SupportInterface);
        }
    }
    // Two families for each of the three interface regions (8 mm squares).
    let base = run(
        &config,
        0,
        roles_for(
            SupportPlanRole::TopInterface,
            vec![square_polygon(0.0, 0.0, 8.0)],
        ),
        false,
    );
    assert!(base.interface_paths().len() >= 2);
}
