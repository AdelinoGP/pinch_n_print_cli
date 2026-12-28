//! Packet `orca-feature-gaps_73` kernel tests (ungated: no `host-algos`
//! feature required). Hand-derived analytical oracles per docs/22.

use slicer_core::algos::top_surface_expansion::{
    classify_points_over_top, clip_inner_walls_over_top, expand_top_surfaces, parse_direction,
    top_fill_replaces_inner_walls, TopOverlap, TopSurfaceExpansionDirection,
    TopSurfaceExpansionParams, TOP_SURFACE_EXPANSION_DIRECTION_KEY,
};
use slicer_core::polygon_ops::{difference, expolygon_area, intersection, union};
use slicer_ir::{
    mm_to_units, ExPolygon, ExtrusionJunction, ExtrusionLine, Point2, Point3WithWidth, Polygon,
    UNITS_PER_MM,
};

fn point(x: f32, y: f32) -> Point2 {
    Point2::from_mm(x, y)
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![point(x0, y0), point(x1, y0), point(x1, y1), point(x0, y1)],
        },
        holes: vec![],
    }
}

fn hole_cw(x0: f32, y0: f32, x1: f32, y1: f32) -> Polygon {
    Polygon {
        points: vec![point(x0, y0), point(x0, y1), point(x1, y1), point(x1, y0)],
    }
}

/// 20x20 outer contour centered in the 60x60 island, with a concentric 10x10
/// hole (outer [20,40]^2, hole [25,35]^2).
fn annulus_20_10() -> ExPolygon {
    let mut ex = rect(20.0, 20.0, 40.0, 40.0);
    ex.holes.push(hole_cw(25.0, 25.0, 35.0, 35.0));
    ex
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys
        .iter()
        .map(|p| expolygon_area(p) / (UNITS_PER_MM * UNITS_PER_MM))
        .sum()
}

fn params(
    expansion_mm: f32,
    margin_mm: f32,
    direction: TopSurfaceExpansionDirection,
) -> TopSurfaceExpansionParams {
    TopSurfaceExpansionParams {
        expansion_mm,
        margin_mm,
        direction,
        top_shell_layers: 3,
        wall_loops: 3,
        only_one_wall_top: false,
        ext_perimeter_width_mm: 0.4,
        perimeter_spacing_mm: 0.4,
        top_solid_infill_width_mm: 0.4,
        ..TopSurfaceExpansionParams::default()
    }
}

fn bbox_mm(polys: &[ExPolygon]) -> (f32, f32, f32, f32) {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for ex in polys {
        for p in &ex.contour.points {
            let (x, y) = p.to_mm();
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
        }
    }
    (min_x, max_x, min_y, max_y)
}

