//! AC-7: `crosshatch-infill` over a 20 x 20 mm sparse region at 20 % density
//! and `infill_direction = 0`.

use std::collections::BTreeSet;

use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops::{clip_polylines, offset_with_miter_limit, OffsetJoinType};
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use crosshatch_infill::CrossHatchInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;

fn s_flow_mm() -> f32 {
    line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap()
}

/// `trunc(trunc(spacing_nm / density) * (if density < 0.999 { 1.08 } else { 1 }))`
/// at canonical 1 nm scale (`FillCrossHatch::_fill_surface_single`).
fn hand_ls_nm(density: f64) -> i64 {
    let spacing_nm = f64::from(s_flow_mm()) * 1_000_000.0;
    let mut ls = (spacing_nm / density) as i64;
    if density < 0.999 {
        ls = (ls as f64 * 1.08) as i64;
    }
    ls
}

fn hand_repeat_ratio(density: f64) -> f64 {
    if density < 0.3 {
        (1.0 - (-5.0 * density).exp()).clamp(0.2, 1.0)
    } else {
        1.0
    }
}

struct LayerOracle {
    direction: i64,
    repeat_layer: bool,
}

/// Hand-derived classification of `print_z` from `generate_infill_layers`.
fn layer_oracle(print_z_mm: f32, density: f64) -> LayerOracle {
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let trans = ls as f64 * 0.4;
    let repeat = ls as f64 * repeat_ratio;
    let period = trans + repeat;
    let mut z_height = f64::from(print_z_mm) * 1_000_000.0;
    z_height += repeat / 2.0 + trans;
    let remains = z_height - (z_height / period).floor() * period;
    let trans_z = remains - repeat;
    let phase = ((z_height % (period * 2.0)) - (period - 1.0)) as i64;
    let direction = if phase <= 0 { -1 } else { 1 };
    if trans_z < 0.0 {
        let _ = (ls, trans, repeat, period);
        LayerOracle {
            direction,
            repeat_layer: true,
        }
    } else {
        let _progress = (trans_z % trans) / trans;
        let _ = (ls, trans, repeat, period);
        LayerOracle {
            direction,
            repeat_layer: false,
        }
    }
}

fn hand_z_for_effective(z_eff_nm: f64, density: f64) -> f32 {
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let trans = ls as f64 * 0.4;
    let repeat = ls as f64 * repeat_ratio;
    let z_nm = z_eff_nm - repeat / 2.0 - trans;
    (z_nm / 1_000_000.0) as f32
}

fn config(density: f64, angle: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", density * 100.0)
        .float("infill_direction", angle)
        .int("fill_multiline", 1)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .build()
}

fn install_bounds(expoly: &ExPolygon) {
    let (mut min_x, mut max_x) = (i64::MAX, i64::MIN);
    let (mut min_y, mut max_y) = (i64::MAX, i64::MIN);
    for p in &expoly.contour.points {
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
    }
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: slicer_ir::units_to_mm(min_x),
                y: slicer_ir::units_to_mm(min_y),
                z: 0.0,
            },
            max: Point3 {
                x: slicer_ir::units_to_mm(max_x),
                y: slicer_ir::units_to_mm(max_y),
                z: 4.0,
            },
        })
        .install();
}

fn make_region(expoly: &ExPolygon, print_z: f32, density: f64, angle: f64) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(print_z)
        .sparse_infill_area(vec![expoly.clone()])
        .build();
    region.set_held_claims(vec!["claim:sparse-fill".to_string()]);
    region.set_config(config(density, angle));
    region
}

fn run_with(
    expoly: &ExPolygon,
    print_z: f32,
    density: f64,
    angle: f64,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    install_bounds(expoly);
    let cfg = config(density, angle);
    let module = CrossHatchInfill::from_config(&cfg).unwrap();
    let region = make_region(expoly, print_z, density, angle);
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &cfg,
        )
        .unwrap();
    MockHost::uninstall();
    assert!(
        output
            .sparse_paths()
            .iter()
            .all(|p| p.role == ExtrusionRole::SparseInfill),
        "crosshatch emits only SparseInfill"
    );
    output.sparse_paths().to_vec()
}

fn to_polylines(paths: &[ExtrusionPath3D]) -> Vec<Vec<Point2>> {
    paths
        .iter()
        .map(|p| p.points.iter().map(|q| Point2::from_mm(q.x, q.y)).collect())
        .collect()
}

fn point_in_expolygon(p: Point2, expoly: &ExPolygon) -> bool {
    let inside_ring = |ring: &[Point2]| -> bool {
        let mut inside = false;
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            if (a.y > p.y) != (b.y > p.y) {
                let x = a.x as f64 + (p.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
                if (p.x as f64) < x {
                    inside = !inside;
                }
            }
        }
        inside
    };
    if !inside_ring(&expoly.contour.points) {
        return false;
    }
    for hole in &expoly.holes {
        if inside_ring(&hole.points) {
            return false;
        }
    }
    true
}

