//! Packet `orca-feature-gaps_73` AC-7 arachne-perimeters tests:
//! `only_one_wall_top` inner-wall clipping under `top_surface_expansion`,
//! ported from canonical `tests/fff_print/test_perimeters.cpp`.

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn base_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("layer_height", 0.2)
        .float("nozzle_diameter", 0.4)
        .float("line_width", 0.45)
        .float("outer_wall_line_width", 0.4)
        .float("inner_wall_line_width", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .int("extra_perimeters", 0)
        .bool("precise_outer_wall", false)
        .string("wall_sequence", "InnerOuter")
        .int("support_raft_layers", 0)
        .string("wall_direction", "counter_clockwise")
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .float("sparse_infill_density", 20.0)
        .bool("only_one_wall_first_layer", false)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("min_width_top_surface", 0.0)
        .int("wall_loops", 3)
        .int("top_shell_layers", 3)
}

fn config(only_one_wall_top: bool, expansion_mm: f64) -> ConfigView {
    base_config()
        .bool("only_one_wall_top", only_one_wall_top)
        .float("top_surface_expansion", expansion_mm)
        .build()
}

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: vec![],
    }
}

fn annulus_mm(outer_half: f32, inner_half: f32) -> ExPolygon {
    let mut ex = rect_mm(-outer_half, -outer_half, outer_half, outer_half);
    ex.holes.push(Polygon {
        points: vec![
            Point2::from_mm(-inner_half, -inner_half),
            Point2::from_mm(-inner_half, inner_half),
            Point2::from_mm(inner_half, inner_half),
            Point2::from_mm(inner_half, -inner_half),
        ],
    });
    ex
}

fn region_60_with_ledge_ring() -> SliceRegionView {
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(1)
        .z(5.0)
        .add_polygon(rect_mm(-30.0, -30.0, 30.0, 30.0))
        .top_shell_index(Some(0))
        .top_solid_fill(vec![annulus_mm(30.0, 27.0)])
        .build()
}

fn run(config: &ConfigView, region: SliceRegionView) -> PerimeterOutputBuilder {
    let module = ArachnePerimeters::from_config(config).unwrap();
    let paint = PaintRegionLayerView::new(5);
    let mut output = PerimeterOutputBuilder::new();
    module
        .run_perimeters(5, &[region], &paint, &mut output, config)
        .unwrap();
    output
}

fn perimeter_length(output: &PerimeterOutputBuilder) -> f64 {
    let mut total = 0.0;
    for wall in output.wall_loops() {
        let pts = &wall.path.points;
        for w in pts.windows(2) {
            let dx = f64::from(w[1].x - w[0].x);
            let dy = f64::from(w[1].y - w[0].y);
            total += (dx * dx + dy * dy).sqrt();
        }
    }
    total
}

fn contains_point(polys: &[ExPolygon], x_mm: f32, y_mm: f32) -> bool {
    let point = Point2::from_mm(x_mm, y_mm);
    let inside_ring = |pts: &[Point2]| {
        let mut inside = false;
        let n = pts.len();
        for i in 0..n {
            let (a, b) = (pts[i], pts[(i + 1) % n]);
            if (a.y > point.y) != (b.y > point.y) {
                let t = (point.y - a.y) as f64 / (b.y - a.y) as f64;
                if (point.x as f64) < a.x as f64 + t * (b.x - a.x) as f64 {
                    inside = !inside;
                }
            }
        }
        inside
    };
    polys.iter().any(|ep| {
        inside_ring(&ep.contour.points) && !ep.holes.iter().any(|hole| inside_ring(&hole.points))
    })
}

/// AC-7 arachne: on the step_with_ledge-style ledge, `one_wall(2.0) <
/// one_wall(0.0) < plain(only_one_wall_top=false)`, all non-empty.
#[test]
fn ledge_one_wall_top_expansion_orders_perimeters() {
    let plain = perimeter_length(&run(&config(false, 2.0), region_60_with_ledge_ring()));
    let one_wall_no_expand =
        perimeter_length(&run(&config(true, 0.0), region_60_with_ledge_ring()));
    let one_wall_expand = perimeter_length(&run(&config(true, 2.0), region_60_with_ledge_ring()));

    assert!(
        plain > 0.0 && one_wall_no_expand > 0.0 && one_wall_expand > 0.0,
        "all three configurations must emit non-empty perimeters"
    );
    assert!(
        one_wall_expand < one_wall_no_expand,
        "one_wall(2.0) must clip inner walls over the ledge: {one_wall_expand} vs {one_wall_no_expand}"
    );
    assert!(
        one_wall_no_expand < plain,
        "one_wall(0.0) must be shorter than plain(only_one_wall_top=false): {one_wall_no_expand} vs {plain}"
    );
}

/// AC-7 arachne grazing wall: a short partial overlap (< 2 * perimeter_width)
/// keeps the inner line whole and withholds its band from published infill;
/// a longer overlap clips it away.
#[test]
fn grazing_wall_is_retained_and_withheld_from_top_fill() {
    let region = |patch: ExPolygon| {
        SliceRegionViewBuilder::new()
            .object_id("obj-1")
            .region_id(1)
            .z(1.0)
            .add_polygon(rect_mm(-10.0, -10.0, 10.0, 10.0))
            .top_shell_index(Some(0))
            .top_solid_fill(vec![patch])
            .build()
    };

    // Tiny corner patch (0.05 mm square): the top area expanded by the 0.85
    // bead margin plus the 0.5 bead clip pull-back only grazes the inner wall
    // corner (< 2 * 0.4 = 0.8 mm removed) -> kept whole, its band withheld from
    // the published fill area.
    let grazing_out = run(
        &config(true, 2.0),
        region(rect_mm(-10.0, -10.0, -9.95, -9.95)),
    );
    let closed_inner_grazing = grazing_out
        .wall_loops()
        .iter()
        .filter(|w| w.perimeter_index == 1)
        .filter(|w| {
            w.path.points.first().map(|p| (p.x, p.y)) == w.path.points.last().map(|p| (p.x, p.y))
        })
        .count();
    assert!(
        closed_inner_grazing >= 1,
        "a grazing inner wall must be retained whole (closed loop); got {closed_inner_grazing}"
    );
    let infill: Vec<ExPolygon> = grazing_out
        .infill_areas()
        .iter()
        .flatten()
        .cloned()
        .collect();
    assert!(
        !infill.is_empty() && contains_point(&infill, 0.0, 0.0),
        "control: the region interior must still be filled"
    );
    assert!(
        !contains_point(&infill, -9.55, -9.55),
        "the kept grazing wall band must be withheld from the published fill area"
    );

    // Larger corner patch: much more of the inner wall runs over top -> the
    // line is clipped away instead of kept whole at the corner.
    let clipped_out = run(
        &config(true, 2.0),
        region(rect_mm(-10.0, -10.0, -8.0, -8.0)),
    );
    let inner_clipped: usize = clipped_out
        .wall_loops()
        .iter()
        .filter(|w| w.perimeter_index == 1)
        .map(|w| {
            w.path
                .points
                .iter()
                .filter(|p| p.x < -8.0 && p.y < -8.0)
                .count()
        })
        .sum();
    assert_eq!(
        inner_clipped, 0,
        "inner walls over the larger top patch must be clipped out of the top corner"
    );
}