#[test]
fn disabled_is_identity() {
    let island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let top = vec![annulus_20_10()];
    let bottom = vec![rect(10.0, 10.0, 12.0, 12.0)];

    let disabled = params(0.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    let out = expand_top_surfaces(&island, &top, &bottom, &disabled);
    assert_eq!(out, top, "expansion 0.0 must return top unchanged");

    let mut zero_shell = params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    zero_shell.top_shell_layers = 0;
    assert_eq!(
        expand_top_surfaces(&island, &top, &bottom, &zero_shell),
        top,
        "top_shell_layers = 0 must disable expansion"
    );

    let mut zero_density = params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    zero_density.top_surface_density_pct = 0.0;
    assert_eq!(
        expand_top_surfaces(&island, &top, &bottom, &zero_density),
        top,
        "top_surface_density = 0 must disable expansion"
    );
}

#[test]
fn inward_and_outward_hand_derived_area() {
    let island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let top = vec![annulus_20_10()];
    let bottom: Vec<ExPolygon> = vec![];
    let p = params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);

    // Original annulus area = 20*20 - 10*10 = 300 mm^2.
    assert!((area_mm2(&top) - 300.0).abs() < 1e-3);
    // Wall band = 0.4 + 0.4*2 = 1.2 mm; infill_region is 57.6x57.6 and does
    // not bind the 24x24 grown outer edge.
    assert!((p.wall_band_mm() - 1.2).abs() < 1e-6);

    let out = expand_top_surfaces(&island, &top, &bottom, &p);
    // Outer edge grows +2 mm per side: [20,40] -> [18,42] (24x24); hole shrinks
    // [25,35] -> [27,33] (6x6). Area = 24*24 - 6*6 = 576 - 36 = 540 mm^2
    // (added 240: 64 inward, 176 outward).
    let (min_x, max_x, min_y, max_y) = bbox_mm(&out);
    assert!((min_x - 18.0).abs() < 0.02, "min_x {min_x}");
    assert!((max_x - 42.0).abs() < 0.02, "max_x {max_x}");
    assert!((min_y - 18.0).abs() < 0.02, "min_y {min_y}");
    assert!((max_y - 42.0).abs() < 0.02, "max_y {max_y}");
    assert!(
        (area_mm2(&out) - 540.0).abs() < 0.05,
        "expected 540 mm^2, got {}",
        area_mm2(&out)
    );

    // A second fixture with a 5.0 mm expansion fills the 10x10 hole fully:
    // original hole adds exactly 100 mm^2 inward (outer edge 20->30).
    let p5 = params(5.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    let out5 = expand_top_surfaces(&island, &top, &bottom, &p5);
    // 30*30 - 0 = 900; original 300; inward 100, outward 500.
    assert!(
        (area_mm2(&out5) - 900.0).abs() < 0.1,
        "expected 900 mm^2, got {}",
        area_mm2(&out5)
    );
    let central_hole = rect(25.0, 25.0, 35.0, 35.0);
    assert!(
        intersection(&out5, &[central_hole])
            .iter()
            .map(expolygon_area)
            .sum::<f64>()
            > 0.0,
        "expansion 5.0 must fill the central 10x10 hole"
    );
}

#[test]
fn direction_modes_partition_growth() {
    let island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let top = vec![annulus_20_10()];
    let bottom: Vec<ExPolygon> = vec![];

    let inward = expand_top_surfaces(
        &island,
        &top,
        &bottom,
        &params(2.0, 0.0, TopSurfaceExpansionDirection::Inward),
    );
    let outward = expand_top_surfaces(
        &island,
        &top,
        &bottom,
        &params(2.0, 0.0, TopSurfaceExpansionDirection::Outward),
    );
    let both = expand_top_surfaces(
        &island,
        &top,
        &bottom,
        &params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward),
    );

    // inward: outer edge stays 20x20 ([20,40]^2), hole shrinks 10->6 (added 64 mm^2).
    let (imin_x, imax_x, imin_y, imax_y) = bbox_mm(&inward);
    assert!((imin_x - 20.0).abs() < 0.02 && (imax_x - 40.0).abs() < 0.02);
    assert!((imin_y - 20.0).abs() < 0.02 && (imax_y - 40.0).abs() < 0.02);
    assert!((area_mm2(&inward) - 364.0).abs() < 0.05);

    // outward: outer grows to 24x24 ([18,42]^2), hole remains 10x10 (added 176 mm^2).
    let (omin_x, omax_x, omin_y, omax_y) = bbox_mm(&outward);
    assert!((omin_x - 18.0).abs() < 0.02 && (omax_x - 42.0).abs() < 0.02);
    assert!((omin_y - 18.0).abs() < 0.02 && (omax_y - 42.0).abs() < 0.02);
    assert!((area_mm2(&outward) - 476.0).abs() < 0.05);
    assert!(
        difference(&top, &outward).is_empty(),
        "outward growth must preserve the original top verbatim"
    );
    assert!(
        !difference(&outward, &top).is_empty(),
        "control: outward growth adds area outside the original top"
    );
    let hole_10 = rect(25.0, 25.0, 35.0, 35.0);
    assert!(
        difference(&inward, &top).iter().all(|p| difference(
            std::slice::from_ref(p),
            std::slice::from_ref(&hole_10)
        )
        .is_empty()),
        "inward growth must stay strictly inside the 10x10 hole"
    );

    // inward_and_outward equals union(inward, outward).
    let joined = union(&inward, &outward);
    assert!((area_mm2(&both) - 540.0).abs() < 0.05);
    assert!(
        (area_mm2(&joined) - area_mm2(&both)).abs() < 0.05,
        "union(inward, outward) must equal inward_and_outward area"
    );
    let sym_diff = union(&difference(&both, &joined), &difference(&joined, &both));
    assert!(
        sym_diff.is_empty(),
        "union(inward, outward) must match inward_and_outward geometry"
    );
    // Every vertex of the margin-free result lies inside the island's
    // 57.6 mm infill region (wall band 1.2 from the 60 mm island boundary).
    let infill_region = slicer_core::polygon_ops::offset(
        &island,
        -1.2,
        slicer_core::polygon_ops::OffsetJoinType::Miter,
        0.0,
    );
    assert!(
        difference(&both, &infill_region).is_empty(),
        "inward_and_outward growth must stay bounded by infill_region"
    );
}

