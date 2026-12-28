//! Packet 14 AC-7, AC-15 and AC-16 for `octagram-spiral-infill`.

use std::collections::HashMap;

use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, Point2, Point3};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use octagram_spiral_infill::OctagramSpiralInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;

fn config_with(mode: &str, direction: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", direction)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .string("center_of_surface_pattern", mode)
        .float("resolution", 0.01)
        .string("top_surface_fill_order", "default")
        .string("bottom_surface_fill_order", "default")
        .bool("calib_flowrate_topinfill_special_order", false)
        .build()
}

fn install_bounds() {
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 30.0,
                y: 12.0,
                z: 4.0,
            },
        })
        .install();
}

fn island_world() -> ExPolygon {
    square_polygon(18.0, 6.0, 10.0)
}

fn make_region(poly: ExPolygon, internal: bool) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(1.0);
    builder = if internal {
        builder
    } else {
        builder
            .top_shell_index(Some(0))
            .top_solid_fill(vec![poly.clone()])
    };
    let mut region = builder.build();
    if internal {
        region.set_internal_solid_fill(vec![poly]);
        region.set_top_shell_index(Some(1));
    }
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    region
}

fn run_with(mode: &str, direction: f64, internal: bool, layer_index: u32) -> Vec<ExtrusionPath3D> {
    install_bounds();
    let poly = island_world();
    let region = make_region(poly, internal);
    let cfg = config_with(mode, direction);
    let module = OctagramSpiralInfill::from_config(&cfg).unwrap();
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
    output.solid_paths().to_vec()
}

fn rotate(p: Point2, angle: f64) -> Point2 {
    let c = angle.cos();
    let s = angle.sin();
    let x = p.x as f64;
    let y = p.y as f64;
    Point2 {
        x: (c * x - s * y).round() as i64,
        y: (s * x + c * y).round() as i64,
    }
}

fn world_units(p: &slicer_ir::Point3WithWidth) -> Point2 {
    Point2::from_mm(p.x, p.y)
}

fn into_rotated_frame(world: Point2, object_centre: Point2, direction: f64) -> Point2 {
    let local = Point2 {
        x: world.x - object_centre.x,
        y: world.y - object_centre.y,
    };
    rotate(local, -direction)
}

fn point_in_polygon(p: Point2, poly: &ExPolygon, tol: i64) -> bool {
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
    let near = |ring: &[Point2]| -> bool {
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
            if ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt() <= tol as f64 {
                return true;
            }
        }
        false
    };
    (inside_ring(&poly.contour.points) && !poly.holes.iter().any(|h| inside_ring(&h.points)))
        || near(&poly.contour.points)
}

