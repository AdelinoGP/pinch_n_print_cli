//! Steep-overhang wall reversal primitive — packet orca-feature-gaps_55.
//!
//! Expected values are hand-derived from canonical `detect_steep_overhang`
//! (`PerimeterGenerator.cpp`) and `thick_polyline_to_multi_path`
//! (`VariableWidth.cpp`), never captured from the implementation.

use slicer_core::perimeter_utils::{
    canonical_segment_widths, default_feature_flags, has_supported_portion, is_steep_wall,
    island_of, reorient_steep_walls, reverse_wall_loop, segments_exit, select_lower_rings,
    LowerFootprint, SteepOverhangParams, SteepWall, SteepWallMeta, NO_ISLAND,
};
use slicer_ir::slice_ir::BoundingBox2;
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, ExtrusionRole, LoopType, Point2, Point3WithWidth, Polygon,
    WallBoundaryType, WallLoop, WidthProfile,
};

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(min_x, min_y),
                Point2::from_mm(max_x, min_y),
                Point2::from_mm(max_x, max_y),
                Point2::from_mm(min_x, max_y),
            ],
        },
        holes: Vec::new(),
    }
}

fn point(x: f32, y: f32) -> Point3WithWidth {
    // exhaustive: test helper pins every Point3WithWidth field for geometry fixtures.
    Point3WithWidth {
        x,
        y,
        z: 0.0,
        width: 0.0,
        flow_factor: 1.0,
        overhang_quartile: None,
        dist_to_top_mm: 0.0,
        overhang_distance_mm: None,
    }
}

fn polyline(points: &[(f32, f32)], width: f32) -> Vec<Point3WithWidth> {
    points
        .iter()
        .map(|&(x, y)| Point3WithWidth {
            width,
            ..point(x, y)
        })
        .collect()
}

fn uniform(width: f32, len: usize) -> Vec<f32> {
    vec![width; len]
}

fn view<'a>(
    points: &'a [Point3WithWidth],
    widths: &'a [f32],
    is_closed: bool,
    is_contour: bool,
    is_outer: bool,
    island: usize,
) -> SteepWall<'a> {
    // exhaustive: test helper pins every SteepWall field for a direct geometry fixture.
    SteepWall {
        points,
        widths,
        is_closed,
        is_contour,
        is_outer,
        island,
    }
}

