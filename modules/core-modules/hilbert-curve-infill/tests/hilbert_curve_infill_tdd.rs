//! Packet 14 AC-6, AC-15, AC-16 and AC-N2 for `hilbert-curve-infill`.

use std::collections::{BTreeSet, HashMap};

use slicer_core::flow::line_width_to_spacing;
use slicer_core::plane_path::CenterOfSurface;
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use hilbert_curve_infill::HilbertCurveInfill;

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
    let module = HilbertCurveInfill::from_config(&cfg).unwrap();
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

fn world_point_units(p: &slicer_ir::Point3WithWidth) -> Point2 {
    Point2::from_mm(p.x, p.y)
}

/// Rotate a world point into the object-local frame and then into the kernel's
/// rotated generation frame (`q_local = world - object_centre`, then
/// `rotate(-direction)`), both in port units.
fn into_rotated_frame(world: Point2, object_centre: Point2, direction: f64) -> Point2 {
    let local = Point2 {
        x: world.x - object_centre.x,
        y: world.y - object_centre.y,
    };
    rotate(local, -direction)
}

/// Expected `shift` anchor in the rotated frame, in port units, hand-derived
/// from the kernel's `snug_bounding_box` construction: inset the 10x10 island
/// by `-0.5*s`, rotate by `-direction`, take its extents, inflate by
/// `SCALED_EPSILON` (1 port unit), then grow by one flow spacing `d`.
fn expected_surface_anchor(direction: f64) -> Point2 {
    let s_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let spacing_units = slicer_ir::mm_to_units(s_mm);
    let object_centre = Point2::from_mm(15.0, 6.0);
    let island = island_world();
    let shrunk: Vec<Point2> = island
        .contour
        .points
        .iter()
        .map(|&p| {
            let local = Point2 {
                x: p.x - object_centre.x,
                y: p.y - object_centre.y,
            };
            if local.x < 0 {
                Point2 {
                    x: local.x + spacing_units / 2,
                    y: local.y,
                }
            } else {
                local
            }
        })
        .collect();
    // Simpler and exact: the island's inset square keeps the same centre; its
    // side is `10mm - s`, so half side is `(100000 - spacing_units)/2`.
    let _ = shrunk;
    let half_side = (100_000 - spacing_units) / 2;
    let centre_local = Point2 {
        x: slicer_ir::mm_to_units(18.0) - object_centre.x,
        y: slicer_ir::mm_to_units(6.0) - object_centre.y,
    };
    let centre_rot = rotate(centre_local, -direction);
    // Rotated square extents min = centre_rot - (half_side, half_side).
    Point2 {
        x: centre_rot.x - half_side - 1 - spacing_units,
        y: centre_rot.y - half_side - 1 - spacing_units,
    }
}

fn expected_model_anchor(direction: f64) -> Point2 {
    // Object bbox object-local [-15, 15] x [-6, 6] mm -> nm, rotate by
    // -direction, take min, convert nm -> port units.
    let hx_nm = 15_i64 * 1_000_000;
    let hy_nm = 6_i64 * 1_000_000;
    let rot = |p: Point2| -> Point2 {
        let c = (-direction).cos();
        let s = (-direction).sin();
        Point2 {
            x: (c * p.x as f64 - s * p.y as f64).round() as i64,
            y: (s * p.x as f64 + c * p.y as f64).round() as i64,
        }
    };
    let corners = [
        Point2 {
            x: -hx_nm,
            y: -hy_nm,
        },
        Point2 {
            x: hx_nm,
            y: -hy_nm,
        },
        Point2 { x: hx_nm, y: hy_nm },
        Point2 {
            x: -hx_nm,
            y: hy_nm,
        },
    ];
    let r: Vec<Point2> = corners.iter().map(|&p| rot(p)).collect();
    let min_x = r.iter().map(|p| p.x).min().unwrap();
    let min_y = r.iter().map(|p| p.y).min().unwrap();
    Point2 {
        x: (min_x as f64 / 100.0).round() as i64,
        y: (min_y as f64 / 100.0).round() as i64,
    }
}