fn assert_vertices_inside_island(paths: &[ExtrusionPath3D], label: &str) {
    let island = island_world();
    let mut checked = 0usize;
    for path in paths {
        for p in &path.points {
            let w = world_units(p);
            assert!(
                point_in_polygon(w, &island, 1),
                "{label}: vertex {w:?} outside island polygon (+1 unit)"
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "{label}: population guard");
}

fn nearest_distance_units(paths: &[ExtrusionPath3D], target_world: Point2) -> i64 {
    let mut best = i64::MAX;
    for path in paths {
        for p in &path.points {
            let w = world_units(p);
            let dx = w.x - target_world.x;
            let dy = w.y - target_world.y;
            let d2 = dx * dx + dy * dy;
            if d2 < best {
                best = d2;
            }
        }
    }
    best
}

fn canonical_points(paths: &[ExtrusionPath3D]) -> Vec<Vec<(i64, i64)>> {
    paths
        .iter()
        .map(|p| {
            p.points
                .iter()
                .map(|q| {
                    let pt = Point2::from_mm(q.x, q.y);
                    (pt.x, pt.y)
                })
                .collect()
        })
        .collect()
}

fn sorted_points(paths: &[ExtrusionPath3D]) -> Vec<(i64, i64)> {
    let mut pts: Vec<(i64, i64)> = paths
        .iter()
        .flat_map(|p| {
            p.points.iter().map(|q| {
                let pt = Point2::from_mm(q.x, q.y);
                (pt.x, pt.y)
            })
        })
        .collect();
    pts.sort_unstable();
    pts
}

fn run_aligned(
    direction: f64,
    align: bool,
    rotation: f64,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    install_bounds();
    let poly = island_world();
    let region = make_region(poly, false);
    let cfg = config_with("each_surface", direction);
    let mut fields = HashMap::new();
    fields.insert(
        "solid_infill_direction".to_string(),
        slicer_ir::ConfigValue::Float(direction),
    );
    fields.insert(
        "align_infill_direction_to_model".to_string(),
        slicer_ir::ConfigValue::Bool(align),
    );
    fields.insert(
        "model_rotation_deg".to_string(),
        slicer_ir::ConfigValue::Float(rotation),
    );
    let mut region = region;
    region.set_config(ConfigView::from_map(fields));
    let module = OctagramSpiralInfill::from_config(&cfg).unwrap();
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
    output.solid_paths().to_vec()
}

fn octagram_centre_and_internal_equality() {
    let island_centre = Point2::from_mm(18.0, 6.0);
    let object_centre = Point2::from_mm(15.0, 6.0);
    for (mode, expected_centre) in [
        ("each_surface", island_centre),
        ("each_model", object_centre),
        ("each_assembly", object_centre),
    ] {
        let paths = run_with(mode, 0.0, false, 0);
        assert!(!paths.is_empty(), "population guard: {mode}");
        assert_vertices_inside_island(&paths, mode);
        let nearest_sq = nearest_distance_units(&paths, expected_centre);
        assert!(nearest_sq <= 25, "{mode}: spiral centre offset too large");
    }
    let internal_surface = run_with("each_surface", 0.0, true, 0);
    assert!(
        !internal_surface.is_empty(),
        "population guard: internal solid"
    );
    let nearest_sq = nearest_distance_units(&internal_surface, island_centre);
    assert!(nearest_sq <= 25);
    for mode in ["each_model", "each_assembly"] {
        let internal = run_with(mode, 0.0, true, 0);
        assert_eq!(internal.len(), internal_surface.len());
        for (a, b) in internal.iter().zip(internal_surface.iter()) {
            assert_eq!(a.points.len(), b.points.len());
            for (pa, pb) in a.points.iter().zip(b.points.iter()) {
                assert_eq!((pa.x, pa.y), (pb.x, pb.y));
            }
        }
    }
}

/// AC-7: Octagram spiral centre is the island centre for `each_surface` and
/// the object centre for `each_model` / `each_assembly`; internal solid equals
/// the `each_surface` run and is centred on its snug-box centre under all
/// modes. Every emitted interior vertex except each ring's closing vertex
/// falls on a multiple of 22.5 degrees from the spiral centre within 0.5
/// degrees in the shifted generation frame; a closing vertex matches
/// `((k*sqrt2 + k + sqrt2)*d, -k*d)`.
#[test]
fn ac7_octagram_centre_directions_and_internal_equality() {
    let s_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let d = slicer_ir::mm_to_units(s_mm);
    let direction = std::f64::consts::FRAC_PI_2;
    let object_centre = Point2::from_mm(15.0, 6.0);
    let centre_local = Point2 {
        x: slicer_ir::mm_to_units(18.0) - object_centre.x,
        y: slicer_ir::mm_to_units(6.0) - object_centre.y,
    };
    // Octagram is a centered generator: `shift = bounding_box.center()`, the
    // rotated island centre, not the snug bbox minimum.
    let anchor = rotate(centre_local, -direction);
    let sqrt2 = 2.0_f64.sqrt();

    let paths = run_with("each_surface", 0.0, false, 0);
    assert!(!paths.is_empty(), "population guard");
    let locks: std::collections::BTreeSet<u64> = paths
        .iter()
        .map(|p| p.order_lock.expect("plane-path fragments are locked"))
        .collect();
    assert_eq!(locks.len(), paths.len(), "distinct lock per path");

    let mut grid_vertices = 0usize;
    let mut closing_vertices = 0usize;
    for path in &paths {
        for (index, p) in path.points.iter().enumerate() {
            if index == 0 || index + 1 == path.points.len() {
                continue;
            }
            let r = into_rotated_frame(world_units(p), object_centre, direction);
            let x = (r.x - anchor.x) as f64;
            let y = (r.y - anchor.y) as f64;
            if x * x + y * y < 100.0 {
                continue;
            }
            let angle = y.atan2(x).to_degrees().rem_euclid(360.0);
            let nearest = (angle / 22.5).round() * 22.5;
            let mut diff = (angle - nearest).abs();
            if diff > 180.0 {
                diff = 360.0 - diff;
            }
            if diff <= 0.5 {
                grid_vertices += 1;
                continue;
            }
            // Must be the ring-closing vertex: find integer k >= 1.
            let k_est = (-y / d as f64).round();
            assert!(
                k_est >= 1.0,
                "off-grid vertex ({x},{y}) has non-positive ring index"
            );
            let expected_x = (k_est * sqrt2 + k_est + sqrt2) * d as f64;
            let expected_y = -k_est * d as f64;
            assert!(
                (x - expected_x).abs() <= 5.0 && (y - expected_y).abs() <= 5.0,
                "off-grid vertex ({x},{y}) does not match closing vertex k={k_est}: ({expected_x},{expected_y})"
            );
            closing_vertices += 1;
        }
    }
    assert!(grid_vertices > 0, "population guard: grid vertices checked");
    assert!(
        closing_vertices > 0,
        "population guard: closing vertices checked"
    );
    octagram_centre_and_internal_equality();
}

#[test]
fn ac15_align_composition_gate_negative_and_discrimination() {
    let a = run_aligned(0.0, true, 30.0, 0);
    let b = run_aligned(30.0, false, 0.0, 0);
    assert!(!a.is_empty(), "population guard");
    assert_eq!(canonical_points(&a), canonical_points(&b));
    let gate_on = run_aligned(0.0, false, 30.0, 0);
    let gate_off = run_aligned(0.0, false, 0.0, 0);
    assert_eq!(canonical_points(&gate_on), canonical_points(&gate_off));
    let neg = run_aligned(0.0, true, -30.0, 0);
    let pos = run_aligned(330.0, false, 0.0, 0);
    let neg_pts = sorted_points(&neg);
    let pos_pts = sorted_points(&pos);
    assert_eq!(neg_pts.len(), pos_pts.len());
    for (n, p) in neg_pts.iter().zip(pos_pts.iter()) {
        assert!((n.0 - p.0).abs() <= 1 && (n.1 - p.1).abs() <= 1);
    }
    let zero = run_aligned(0.0, false, 0.0, 0);
    assert_ne!(canonical_points(&a), canonical_points(&zero));
    let layer1 = run_aligned(0.0, true, 30.0, 1);
    let layer1_direct = run_aligned(30.0, false, 0.0, 1);
    assert_eq!(canonical_points(&layer1), canonical_points(&layer1_direct));
}

#[test]
fn ac16_missing_object_is_fatal_before_any_path_push() {
    MockHost::new().install();
    let poly = island_world();
    let region = make_region(poly, false);
    let cfg = config_with("each_surface", 0.0);
    let module = OctagramSpiralInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    let error = module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .expect_err("missing object_bounds must fail");
    MockHost::uninstall();
    assert!(error.fatal);
    assert_eq!(error.code, 1);
    assert!(error.message.contains("object_bounds"));
    assert!(output.solid_paths().is_empty());
}

// ── Packet 21: surface fill order and calibration order ────────────────────

use std::collections::BTreeSet;

use slicer_core::plane_path::{fill_plane_path, PlanePathKind, PlanePathOutput, PlanePathParams};
use slicer_core::polygon_ops::{offset_with_miter_limit, OffsetJoinType};
use slicer_core::surface_fill_order::SurfaceFillOrder;
use slicer_ir::ExtrusionRole;

fn annulus_world() -> ExPolygon {
    let contour = square_polygon(10.0, 10.0, 20.0);
    let hole = square_polygon(10.0, 10.0, 6.0);
    ExPolygon {
        contour: contour.contour,
        holes: vec![hole.contour],
    }
}

fn annulus_center() -> Point2 {
    Point2::from_mm(20.0, 10.0)
}

fn install_annulus_bounds() {
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 40.0,
                y: 20.0,
                z: 4.0,
            },
        })
        .install();
}