fn closed_loop_points(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> Vec<Point3WithWidth> {
    let mut points = polyline(
        &[
            (min_x, min_y),
            (max_x, min_y),
            (max_x, max_y),
            (min_x, max_y),
            (min_x, min_y),
        ],
        0.45,
    );
    // Width is set by callers through `wall_loop`.
    for p in &mut points {
        p.width = 0.45;
    }
    points
}

fn wall_loop(
    points: Vec<Point3WithWidth>,
    widths: Vec<f32>,
    perimeter_index: u32,
    loop_type: LoopType,
) -> WallLoop {
    let feature_flags = vec![default_feature_flags(); points.len()];
    // exhaustive: test fixture pins every WallLoop field for reversal tests.
    WallLoop {
        perimeter_index,
        loop_type,
        // exhaustive: test fixture pins every ExtrusionPath3D field for wall loops.
        path: ExtrusionPath3D {
            points,
            role: if perimeter_index == 0 {
                ExtrusionRole::OuterWall
            } else {
                ExtrusionRole::InnerWall
            },
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        width_profile: WidthProfile { widths },
        feature_flags,
        boundary_type: WallBoundaryType::Interior,
    }
}

fn meta(is_closed: bool, is_contour: bool, is_outer: bool, island: usize) -> SteepWallMeta {
    SteepWallMeta {
        is_closed,
        is_contour,
        is_outer,
        island,
    }
}

fn bbox(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> BoundingBox2 {
    BoundingBox2 {
        min: Point2::from_mm(min_x, min_y),
        max: Point2::from_mm(max_x, max_y),
    }
}

fn assert_reversed(before: &WallLoop, after: &WallLoop) {
    let mut expected_points = before.path.points.clone();
    expected_points.reverse();
    assert_eq!(after.path.points, expected_points);
    let mut expected_widths = before.width_profile.widths.clone();
    expected_widths.reverse();
    assert_eq!(after.width_profile.widths, expected_widths);
    let mut expected_flags = before.feature_flags.clone();
    expected_flags.reverse();
    assert_eq!(after.feature_flags, expected_flags);
}

#[test]
fn threshold_zero_is_steep_without_a_boundary() {
    let points = polyline(&[(-1.0, 0.0), (1.0, 0.0)], 0.45);
    let widths = uniform(0.45, points.len());
    let lower = LowerFootprint::new(&[], false, 0.4);
    let params = SteepOverhangParams {
        threshold_value: 0.0,
        threshold_is_percent: false,
        ..SteepOverhangParams::default()
    };
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn fifty_percent_is_steep_only_when_the_wall_leaves_the_footprint() {
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], true, 0.4);
    let params = SteepOverhangParams::default(); // 50% of width, second arm off

    let inside = polyline(&[(2.0, 5.0), (8.0, 5.0)], 0.45);
    let inside_widths = uniform(0.45, inside.len());
    assert!(!is_steep_wall(
        &view(&inside, &inside_widths, false, true, true, 0),
        &lower,
        &params
    ));

    let leaving = polyline(&[(-1.0, 5.0), (11.0, 5.0)], 0.45);
    let leaving_widths = uniform(0.45, leaving.len());
    assert!(is_steep_wall(
        &view(&leaving, &leaving_widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn literal_threshold_above_half_width_requires_a_deeper_overhang() {
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], true, 0.4);
    let params = SteepOverhangParams {
        threshold_value: 1.0,
        threshold_is_percent: false,
        ..SteepOverhangParams::default()
    };
    // offset = 1.0 - 0.5 * 0.45 = 0.775 mm.
    let half_mm = polyline(&[(2.0, 5.0), (10.5, 5.0)], 0.45);
    let half_widths = uniform(0.45, half_mm.len());
    assert!(!is_steep_wall(
        &view(&half_mm, &half_widths, false, true, true, 0),
        &lower,
        &params
    ));
    let full_mm = polyline(&[(2.0, 5.0), (11.0, 5.0)], 0.45);
    let full_widths = uniform(0.45, full_mm.len());
    assert!(is_steep_wall(
        &view(&full_mm, &full_widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn per_segment_width_is_the_threshold_base() {
    // threshold = 150% -> offset = 1.5w - 0.5w = w.
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], true, 0.4);
    let params = SteepOverhangParams {
        threshold_value: 150.0,
        threshold_is_percent: true,
        second_arm: false,
        ..SteepOverhangParams::default()
    };

    // Supported segments at 0.45 mm, then a 0.30 mm run whose centerline
    // reaches 0.40 mm beyond the previous edge (x = 10). For w = 0.30 the
    // offset is 0.30 < 0.40 -> exits.
    let points = polyline(&[(2.0, 5.0), (9.0, 5.0), (9.1, 5.0), (10.4, 5.0)], 0.0);
    let widths = vec![0.45, 0.45, 0.30, 0.30];
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &params
    ));

    // Replacing the run's width with the 0.45 role width gives offset 0.45,
    // which is greater than the 0.40 excursion -> no exit.
    let role_points = polyline(&[(2.0, 5.0), (9.0, 5.0), (9.1, 5.0), (10.4, 5.0)], 0.45);
    let role_widths = uniform(0.45, role_points.len());
    assert!(!is_steep_wall(
        &view(&role_points, &role_widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn canonical_segment_widths_split_ramps_and_take_the_max() {
    // 0.50 -> 0.75 ramp: delta 0.25 > 0.05 -> ceil(0.25 / 0.05) = 5 sub-lines,
    // widths max(a, b) = 0.55, 0.60, 0.65, 0.70, 0.75.
    let points = polyline(&[(0.0, 0.0), (12.0, 0.0)], 0.0);
    let widths = vec![0.50, 0.75];
    let paths = canonical_segment_widths(&points, &widths);
    assert_eq!(paths.len(), 5);
    for (path, expected) in paths.iter().zip([0.55, 0.60, 0.65, 0.70, 0.75]) {
        assert!(
            (path.width_mm - expected).abs() < 1e-5,
            "expected sub-line width {expected}, got {}",
            path.width_mm
        );
        assert!(path.points.len() >= 2);
    }
    assert_eq!(paths[0].points[0], Point2::from_mm(0.0, 0.0));
    assert_eq!(
        *paths.last().unwrap().points.last().unwrap(),
        Point2::from_mm(12.0, 0.0)
    );

    // Uniform widths stay one path with all vertices.
    let uniform_points = polyline(&[(0.0, 0.0), (5.0, 0.0), (10.0, 0.0)], 0.45);
    let uniform_widths = uniform(0.45, uniform_points.len());
    let uniform_paths = canonical_segment_widths(&uniform_points, &uniform_widths);
    assert_eq!(uniform_paths.len(), 1);
    assert!((uniform_paths[0].width_mm - 0.45).abs() < 1e-6);
    assert_eq!(uniform_paths[0].points.len(), 3);

    // Widths within MERGE_TOLERANCE (1e-4 mm) merge into the running path's
    // first width, never replacing it.
    let merge_points = polyline(&[(0.0, 0.0), (1.0, 0.0), (2.0, 0.0), (3.0, 0.0)], 0.0);
    let merge_widths = vec![0.45, 0.45, 0.45005, 0.45005];
    let merged = canonical_segment_widths(&merge_points, &merge_widths);
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].width_mm, 0.45);
    assert_eq!(merged[0].points.len(), 4);
}

#[test]
fn no_overhang_area_is_never_steep_above_epsilon() {
    // The region lies inside the previous footprint: `overhang_areas` empty.
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], false, 0.4);
    assert!(!lower.unioned.is_empty());
    let points = polyline(&[(-5.0, 5.0), (15.0, 5.0)], 0.45);
    let widths = uniform(0.45, points.len());
    for params in [
        SteepOverhangParams::default(),
        SteepOverhangParams {
            threshold_value: 1.0,
            threshold_is_percent: false,
            ..SteepOverhangParams::default()
        },
        SteepOverhangParams {
            threshold_value: 10.0,
            threshold_is_percent: true,
            ..SteepOverhangParams::default()
        },
    ] {
        assert!(!is_steep_wall(
            &view(&points, &widths, false, true, true, 0),
            &lower,
            &params
        ));
    }
    // threshold < EPSILON still fires.
    let zero = SteepOverhangParams {
        threshold_value: 0.0,
        threshold_is_percent: false,
        ..SteepOverhangParams::default()
    };
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &zero
    ));
}

#[test]
fn empty_boundary_with_overhang_is_steep() {
    let lower = LowerFootprint::new(&[], true, 0.4);
    assert!(lower.unioned.is_empty());
    let points = polyline(&[(0.0, 0.0), (1.0, 0.0)], 0.45);
    let widths = uniform(0.45, points.len());
    let params = SteepOverhangParams::default();
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn second_arm_fires_beyond_half_nozzle() {
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], true, 0.4);
    let arachne_params = SteepOverhangParams {
        threshold_value: 1.0,
        threshold_is_percent: false,
        second_arm: true,
        ..SteepOverhangParams::default()
    };
    let classic_params = SteepOverhangParams {
        second_arm: false,
        ..arachne_params.clone()
    };

    // Centerline 0.5 mm beyond the previous edge: threshold offset 0.775 does
    // not fire, but 0.5 > 0.5 * nozzle (0.2) fires the arachne second arm.
    let half_mm = polyline(&[(2.0, 5.0), (10.5, 5.0)], 0.45);
    let half_widths = uniform(0.45, half_mm.len());
    assert!(is_steep_wall(
        &view(&half_mm, &half_widths, false, true, true, 0),
        &lower,
        &arachne_params
    ));
    assert!(!is_steep_wall(
        &view(&half_mm, &half_widths, false, true, true, 0),
        &lower,
        &classic_params
    ));

    // 0.1 mm excursion fires neither arm.
    let tenth_mm = polyline(&[(2.0, 5.0), (10.1, 5.0)], 0.45);
    let tenth_widths = uniform(0.45, tenth_mm.len());
    assert!(!is_steep_wall(
        &view(&tenth_mm, &tenth_widths, false, true, true, 0),
        &lower,
        &arachne_params
    ));
}

#[test]
fn lower_footprint_is_unioned() {
    // Two touching previous-layer regions sharing the edge x = 5. Their union
    // is [0,10] x [0,10]; at width 0.45 and 10% threshold the offset is
    // 0.045 - 0.225 = -0.18, so a wall along x = 5 is well inside the union.
    let touching = vec![rect(0.0, 0.0, 5.0, 10.0), rect(5.0, 0.0, 10.0, 10.0)];
    let lower = LowerFootprint::new(&touching, true, 0.4);
    assert_eq!(lower.unioned.len(), 1);
    let params = SteepOverhangParams {
        threshold_value: 10.0,
        threshold_is_percent: true,
        ..SteepOverhangParams::default()
    };
    let points = polyline(&[(5.0, 2.0), (5.0, 8.0)], 0.45);
    let widths = uniform(0.45, points.len());
    assert!(!is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &params
    ));

    // Discriminator: without the union, each shrunk rectangle leaves a
    // channel along x = 5, so the same wall exits.
    let ununioned = LowerFootprint {
        unioned: touching,
        ..lower.clone()
    };
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &ununioned,
        &params
    ));
}