fn near_expolygon_boundary(p: Point2, expoly: &ExPolygon, tol: i64) -> bool {
    let near_ring = |ring: &[Point2]| -> bool {
        for i in 0..ring.len() {
            let a = ring[i];
            let b = ring[(i + 1) % ring.len()];
            let dx = (b.x - a.x) as f64;
            let dy = (b.y - a.y) as f64;
            let len2 = dx * dx + dy * dy;
            if len2 == 0.0 {
                continue;
            }
            let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
            let qx = a.x as f64 + t * dx;
            let qy = a.y as f64 + t * dy;
            let dist = ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt();
            if dist <= tol as f64 {
                return true;
            }
        }
        false
    };
    near_ring(&expoly.contour.points) || expoly.holes.iter().any(|h| near_ring(&h.points))
}

fn polyline_length(points: &[Point2]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = (pair[1].x - pair[0].x) as f64;
            let dy = (pair[1].y - pair[0].y) as f64;
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

#[test]
fn repeat_layer_direction_and_pitch_and_anchor() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let repeat_ratio_for_ratio = repeat_ratio;

    // Repeat layer with direction +1: z_eff = period + repeat/2 -> print_z = repeat.
    let z_plus = hand_z_for_effective(
        (ls as f64 * 0.4 + ls as f64 * repeat_ratio) + (ls as f64 * repeat_ratio) / 2.0,
        density,
    );
    let oracle = layer_oracle(z_plus, density);
    assert!(oracle.repeat_layer, "hand-derived z must be a repeat layer");
    assert_eq!(oracle.direction, 1);

    let paths_plus = run_with(&expoly, z_plus, density, 0.0, 0);
    assert!(
        !paths_plus.is_empty(),
        "population guard: repeat layer emits paths"
    );
    let polylines = to_polylines(&paths_plus);
    for pl in &polylines {
        for pair in pl.windows(2) {
            assert_eq!(
                pair[0].y, pair[1].y,
                "direction +1 repeat layer segments must be parallel to x"
            );
        }
    }

    // Repeat pitch is ls (rows spaced `grid_size = line_spacing` in
    // `generate_repeat_pattern`).
    let mut row_ys: Vec<i64> = polylines
        .iter()
        .flat_map(|pl| pl.first().map(|p| p.y))
        .collect();
    row_ys.sort_unstable();
    row_ys.dedup();
    assert!(row_ys.len() >= 2, "population guard: multiple repeat rows");
    // nm coordinates are quantised to the 100 nm port grid at emission, so
    // each individual gap rounds to within 1 port unit of ls/100.
    let ls_port_f = ls as f64 / 100.0;
    for pair in row_ys.windows(2) {
        let gap = (pair[1] - pair[0]) as f64;
        assert!(
            (gap - ls_port_f).abs() <= 1.0,
            "repeat pitch must equal trunc(trunc(spacing_nm/density)*1.08) = {ls} nm ({} port units), got {gap}",
            ls_port_f
        );
    }
    let span = (*row_ys.last().unwrap() - row_ys[0]) as f64;
    let expected_span = (row_ys.len() - 1) as f64 * ls_port_f;
    assert!(
        (span - expected_span).abs() <= 1.0,
        "repeat pitch span must equal {expected_span} port units, got {span}"
    );

    // Direction -1 repeat layer: z_eff = 2*period + repeat/2.
    let z_minus = hand_z_for_effective(
        2.0 * (ls as f64 * 0.4 + ls as f64 * repeat_ratio) + (ls as f64 * repeat_ratio) / 2.0,
        density,
    );
    let oracle_minus = layer_oracle(z_minus, density);
    assert!(oracle_minus.repeat_layer);
    assert_eq!(oracle_minus.direction, -1);
    let paths_minus = run_with(&expoly, z_minus, density, 0.0, 0);
    assert!(
        !paths_minus.is_empty(),
        "population guard: flipped repeat layer"
    );
    for pl in to_polylines(&paths_minus) {
        for pair in pl.windows(2) {
            assert_eq!(
                pair[0].x, pair[1].x,
                "direction -1 repeat layer segments must be parallel to y"
            );
        }
    }
    let _ = repeat_ratio_for_ratio;
}