fn expected_assembly_anchor() -> Point2 {
    // extended_object_bounding_box: merge xy-swapped corners into
    // [-15mm,15mm]^2, scale by sqrt(2), never rotated.
    let half = 15.0_f64 * 1_000_000.0 * 2.0_f64.sqrt();
    Point2 {
        x: (-half / 100.0).round() as i64,
        y: (-half / 100.0).round() as i64,
    }
}

fn anchor_mod_congruent(r: Point2, anchor: Point2, d: i64) -> bool {
    let dist = |v: i64| {
        let m = v.rem_euclid(d);
        m.min(d - m)
    };
    dist(r.x - anchor.x) <= 1 && dist(r.y - anchor.y) <= 1
}

#[test]
fn ac6_hilbert_anchors_follow_center_of_surface_pattern_and_internal_is_snug() {
    let s_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let d = slicer_ir::mm_to_units(s_mm);
    let object_centre = Point2::from_mm(15.0, 6.0);
    let direction = std::f64::consts::FRAC_PI_2; // solid_infill_direction = 0

    let surface_anchor = expected_surface_anchor(direction);
    let model_anchor = expected_model_anchor(direction);
    let assembly_anchor = expected_assembly_anchor();
    // Hand-derived mm values from AC-6: each_model (-6,-15) mm;
    // each_assembly (-15*sqrt(2), -15*sqrt(2)) mm.
    assert_eq!(model_anchor, Point2::from_mm(-6.0, -15.0));
    assert_eq!(
        assembly_anchor,
        Point2 {
            x: (-15.0_f64 * 2.0_f64.sqrt() * 10_000.0).round() as i64,
            y: (-15.0_f64 * 2.0_f64.sqrt() * 10_000.0).round() as i64,
        }
    );
    let anchors = [surface_anchor, model_anchor, assembly_anchor];
    for i in 0..anchors.len() {
        for j in (i + 1)..anchors.len() {
            assert!(
                !anchor_mod_congruent(anchors[i], anchors[j], d),
                "mode anchors {i} and {j} must not be congruent mod d"
            );
        }
    }

    for (mode, anchor) in [
        ("each_surface", surface_anchor),
        ("each_model", model_anchor),
        ("each_assembly", assembly_anchor),
    ] {
        let paths = run_with(mode, 0.0, false, 0);
        assert!(!paths.is_empty(), "population guard: {mode} emits paths");
        let locks: BTreeSet<u64> = paths
            .iter()
            .map(|p| p.order_lock.expect("plane-path fragments are locked"))
            .collect();
        assert_eq!(
            locks.len(),
            paths.len(),
            "every path carries a distinct lock tag"
        );
        let mut interior_on_lattice = 0usize;
        for path in &paths {
            for (index, p) in path.points.iter().enumerate() {
                let world = world_point_units(p);
                assert!(
                    point_in_polygon(world, &island_world(), 1),
                    "{mode}: vertex {world:?} outside island polygon (+1 unit)"
                );
                if index == 0 || index + 1 == path.points.len() {
                    continue;
                }
                let r = into_rotated_frame(world, object_centre, direction);
                assert!(
                    anchor_mod_congruent(r, anchor, d),
                    "{mode}: interior vertex {r:?} is not on lattice anchored at {anchor:?} mod d={d}"
                );
                interior_on_lattice += 1;
            }
        }
        assert!(
            interior_on_lattice > 0,
            "{mode}: population guard interior vertices"
        );
        // Hilbert lattice vertex count bounds for the island side W and
        // d = mm_to_units(s).
        let w_units = 100_000;
        let upper = (w_units as f64 * w_units as f64) / (d as f64 * d as f64);
        let lower = upper - 4.0 * w_units as f64 / d as f64;
        assert!(
            (interior_on_lattice as f64) >= lower && (interior_on_lattice as f64) <= upper,
            "{mode}: lattice vertex count {interior_on_lattice} outside [{lower}, {upper}]"
        );
    }

    // Internal solid: all three authored modes emit identical fragments with
    // the snug anchor.
    let internal_surface = run_with("each_surface", 0.0, true, 0);
    assert!(
        !internal_surface.is_empty(),
        "population guard: internal solid emits paths"
    );
    for mode in ["each_model", "each_assembly"] {
        let internal = run_with(mode, 0.0, true, 0);
        assert_eq!(
            internal.len(),
            internal_surface.len(),
            "{mode}: internal solid path count must equal each_surface"
        );
        for (a, b) in internal.iter().zip(internal_surface.iter()) {
            assert_eq!(a.points.len(), b.points.len());
            for (pa, pb) in a.points.iter().zip(b.points.iter()) {
                assert_eq!((pa.x, pa.y), (pb.x, pb.y));
            }
        }
    }
    for path in &internal_surface {
        assert_eq!(path.role, ExtrusionRole::InternalSolidInfill);
        for (index, p) in path.points.iter().enumerate() {
            if index == 0 || index + 1 == path.points.len() {
                continue;
            }
            let r = into_rotated_frame(world_point_units(p), object_centre, direction);
            assert!(anchor_mod_congruent(r, surface_anchor, d));
        }
    }
    // The internal-solid anchor differs from the object-bbox anchor, so a
    // regression to the object-bbox branch is observable.
    assert!(!anchor_mod_congruent(surface_anchor, model_anchor, d));
}