#[test]
fn bbox_selection_keeps_whole_rings_and_drops_the_rest() {
    // Lower island [0,2] x [0,2]; wall bbox at x = 2.3 has all lower vertices
    // strictly left, so the ring is dropped. A literal 1.0 mm threshold has
    // offset 0.775 mm, which would reach the wall if the ring were kept.
    let lower_island = rect(0.0, 0.0, 2.0, 2.0);
    let wall_bbox = bbox(2.3, 3.0, 2.3, 4.0);
    assert!(select_lower_rings(std::slice::from_ref(&lower_island), &wall_bbox).is_empty());

    let lower = LowerFootprint::new(std::slice::from_ref(&lower_island), true, 0.4);
    let params = SteepOverhangParams {
        threshold_value: 1.0,
        threshold_is_percent: false,
        ..SteepOverhangParams::default()
    };
    let points = polyline(&[(2.3, 3.0), (2.3, 4.0)], 0.45);
    let widths = uniform(0.45, points.len());
    assert!(is_steep_wall(
        &view(&points, &widths, false, true, true, 0),
        &lower,
        &params
    ));

    // Kept rings are never clipped and holes follow their own keep/drop test.
    let mut holed = rect(0.0, 0.0, 10.0, 10.0);
    holed.holes.push(Polygon {
        points: vec![
            Point2::from_mm(4.0, 4.0),
            Point2::from_mm(4.0, 6.0),
            Point2::from_mm(6.0, 6.0),
            Point2::from_mm(6.0, 4.0),
        ],
    });
    let overlapping = bbox(0.5, 0.5, 5.5, 5.5);
    let kept = select_lower_rings(std::slice::from_ref(&holed), &overlapping);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].contour, holed.contour, "kept contour must be whole");
    assert_eq!(
        kept[0].holes, holed.holes,
        "intersecting hole is kept whole"
    );

    // Bbox that excludes the hole drops it, filling the hole in the kept
    // contour (canonical Polygons offset semantics).
    let hole_dropped = bbox(0.5, 0.5, 3.0, 3.0);
    let kept = select_lower_rings(std::slice::from_ref(&holed), &hole_dropped);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].contour, holed.contour);
    assert!(kept[0].holes.is_empty());
}