#[test]
fn repeat_layer_offsets_match_object_centre_anchored_grid_and_inset_extent() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let period = ls as f64 * 0.4 + ls as f64 * repeat_ratio;
    let z = hand_z_for_effective(period + ls as f64 * repeat_ratio / 2.0, density);
    let paths = run_with(&expoly, z, density, 0.0, 0);
    assert!(!paths.is_empty(), "population guard");
    let polylines = to_polylines(&paths);

    // Inset expolygon = offset(expoly, -0.5 * s_flow) (`Fill::fill_surface`).
    let inset = offset_with_miter_limit(
        std::slice::from_ref(&expoly),
        -0.5 * s_flow_mm(),
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    assert_eq!(inset.len(), 1, "inset of the square stays one polygon");
    let inset_poly = &inset[0];

    // Every vertex lies inside the inset region (+1 unit).
    for pl in &polylines {
        for &p in pl {
            assert!(
                point_in_expolygon(p, inset_poly) || near_expolygon_boundary(p, inset_poly, 1),
                "vertex {p:?} lies outside the -0.5*spacing inset region"
            );
        }
    }

    // Object-bbox centre is (10, 10) mm = (0,0) local (object bounds are the
    // square). bb.min = align_to_grid(min_y, 4*ls) with floor semantics.
    let center_nm = 10.0_f64 * 1_000_000.0;
    let square_min_nm = 0.0_f64 - center_nm; // -10 mm
    let square_max_nm = 20.0_f64 * 1_000_000.0 - center_nm; // +10 mm
    let aligned_min = if (square_min_nm as i64) < 0 {
        (((square_min_nm as i64) - 4 * ls + 1) / (4 * ls)) * (4 * ls)
    } else {
        ((square_min_nm as i64) / (4 * ls)) * (4 * ls)
    };
    let _ = aligned_min;

    // Emitted offset set: {bb.min + k*ls} intersect the inset vertical extent.
    // The repeat rows are at world y = 10mm + (aligned_min + k*ls)/1e6 mm.
    let mut expected_ys: Vec<i64> = Vec::new();
    let inset_min_y = inset_poly.contour.points.iter().map(|p| p.y).min().unwrap();
    let inset_max_y = inset_poly.contour.points.iter().map(|p| p.y).max().unwrap();
    let num_of_lines = ((square_max_nm as i64 - aligned_min) / ls) + 1;
    let grid_y_max = aligned_min + (num_of_lines - 1) * ls;
    for k in 0..num_of_lines {
        let local_nm = aligned_min + k * ls;
        assert!(local_nm <= grid_y_max);
        let world_units = ((center_nm + local_nm as f64) / 100.0).round() as i64;
        if world_units > inset_min_y && world_units < inset_max_y {
            expected_ys.push(world_units);
        }
    }
    let observed_ys: BTreeSet<i64> = polylines.iter().map(|pl| pl[0].y).collect();
    let expected_set: BTreeSet<i64> = expected_ys.into_iter().collect();
    assert!(!expected_set.is_empty(), "population guard: expected lines");
    for y in &observed_ys {
        assert!(
            expected_set.iter().any(|e| (e - y).abs() <= 1),
            "row {y} is not in the object-centre-anchored grid set"
        );
    }
    assert_eq!(
        observed_ys.len(),
        expected_set.len(),
        "repeat line count must match generate_repeat_pattern's num_of_lines clipped to the inset"
    );

    // Wall-to-wall: every line endpoint is within 1 unit of the inset boundary.
    for pl in &polylines {
        assert!(pl.len() >= 2);
        for &endpoint in [pl.first().unwrap(), pl.last().unwrap()] {
            assert!(
                near_expolygon_boundary(endpoint, inset_poly, 1),
                "repeat line endpoint {endpoint:?} must sit on the inset boundary"
            );
        }
    }
}

#[test]
fn transform_layer_rows_and_cycle_pitch() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let trans = ls as f64 * 0.4;
    let repeat = ls as f64 * repeat_ratio;
    let period = trans + repeat;
    let z = hand_z_for_effective(period + repeat + 0.2 * trans, density);
    let oracle = layer_oracle(z, density);
    assert!(
        !oracle.repeat_layer,
        "hand-derived z must be a transform layer"
    );

    let paths = run_with(&expoly, z, density, 0.0, 0);
    assert!(
        !paths.is_empty(),
        "population guard: transform layer emits paths"
    );
    let polylines = to_polylines(&paths);

    let inset = offset_with_miter_limit(
        std::slice::from_ref(&expoly),
        -0.5 * s_flow_mm(),
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    let inset_poly = &inset[0];
    for pl in &polylines {
        for &p in pl {
            assert!(
                point_in_expolygon(p, inset_poly) || near_expolygon_boundary(p, inset_poly, 1),
                "vertex {p:?} lies outside the inset region"
            );
        }
        assert!(pl.len() >= 2);
        for &endpoint in [pl.first().unwrap(), pl.last().unwrap()] {
            assert!(
                near_expolygon_boundary(endpoint, inset_poly, 1),
                "transform row endpoints must sit on the inset boundary"
            );
        }
    }

    // `generate_transform_pattern` uses grid_size = 2 * line_spacing; each row
    // concatenates 4-point cycles translated by grid_size. Therefore interior
    // points repeat as p[i + 4] - p[i] == (grid_size, 0).
    let grid_nm = 2 * ls;
    let grid_port = ((grid_nm as f64) / 100.0).round() as i64;
    let mut cycles_checked = 0usize;
    for pl in &polylines {
        let mut matched = 0usize;
        for i in 0..pl.len().saturating_sub(4) {
            let dx = pl[i + 4].x - pl[i].x;
            let dy = pl[i + 4].y - pl[i].y;
            if (dx - grid_port).abs() <= 2 && dy.abs() <= 2 {
                matched += 1;
            }
        }
        assert!(
            matched > 0,
            "transform row must contain four-point cycles at pitch 2*ls = {grid_port} port units: {pl:?}"
        );
        cycles_checked += matched;
    }
    assert!(cycles_checked > 0, "population guard: cycle pitch checked");

    // Row count matches the hand-derived `generate_transform_pattern` count
    // clipped to the inset region. Local frame is centred on the object bbox
    // (10, 10) mm, so the inset square spans ±9.7965 mm = ±9,796,500 nm.
    let center_nm = 10.0_f64 * 1_000_000.0;
    let inset_min_nm = -9_796_500_i64;
    let inset_max_nm = 9_796_500_i64;
    let four_ls = 4 * ls;
    let aligned_min = if inset_min_nm < 0 {
        ((inset_min_nm - four_ls + 1) / four_ls) * four_ls
    } else {
        (inset_min_nm / four_ls) * four_ls
    };
    let height = inset_max_nm - aligned_min;
    // `generate_transform_pattern` uses grid_size = 2 * line_spacing.
    let rows = height / grid_nm + 2;
    let trans = ls as f64 * 0.4;
    let repeat = ls as f64 * hand_repeat_ratio(density);
    let period = trans + repeat;
    let z_eff = f64::from(z) * 1_000_000.0 + repeat / 2.0 + trans;
    let remains = z_eff - (z_eff / period).floor() * period;
    let progress = ((remains - repeat) % trans) / trans;
    let inprogress = (progress + 0.1) * 2.0;
    let offset = inprogress / 8.0 * grid_nm as f64;
    let mut expected_rows = 0usize;
    for i in 0..rows {
        let odd_local = aligned_min + grid_nm * i;
        let even_local = aligned_min + ((i as f64 + 0.5) * grid_nm as f64).round() as i64;
        for local in [odd_local, even_local] {
            let nominal = local as f64;
            if nominal + offset > inset_min_nm as f64 && nominal - offset < inset_max_nm as f64 {
                expected_rows += 1;
            }
        }
    }
    assert!(
        expected_rows > 0,
        "population guard: hand-derived transform row count"
    );
    assert_eq!(
        polylines.len(),
        expected_rows,
        "transform row count must equal the hand-derived generate_transform_pattern count clipped to the inset"
    );
    let _ = center_nm;
}

