//! Packet 14 AC-7, AC-15 and AC-16 for `archimedean-chords-infill`.

use std::collections::HashMap;

use slicer_core::flow::line_width_to_spacing;
use slicer_ir::{BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, Point2, Point3};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use archimedean_chords_infill::ArchimedeanChordsInfill;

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
    let module = ArchimedeanChordsInfill::from_config(&cfg).unwrap();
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

fn world_units(p: &slicer_ir::Point3WithWidth) -> Point2 {
    Point2::from_mm(p.x, p.y)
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
    let module = ArchimedeanChordsInfill::from_config(&cfg).unwrap();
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

fn spiral_centre_check_and_internal_equality() {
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
        assert!(
            nearest_sq <= 25,
            "{mode}: spiral centre nearest point is {} units from expected centre {:?}",
            (nearest_sq as f64).sqrt(),
            expected_centre
        );
    }

    let internal_surface = run_with("each_surface", 0.0, true, 0);
    assert!(
        !internal_surface.is_empty(),
        "population guard: internal solid"
    );
    let nearest_sq = nearest_distance_units(&internal_surface, island_centre);
    assert!(
        nearest_sq <= 25,
        "internal solid centred on snug-box centre"
    );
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

/// AC-7: Archimedean spiral centre is the island centre for `each_surface`
/// and the object centre for `each_model` / `each_assembly`. On the main
/// fragment the radius from that centre is non-decreasing within one spacing
/// `d`; an internal-solid polygon equals the `each_surface` run and is centred
/// on its snug-box centre under all three modes. Every path carries a
/// distinct lock tag and vertices stay inside the role polygon (+1 unit).
#[test]
fn ac7_archimedean_spiral_centre_radius_and_internal_equality() {
    let s_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let d = slicer_ir::mm_to_units(s_mm);
    let island_centre = Point2::from_mm(18.0, 6.0);
    for mode in ["each_surface", "each_model", "each_assembly"] {
        let paths = run_with(mode, 0.0, false, 0);
        assert!(!paths.is_empty(), "population guard: {mode}");
        let locks: std::collections::BTreeSet<u64> = paths
            .iter()
            .map(|p| p.order_lock.expect("plane-path fragments are locked"))
            .collect();
        assert_eq!(locks.len(), paths.len(), "{mode}: distinct lock per path");
        let centre = if mode == "each_surface" {
            island_centre
        } else {
            Point2::from_mm(15.0, 6.0)
        };
        // Main fragment: the fragment with the most vertices.
        let main = paths
            .iter()
            .max_by_key(|p| p.points.len())
            .expect("non-empty paths");
        let mut prev_radius = -1.0_f64;
        for p in &main.points {
            let w = world_units(p);
            let dx = (w.x - centre.x) as f64;
            let dy = (w.y - centre.y) as f64;
            let radius = (dx * dx + dy * dy).sqrt();
            assert!(
                radius >= prev_radius - d as f64,
                "{mode}: radius {radius} dropped below previous {prev_radius} by more than d={d}"
            );
            prev_radius = radius;
        }
    }
    spiral_centre_check_and_internal_equality();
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
    let module = ArchimedeanChordsInfill::from_config(&cfg).unwrap();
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