#[test]
fn hole_edges_count_as_boundary() {
    let mut island = rect(0.0, 0.0, 10.0, 10.0);
    island.holes.push(Polygon {
        points: vec![
            Point2::from_mm(4.0, 4.0),
            Point2::from_mm(4.0, 6.0),
            Point2::from_mm(6.0, 6.0),
            Point2::from_mm(6.0, 4.0),
        ],
    });
    let lower = LowerFootprint::new(&[island], true, 0.4);
    let params = SteepOverhangParams::default(); // 50% -> offset 0

    // Wall crossing the hole exits the lower footprint through the hole edge.
    let crossing = polyline(&[(2.0, 5.0), (8.0, 5.0)], 0.45);
    let crossing_widths = uniform(0.45, crossing.len());
    assert!(is_steep_wall(
        &view(&crossing, &crossing_widths, false, true, true, 0),
        &lower,
        &params
    ));

    // Wall strictly in the solid part does not exit.
    let solid = polyline(&[(1.0, 2.0), (3.0, 2.0)], 0.45);
    let solid_widths = uniform(0.45, solid.len());
    assert!(!is_steep_wall(
        &view(&solid, &solid_widths, false, true, true, 0),
        &lower,
        &params
    ));
}

#[test]
fn flags_are_per_island_and_class_wide() {
    // island0 outer contour [0,20]^2; its lower support covers only [1,11]^2
    // plus island1's block [29,-1]-[41,11]. Island0's outer contour and hole B
    // ([10,12]^2, crossing x = 11) leave the lower footprint; hole A
    // ([2,4]^2) and island1's contour ([30,40]x[0,10]) are fully supported.
    let mut island0 = rect(0.0, 0.0, 20.0, 20.0);
    island0.holes.push(Polygon {
        points: vec![
            Point2::from_mm(2.0, 2.0),
            Point2::from_mm(2.0, 4.0),
            Point2::from_mm(4.0, 4.0),
            Point2::from_mm(4.0, 2.0),
        ],
    });
    island0.holes.push(Polygon {
        points: vec![
            Point2::from_mm(10.0, 10.0),
            Point2::from_mm(10.0, 12.0),
            Point2::from_mm(12.0, 12.0),
            Point2::from_mm(12.0, 10.0),
        ],
    });
    let island1 = rect(30.0, 0.0, 40.0, 10.0);
    let islands = vec![island0, island1];
    assert_eq!(island_of(1.5, 1.5, &islands), Some(0));
    assert_eq!(island_of(11.0, 11.0, &islands), None, "inside hole B");
    assert_eq!(island_of(3.0, 3.0, &islands), None, "inside hole A");
    assert_eq!(island_of(35.0, 5.0, &islands), Some(1));

    let lower = LowerFootprint::new(
        &[rect(1.0, 1.0, 11.0, 11.0), rect(29.0, -1.0, 41.0, 11.0)],
        true,
        0.4,
    );
    let params = SteepOverhangParams::default(); // 50%, offset 0

    let mut walls = vec![
        wall_loop(
            closed_loop_points(0.0, 0.0, 20.0, 20.0),
            uniform(0.45, 5),
            0,
            LoopType::Outer,
        ),
        wall_loop(
            closed_loop_points(2.0, 2.0, 4.0, 4.0),
            uniform(0.45, 5),
            1,
            LoopType::Inner,
        ),
        wall_loop(
            closed_loop_points(10.0, 10.0, 12.0, 12.0),
            uniform(0.45, 5),
            1,
            LoopType::Inner,
        ),
        wall_loop(
            closed_loop_points(30.0, 0.0, 40.0, 10.0),
            uniform(0.45, 5),
            0,
            LoopType::Outer,
        ),
    ];
    let before = walls.clone();
    let metas = vec![
        meta(true, true, true, 0),
        meta(true, false, false, 0),
        meta(true, false, false, 0),
        meta(true, true, true, 1),
    ];
    let mut refs: Vec<&mut WallLoop> = walls.iter_mut().collect();
    reorient_steep_walls(&mut refs, &metas, &lower, &params);

    assert_reversed(&before[0], &walls[0]); // island0 contour steep
    assert_reversed(&before[1], &walls[1]); // class-wide: hole flag set by hole B
    assert_reversed(&before[2], &walls[2]); // island0 hole B steep
    assert_eq!(before[3], walls[3], "island1 is supported, not reversed");
}