fn annulus_config(top: &str, bottom: &str, calib: bool, direction: f64) -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", direction)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .string("center_of_surface_pattern", "each_surface")
        .float("resolution", 0.01)
        .string("top_surface_fill_order", top)
        .string("bottom_surface_fill_order", bottom)
        .bool("calib_flowrate_topinfill_special_order", calib)
        .build()
}

fn make_annulus_region(role: &str) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(1.0);
    if role == "top" {
        builder = builder
            .top_shell_index(Some(0))
            .top_solid_fill(vec![annulus_world()]);
    }
    let mut region = builder.build();
    if role == "bottom" {
        region.set_bottom_shell_index(Some(0));
        region.set_bottom_solid_fill(vec![annulus_world()]);
    } else if role == "internal" {
        region.set_top_shell_index(Some(1));
        region.set_internal_solid_fill(vec![annulus_world()]);
    }
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    region
}

fn run_annulus(
    role: &str,
    top: &str,
    bottom: &str,
    calib: bool,
    direction: f64,
) -> Vec<ExtrusionPath3D> {
    install_annulus_bounds();
    let region = make_annulus_region(role);
    let cfg = annulus_config(top, bottom, calib, direction);
    let module = OctagramSpiralInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .unwrap();
    MockHost::uninstall();
    output.solid_paths().to_vec()
}