#[test]
fn ac6_direction_30_segments_and_assembly_anchor_unrotated() {
    let direction = 30.0_f64.to_radians() + std::f64::consts::FRAC_PI_2;
    let paths = run_with("each_assembly", 30.0, false, 0);
    assert!(!paths.is_empty(), "population guard");
    let mut checked = 0usize;
    for path in &paths {
        for pair in path.points.windows(2) {
            let a = world_point_units(&pair[0]);
            let b = world_point_units(&pair[1]);
            let length = (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
            if length < 1500.0 {
                // Short clip fragments rounded to the 100 nm grid carry more
                // than 0.1 degree of endpoint quantisation noise.
                continue;
            }
            let angle = ((b.y - a.y) as f64).atan2((b.x - a.x) as f64).to_degrees();
            let angle = angle.rem_euclid(180.0);
            let diff_to = |target: f64| {
                let mut d = (angle - target).rem_euclid(180.0);
                if d > 90.0 {
                    d = 180.0 - d;
                }
                d
            };
            assert!(
                diff_to(30.0) <= 0.1 || diff_to(120.0) <= 0.1,
                "segment angle {angle} must be 30 or 120 mod 180"
            );
            checked += 1;
        }
    }
    assert!(checked > 0);

    // Assembly anchor is direction-independent; model anchor moves.
    let s_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let d = slicer_ir::mm_to_units(s_mm);
    let object_centre = Point2::from_mm(15.0, 6.0);
    let assembly_anchor = expected_assembly_anchor();
    let model_anchor_0 = expected_model_anchor(std::f64::consts::FRAC_PI_2);
    let model_anchor_30 = expected_model_anchor(direction);
    assert!(!anchor_mod_congruent(model_anchor_0, model_anchor_30, d));
    let assembly_paths = run_with("each_assembly", 0.0, false, 0);
    let mut assembly_ok = false;
    for path in &assembly_paths {
        for (index, p) in path.points.iter().enumerate() {
            if index == 0 || index + 1 == path.points.len() {
                continue;
            }
            let r = into_rotated_frame(
                world_point_units(p),
                object_centre,
                std::f64::consts::FRAC_PI_2,
            );
            if anchor_mod_congruent(r, assembly_anchor, d) {
                assembly_ok = true;
            }
        }
    }
    assert!(assembly_ok);
    let mut assembly_30_ok = false;
    for path in &paths {
        for (index, p) in path.points.iter().enumerate() {
            if index == 0 || index + 1 == path.points.len() {
                continue;
            }
            let r = into_rotated_frame(world_point_units(p), object_centre, direction);
            if anchor_mod_congruent(r, assembly_anchor, d) {
                assembly_30_ok = true;
            }
        }
    }
    assert!(
        assembly_30_ok,
        "assembly anchor must stay unrotated at direction 30"
    );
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
    let module = HilbertCurveInfill::from_config(&cfg).unwrap();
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
    // Plane-path `_layer_angle` is 0: layer 1 keeps the same 30 deg base.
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
    let module = HilbertCurveInfill::from_config(&cfg).unwrap();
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

#[test]
fn ac_n2_unknown_center_of_surface_pattern_falls_back_to_each_surface() {
    let unknown = run_with("each_part", 0.0, false, 0);
    let surface = run_with("each_surface", 0.0, false, 0);
    assert!(!surface.is_empty(), "population guard");
    assert_eq!(canonical_points(&unknown), canonical_points(&surface));
    assert_eq!(
        CenterOfSurface::from_key("each_part"),
        CenterOfSurface::EachSurface
    );
}

// ── Packet 21: calibration special order ───────────────────────────────────

use slicer_core::plane_path::{fill_plane_path, PlanePathKind, PlanePathOutput, PlanePathParams};
use slicer_core::polygon_ops::{offset_with_miter_limit, OffsetJoinType};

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

fn hilbert_annulus_config(calib: bool) -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", 0.0)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .string("center_of_surface_pattern", "each_surface")
        .float("resolution", 0.01)
        .bool("calib_flowrate_topinfill_special_order", calib)
        .build()
}

fn run_hilbert_annulus(calib: bool) -> Vec<ExtrusionPath3D> {
    install_annulus_bounds();
    let poly = annulus_world();
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(1.0)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![poly])
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    let cfg = hilbert_annulus_config(calib);
    let module = HilbertCurveInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .unwrap();
    MockHost::uninstall();
    output.solid_paths().to_vec()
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

fn kernel_hilbert_annulus(calib: bool) -> PlanePathOutput {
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
        direction_rad: 0.0,
        resolution_mm: 0.01,
        object_half_extent_nm: (20_000_000, 10_000_000),
        fill_order: slicer_core::surface_fill_order::SurfaceFillOrder::Default,
        flow_calib_special_order: calib,
        ..PlanePathParams::default()
    };
    fill_plane_path(PlanePathKind::HilbertCurve, &local, &params)
}

