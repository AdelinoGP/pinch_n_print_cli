//! AC-6: `monotonic-infill` on the AC-4 fixture holding all three solid claims.

use slicer_core::fill_lines::{fill_surface_by_lines, LinesParams};
use slicer_core::flow::{flow_to_width, line_width_to_spacing};
use slicer_ir::{BoundingBox3, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use monotonic_infill::MonotonicInfill;

fn config() -> slicer_ir::ConfigView {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", 45.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        // Packet 64 manifest defaults (required reads); narrow split off so
        // these baseline fill tests keep their pre-packet geometry (narrow
        // coverage is proved in narrow_internal_solid_tdd.rs).
        .bool("detect_narrow_internal_solid_infill", false)
        .float("seam_gap", 0.04)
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
                y: 20.0,
                z: 4.0,
            },
        })
        .install();
}

fn fixture(held: &[&str]) -> (SliceRegionView, ExPolygon, ExPolygon, ExPolygon) {
    let top = square_polygon(5.0, 5.0, 4.0);
    let internal = square_polygon(15.0, 15.0, 4.0);
    let bottom = square_polygon(25.0, 5.0, 4.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .top_shell_index(Some(1))
        .top_solid_fill(vec![top.clone()])
        .bottom_shell_index(Some(0))
        .bottom_solid_fill(vec![bottom.clone()])
        .build();
    region.set_internal_solid_fill(vec![internal.clone()]);
    region.set_held_claims(held.iter().map(|c| (*c).to_string()).collect());
    (region, top, internal, bottom)
}

fn run(region: &SliceRegionView, layer_index: u32) -> Vec<ExtrusionPath3D> {
    install_bounds();
    let config = config();
    let module = MonotonicInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(region),
            &paint,
            &mut output,
            &config,
        )
        .unwrap();
    MockHost::uninstall();
    output.solid_paths().to_vec()
}