#[test]
fn open_wall_marks_the_hole_class_and_is_not_reversed() {
    let island0 = rect(0.0, 0.0, 20.0, 20.0);
    let islands = vec![island0];
    assert_eq!(island_of(12.0, 10.0, &islands), Some(0));
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 8.0, 8.0)], true, 0.4);
    let params = SteepOverhangParams::default();

    let open_points = polyline(&[(10.0, 10.0), (15.0, 10.0)], 0.45);
    let open_widths = uniform(0.45, open_points.len());
    let mut walls = vec![
        wall_loop(open_points.clone(), open_widths.clone(), 0, LoopType::Outer),
        wall_loop(
            closed_loop_points(2.0, 2.0, 4.0, 4.0),
            uniform(0.45, 5),
            1,
            LoopType::Inner,
        ),
    ];
    let before = walls.clone();
    let metas = vec![
        meta(false, false, true, 0), // open line: hole class
        meta(true, false, false, 0), // closed hole loop, individually supported
    ];
    let mut refs: Vec<&mut WallLoop> = walls.iter_mut().collect();
    reorient_steep_walls(&mut refs, &metas, &lower, &params);

    assert_eq!(walls[0].path.points, before[0].path.points);
    assert_eq!(
        walls[0].width_profile.widths,
        before[0].width_profile.widths
    );
    assert_eq!(walls[0].feature_flags, before[0].feature_flags);
    assert_reversed(&before[1], &walls[1]);

    // The open line itself is steep and classed as a hole.
    let open_view = view(&open_points, &open_widths, false, false, true, 0);
    assert!(is_steep_wall(&open_view, &lower, &params));
}