fn assert_paths_match_kernel(paths: &[ExtrusionPath3D], expected: &[Vec<Point2>], label: &str) {
    assert_eq!(paths.len(), expected.len(), "{label}: path count");
    for (index, (path, expected_points)) in paths.iter().zip(expected.iter()).enumerate() {
        let got: Vec<Point2> = path
            .points
            .iter()
            .map(|q| Point2::from_mm(q.x, q.y))
            .collect();
        assert_eq!(
            got.len(),
            expected_points.len(),
            "{label}: path {index} vertices"
        );
        for (point, expected_point) in got.iter().zip(expected_points.iter()) {
            assert!(
                (point.x - expected_point.x).abs() <= 4 && (point.y - expected_point.y).abs() <= 4,
                "{label}: path {index} point {point:?} != {expected_point:?}"
            );
        }
    }
}

#[test]
fn calib_hilbert_chain_order_under_one_tag() {
    let default_paths = run_hilbert_annulus(false);
    let calib_paths = run_hilbert_annulus(true);
    assert!(
        default_paths.len() >= 3,
        "population guard: annulus yields at least 3 fragments, got {}",
        default_paths.len()
    );
    let default_tags: BTreeSet<u64> = default_paths
        .iter()
        .map(|p| p.order_lock.expect("paths locked"))
        .collect();
    assert_eq!(
        default_tags.len(),
        default_paths.len(),
        "flag off emits distinct per-fragment tags"
    );
    let calib_tags: BTreeSet<u64> = calib_paths
        .iter()
        .map(|p| p.order_lock.expect("paths locked"))
        .collect();
    assert_eq!(calib_tags.len(), 1, "flag on locks one block");
    assert_eq!(
        calib_paths.len(),
        default_paths.len(),
        "flag preserves the fragment count"
    );
    assert_ne!(
        canonical_points(&calib_paths),
        canonical_points(&default_paths),
        "calibration chain changes the default clip-order sequence"
    );

    let center = annulus_center();
    let kernel = kernel_hilbert_annulus(true);
    let expected: Vec<Vec<Point2>> = kernel
        .fragments
        .iter()
        .map(|fragment| translate_points(fragment, center.x, center.y))
        .collect();
    assert_paths_match_kernel(&calib_paths, &expected, "hilbert calib");
    assert!(
        kernel.single_block,
        "kernel calibration branch reports one block"
    );
}