#[test]
fn margin_and_min_top_guard() {
    // 20x20 island with a 16x16 top: wall band 1.2 + margin 0.5 = 1.7 mm.
    let island = vec![rect(0.0, 0.0, 20.0, 20.0)];
    let top = vec![rect(2.0, 2.0, 18.0, 18.0)];
    let bottom: Vec<ExPolygon> = vec![];

    let out = expand_top_surfaces(
        &island,
        &top,
        &bottom,
        &params(2.0, 0.5, TopSurfaceExpansionDirection::InwardAndOutward),
    );
    let (min_x, max_x, min_y, max_y) = bbox_mm(&out);
    // Allowed region is 20 - 2*(1.2 + 0.5) = 16.6 square: [1.7, 18.3].
    assert!(
        (min_x - 1.7).abs() < 0.01 && (max_x - 18.3).abs() < 0.01,
        "margin must hold expanded vertices >= wall_band + margin from island boundary; bbox = ({min_x},{max_x})"
    );
    assert!((min_y - 1.7).abs() < 0.01 && (max_y - 18.3).abs() < 0.01);
    assert!(
        (area_mm2(&out) - 16.6 * 16.6).abs() < 0.05,
        "margin clamp must limit grown top to 16.6^2 mm^2, got {}",
        area_mm2(&out)
    );

    // margin 10 exceeds the 20x20 infill region entirely: grown is empty and
    // the original top is preserved.
    let clamped = expand_top_surfaces(
        &island,
        &top,
        &bottom,
        &params(2.0, 10.0, TopSurfaceExpansionDirection::InwardAndOutward),
    );
    assert!(
        difference(&clamped, &top).is_empty() && difference(&top, &clamped).is_empty(),
        "margin 10.0 must clamp growth to zero and preserve original top"
    );
    assert!((area_mm2(&clamped) - area_mm2(&top)).abs() < 1e-6);

    // Narrow exposed top strip 0.5 mm wide (< 2 * min_top = 0.8 mm) is skipped.
    let strip = vec![rect(5.0, 5.0, 25.0, 5.5)];
    let strip_island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let skipped = expand_top_surfaces(
        &strip_island,
        &strip,
        &bottom,
        &params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward),
    );
    assert_eq!(
        skipped, strip,
        "a 0.5 mm strip below 2*min_top must be skipped and returned unchanged"
    );
}

