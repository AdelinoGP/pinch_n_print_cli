//! Packet 14 AC-9, AC-15 and AC-16 for `monotonicline-infill`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::{flow_to_width, line_width_to_spacing};
use slicer_ir::{
    BoundingBox3, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use monotonicline_infill::MonotoniclineInfill;

const LINE_WIDTH: f32 = 0.45;
const LAYER_HEIGHT: f32 = 0.2;

fn config() -> ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", 0.0)
        .float("line_width", f64::from(LINE_WIDTH))
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .build()
}

fn install_bounds_30x20() {
    MockHost::new()
        .with_object_bounds(BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 30.0,
                y: 20.0,
                z: 4.0,
            },
        })
        .install();
}

fn square(cx: f32, cy: f32, side: f32) -> ExPolygon {
    square_polygon(cx, cy, side)
}

fn region_with(polys: Vec<ExPolygon>, role: ExtrusionRole) -> SliceRegionView {
    let mut builder = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(LAYER_HEIGHT)
        .z(1.0);
    builder = match role {
        ExtrusionRole::TopSolidInfill => builder.top_shell_index(Some(0)).top_solid_fill(polys),
        ExtrusionRole::BottomSolidInfill => {
            builder.bottom_shell_index(Some(0)).bottom_solid_fill(polys)
        }
        _ => builder.top_shell_index(Some(1)).top_solid_fill(polys),
    };
    let mut region = builder.build();
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    region
}

fn run_with_region(
    region: &SliceRegionView,
    cfg: &ConfigView,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    let module = MonotoniclineInfill::from_config(cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(region),
            &paint,
            &mut output,
            cfg,
        )
        .unwrap();
    output.solid_paths().to_vec()
}

fn run(polys: Vec<ExPolygon>, role: ExtrusionRole, layer_index: u32) -> Vec<ExtrusionPath3D> {
    install_bounds_30x20();
    let region = region_with(polys, role);
    let cfg = config();
    let paths = run_with_region(&region, &cfg, layer_index);
    MockHost::uninstall();
    paths
}

fn point_in_polygon(p: Point2, poly: &ExPolygon) -> bool {
    let ring = &poly.contour.points;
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
}

fn near_edge(p: Point2, poly: &ExPolygon, tol: i64) -> bool {
    let ring = &poly.contour.points;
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
}

fn inside_or_edge(p: Point2, poly: &ExPolygon, tol: i64) -> bool {
    point_in_polygon(p, poly) || near_edge(p, poly, tol)
}

fn path_points_mm(path: &ExtrusionPath3D) -> Vec<Point2> {
    path.points
        .iter()
        .map(|p| Point2::from_mm(p.x, p.y))
        .collect()
}

fn line_angle_deg(a: Point2, b: Point2) -> f64 {
    let dx = (b.x - a.x) as f64;
    let dy = (b.y - a.y) as f64;
    dy.atan2(dx).to_degrees().rem_euclid(180.0)
}

fn angle_diff_mod_180(a: f64, b: f64) -> f64 {
    let mut d = (a - b).rem_euclid(180.0);
    if d > 90.0 {
        d = 180.0 - d;
    }
    d
}

fn adjusted_ls(width_units: i64, spacing_units: i64) -> i64 {
    let intervals = (width_units - 1) / spacing_units;
    if intervals < 1 {
        spacing_units
    } else {
        let candidate = (width_units - 1) / intervals;
        if candidate as f64 / spacing_units as f64 > 1.2 {
            (spacing_units as f64 * 1.2 + 0.5).floor() as i64
        } else {
            candidate
        }
    }
}