fn pp_units(path: &ExtrusionPath3D) -> Vec<Point2> {
    path.points
        .iter()
        .map(|p| Point2::from_mm(p.x, p.y))
        .collect()
}

fn path_sequences(paths: &[ExtrusionPath3D]) -> Vec<Vec<(i64, i64)>> {
    paths
        .iter()
        .map(|path| pp_units(path).iter().map(|p| (p.x, p.y)).collect())
        .collect()
}

fn assert_paths_match_world(paths: &[ExtrusionPath3D], expected: &[Vec<Point2>], label: &str) {
    assert_eq!(paths.len(), expected.len(), "{label}: path count");
    for (index, (path, expected_points)) in paths.iter().zip(expected.iter()).enumerate() {
        let got = pp_units(path);
        assert_eq!(
            got.len(),
            expected_points.len(),
            "{label}: path {index} vertex count"
        );
        for (point, expected_point) in got.iter().zip(expected_points.iter()) {
            assert!(
                (point.x - expected_point.x).abs() <= 4 && (point.y - expected_point.y).abs() <= 4,
                "{label}: path {index} point {point:?} != expected {expected_point:?}"
            );
        }
    }
}

fn translate_points(points: &[Point2], dx: i64, dy: i64) -> Vec<Point2> {
    points
        .iter()
        .map(|p| Point2 {
            x: p.x + dx,
            y: p.y + dy,
        })
        .collect()
}