#[test]
fn print_z_only_layer_index_independent() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let period = ls as f64 * 0.4 + ls as f64 * repeat_ratio;
    let z = hand_z_for_effective(period + ls as f64 * repeat_ratio / 2.0, density);
    let a = run_with(&expoly, z, density, 0.0, 0);
    let b = run_with(&expoly, z, density, 0.0, 7);
    assert!(!a.is_empty());
    assert_eq!(
        to_polylines(&a),
        to_polylines(&b),
        "geometry must depend on print_z only, not layer_index"
    );
}

#[test]
fn density_100_has_no_1_08_pitch_and_rotation_follows_infill_direction() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 1.0;
    let ls = hand_ls_nm(density);
    let spacing_nm = f64::from(s_flow_mm()) * 1_000_000.0;
    assert_eq!(
        ls,
        (spacing_nm / 1.0) as i64,
        "100% density uses no 1.08 factor"
    );
    let repeat_ratio = hand_repeat_ratio(density);
    let period = ls as f64 * 0.4 + ls as f64 * repeat_ratio;
    let z = hand_z_for_effective(period + ls as f64 * repeat_ratio / 2.0, density);
    let paths = run_with(&expoly, z, density, 0.0, 0);
    assert!(!paths.is_empty(), "population guard: 100% repeat layer");
    let mut ys: Vec<i64> = to_polylines(&paths).iter().map(|pl| pl[0].y).collect();
    ys.sort_unstable();
    ys.dedup();
    let ls_port_f = ls as f64 / 100.0;
    for pair in ys.windows(2) {
        let gap = (pair[1] - pair[0]) as f64;
        assert!(
            (gap - ls_port_f).abs() <= 1.0,
            "100% density pitch equals trunc(spacing_nm/1.0) = {ls} nm ({ls_port_f} port units), got {gap}"
        );
    }
    let span = (*ys.last().unwrap() - ys[0]) as f64;
    let expected_span = (ys.len() - 1) as f64 * ls_port_f;
    assert!((span - expected_span).abs() <= 1.0);

    // Rotation: infill_direction = 30° must rotate the repeat lines by 30°.
    let paths_30 = run_with(&expoly, z, density, 30.0, 0);
    assert!(
        !paths_30.is_empty(),
        "population guard: rotated repeat layer"
    );
    let mut checked = 0usize;
    for pl in to_polylines(&paths_30) {
        for pair in pl.windows(2) {
            let dx = (pair[1].x - pair[0].x) as f64;
            let dy = (pair[1].y - pair[0].y) as f64;
            if dx == 0.0 && dy == 0.0 {
                continue;
            }
            let angle = dy.atan2(dx).to_degrees().rem_euclid(180.0);
            let diff = (angle - 30.0_f64).rem_euclid(180.0);
            let diff = diff.min(180.0 - diff);
            assert!(
                diff <= 0.2,
                "repeat segments must rotate to infill_direction 30°, got {angle}°"
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "population guard: rotated segments checked");
}

/// Notched fixture: 20 x 20 mm square, two vertical slots cut from the top
/// edge leaving ribs of width W = 1.5 mm and W' = 0.6 mm.
fn notched_fixture() -> ExPolygon {
    // Outer 20x20 mm: (0,0)-(20,20). Slots from y=12 to y=20:
    // slot A x in [0, 8.25]? Better leave border: ribs:
    //   W = 1.5 mm rib at x in [9.25, 10.75]? We need two ribs crossed by a
    // repeat line, plus material around slots. Construct polygon clockwise?
    // CCW outer path:
    // (0,0) -> (20,0) -> (20,20) -> (11.5,20) -> (11.5,12) -> (10.0,12)
    // -> (10.0,20)? That's one slot. Let's create two slots and three top prongs:
    // left prong x [0, 6], slot1 x [6, 8.75]? rib widths only matter where
    // fragment is isolated: each rib is a vertical strip between two slots.
    // Design: bottom base y in [0,12]; slot1 x in [4, 8.25], slot2 x in [8.85, 13]?
    // Rib1 between slots width 0.6? Let's place ribs explicitly:
    //   rib_long  x in [8.0, 9.5]   (W = 1.5 mm)
    //   rib_short x in [12.0, 12.6] (W' = 0.6 mm)
    // with slots between/around them, all from y=12 to y=20, and side borders.
    // Polygon (CCW):
    // (0,0) -> (20,0) -> (20,20) -> (13.5,20) -> (13.5,12) -> (12.6,12)
    // -> (12.6,20) -> (12.0,20) -> (12.0,12) -> (9.5,12) -> (9.5,20)
    // -> (8.0,20) -> (8.0,12) -> (6.0,12) -> (6.0,20) -> (0,20) -> close.
    // But ribs at x [8.0,9.5] and [12.0,12.6] connect to the base at y=12,
    // and the top is open between them (slots).
    let pts_mm: [(f32, f32); 16] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 20.0),
        (13.5, 20.0),
        (13.5, 12.0),
        (12.6, 12.0),
        (12.6, 20.0),
        (12.0, 20.0),
        (12.0, 12.0),
        (9.5, 12.0),
        (9.5, 20.0),
        (8.0, 20.0),
        (8.0, 12.0),
        (6.0, 12.0),
        (6.0, 20.0),
        (0.0, 20.0),
    ];
    ExPolygon {
        contour: Polygon {
            points: pts_mm.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        },
        holes: Vec::new(),
    }
}