fn point_in_expolygon(p: Point2, expoly: &ExPolygon) -> bool {
    let ring = &expoly.contour.points;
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

fn near_expolygon_edge(p: Point2, expoly: &ExPolygon, tol: i64) -> bool {
    let ring = &expoly.contour.points;
    for i in 0..ring.len() {
        let a = ring[i];
        let b = ring[(i + 1) % ring.len()];
        let dx = (b.x - a.x) as f64;
        let dy = (b.y - a.y) as f64;
        let len2 = dx * dx + dy * dy;
        let t = (((p.x - a.x) as f64 * dx + (p.y - a.y) as f64 * dy) / len2).clamp(0.0, 1.0);
        let qx = a.x as f64 + t * dx;
        let qy = a.y as f64 + t * dy;
        let dist = ((p.x as f64 - qx).powi(2) + (p.y as f64 - qy).powi(2)).sqrt();
        if dist <= tol as f64 {
            return true;
        }
    }
    false
}

fn path_point(p: &slicer_ir::Point3WithWidth) -> Point2 {
    Point2 {
        x: slicer_ir::mm_to_units(p.x),
        y: slicer_ir::mm_to_units(p.y),
    }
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

#[test]
fn order_locks_and_kernel_order_per_expolygon() {
    install_bounds();
    let (region, top, internal, bottom) = fixture(&[
        "claim:top-fill",
        "claim:bottom-fill",
        "claim:internal-solid-fill",
    ]);
    let paths = run(&region, 0);
    assert!(!paths.is_empty(), "population guard: solid paths exist");

    // Every path has Some(order_lock); each expolygon's paths share one tag.
    for path in &paths {
        assert!(
            path.order_lock.is_some(),
            "every monotonic path must be order-locked"
        );
    }
    let mut per_role_and_source: Vec<(usize, u64)> = Vec::new();
    for (i, path) in paths.iter().enumerate() {
        let p = path_point(&path.points[0]);
        let source_idx = if point_in_expolygon(p, &top) || near_expolygon_edge(p, &top, 1) {
            0
        } else if point_in_expolygon(p, &internal) || near_expolygon_edge(p, &internal, 1) {
            1
        } else if point_in_expolygon(p, &bottom) || near_expolygon_edge(p, &bottom, 1) {
            2
        } else {
            panic!("path {i} starts outside every fixture polygon: {p:?}");
        };
        per_role_and_source.push((source_idx, path.order_lock.unwrap()));
    }
    let mut tag_by_source = std::collections::BTreeMap::new();
    for (source, tag) in &per_role_and_source {
        if let Some(prev) = tag_by_source.insert(*source, *tag) {
            assert_eq!(prev, *tag, "one expolygon must use one order-lock tag");
        }
    }
    let distinct: std::collections::BTreeSet<u64> = tag_by_source.values().copied().collect();
    assert_eq!(
        distinct.len(),
        tag_by_source.len(),
        "distinct expolygons must carry distinct order-lock tags"
    );

    // Path order equals kernel order for each role set.
    let reference = Point2::from_mm(15.0, 10.0);
    let spacing_units = slicer_ir::mm_to_units(line_width_to_spacing(0.45, 0.2).unwrap());
    let kernel_top = fill_surface_by_lines(
        &top,
        &LinesParams {
            spacing_units,
            density: 1.0,
            angle_rad: 45.0_f64.to_radians(),
            reference,
            monotonic: true,
            // dont_connect / dont_adjust default false via FRU.
            ..LinesParams::default()
        },
    );
    let top_paths: Vec<&ExtrusionPath3D> = paths
        .iter()
        .filter(|path| {
            let p = path_point(&path.points[0]);
            point_in_expolygon(p, &top) || near_expolygon_edge(p, &top, 1)
        })
        .collect();
    assert_eq!(
        top_paths.len(),
        kernel_top.polylines.len(),
        "the module must emit exactly the kernel polylines"
    );
    for (path, kernel_line) in top_paths.iter().zip(kernel_top.polylines.iter()) {
        let got: Vec<Point2> = path.points.iter().map(path_point).collect();
        let expected: Vec<Point2> = kernel_line.clone();
        assert_eq!(got.len(), expected.len());
        for (g, e) in got.iter().zip(expected.iter()) {
            assert!(
                (g.x - e.x).abs() <= 1 && (g.y - e.y).abs() <= 1,
                "path order must equal kernel order: {got:?} vs {expected:?}"
            );
        }
    }
    drop(run(&region, 0));
}

#[test]
fn direction_follows_solid_infill_direction_plus_layer_angle() {
    for (direction, layer_index, expected) in [
        (0.0, 0, 0.0),
        (0.0, 1, 90.0),
        (30.0, 0, 30.0),
        (30.0, 1, 120.0),
    ] {
        install_bounds();
        let (mut region, _top, _internal, _bottom) = fixture(&[
            "claim:top-fill",
            "claim:bottom-fill",
            "claim:internal-solid-fill",
        ]);
        let mut fields = std::collections::HashMap::new();
        fields.insert(
            "solid_infill_direction".to_string(),
            slicer_ir::ConfigValue::Float(direction),
        );
        let view = slicer_ir::ConfigView::from_map(fields);
        region.set_config(view);
        let paths = run(&region, layer_index);
        assert!(
            !paths.is_empty(),
            "population guard: solid paths for direction {direction} layer {layer_index}"
        );

        let mut checked = 0usize;
        for path in &paths {
            for pair in path.points.windows(2) {
                let a = path_point(&pair[0]);
                let b = path_point(&pair[1]);
                let len = (((b.x - a.x) as f64).powi(2) + ((b.y - a.y) as f64).powi(2)).sqrt();
                // Infill lines span the 4 mm square (~36000 units); the
                // contour connectors between lines are one spacing long
                // (~4400 units). Only the infill lines carry the fill
                // direction.
                if len > 20_000.0 {
                    let angle = line_angle_deg(a, b);
                    assert!(
                        angle_diff_mod_180(angle, expected) <= 0.1,
                        "direction {direction} layer {layer_index}: got {angle}°, expected {expected}° (mod 180)"
                    );
                    checked += 1;
                }
            }
        }
        assert!(
            checked > 0,
            "population guard: long infill segments checked"
        );
    }
}

#[test]
fn internal_solid_width_matches_flow_to_width_of_adjusted_spacing() {
    let (mut region, _top, _internal, _bottom) = fixture(&[
        "claim:top-fill",
        "claim:bottom-fill",
        "claim:internal-solid-fill",
    ]);
    // Direction 0 keeps the rotated square width at 4 mm = 40000 units.
    let mut fields = std::collections::HashMap::new();
    fields.insert(
        "solid_infill_direction".to_string(),
        slicer_ir::ConfigValue::Float(0.0),
    );
    region.set_config(slicer_ir::ConfigView::from_map(fields));
    let paths = run(&region, 0);
    assert!(!paths.is_empty(), "population guard: solid paths exist");

    // Hand-derived: spacing = line_width_to_spacing(0.45, 0.2) = 0.40708 mm ->
    // 4071 units; `_adjust_solid_spacing(40000, 4071)`:
    // intervals = (40000 - 1) / 4071 = 9; distance_new = 39999 / 9 = 4444.
    let spacing_mm = line_width_to_spacing(0.45, 0.2).unwrap();
    let spacing_units = slicer_ir::mm_to_units(spacing_mm);
    assert_eq!(spacing_units, 4071);
    let adjusted = (40000 - 1) / 4071;
    assert_eq!(adjusted, 9);
    let distance_new = (40000 - 1) / 9;
    assert_eq!(distance_new, 4444);
    let expected_width = flow_to_width(slicer_ir::units_to_mm(distance_new), 0.2);
    let tolerance_mm = 1.0 / 10_000.0;

    let mut widths_checked = 0usize;
    for path in &paths {
        if path.role != ExtrusionRole::InternalSolidInfill {
            continue;
        }
        for p in &path.points {
            assert!(
                (p.width - expected_width).abs() <= tolerance_mm,
                "InternalSolidInfill width {} != flow_to_width(adjusted_spacing) {expected_width}",
                p.width
            );
            widths_checked += 1;
        }
    }
    assert!(
        widths_checked > 0,
        "population guard: internal-solid widths checked"
    );
}

#[test]
fn only_top_claim_emits_no_internal_or_bottom_paths() {
    let (region, _top, _internal, _bottom) = fixture(&["claim:top-fill"]);
    let paths = run(&region, 0);
    assert!(
        !paths.iter().any(|p| matches!(
            p.role,
            ExtrusionRole::InternalSolidInfill | ExtrusionRole::BottomSolidInfill
        )),
        "holding only claim:top-fill must emit no InternalSolidInfill or BottomSolidInfill path"
    );
}

#[test]
fn coverage_conservation_all_three_claims_held() {
    let (mut region, top, internal, bottom) = fixture(&[
        "claim:top-fill",
        "claim:bottom-fill",
        "claim:internal-solid-fill",
    ]);
    // Direction 0 makes the kernel's rotated vertical lines horizontal in
    // world space at y = x0 + k * ls.
    let mut fields = std::collections::HashMap::new();
    fields.insert(
        "solid_infill_direction".to_string(),
        slicer_ir::ConfigValue::Float(0.0),
    );
    region.set_config(slicer_ir::ConfigView::from_map(fields));
    let paths = run(&region, 0);
    assert!(!paths.is_empty(), "population guard: solid paths exist");

    // Role by source polygon.
    let mut bottom_paths = 0usize;
    let mut top_paths = 0usize;
    let mut internal_paths = 0usize;
    for path in &paths {
        let first = path_point(&path.points[0]);
        if point_in_expolygon(first, &bottom) || near_expolygon_edge(first, &bottom, 1) {
            assert_eq!(
                path.role,
                ExtrusionRole::BottomSolidInfill,
                "depth-0 bottom_solid_fill must emit BottomSolidInfill"
            );
            bottom_paths += 1;
        } else if point_in_expolygon(first, &top) || near_expolygon_edge(first, &top, 1) {
            assert_eq!(
                path.role,
                ExtrusionRole::InternalSolidInfill,
                "depth>=1 top_solid_fill must emit InternalSolidInfill"
            );
            top_paths += 1;
        } else if point_in_expolygon(first, &internal) || near_expolygon_edge(first, &internal, 1) {
            assert_eq!(
                path.role,
                ExtrusionRole::InternalSolidInfill,
                "internal_solid_fill bucket must emit InternalSolidInfill"
            );
            internal_paths += 1;
        } else {
            panic!("path starts outside every source polygon");
        }
        for p in &path.points {
            let pt = path_point(p);
            let in_any = [&top, &internal, &bottom]
                .iter()
                .any(|poly| point_in_expolygon(pt, poly) || near_expolygon_edge(pt, poly, 1));
            assert!(
                in_any,
                "vertex {pt:?} must lie inside its source polygon (+1 unit)"
            );
        }
    }
    assert!(top_paths > 0, "deep top_solid_fill must receive paths");
    assert!(
        internal_paths > 0,
        "internal_solid_fill bucket must receive paths"
    );
    assert!(
        bottom_paths > 0,
        "depth-0 bottom_solid_fill must receive paths"
    );

    // Hand-derived: spacing = line_width_to_spacing(0.45, 0.2) = 0.40708 mm ->
    // 4071 units; `_adjust_solid_spacing(40000, 4071)`:
    // intervals = (40000 - 1) / 4071 = 9; ls = 39999 / 9 = 4444.
    // x0 = bbox_min + (ls + 1) / 2; outer offset = trunc(-0.05 * 4071) = -203,
    // so the outer edge is 203 units inside the square edge. With a 4 mm
    // square, lines x0 + k*4444 for k = 0..=8 fit inside [edge+203, edge+39797]:
    // 9 lines, first within 2300 units of the edge and last within 2300.
    let spacing_mm = line_width_to_spacing(0.45, 0.2).unwrap();
    let spacing_units = slicer_ir::mm_to_units(spacing_mm);
    assert_eq!(spacing_units, 4071);
    let intervals = (40000 - 1) / spacing_units;
    assert_eq!(intervals, 9);
    let ls = (40000 - 1) / intervals;
    assert_eq!(ls, 4444);
    let offset1 = (-(0.5 - 0.45) * spacing_units as f64) as i64;
    assert_eq!(offset1, -203);

    let mut checked_polygons = 0usize;
    for (poly, role) in [
        (&top, ExtrusionRole::InternalSolidInfill),
        (&internal, ExtrusionRole::InternalSolidInfill),
        (&bottom, ExtrusionRole::BottomSolidInfill),
    ] {
        let poly_paths: Vec<&ExtrusionPath3D> = paths
            .iter()
            .filter(|path| {
                path.role == role && {
                    let first = path_point(&path.points[0]);
                    point_in_expolygon(first, poly) || near_expolygon_edge(first, poly, 1)
                }
            })
            .collect();
        assert!(
            !poly_paths.is_empty(),
            "population guard: every square polygon receives paths"
        );
        let edge_min = poly.contour.points.iter().map(|p| p.y).min().unwrap();
        let edge_max = poly.contour.points.iter().map(|p| p.y).max().unwrap();
        let x0 = edge_min + (ls + 1) / 2;
        let mut line_ys: Vec<i64> = Vec::new();
        for path in &poly_paths {
            for pair in path.points.windows(2) {
                let a = path_point(&pair[0]);
                let b = path_point(&pair[1]);
                if (a.y - b.y).abs() <= 1 && (a.x - b.x).abs() > 2000 {
                    let mid = (a.y + b.y) / 2;
                    if !line_ys.iter().any(|existing| (existing - mid).abs() <= 2) {
                        line_ys.push(mid);
                    }
                }
            }
        }
        line_ys.sort_unstable();
        assert_eq!(
            line_ys.len() as i64,
            intervals,
            "line count must equal the hand-derived `_adjust_solid_spacing` count for a 4 mm square"
        );
        for (k, &y) in line_ys.iter().enumerate() {
            let expected = x0 + (k as i64) * ls;
            assert!(
                (y - expected).abs() <= 2,
                "line {k} at {y} != hand-derived {expected}"
            );
            assert!(y > edge_min + offset1 - 2 && y < edge_max - offset1 + 2);
        }
        let first = line_ys[0];
        let last = *line_ys.last().unwrap();
        assert!(
            first - edge_min <= ls && edge_max - last <= ls,
            "first/last lines must sit within ls of the two extreme edges"
        );
        checked_polygons += 1;
    }
    assert_eq!(checked_polygons, 3);
}

// ---------------------------------------------------------------------------
// Packet 11 AC-12: monotonic alignment
// ---------------------------------------------------------------------------

fn pkt11_run_with(
    direction: f64,
    align: bool,
    rotation: f64,
    layer_index: u32,
) -> Vec<ExtrusionPath3D> {
    install_bounds();
    let (mut region, _top, _internal, _bottom) = fixture(&[
        "claim:top-fill",
        "claim:bottom-fill",
        "claim:internal-solid-fill",
    ]);
    let mut fields = std::collections::HashMap::new();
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
    region.set_config(slicer_ir::ConfigView::from_map(fields));
    let config = config();
    let module = MonotonicInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            layer_index,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &config,
        )
        .unwrap();
    MockHost::uninstall();
    output.solid_paths().to_vec()
}

fn pkt11_monotonic_points(paths: &[ExtrusionPath3D]) -> Vec<(i64, i64)> {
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
fn ac12_monotonic_alignment_composes_gates_and_negates() {
    for layer_index in [0, 1] {
        let run = |direction: f64, align: bool, rotation: f64| {
            pkt11_run_with(direction, align, rotation, layer_index)
        };
        let case_a = run(45.0, true, 30.0);
        let case_b = run(75.0, false, 0.0);
        let case_neg = run(45.0, true, -30.0);
        let case_15 = run(15.0, false, 0.0);
        let case_off = run(45.0, false, 30.0);
        let case_zero = run(45.0, false, 0.0);
        assert!(
            !case_a.is_empty(),
            "alignment fixture must emit solid paths for layer {layer_index}"
        );
        for (label, left, right) in [
            ("composition", &case_a, &case_b),
            ("negative rotation", &case_neg, &case_15),
            ("gate off", &case_off, &case_zero),
        ] {
            let lp = pkt11_monotonic_points(left);
            let rp = pkt11_monotonic_points(right);
            assert_eq!(
                lp.len(),
                rp.len(),
                "{label} layer {layer_index}: point counts"
            );
            for (l, r) in lp.iter().zip(&rp) {
                assert!(
                    (l.0 - r.0).abs() <= 1 && (l.1 - r.1).abs() <= 1,
                    "{label} layer {layer_index}: vertex {l:?} != {r:?}"
                );
            }
            // Order-lock grouping is identical: same multiset of
            // (role, order_lock) per path.
            let mut left_groups: Vec<_> = left
                .iter()
                .map(|path| (format!("{:?}", path.role), path.order_lock))
                .collect();
            let mut right_groups: Vec<_> = right
                .iter()
                .map(|path| (format!("{:?}", path.role), path.order_lock))
                .collect();
            left_groups.sort();
            right_groups.sort();
            assert_eq!(
                left_groups, right_groups,
                "{label} layer {layer_index}: order-lock grouping must match"
            );
        }
    }
}
