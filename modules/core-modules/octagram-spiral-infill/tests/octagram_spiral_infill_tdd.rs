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