/// Hand-derived line count for a 20 mm square at full infill:
/// `spacing_units = mm_to_units(line_width_to_spacing(0.45, 0.2)) = 4071`;
/// `intervals = (200000 - 1) / 4071 = 49`; `ls = 199999 / 49 = 4081`;
/// outer offset `= trunc(-0.05 * 4071) = -203`; `x0 = 0 + (4081 + 1)/2 = 2041`;
/// line positions `x0 + k*ls <= 199797` gives k = 0..=48 -> 49 lines.
#[test]
fn ac9_two_point_paths_locks_line_count_direction_and_containment() {
    let side_mm = 20.0_f32;
    let top = square(10.0, 10.0, side_mm);
    let spacing_mm = line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap();
    let spacing_units = slicer_ir::mm_to_units(spacing_mm);
    assert_eq!(spacing_units, 4071);
    let width_units = slicer_ir::mm_to_units(side_mm);
    let ls = adjusted_ls(width_units, spacing_units);
    assert_eq!(ls, 4081);
    let outer_offset = (-(0.5 - 0.45) * spacing_units as f64) as i64;
    assert_eq!(outer_offset, -203);
    let x0 = (ls + 1) / 2;
    let outer_max = width_units + outer_offset;
    let expected_lines = (outer_max - x0) / ls + 1;
    assert_eq!(expected_lines, 49);

    for layer_index in [0u32, 1] {
        let paths = run(
            vec![top.clone()],
            ExtrusionRole::TopSolidInfill,
            layer_index,
        );
        assert!(
            !paths.is_empty(),
            "population guard: monotonicline emits paths"
        );
        assert_eq!(
            paths.len() as i64,
            expected_lines,
            "path count equals the hand-derived adjusted solid spacing count"
        );
        let tags: BTreeSet<u64> = paths.iter().map(|p| p.order_lock.unwrap()).collect();
        assert_eq!(
            tags.len(),
            1,
            "one inset expolygon shares one order-lock tag"
        );
        let expected_angle = if layer_index == 0 { 0.0 } else { 90.0 };
        let adjusted_width = flow_to_width(slicer_ir::units_to_mm(ls), LAYER_HEIGHT);
        for path in &paths {
            assert_eq!(path.points.len(), 2, "every path is a two-point scan line");
            assert_eq!(path.role, ExtrusionRole::TopSolidInfill);
            let pts: Vec<Point2> = path
                .points
                .iter()
                .map(|p| Point2::from_mm(p.x, p.y))
                .collect();
            assert!(
                angle_diff_mod_180(line_angle_deg(pts[0], pts[1]), expected_angle) <= 0.1,
                "layer {layer_index} line direction must be {expected_angle} mod 180"
            );
            for p in &path.points {
                assert!((p.width - adjusted_width).abs() < 1e-4);
                let pt = Point2::from_mm(p.x, p.y);
                assert!(
                    inside_or_edge(pt, &top, 1),
                    "vertex {pt:?} must lie inside the role polygon (+1 unit)"
                );
            }
        }
    }
}

#[test]
fn ac9_module_output_equals_dont_connect_kernel_and_control_connects() {
    install_bounds_30x20();
    let top = square(10.0, 10.0, 20.0);
    let region = region_with(vec![top.clone()], ExtrusionRole::TopSolidInfill);
    let cfg = config();
    let paths = run_with_region(&region, &cfg, 0);
    MockHost::uninstall();

    let spacing_units =
        slicer_ir::mm_to_units(line_width_to_spacing(LINE_WIDTH, LAYER_HEIGHT).unwrap());
    let reference = Point2::from_mm(15.0, 10.0);
    let direct_true = fill_surface_by_lines(
        &top,
        &LinesParams {
            spacing_units,
            density: 1.0,
            angle_rad: 0.0,
            reference,
            monotonic: true,
            dont_connect: true,
            dont_adjust: false,
            ..LinesParams::default()
        },
    );
    let direct_false = fill_surface_by_lines(
        &top,
        &LinesParams {
            spacing_units,
            density: 1.0,
            angle_rad: 0.0,
            reference,
            monotonic: true,
            dont_connect: false,
            dont_adjust: false,
            ..LinesParams::default()
        },
    );
    assert_eq!(paths.len(), direct_true.polylines.len());
    for (path, expected) in paths.iter().zip(direct_true.polylines.iter()) {
        let got = path_points_mm(path);
        assert_eq!(got.len(), expected.len());
        for (g, e) in got.iter().zip(expected.iter()) {
            assert!((g.x - e.x).abs() <= 1 && (g.y - e.y).abs() <= 1);
        }
    }
    assert!(
        direct_false.polylines.len() < direct_true.polylines.len(),
        "the dont_connect=false control must connect scan lines into fewer polylines"
    );
}