#[test]
fn internal_only_skips_supported_outer_and_reverses_unsupported_outer() {
    let lower = LowerFootprint::new(&[rect(1.0, 1.0, 10.0, 10.0)], true, 0.4);
    let params = SteepOverhangParams {
        internal_only: true,
        ..SteepOverhangParams::default()
    };

    // Island0: outer contour [0,10]^2 leaves the lower footprint (threshold
    // 50% offset 0 -> steep) but has a supported portion (edges on x/y = 10
    // touch the grown lower footprint). Inner loop outside the footprint is
    // steep and not outer, so it reverses.
    let mut walls = vec![
        wall_loop(
            closed_loop_points(0.0, 0.0, 10.0, 10.0),
            uniform(0.45, 5),
            0,
            LoopType::Outer,
        ),
        wall_loop(
            closed_loop_points(25.0, 25.0, 28.0, 28.0),
            uniform(0.45, 5),
            1,
            LoopType::Inner,
        ),
        // Island1: outer contour [30,40] x [0,10] is fully unsupported.
        wall_loop(
            closed_loop_points(30.0, 0.0, 40.0, 10.0),
            uniform(0.45, 5),
            0,
            LoopType::Outer,
        ),
    ];
    let before = walls.clone();
    let metas = vec![
        meta(true, true, true, 0),
        meta(true, true, false, 0),
        meta(true, true, true, 1),
    ];
    let mut refs: Vec<&mut WallLoop> = walls.iter_mut().collect();
    reorient_steep_walls(&mut refs, &metas, &lower, &params);

    assert_eq!(before[0], walls[0], "supported outer loop is skipped");
    assert_reversed(&before[1], &walls[1]);
    assert_reversed(&before[2], &walls[2]);

    // Direct check of supported-portion semantics.
    let supported_view = view(
        &before[0].path.points,
        &before[0].width_profile.widths,
        true,
        true,
        true,
        0,
    );
    assert!(has_supported_portion(&supported_view, &lower));
    let unsupported_view = view(
        &before[2].path.points,
        &before[2].width_profile.widths,
        true,
        true,
        true,
        1,
    );
    assert!(!has_supported_portion(&unsupported_view, &lower));

    // With internal_only off, the supported outer loop reverses too.
    let mut walls_off = before.clone();
    let params_off = SteepOverhangParams::default();
    let mut refs: Vec<&mut WallLoop> = walls_off.iter_mut().collect();
    reorient_steep_walls(&mut refs, &metas, &lower, &params_off);
    assert_reversed(&before[0], &walls_off[0]);
}