#[test]
fn canonical_short_drop_both_directions() {
    let expoly = notched_fixture();
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let period = ls as f64 * 0.4 + ls as f64 * repeat_ratio;
    let z = hand_z_for_effective(period + ls as f64 * repeat_ratio / 2.0, density);
    let oracle = layer_oracle(z, density);
    assert!(oracle.repeat_layer && oracle.direction == 1);

    let paths = run_with(&expoly, z, density, 0.0, 0);
    assert!(
        !paths.is_empty(),
        "population guard: notched fixture emits paths"
    );
    let polylines = to_polylines(&paths);

    let s_flow = s_flow_mm() as f64;
    let minlength_units = 0.8 * s_flow * 10_000.0;
    // Inset by -0.5 * s_flow: a rib of width W yields a horizontal fragment
    // of length W - s_flow (`FillCrossHatch::_fill_surface_single` drops
    // polylines shorter than `minlength = scale_(0.8 * this->spacing)`).
    let long_expected = (1.5 - s_flow) * 10_000.0; // 1.0929 mm
    let short_expected = (0.6 - s_flow) * 10_000.0; // 0.1929 mm
    assert!(long_expected > minlength_units);
    assert!(short_expected > 0.0 && short_expected < minlength_units);
    assert!(
        minlength_units < 0.8 * f64::from(LINE_WIDTH) / density * 10_000.0,
        "the linker's minlength is looser than canonical 0.8*s_flow"
    );

    // Pre-drop clip: build the hand-derived repeat line crossing each rib and
    // clip it with `clip_polylines` to the inset expolygon, proving the short
    // fragment exists before the drop.
    let inset = offset_with_miter_limit(
        std::slice::from_ref(&expoly),
        -0.5 * s_flow as f32,
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    assert_eq!(inset.len(), 1);
    // Pick a repeat line y inside the rib region (ribs span y 12..20 mm).
    // Repeat lines are at y = bb.min + k*ls; find one in [13mm, 19mm].
    let center_nm = 10.0_f64 * 1_000_000.0;
    let square_min_nm = -center_nm;
    let aligned_min = if (square_min_nm as i64) < 0 {
        (((square_min_nm as i64) - 4 * ls + 1) / (4 * ls)) * (4 * ls)
    } else {
        ((square_min_nm as i64) / (4 * ls)) * (4 * ls)
    };
    let mut probe_y_units = None;
    for k in 0..100 {
        let local_nm = aligned_min + k * ls;
        let world_units = ((center_nm + local_nm as f64) / 100.0).round() as i64;
        if world_units > 13 * 10_000 && world_units < 19 * 10_000 {
            probe_y_units = Some(world_units);
            break;
        }
    }
    let probe_y = probe_y_units.expect("hand-derived repeat line inside the rib region");
    let pre_drop = clip_polylines(
        &[vec![
            Point2 { x: 0, y: probe_y },
            Point2 {
                x: 20 * 10_000,
                y: probe_y,
            },
        ]],
        &inset,
    );
    let pre_lengths: Vec<f64> = pre_drop.iter().map(|pl| polyline_length(pl)).collect();
    assert!(
        pre_lengths
            .iter()
            .any(|&len| (len - long_expected).abs() < 60.0),
        "pre-drop clip must contain the long rib fragment ≈ {long_expected} units, got {pre_lengths:?}"
    );
    assert!(
        pre_lengths
            .iter()
            .any(|&len| (len - short_expected).abs() < 60.0),
        "pre-drop clip must contain the short rib fragment ≈ {short_expected} units, got {pre_lengths:?}"
    );

    // Module output: the long fragment survives, the short fragment is absent.
    let module_lengths: Vec<f64> = polylines.iter().map(|pl| polyline_length(pl)).collect();
    assert!(
        module_lengths
            .iter()
            .any(|&len| (len - long_expected).abs() < 80.0),
        "module must emit the long fragment L ≈ {long_expected} units; got {module_lengths:?}"
    );
    assert!(
        !module_lengths
            .iter()
            .any(|&len| (len - short_expected).abs() < 80.0),
        "module must drop the short fragment L' ≈ {short_expected} units"
    );
    assert!(
        !module_lengths
            .iter()
            .any(|&len| len > 0.0 && len < minlength_units - 2.0),
        "no module fragment may be shorter than canonical 0.8*s_flow = {minlength_units} units"
    );

    // Every emitted vertex lies inside the inset region (+1 unit).
    for pl in &polylines {
        for &p in pl {
            assert!(
                point_in_expolygon(p, &inset[0]) || near_expolygon_boundary(p, &inset[0], 1),
                "vertex {p:?} lies outside the inset region"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Packet 11 AC-7 / AC-12: crosshatch multiline and model alignment
// ---------------------------------------------------------------------------

fn pkt11_config(
    density: f64,
    angle: f64,
    fill_multiline: i64,
    align: bool,
    rotation: f64,
) -> ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", density * 100.0)
        .float("infill_direction", angle)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .int("fill_multiline", fill_multiline)
        .bool("align_infill_direction_to_model", align)
        .float("model_rotation_deg", rotation)
        .build()
}

fn pkt11_run(
    expoly: &ExPolygon,
    print_z: f32,
    config: &ConfigView,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    install_bounds(expoly);
    let module = CrossHatchInfill::from_config(config).unwrap();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(print_z)
        .sparse_infill_area(vec![expoly.clone()])
        .build();
    region.set_held_claims(vec!["claim:sparse-fill".to_string()]);
    region.set_config(config.clone());
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            config,
        )
        .unwrap();
    MockHost::uninstall();
    output.sparse_paths().to_vec()
}

#[test]
fn ac7_crosshatch_multiline_pairs_and_grid_pitch() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let repeat_ratio = hand_repeat_ratio(density);
    // Multiline divides the density by N before the 1 nm spacing truncation
    // (canonical FillCrossHatch::_fill_surface_single).
    let spacing_nm = f64::from(s_flow_mm()) * 1_000_000.0;
    let ls = ((spacing_nm / (density / 2.0)) as i64 as f64 * 1.08) as i64;
    let repeat = ls as f64 * repeat_ratio;
    // hand_z_for_effective(period + repeat/2) = repeat / 1e6 mm.
    let z = (repeat / 1_000_000.0) as f32;
    let config = pkt11_config(density, 0.0, 2, false, 0.0);
    let paths = pkt11_run(&expoly, z, &config, 0);
    assert!(!paths.is_empty(), "repeat layer must emit multiline paths");

    // Every emitted leg is horizontal, and the sorted row positions form
    // consecutive pairs separated by s = 4071 units.
    let mut rows: Vec<i64> = Vec::new();
    for path in &paths {
        for pair in path.points.windows(2) {
            let y0 = slicer_ir::mm_to_units(pair[0].y);
            let y1 = slicer_ir::mm_to_units(pair[1].y);
            let x0 = slicer_ir::mm_to_units(pair[0].x);
            let x1 = slicer_ir::mm_to_units(pair[1].x);
            if (y0 - y1).abs() <= 2 && (x0 - x1).abs() > 10_000 {
                rows.push(y0);
            }
        }
    }
    rows.sort_unstable();
    rows.dedup();
    assert!(
        rows.len() >= 4 && rows.len().is_multiple_of(2),
        "complete pairs expected"
    );
    let mut centres = Vec::new();
    for pair in rows.chunks_exact(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (gap - 4071).abs() <= 2,
            "multiline pair gap must be s = 4071, got {gap}"
        );
        centres.push((pair[0] + pair[1]) / 2);
    }
    let expected_pitch_port = ls as f64 / 100.0;
    assert!(
        (expected_pitch_port - 43_966.0).abs() <= 1.5,
        "canonical 1 nm pitch must be within 1.5 port units of trunc(4071/(0.2/2))*1.08 = 43966, got {expected_pitch_port}"
    );
    for pair in centres.windows(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (gap as f64 - expected_pitch_port).abs() <= 1.0,
            "repeat pitch must equal trunc_nm(spacing_nm/(d/2))*1.08 = {ls} nm ({expected_pitch_port} port units), got {gap}"
        );
    }
    // repeat_ratio keeps reading the unadjusted d = 0.2.
    let expected_ratio = (1.0 - (-5.0_f64 * 0.2).exp()).clamp(0.2, 1.0);
    assert!((repeat_ratio - expected_ratio).abs() < 1e-12);
    assert!((expected_ratio - 0.632_120_558_8).abs() < 1e-9);
}