#[test]
fn ac9_u_shape_monotonic_precedence() {
    let pts_mm: [(f32, f32); 8] = [
        (0.0, 0.0),
        (20.0, 0.0),
        (20.0, 20.0),
        (13.0, 20.0),
        (13.0, 12.0),
        (7.0, 12.0),
        (7.0, 20.0),
        (0.0, 20.0),
    ];
    let u_shape = ExPolygon {
        contour: Polygon {
            points: pts_mm.iter().map(|&(x, y)| Point2::from_mm(x, y)).collect(),
        },
        holes: Vec::new(),
    };
    let paths = run(vec![u_shape], ExtrusionRole::TopSolidInfill, 0);
    assert!(!paths.is_empty(), "population guard: U-shape emits paths");

    // World direction 0 makes the kernel's vertical lines horizontal. Kernel
    // monotonic precedence means every segment is emitted after every
    // overlapping segment on the line to its left (smaller world y here).
    let mut segments: Vec<(i64, i64, i64, usize)> = Vec::new();
    for (seq, path) in paths.iter().enumerate() {
        let pts = path_points_mm(path);
        for pair in pts.windows(2) {
            if pair[0].y == pair[1].y && pair[0].x != pair[1].x {
                let (lo, hi) = if pair[0].x < pair[1].x {
                    (pair[0].x, pair[1].x)
                } else {
                    (pair[1].x, pair[0].x)
                };
                segments.push((pair[0].y, lo, hi, seq));
            }
        }
    }
    assert!(!segments.is_empty());
    for &(y, lo, hi, seq) in &segments {
        for &(y_left, lo_left, hi_left, seq_left) in &segments {
            if y_left < y && lo_left <= hi && lo <= hi_left && seq_left > seq {
                panic!("monotonic precedence violated between sequence {seq_left} and {seq}");
            }
        }
    }
}

fn run_aligned(
    direction: f64,
    align: bool,
    rotation: f64,
    layer_index: u32,
    role: ExtrusionRole,
) -> Vec<ExtrusionPath3D> {
    install_bounds_30x20();
    let top = square(10.0, 10.0, 20.0);
    let region = region_with(vec![top], role);
    let cfg = config();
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
    let module = MonotoniclineInfill::from_config(&cfg).unwrap();
    let region_cfg = ConfigView::from_map(fields);
    let mut region = region;
    region.set_config(region_cfg);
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
    // Composition A == B, point for point.
    let a = run_aligned(0.0, true, 30.0, 0, ExtrusionRole::TopSolidInfill);
    let b = run_aligned(30.0, false, 0.0, 0, ExtrusionRole::TopSolidInfill);
    assert!(!a.is_empty(), "population guard: alignment emits paths");
    assert_eq!(
        canonical_points(&a),
        canonical_points(&b),
        "A (align+30) must equal B (base 30)"
    );

    // Gate off: model_rotation_deg is inert while the bool is false.
    let gate_on = run_aligned(0.0, false, 30.0, 0, ExtrusionRole::TopSolidInfill);
    let gate_off = run_aligned(0.0, false, 0.0, 0, ExtrusionRole::TopSolidInfill);
    assert_eq!(canonical_points(&gate_on), canonical_points(&gate_off));

    // Negative rotation: -30 aligned equals base 330 (mod 360).
    let neg = run_aligned(0.0, true, -30.0, 0, ExtrusionRole::TopSolidInfill);
    let pos = run_aligned(330.0, false, 0.0, 0, ExtrusionRole::TopSolidInfill);
    let neg_pts = sorted_points(&neg);
    let pos_pts = sorted_points(&pos);
    assert_eq!(neg_pts.len(), pos_pts.len());
    for (n, p) in neg_pts.iter().zip(pos_pts.iter()) {
        assert!(
            (n.0 - p.0).abs() <= 1 && (n.1 - p.1).abs() <= 1,
            "negative-rotation arm {n:?} != base-330 arm {p:?}"
        );
    }

    // Discrimination: aligned case differs from the unaligned zero run.
    let zero = run_aligned(0.0, false, 0.0, 0, ExtrusionRole::TopSolidInfill);
    assert_ne!(canonical_points(&a), canonical_points(&zero));

    // Monotonicline alternates layer angle after the alignment term:
    // layer 1 total = 30 + 90 = 120 degrees.
    let layer1 = run_aligned(0.0, true, 30.0, 1, ExtrusionRole::TopSolidInfill);
    let layer1_direct = run_aligned(30.0, false, 0.0, 1, ExtrusionRole::TopSolidInfill);
    assert_eq!(canonical_points(&layer1), canonical_points(&layer1_direct));
    let _ = BTreeMap::<u64, u64>::new();
}

#[test]
fn ac16_missing_object_is_fatal_before_any_path_push() {
    MockHost::new().install();
    let top = square(10.0, 10.0, 20.0);
    let region = region_with(vec![top], ExtrusionRole::TopSolidInfill);
    let cfg = config();
    let module = MonotoniclineInfill::from_config(&cfg).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    let error = module
        .run_infill(0, std::slice::from_ref(&region), &paint, &mut output, &cfg)
        .expect_err("missing object_bounds must fail");
    MockHost::uninstall();
    assert!(error.fatal);
    assert_eq!(
        error.code, 1,
        "monotonicline-infill object_bounds error code"
    );
    assert!(error.message.contains("object_bounds"));
    assert!(
        output.solid_paths().is_empty(),
        "no partial fill may be pushed"
    );
}