fn kernel_annulus(fill_order: SurfaceFillOrder, calib: bool, direction: f64) -> PlanePathOutput {
    let spacing_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let center = annulus_center();
    let inset = offset_with_miter_limit(
        &[annulus_world()],
        -(0.5 * spacing_mm),
        OffsetJoinType::Miter,
        3.0,
        0.0,
    );
    assert_eq!(inset.len(), 1, "annulus insets to one expolygon");
    let local = ExPolygon {
        contour: slicer_ir::Polygon {
            points: translate_points(&inset[0].contour.points, -center.x, -center.y),
        },
        holes: inset[0]
            .holes
            .iter()
            .map(|hole| slicer_ir::Polygon {
                points: translate_points(&hole.points, -center.x, -center.y),
            })
            .collect(),
    };
    let params = PlanePathParams {
        spacing_mm: f64::from(spacing_mm),
        density: 1.0,
        direction_rad: direction.to_radians(),
        resolution_mm: 0.01,
        object_half_extent_nm: (20_000_000, 10_000_000),
        fill_order,
        flow_calib_special_order: calib,
        ..PlanePathParams::default()
    };
    fill_plane_path(PlanePathKind::OctagramSpiral, &local, &params)
}

fn kernel_world_fragments(out: &PlanePathOutput) -> Vec<Vec<Point2>> {
    let center = annulus_center();
    out.fragments
        .iter()
        .map(|fragment| translate_points(fragment, center.x, center.y))
        .collect()
}

fn kernel_world_source(out: &PlanePathOutput) -> Vec<Point2> {
    let center = annulus_center();
    translate_points(&out.source, center.x, center.y)
}

fn ring_inside(point: Point2, ring: &[Point2]) -> bool {
    let mut inside = false;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        if (a.y > point.y) != (b.y > point.y) {
            let x = a.x as f64 + (point.y - a.y) as f64 * (b.x - a.x) as f64 / (b.y - a.y) as f64;
            if (point.x as f64) < x {
                inside = !inside;
            }
        }
    }
    inside
}

fn near_ring(point: Point2, ring: &[Point2], tol: f64) -> bool {
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let len2 = dx * dx + dy * dy;
        let t = if len2 == 0.0 {
            0.0
        } else {
            (((point.x - a.x) as f64 * dx + (point.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0)
        };
        let qx = a.x as f64 + t * dx;
        let qy = a.y as f64 + t * dy;
        if ((point.x as f64 - qx).powi(2) + (point.y as f64 - qy).powi(2)).sqrt() <= tol {
            return true;
        }
    }
    false
}

fn annulus_contains(point: Point2, tol: f64) -> bool {
    let poly = annulus_world();
    let in_contour = ring_inside(point, &poly.contour.points);
    let in_hole = poly
        .holes
        .iter()
        .any(|hole| ring_inside(point, &hole.points));
    (in_contour && !in_hole)
        || near_ring(point, &poly.contour.points, tol)
        || poly
            .holes
            .iter()
            .any(|hole| near_ring(point, &hole.points, tol))
}

fn point_seg_dist_sq(p: Point2, a: Point2, b: Point2) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    let len2 = dx * dx + dy * dy;
    let t = if len2 == 0.0 {
        0.0
    } else {
        (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0)
    };
    let px = (a.x as f64 + t * dx) - p.x as f64;
    let py = (a.y as f64 + t * dy) - p.y as f64;
    px * px + py * py
}

/// Independent `ClipperUtils.cpp` `restore_source_path_order` key oracle:
/// returns `((front, offset), runs_forward)` for an emitted fragment.
fn restore_key_oracle(source: &[Point2], fragment: &[Point2]) -> ((usize, f64), bool) {
    let src = source;
    let find = |point: Point2| src.iter().position(|s| *s == point);
    let mut front = fragment.iter().find_map(|p| find(*p)).unwrap_or(usize::MAX);
    let mut back = fragment
        .iter()
        .rev()
        .find_map(|p| find(*p))
        .unwrap_or(usize::MAX);
    let source_dir: (f64, f64);
    if front == usize::MAX {
        let first = fragment[0];
        let mut best = f64::MAX;
        let mut best_i = 0usize;
        for i in 0..src.len() - 1 {
            let d = point_seg_dist_sq(first, src[i], src[i + 1]);
            if d < best {
                best = d;
                best_i = i;
            }
        }
        front = best_i;
        back = best_i;
        source_dir = (
            (src[front + 1].x - src[front].x) as f64,
            (src[front + 1].y - src[front].y) as f64,
        );
    } else {
        let hi = (back + 1).min(src.len() - 1);
        let lo = if front > 0 { front - 1 } else { 0 };
        source_dir = (
            (src[hi].x - src[lo].x) as f64,
            (src[hi].y - src[lo].y) as f64,
        );
    }
    let first = fragment[0];
    let last = *fragment.last().expect("non-empty fragment");
    let dot = (last.x - first.x) as f64 * source_dir.0 + (last.y - first.y) as f64 * source_dir.1;
    let (runs_forward, ordered_front) = if front > back {
        (false, back)
    } else if front == back {
        (dot >= 0.0, front)
    } else {
        (true, front)
    };
    let seg_hi = (ordered_front + 1).min(src.len() - 1);
    let seg = (
        (src[seg_hi].x - src[ordered_front].x) as f64,
        (src[seg_hi].y - src[ordered_front].y) as f64,
    );
    let offset = (first.x - src[ordered_front].x) as f64 * seg.0
        + (first.y - src[ordered_front].y) as f64 * seg.1;
    ((ordered_front, offset), runs_forward)
}