#[test]
fn zero_top_fill_guards() {
    assert!(!top_fill_replaces_inner_walls(0, 100.0, 2.0));
    assert!(!top_fill_replaces_inner_walls(3, 0.0, 2.0));
    assert!(!top_fill_replaces_inner_walls(3, 100.0, 0.0));
    assert!(top_fill_replaces_inner_walls(3, 100.0, 2.0));

    let island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let top = vec![annulus_20_10()];
    let bottom: Vec<ExPolygon> = vec![];

    let mut p = params(2.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    p.top_shell_layers = 0;
    assert_eq!(expand_top_surfaces(&island, &top, &bottom, &p), top);

    p.top_shell_layers = 3;
    p.top_surface_density_pct = 0.0;
    assert_eq!(expand_top_surfaces(&island, &top, &bottom, &p), top);
}

#[test]
fn unknown_direction_rejected() {
    assert_eq!(
        parse_direction("inward_and_outward"),
        Ok(TopSurfaceExpansionDirection::InwardAndOutward)
    );
    assert_eq!(
        parse_direction("inward"),
        Ok(TopSurfaceExpansionDirection::Inward)
    );
    assert_eq!(
        parse_direction("outward"),
        Ok(TopSurfaceExpansionDirection::Outward)
    );
    let error = parse_direction("sideways").expect_err("unknown direction must reject");
    assert_eq!(error.value, "sideways");
    let message = error.to_string();
    assert!(
        message.contains(TOP_SURFACE_EXPANSION_DIRECTION_KEY),
        "typed error must name the key, got: {message}"
    );
    assert!(
        message.contains("sideways"),
        "typed error must name the rejected value, got: {message}"
    );
}

#[test]
fn distinct_islands_never_bleed() {
    // Island A [0,20]x[0,20] has an exposed 10x10 top; island B
    // [21,41]x[0,20] has none. Expansion 5.0 must stay inside A.
    let island_a = rect(0.0, 0.0, 20.0, 20.0);
    let island_b = rect(21.0, 0.0, 41.0, 20.0);
    let top = vec![rect(5.0, 5.0, 15.0, 15.0)];
    let bottom: Vec<ExPolygon> = vec![];
    let mut p = params(5.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);
    p.wall_loops = 0; // no wall band: only the island boundary constrains grown

    let out = expand_top_surfaces(&[island_a.clone(), island_b.clone()], &top, &bottom, &p);
    assert!(
        !out.is_empty(),
        "island A's exposed top must produce non-empty output"
    );
    let bleed = intersection(&out, &[island_b.clone()]);
    assert!(
        bleed.is_empty(),
        "expansion must not bleed from island A into island B across a 1 mm gap"
    );
    let outside_a = difference(&out, &[island_a]);
    assert!(
        outside_a.is_empty(),
        "per-island expansion must stay inside its own island"
    );
}

#[test]
fn bottom_surface_never_claimed() {
    let island = vec![rect(0.0, 0.0, 60.0, 60.0)];
    let top = vec![rect(20.0, 20.0, 40.0, 40.0)];
    // Expansion 5 grows [20,40]^2 to [15,45]^2. Bottom covers the strip
    // x in [40,45], y in [15,45] (5 * 30 = 150 mm^2) outside the original top.
    let bottom = vec![rect(40.0, 15.0, 45.0, 45.0)];
    let p = params(5.0, 0.0, TopSurfaceExpansionDirection::InwardAndOutward);

    let out = expand_top_surfaces(&island, &top, &bottom, &p);
    let claimed_bottom = intersection(&out, &bottom);
    assert!(
        claimed_bottom.is_empty(),
        "new_top must never claim any bottom area"
    );
    assert!(
        (area_mm2(&out) - 750.0).abs() < 0.1,
        "expected 30*30 - 5*30 = 750 mm^2, got {}",
        area_mm2(&out)
    );
    assert!(
        difference(&out, &top)
            .iter()
            .map(expolygon_area)
            .sum::<f64>()
            > 0.0,
        "control: expansion must still grow outside the original top"
    );
}

#[test]
fn classify_and_clip_helpers() {
    let top_region = vec![rect(10.0, 0.0, 20.0, 10.0)];
    let outside = [point(0.0, 5.0), point(5.0, 5.0)];
    let full = [point(12.0, 2.0), point(18.0, 8.0)];
    let partial = [point(5.0, 5.0), point(15.0, 5.0)];
    assert_eq!(
        classify_points_over_top(&outside, &top_region),
        TopOverlap::None
    );
    assert_eq!(
        classify_points_over_top(&full, &top_region),
        TopOverlap::Full
    );
    assert_eq!(
        classify_points_over_top(&partial, &top_region),
        TopOverlap::Partial
    );

    // Full line over top is dropped; line outside is kept untouched.
    let junction = |x: f32, y: f32| ExtrusionJunction {
        // exhaustive: clip-oracle junction sets every vertex field explicitly.
        p: Point3WithWidth {
            x,
            y,
            z: 0.0,
            width: 0.4,
            flow_factor: 1.0,
            overhang_quartile: None,
            dist_to_top_mm: 0.0,
            overhang_distance_mm: None,
        },
        perimeter_index: 1,
    };
    let full_line = ExtrusionLine {
        junctions: vec![junction(12.0, 2.0), junction(18.0, 8.0)],
        inset_idx: 1,
        is_odd: false,
        is_closed: false,
    };
    let (kept_full, bands_full) = clip_inner_walls_over_top(&[full_line], &top_region, 0.4);
    assert!(kept_full.is_empty(), "full-over-top line must be dropped");
    assert!(bands_full.is_empty());

    // A partial line crossing only a short segment (< 2*width) is kept whole
    // and its band is reported in kept_over_top. The pull-back moves the cut
    // to x = 10 - 0.2 = 9.8, so [9.0, 10.1] loses only 0.3 mm (< 0.8 mm).
    let grazing = ExtrusionLine {
        junctions: vec![junction(9.0, 5.0), junction(10.1, 5.0)],
        inset_idx: 1,
        is_odd: false,
        is_closed: false,
    };
    let (kept_grazing, bands_grazing) =
        clip_inner_walls_over_top(&[grazing.clone()], &top_region, 0.4);
    assert_eq!(kept_grazing.len(), 1);
    assert_eq!(kept_grazing[0].junctions.len(), 2);
    assert!(
        !bands_grazing.is_empty(),
        "grazing line band must be reported for top-fill withholding"
    );

    // A long line crossing deep into top is clipped to its outside piece.
    let crossing = ExtrusionLine {
        junctions: vec![junction(2.0, 5.0), junction(18.0, 5.0)],
        inset_idx: 1,
        is_odd: false,
        is_closed: false,
    };
    let (kept_crossing, bands_crossing) = clip_inner_walls_over_top(&[crossing], &top_region, 0.4);
    assert_eq!(kept_crossing.len(), 1);
    assert!(bands_crossing.is_empty());
    assert!(
        kept_crossing[0].junctions.iter().all(|j| j.p.x < 10.05),
        "clipped piece must stay outside the top region; junctions: {:?}",
        kept_crossing[0].junctions
    );
    assert!(mm_to_units(kept_crossing[0].junctions[0].p.x) > mm_to_units(0.0));
}