#[test]
fn reverse_wall_loop_preserves_parallel_arrays_and_the_close_repeat() {
    let mut points = polyline(&[(0.0, 0.0), (4.0, 0.0), (4.0, 4.0), (0.0, 0.0)], 0.45);
    points[0].width = 0.40;
    points[1].width = 0.50;
    points[2].width = 0.60;
    points[3].width = 0.40;
    let widths = vec![0.40, 0.50, 0.60, 0.40];
    let mut wall = wall_loop(points.clone(), widths, 0, LoopType::Outer);
    wall.feature_flags[0].fuzzy_skin = true;
    wall.feature_flags[1].tool_index = Some(1);
    wall.feature_flags[2].tool_index = Some(2);
    wall.feature_flags[3].fuzzy_skin = true;

    let before = wall.clone();
    reverse_wall_loop(&mut wall);

    assert_eq!(
        wall.path.points,
        before.path.points.iter().rev().cloned().collect::<Vec<_>>()
    );
    assert_eq!(
        wall.width_profile.widths,
        before
            .width_profile
            .widths
            .iter()
            .rev()
            .copied()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        wall.feature_flags,
        before
            .feature_flags
            .iter()
            .rev()
            .cloned()
            .collect::<Vec<_>>()
    );
    assert_eq!(
        wall.path.points.first().map(|p| (p.x, p.y)),
        wall.path.points.last().map(|p| (p.x, p.y)),
        "closed N+1 representation keeps its closing repeat"
    );
    assert_eq!(
        wall.path.points.first().map(|p| (p.x, p.y)),
        Some((0.0, 0.0))
    );
}

#[test]
fn segments_exit_and_lower_ring_selection_handle_empty_inputs() {
    // Empty lower + segments -> exits (canonical diff against empty set).
    let points = polyline(&[(0.0, 0.0), (1.0, 0.0)], 0.45);
    assert!(segments_exit(&points, &[], 0.0, &bbox(0.0, 0.0, 1.0, 0.0)));
    // A single point has no segments.
    assert!(!segments_exit(
        &points[..1],
        &[],
        0.0,
        &bbox(0.0, 0.0, 1.0, 0.0)
    ));
    // A wall whose island cannot be resolved is skipped by reorient.
    let lower = LowerFootprint::new(&[], false, 0.4);
    let params = SteepOverhangParams {
        threshold_value: 0.0,
        threshold_is_percent: false,
        ..SteepOverhangParams::default()
    };
    let mut walls = vec![wall_loop(
        closed_loop_points(0.0, 0.0, 4.0, 4.0),
        uniform(0.45, 5),
        0,
        LoopType::Outer,
    )];
    let before = walls.clone();
    let metas = vec![meta(true, true, true, NO_ISLAND)];
    let mut refs: Vec<&mut WallLoop> = walls.iter_mut().collect();
    reorient_steep_walls(&mut refs, &metas, &lower, &params);
    assert_eq!(walls[0], before[0]);
}