fn pkt11_points(paths: &[ExtrusionPath3D]) -> Vec<(i64, i64)> {
    let mut points: Vec<(i64, i64)> = paths
        .iter()
        .flat_map(|path| {
            path.points
                .iter()
                .map(|p| (slicer_ir::mm_to_units(p.x), slicer_ir::mm_to_units(p.y)))
        })
        .collect();
    points.sort_unstable();
    points
}

#[test]
fn ac12_crosshatch_alignment_composes_gates_and_negates() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let z = hand_z_for_effective(
        (ls as f64 * 0.4 + ls as f64 * repeat_ratio) + (ls as f64 * repeat_ratio) / 2.0,
        density,
    );

    let case_a = pkt11_run(&expoly, z, &pkt11_config(density, 45.0, 1, true, 30.0), 0);
    let case_b = pkt11_run(&expoly, z, &pkt11_config(density, 75.0, 1, false, 0.0), 0);
    let case_neg = pkt11_run(&expoly, z, &pkt11_config(density, 45.0, 1, true, -30.0), 0);
    let case_15 = pkt11_run(&expoly, z, &pkt11_config(density, 15.0, 1, false, 0.0), 0);
    let case_off = pkt11_run(&expoly, z, &pkt11_config(density, 45.0, 1, false, 30.0), 0);
    let case_zero = pkt11_run(&expoly, z, &pkt11_config(density, 45.0, 1, false, 0.0), 0);

    assert!(!case_a.is_empty(), "alignment fixture must emit paths");
    for (label, left, right) in [
        ("composition", &case_a, &case_b),
        ("negative rotation", &case_neg, &case_15),
        ("gate off", &case_off, &case_zero),
    ] {
        let lp = pkt11_points(left);
        let rp = pkt11_points(right);
        assert_eq!(lp.len(), rp.len(), "{label}: point counts");
        for (l, r) in lp.iter().zip(&rp) {
            assert!(
                (l.0 - r.0).abs() <= 1 && (l.1 - r.1).abs() <= 1,
                "{label}: vertex {l:?} != {r:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Packet 14 AC-5: sparse_infill_smooth_factor on crosshatch
// ---------------------------------------------------------------------------

fn smooth_run(
    expoly: &ExPolygon,
    print_z: f32,
    density: f64,
    smooth: Option<f64>,
) -> Vec<ExtrusionPath3D> {
    install_bounds(expoly);
    let mut builder = ConfigViewBuilder::new()
        .float("sparse_infill_density", density * 100.0)
        .float("infill_direction", 0.0)
        .int("fill_multiline", 1)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0);
    if let Some(factor) = smooth {
        builder = builder
            .float("sparse_infill_smooth_factor", factor)
            .float("resolution", 0.01);
    }
    let cfg = builder.build();
    let module = CrossHatchInfill::from_config(&cfg).unwrap();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(print_z)
        .sparse_infill_area(vec![expoly.clone()])
        .build();
    region.set_held_claims(vec!["claim:sparse-fill".to_string()]);
    region.set_config(cfg.clone());
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .unwrap();
    MockHost::uninstall();
    output.sparse_paths().to_vec()
}

fn point_segments_distance_units(p: Point2, poly: &[Point2]) -> f64 {
    let mut best = f64::MAX;
    for pair in poly.windows(2) {
        let a = pair[0];
        let b = pair[1];
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0.0 {
            0.0
        } else {
            (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0)
        };
        let qx = a.x as f64 + t * dx;
        let qy = a.y as f64 + t * dy;
        best = best.min(((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt());
    }
    best
}

#[test]
fn ac5_smooth_factor_zero_is_identity_and_50_rounds_transition_corners() {
    let expoly = square_polygon(10.0, 10.0, 20.0);
    let density = 0.2;
    let ls = hand_ls_nm(density);
    let repeat_ratio = hand_repeat_ratio(density);
    let trans = ls as f64 * 0.4;
    let repeat = ls as f64 * repeat_ratio;
    // Transform layer: z_eff = repeat + 0.4 * trans.
    let z_transform = hand_z_for_effective(repeat + 0.4 * trans, density);
    let oracle = layer_oracle(z_transform, density);
    assert!(!oracle.repeat_layer, "hand-derived transform layer");

    // Factor 0 equals the pre-packet output (module config without the key).
    let pre_packet = smooth_run(&expoly, z_transform, density, None);
    let zero = smooth_run(&expoly, z_transform, density, Some(0.0));
    let fifty = smooth_run(&expoly, z_transform, density, Some(50.0));
    assert!(
        !zero.is_empty(),
        "population guard: transform layer emits paths"
    );
    assert_eq!(pre_packet.len(), zero.len());
    for (a, b) in pre_packet.iter().zip(zero.iter()) {
        assert_eq!(a.points.len(), b.points.len());
        for (pa, pb) in a.points.iter().zip(b.points.iter()) {
            assert_eq!((pa.x, pa.y, pa.width, pa.z), (pb.x, pb.y, pb.width, pb.z));
        }
    }

    let zero_polys = to_polylines(&zero);
    let fifty_polys = to_polylines(&fifty);
    let zero_vertices: usize = zero_polys.iter().map(Vec::len).sum();
    let fifty_vertices: usize = fifty_polys.iter().map(Vec::len).sum();
    assert!(
        fifty_vertices > zero_vertices,
        "factor 50 must produce strictly more vertices ({fifty_vertices} vs {zero_vertices})"
    );

    // Factor-0 interior corner vertices must not survive at factor 50.
    let eps = 1e-4_f64;
    let mut corners: Vec<Point2> = Vec::new();
    for poly in &zero_polys {
        for window in poly.windows(3) {
            let a = window[0];
            let b = window[1];
            let c = window[2];
            let in_x = (b.x - a.x) as f64;
            let in_y = (b.y - a.y) as f64;
            let out_x = (c.x - b.x) as f64;
            let out_y = (c.y - b.y) as f64;
            let in_len = (in_x * in_x + in_y * in_y).sqrt();
            let out_len = (out_x * out_x + out_y * out_y).sqrt();
            if in_len == 0.0 || out_len == 0.0 {
                continue;
            }
            let dot = (in_x * out_x + in_y * out_y) / (in_len * out_len);
            let cross = ((in_x * out_y - in_y * out_x) / (in_len * out_len)).abs();
            if cross >= eps && dot >= -0.9 {
                corners.push(b);
            }
        }
    }
    assert!(
        !corners.is_empty(),
        "population guard: interior corners exist"
    );
    let fifty_set: BTreeSet<(i64, i64)> = fifty_polys
        .iter()
        .flat_map(|p| p.iter().map(|q| (q.x, q.y)))
        .collect();
    for corner in &corners {
        assert!(
            !fifty_set.contains(&(corner.x, corner.y)),
            "corner vertex {corner:?} must be replaced by a curve at factor 50"
        );
    }

    // Every new vertex stays within 0.25 * min(adjacent leg lengths) of the
    // factor-0 path: compute the nearest factor-0 corner leg bound for each
    // factor-50 vertex.
    let mut max_allowed = 0.0_f64;
    let mut corner_bounds: Vec<(Point2, f64)> = Vec::new();
    for poly in &zero_polys {
        for window in poly.windows(3) {
            let a = window[0];
            let b = window[1];
            let c = window[2];
            let in_len = (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
            let out_len = (((c.x - b.x) as f64).powi(2) + ((c.y - b.y) as f64).powi(2)).sqrt();
            corner_bounds.push((b, 0.25 * in_len.min(out_len)));
        }
    }
    for poly in &fifty_polys {
        for p in poly {
            let nearest_dist = zero_polys
                .iter()
                .map(|z| point_segments_distance_units(*p, z))
                .fold(f64::MAX, f64::min);
            let (_, bound) = corner_bounds
                .iter()
                .min_by(|(a, _), (b, _)| {
                    let da = ((a.x - p.x) as f64).powi(2) + ((a.y - p.y) as f64).powi(2);
                    let db = ((b.x - p.x) as f64).powi(2) + ((b.y - p.y) as f64).powi(2);
                    da.partial_cmp(&db).unwrap()
                })
                .expect("corner bounds");
            max_allowed = max_allowed.max(*bound);
            assert!(
                nearest_dist <= bound + 2.0,
                "vertex {p:?} is {nearest_dist} units from the factor-0 path (allowed {bound})"
            );
        }
    }
    assert!(max_allowed > 0.0);

    // Every vertex lies inside the -0.5*s inset region (+1 unit).
    let inset = offset_with_miter_limit(
        std::slice::from_ref(&expoly),
        -0.5 * s_flow_mm(),
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    for poly in &fifty_polys {
        for &p in poly {
            assert!(
                point_in_expolygon(p, &inset[0]) || near_expolygon_boundary(p, &inset[0], 1),
                "vertex {p:?} outside the inset region"
            );
        }
    }

    // Repeat layer: straight lines unchanged at factor 0 and 100.
    let z_repeat = hand_z_for_effective((trans + repeat) + repeat / 2.0, density);
    assert!(layer_oracle(z_repeat, density).repeat_layer);
    let repeat_zero = smooth_run(&expoly, z_repeat, density, Some(0.0));
    let repeat_100 = smooth_run(&expoly, z_repeat, density, Some(100.0));
    assert!(
        !repeat_zero.is_empty(),
        "population guard: repeat layer emits paths"
    );
    assert_eq!(repeat_zero.len(), repeat_100.len());
    for (a, b) in repeat_zero.iter().zip(repeat_100.iter()) {
        assert_eq!(a.points.len(), b.points.len());
        for (pa, pb) in a.points.iter().zip(b.points.iter()) {
            assert_eq!((pa.x, pa.y), (pb.x, pb.y));
        }
    }
}