fn single_tag(paths: &[ExtrusionPath3D]) -> u64 {
    let tags: BTreeSet<u64> = paths
        .iter()
        .map(|p| p.order_lock.expect("module paths are locked"))
        .collect();
    assert_eq!(tags.len(), 1, "all paths must share one block tag");
    *tags.iter().next().unwrap()
}

fn distinct_tags(paths: &[ExtrusionPath3D]) -> BTreeSet<u64> {
    paths
        .iter()
        .map(|p| p.order_lock.expect("module paths are locked"))
        .collect()
}

#[test]
fn fill_order_plane_path_outward_inward_and_default() {
    let top_default = run_annulus("top", "default", "default", false, 0.0);
    let kernel_default = kernel_annulus(SurfaceFillOrder::Default, false, 0.0);
    assert!(
        kernel_default.fragments.len() >= 3,
        "fixture must yield at least 3 fragments, got {}",
        kernel_default.fragments.len()
    );
    let top_outward = run_annulus("top", "outward", "default", false, 0.0);
    let top_inward = run_annulus("top", "inward", "default", false, 0.0);
    let kernel_outward = kernel_annulus(SurfaceFillOrder::Outward, false, 0.0);
    let out_world = kernel_world_fragments(&kernel_outward);
    let source_world = kernel_world_source(&kernel_default);

    // Default: module equals kernel default fragments and locks per fragment.
    assert_paths_match_world(
        &top_default,
        &kernel_world_fragments(&kernel_default),
        "default",
    );
    assert_eq!(
        distinct_tags(&top_default).len(),
        top_default.len(),
        "default emits distinct per-fragment tags"
    );

    // Outward: module equals kernel outward fragments, ordered by increasing
    // restore_source_path_order key, each running forward along the source.
    assert_paths_match_world(&top_outward, &out_world, "outward");
    let mut previous_key: Option<(usize, f64)> = None;
    for fragment in &out_world {
        let (key, forward) = restore_key_oracle(&source_world, fragment);
        assert!(
            forward,
            "outward fragment must run with the source direction"
        );
        if let Some(prev) = previous_key {
            assert!(
                key > prev,
                "outward keys must increase: {prev:?} -> {key:?}"
            );
        }
        previous_key = Some(key);
    }
    single_tag(&top_outward);

    // Inward: exactly the reversed outward sequence, each fragment reversed.
    let expected_inward: Vec<Vec<(i64, i64)>> = top_outward
        .iter()
        .rev()
        .map(|path| pp_units(path).iter().rev().map(|p| (p.x, p.y)).collect())
        .collect();
    assert_eq!(path_sequences(&top_inward), expected_inward);
    single_tag(&top_inward);

    // Swept footprint lies inside the top polygon (+1 unit).
    for (label, paths) in [("outward", &top_outward), ("inward", &top_inward)] {
        for path in paths {
            for point in pp_units(path) {
                assert!(
                    annulus_contains(point, 1.0),
                    "{label}: vertex {point:?} outside top polygon (+1)"
                );
            }
        }
    }

    // bottom_surface_fill_order acts on the exposed-bottom role only.
    let bottom_default = run_annulus("bottom", "default", "default", false, 0.0);
    let bottom_outward = run_annulus("bottom", "default", "outward", false, 0.0);
    assert!(!bottom_default.is_empty(), "population guard: bottom");
    assert!(
        bottom_default
            .iter()
            .all(|p| p.role == ExtrusionRole::BottomSolidInfill),
        "exposed bottom role"
    );
    assert_ne!(
        path_sequences(&bottom_default),
        path_sequences(&bottom_outward),
        "bottom_surface_fill_order changes exposed-bottom order"
    );
    let kernel_bottom_outward = kernel_annulus(SurfaceFillOrder::Outward, false, 0.0);
    assert_paths_match_world(
        &bottom_outward,
        &kernel_world_fragments(&kernel_bottom_outward),
        "bottom outward",
    );
    // Top key does not act on bottom, and bottom key does not act on top.
    assert_eq!(
        path_sequences(&bottom_default),
        path_sequences(&run_annulus("bottom", "inward", "default", false, 0.0))
    );
    assert_eq!(
        path_sequences(&top_default),
        path_sequences(&run_annulus("top", "default", "inward", false, 0.0))
    );
}

#[test]
fn calib_octagram_chain_order_under_one_tag() {
    let default_paths = run_annulus("top", "default", "default", false, 0.0);
    let calib_paths = run_annulus("top", "default", "default", true, 0.0);
    assert!(
        default_paths.len() >= 3,
        "population guard: annulus yields at least 3 fragments"
    );
    assert_eq!(
        distinct_tags(&default_paths).len(),
        default_paths.len(),
        "flag off emits distinct per-fragment tags"
    );
    assert_eq!(
        distinct_tags(&calib_paths).len(),
        1,
        "flag on locks the exposed top as one block"
    );
    assert_ne!(
        path_sequences(&default_paths),
        path_sequences(&calib_paths),
        "flag changes the emitted fragment order"
    );
    let kernel = kernel_annulus(SurfaceFillOrder::Default, true, 0.0);
    assert_paths_match_world(&calib_paths, &kernel_world_fragments(&kernel), "calib");
    for path in &calib_paths {
        for point in pp_units(path) {
            assert!(
                annulus_contains(point, 1.0),
                "calib vertex {point:?} outside top polygon (+1)"
            );
        }
    }
    // Forced order wins over calibration.
    let inward = run_annulus("top", "inward", "default", false, 0.0);
    let inward_calib = run_annulus("top", "inward", "default", true, 0.0);
    assert_eq!(path_sequences(&inward_calib), path_sequences(&inward));
    // Flag on exposed bottom leaves bottom unchanged.
    let bottom_off = run_annulus("bottom", "default", "default", false, 0.0);
    let bottom_on = run_annulus("bottom", "default", "default", true, 0.0);
    assert_eq!(path_sequences(&bottom_on), path_sequences(&bottom_off));
}

#[test]
fn from_config_rejects_out_of_domain_fill_order_values() {
    for (key, value) in [
        ("top_surface_fill_order", "centre-out"),
        ("bottom_surface_fill_order", ""),
    ] {
        let (top, bottom) = if key == "top_surface_fill_order" {
            (value, "default")
        } else {
            ("default", value)
        };
        let cfg = annulus_config(top, bottom, false, 0.0);
        let error = OctagramSpiralInfill::from_config(&cfg)
            .err()
            .expect("out-of-domain enum value must fail");
        assert!(error.fatal, "{key}: fatal");
        assert!(error.message.contains(key), "{key}: {}", error.message);
        let expected_value = if value.is_empty() {
            "''".to_string()
        } else {
            value.to_string()
        };
        assert!(
            error.message.contains(&expected_value),
            "{key}: message must name value {expected_value:?}: {}",
            error.message
        );
    }
}
