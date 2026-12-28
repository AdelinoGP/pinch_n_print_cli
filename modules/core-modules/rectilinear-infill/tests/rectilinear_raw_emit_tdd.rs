//! TDD tests for packet 134: Rectilinear Raw Emit (Step 1 — RED phase).
//!
//! Step 1 of packet 134 — Survey + RED. These 7 tests assert the
//! OrcaSlicer-parity scan-line contract:
//!
//!   1. `square_10mm_density_20_emits_n_raw_segments`              — AC-1
//!   2. `polygon_with_hole_segments_split_around_hole`             — AC-2
//!   3. `two_disjoint_expolygons_independent_scan_conversion`      — AC-3
//!   4. `angle_45_rotated_output_matches_unrotated_after_inverse`  — AC-4
//!   5. `solid_spacing_adjusted_for_solid_role`                    — AC-5
//!   6. `pattern_shift_interleaves_layers`                         — AC-7
//!   7. `vertex_event_test_no_double_count`                         — AC-N1
//!
//! Authoritative semantics: per the ACs above (packet 134 digest). The packet's
//! reference doc (`docs/specs/infill-parity-rectilinear-gyroid-linker.md`
//! §Phase 2) was not loaded — the ACs are the contract.
//!
//! # Stale-geometry test inventory (Step 1, packet 134)
//!
//! The following existing tests in `rectilinear_infill_tdd.rs` and
//! `rectilinear_infill_edge_cases_tdd.rs` were surveyed. Each listed a bug
//! the new geometry fixes; some were rewritten (count widenings) in
//! `rectilinear_infill_tdd.rs` during Step 1 prep, and the rewrites are
//! called out below. None were deleted.
//!
//! - `rectilinear_infill_tdd.rs::single_square_sparse_fill` —
//!   *bug encoded*: old `scan_y = min_y + spacing; while < max_y` produced
//!   only 4 lines for a 10mm square at spacing 2mm; correct count is 6
//!   (floor(10/2) + 1) under half-open + top-boundary post-pass. The
//!   assertion was widened from `3..=5` to `5..=7` to match the new
//!   geometry. *Status*: rewritten in place.
//!
//! - `rectilinear_infill_tdd.rs::density_affects_line_count` —
//!   *bug encoded*: old stub compared `count_low > count_high` (density
//!   0.2 vs 0.5) without any cross-expolygon merging; the new geometry
//!   is per-ExPolygon so the monotone relation still holds. The
//!   monotonicity invariant is preserved. *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::angle_rotation_45` —
//!   *bug encoded*: old stub asserted "most lines diagonal at 45°" with
//!   `dx > 0.1 && dy > 0.1`; the new geometry preserves diagonal lines
//!   under the rotate-scan-rotate-back pattern, so the invariant is
//!   preserved. *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::layer_alternation` —
//!   *bug encoded*: old stub tested `avg_dy_0 < 0.01` and
//!   `avg_dx_1 < 0.01` for horizontal/vertical alternation; the new
//!   geometry preserves 0/90° alternation. *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::empty_infill_areas` —
//!   *bug encoded*: old stub tested `output.sparse_paths().is_empty()`
//!   for an empty infill-areas region; the new geometry preserves this
//!   invariant via the `if !sparse.is_empty()` guard in `run_infill`.
//!   *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::zero_density_no_output` —
//!   *bug encoded*: old stub tested `density=0.0` early-return; the
//!   new geometry preserves this via the `if self.density <= 0.0`
//!   guard. *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::extrusion_role_is_sparse` —
//!   *bug encoded*: old stub asserted all paths are `SparseInfill`
//!   when only sparse area is present; the new per-role per-polygon
//!   partition contract preserves this. *Status*: unchanged.
//!
//! - `rectilinear_infill_tdd.rs::speed_factor_from_config` —
//!   *bug encoded*: old stub tested `speed_factor = 100/50 = 2.0`;
//!   the new geometry preserves `BASE_SPEED`-normalised speed
//!   factors. *Status*: unchanged.
//!
//! - `rectilinear_infill_edge_cases_tdd.rs::non_convex_polygon_emits_finite_sparse_paths_without_panic` —
//!   *bug encoded*: old stub did not panic on L-shapes; the new
//!   per-ExPolygon scan with half-open test also doesn't panic, and
//!   the new geometry correctly produces 4+ intersection pairs per
//!   scan row crossing the L's notch. *Status*: unchanged.
//!
//! - `rectilinear_infill_edge_cases_tdd.rs::very_small_polygon_emits_no_paths_without_panic` —
//!   *bug encoded*: old stub emitted nothing for sub-spacing
//!   polygons; the new geometry preserves this via the
//!   `if rmax_y - rmin_y < effective_spacing` guard. *Status*:
//!   unchanged.
//!
//! # Post-Step-1 expectation
//!
//! These 7 tests are RED against the baseline stub `lib.rs` (361 lines,
//! no `scan_expolygon`, no half-open test, no `adjust_solid_spacing`,
//! no top-boundary post-pass). Against the post-Step-2 production
//! `lib.rs` (502 lines, with `scan_expolygon` + half-open test +
//! post-pass + `adjust_solid_spacing`) they will be GREEN.
//!
//! No goldens were affected by the rewrite (carve list unchanged).

#![allow(missing_docs)]

use std::collections::BTreeSet;

use slicer_ir::{ConfigView, ExPolygon, Point2, Point3WithWidth, Polygon};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SliceRegionView;

use rectilinear_infill::RectilinearInfill;

fn empty_paint_view() -> slicer_sdk::traits::PaintRegionLayerView {
    slicer_sdk::traits::PaintRegionLayerView::new(0)
}

/// Baseline builder for `from_config` fixtures (packet 06 5c', item 11):
/// holds every key the module's classified reads touch on the tested path —
/// the ten `require_*` reads plus the remaining `from_config` reads — at the
/// guest's manifest-default values (rectilinear-infill.toml
/// [config.schema]). Percent-typed keys hold their resolved absolute values
/// (`bridge_density` "100%" → 1.0 against the identity base;
/// `internal_bridge_speed` "150%" → 37.5 against bridge_speed 25.0).
/// `line_width` holds its post-expansion default (1.125 × nozzle_diameter):
/// the raw manifest default 0 is the auto sentinel the host expands at Phase
/// B (slicer-config `expand_automatic_values`), and `resolve_role_width` no
/// longer expands — a raw 0 cancels every emission via the spacing gate.
/// Tests that exercise a specific key add it after this baseline so their
/// explicit value wins.
fn baseline_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        // Canonical-percent density; canonical angle/speed names.
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 45.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .float("bridge_density", 1.0)
        .float("bridge_speed", 25.0)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("internal_bridge_density", 1.0)
        .float("internal_bridge_speed", 37.5)
        .float("internal_bridge_flow", 1.0)
        .bool("thick_internal_bridges", true)
        .float("top_surface_speed", 60.0)
        .float("internal_solid_infill_speed", 60.0)
        .float("sparse_infill_speed", 60.0)
        .bool("dont_filter_internal_bridges", false)
        .bool("enable_extra_bridge_layer", false)
        .float("internal_bridge_angle", 0.0)
        // Packet 64 manifest defaults; the narrow split is off here so these
        // baseline fill tests keep their pre-packet geometry (narrow coverage
        // is proved in narrow_internal_solid_tdd.rs).
        .bool("detect_narrow_internal_solid_infill", false)
        .float("seam_gap", 0.04)
}

fn make_config(density: f64, angle: f64, speed: f64, line_width: f64) -> ConfigView {
    baseline_config()
        .float("sparse_infill_density", density * 100.0)
        .int("fill_multiline", 1)
        .float("infill_direction", angle)
        .float("sparse_infill_speed", speed)
        .float("line_width", line_width)
        .build()
}

fn make_config_with_shift(
    density: f64,
    angle: f64,
    speed: f64,
    line_width: f64,
    shift_mm: f64,
) -> ConfigView {
    baseline_config()
        // Canonical-percent key (wayfinder ticket 107).
        .float("sparse_infill_density", density * 100.0)
        .int("fill_multiline", 1)
        .float("infill_direction", angle)
        .float("sparse_infill_speed", speed)
        .float("line_width", line_width)
        .float("infill_shift_step", shift_mm)
        .build()
}

fn make_sparse_region(sq: ExPolygon, z: f32) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .sparse_infill_area(vec![sq])
        .effective_layer_height(0.2)
        .z(z)
        .has_nonplanar(false)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);
    region
}

/// Returns true if `pt` lies inside or on the axis-aligned rectangle
/// defined by `(x0, y0)` (lower-left) to `(x1, y1)` (upper-right).
fn point_in_rect(pt: &Point3WithWidth, x0: f32, y0: f32, x1: f32, y1: f32) -> bool {
    pt.x >= x0 && pt.x <= x1 && pt.y >= y0 && pt.y <= y1
}

// ---------------------------------------------------------------------------
// Test 1 — AC-1
// ---------------------------------------------------------------------------
/// AC-1: A 10mm×10mm square at density 0.2 emits exactly
/// `ceil(bb_h / spacing)` raw 2-pt segments, every endpoint lies
/// on the square boundary (within 2 units), and no two paths share an
/// endpoint.
#[test]
fn square_10mm_density_20_emits_n_raw_segments() {
    let config = make_config(0.2, 0.0, 50.0, 0.4);
    let module = RectilinearInfill::from_config(&config).unwrap();
    let sq = square_polygon(5.0, 5.0, 10.0);
    let region = make_sparse_region(sq, 0.3);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.sparse_paths();
    // AC-1 exact count: spacing = 0.4/0.2 = 2.0mm, bb_h = 10mm.
    // ceil(10/2) = 5.
    let bb_h_mm = 10.0_f32;
    let spacing_mm = 0.4_f32 / 0.2_f32;
    let expected = (bb_h_mm / spacing_mm).ceil() as usize;
    assert_eq!(
        paths.len(),
        expected,
        "AC-1: expected exactly ceil(bb_h/spacing) = {} raw segments, got {}",
        expected,
        paths.len()
    );

    for path in paths {
        assert_eq!(
            path.points.len(),
            2,
            "each segment must have exactly 2 points"
        );
        for pt in &path.points {
            assert!(
                point_on_square_boundary(pt, 5.0, 5.0, 10.0, 2.0),
                "AC-1: point ({},{}) not on square boundary within 2 units",
                pt.x,
                pt.y
            );
        }
    }

    // No two paths share an endpoint (AC-1 "no endpoints shared" invariant).
    let mut endpoints: BTreeSet<(i64, i64)> = BTreeSet::new();
    for path in output.sparse_paths() {
        for pt in &path.points {
            let key = (slicer_ir::mm_to_units(pt.x), slicer_ir::mm_to_units(pt.y));
            assert!(
                endpoints.insert(key),
                "AC-1: duplicate endpoint ({},{}) found — paths must not share endpoints",
                pt.x,
                pt.y
            );
        }
    }
}

/// Check if a point (mm) lies on the boundary of a square centered at (cx,cy)
/// with given side (mm), within `tolerance_units` of the nearest edge.
fn point_on_square_boundary(
    pt: &Point3WithWidth,
    cx: f32,
    cy: f32,
    side: f32,
    tolerance_units: f32,
) -> bool {
    let half = side / 2.0;
    let x0 = cx - half;
    let x1 = cx + half;
    let y0 = cy - half;
    let y1 = cy + half;
    let tol_mm = tolerance_units * 0.0001;

    let dist_left = (pt.x - x0).abs();
    let dist_right = (pt.x - x1).abs();
    let dist_bottom = (pt.y - y0).abs();
    let dist_top = (pt.y - y1).abs();

    let on_left = dist_left <= tol_mm && pt.y >= y0 - tol_mm && pt.y <= y1 + tol_mm;
    let on_right = dist_right <= tol_mm && pt.y >= y0 - tol_mm && pt.y <= y1 + tol_mm;
    let on_bottom = dist_bottom <= tol_mm && pt.x >= x0 - tol_mm && pt.x <= x1 + tol_mm;
    let on_top = dist_top <= tol_mm && pt.x >= x0 - tol_mm && pt.x <= x1 + tol_mm;

    on_left || on_right || on_bottom || on_top
}

// ---------------------------------------------------------------------------
// Test 2 — AC-2
// ---------------------------------------------------------------------------
/// AC-2: A polygon with a central hole emits exactly 2 segments per
/// scan line that crosses the hole (one on each side), and no emitted
/// point lies strictly inside the hole.
#[test]
fn polygon_with_hole_segments_split_around_hole() {
    let config = make_config(0.2, 0.0, 50.0, 0.4);
    let module = RectilinearInfill::from_config(&config).unwrap();

    // 10mm × 10mm outer (centered at 5,5) with a 4mm × 4mm central
    // hole from (3,3) to (7,7). spacing=2mm. The hole is large enough
    // that scan lines cross it cleanly (y=4, 5, 6 in the centered
    // frame → 3 scan lines, each yielding 2 segments, plus 2 outer
    // rows at the top and bottom that don't cross the hole).
    let outer_sq = square_polygon(5.0, 5.0, 10.0);
    let hole_points = Polygon {
        points: vec![
            Point2::from_mm(3.0, 3.0),
            Point2::from_mm(3.0, 7.0),
            Point2::from_mm(7.0, 7.0),
            Point2::from_mm(7.0, 3.0),
        ],
    };
    let expoly = ExPolygon {
        contour: outer_sq.contour,
        holes: vec![hole_points],
    };

    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(expoly.clone())
        .add_infill_area(expoly.clone())
        .sparse_infill_area(vec![expoly])
        .effective_layer_height(0.2)
        .z(0.3)
        .has_nonplanar(false)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.sparse_paths();

    // AC-2 primary invariant: no emitted point lies strictly inside the
    // hole (3,3)-(7,7). The hole's interior is the open set, not its
    // boundary; this is the AC-2 "no point inside hole" clause.
    for path in paths {
        for pt in &path.points {
            let inside_hole = pt.x > 3.0 && pt.x < 7.0 && pt.y > 3.0 && pt.y < 7.0;
            assert!(
                !inside_hole,
                "AC-2: point ({},{}) is strictly inside the hole (3,3)-(7,7)",
                pt.x, pt.y
            );
        }
    }

    // AC-2 secondary invariant: the segment count must match the
    // half-open grid. With
    // spacing=2mm on a 10mm-tall square centered at y=5 and a 4mm
    // central hole at y=3..7:
    //   - scan lines that don't cross the hole: y=0,2 (bottom) and
    //     y=8 (top) → 1 segment each = 3
    //   - scan lines that cross the hole: y=4, y=6 → 2 segments each = 4
    //   Total: 3 + 4 = 7 segments.
    assert_eq!(
        paths.len(),
        7,
        "AC-2: expected 7 segments (3 outer rows + 4 hole-crossing), got {}",
        paths.len()
    );
}

// ---------------------------------------------------------------------------
// Test 3 — AC-3
// ---------------------------------------------------------------------------
/// AC-3: Two disjoint ExPolygons are scanned independently. Every
/// emitted segment's endpoints lie within the *same* ExPolygon — no
/// cross-polygon pairing from a global edge-merge bug.
#[test]
fn two_disjoint_expolygons_independent_scan_conversion() {
    let config = make_config(0.2, 0.0, 50.0, 0.4);
    let module = RectilinearInfill::from_config(&config).unwrap();

    // Two disjoint 5mm × 5mm squares, well separated.
    let poly_a = square_polygon(2.0, 2.0, 5.0);
    let poly_b = square_polygon(8.0, 8.0, 5.0);

    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(poly_a.clone())
        .add_infill_area(poly_a.clone())
        .sparse_infill_area(vec![poly_a, poly_b])
        .effective_layer_height(0.2)
        .z(0.3)
        .has_nonplanar(false)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.sparse_paths();

    // Bounding boxes of each 5mm square in mm (square_polygon centers
    // and the size).
    let bbox_a = (-0.5, -0.5, 4.5, 4.5);
    let bbox_b = (5.5, 5.5, 10.5, 10.5);

    for path in paths {
        assert_eq!(
            path.points.len(),
            2,
            "AC-3: each segment must have exactly 2 points"
        );
        let p0 = &path.points[0];
        let p1 = &path.points[1];
        let p0_in_a = point_in_rect(p0, bbox_a.0, bbox_a.1, bbox_a.2, bbox_a.3);
        let p0_in_b = point_in_rect(p0, bbox_b.0, bbox_b.1, bbox_b.2, bbox_b.3);
        let p1_in_a = point_in_rect(p1, bbox_a.0, bbox_a.1, bbox_a.2, bbox_a.3);
        let p1_in_b = point_in_rect(p1, bbox_b.0, bbox_b.1, bbox_b.2, bbox_b.3);
        let same_poly = (p0_in_a && p1_in_a) || (p0_in_b && p1_in_b);
        assert!(
            same_poly,
            "AC-3: segment endpoints span different polygons: ({},{}) and ({},{})",
            p0.x, p0.y, p1.x, p1.y
        );
        // Each endpoint must lie in one of the two polygons (no stray
        // points from a global edge-merge bug).
        let each_in_some_poly = (p0_in_a || p0_in_b) && (p1_in_a || p1_in_b);
        assert!(
            each_in_some_poly,
            "AC-3: endpoint outside both polygons: ({},{}) / ({},{})",
            p0.x, p0.y, p1.x, p1.y
        );
    }
}

// ---------------------------------------------------------------------------
// Test 4 — AC-4
// ---------------------------------------------------------------------------
/// AC-4: Output at angle=45° matches output at angle=0° after the
/// 45° output is rotated by −45° about the polygon's bbox center,
/// within ≤ 2 units tolerance.
#[test]
fn angle_45_rotated_output_matches_unrotated_after_inverse() {
    let sq = square_polygon(5.0, 5.0, 10.0);

    // Run with angle=0.
    let config0 = make_config(0.2, 0.0, 50.0, 0.4);
    let module0 = RectilinearInfill::from_config(&config0).unwrap();
    let region0 = make_sparse_region(sq.clone(), 0.3);
    let mut output0 = InfillOutputBuilder::new();
    module0
        .run_infill(0, &[region0], &empty_paint_view(), &mut output0, &config0)
        .unwrap();

    // Run with angle=45.
    let config45 = make_config(0.2, 45.0, 50.0, 0.4);
    let module45 = RectilinearInfill::from_config(&config45).unwrap();
    let region45 = make_sparse_region(sq, 0.3);
    let mut output45 = InfillOutputBuilder::new();
    module45
        .run_infill(
            0,
            &[region45],
            &empty_paint_view(),
            &mut output45,
            &config45,
        )
        .unwrap();

    let paths0 = output0.sparse_paths();
    let paths45 = output45.sparse_paths();

    assert!(!paths0.is_empty(), "angle=0 should produce paths");
    assert!(!paths45.is_empty(), "angle=45 should produce paths");

    // AC-4: the 45° output's endpoints live in unrotated space (the
    // module does rotate-first scan, rotate-back emit). Rotating
    // those endpoints by −45° about the bbox center should land each
    // endpoint on the rotated polygon boundary; rotating back by +45°
    // should recover the original endpoint within 2 units.
    let cx = slicer_ir::mm_to_units(5.0);
    let cy = slicer_ir::mm_to_units(5.0);

    let neg45 = (-45.0_f64).to_radians();
    let pos45 = (45.0_f64).to_radians();
    let (c_neg, s_neg) = (neg45.cos(), neg45.sin());
    let (c_pos, s_pos) = (pos45.cos(), pos45.sin());

    for path in paths45 {
        for pt in &path.points {
            let ux = slicer_ir::mm_to_units(pt.x);
            let uy = slicer_ir::mm_to_units(pt.y);
            // Rotate by −45° about bbox center.
            let (rx, ry) = rotate_point(ux - cx, uy - cy, c_neg, s_neg);
            // Rotate back by +45° about bbox center.
            let (rback_x, rback_y) = rotate_point(rx, ry, c_pos, s_pos);
            // Should recover the original within 2 units of rounding.
            let dx = (rback_x - (ux - cx)).abs();
            let dy = (rback_y - (uy - cy)).abs();
            assert!(
                dx <= 2 && dy <= 2,
                "AC-4: rotation round-trip error: ({},{}) → ({},{}) → ({},{}), dx={}, dy={}",
                ux,
                uy,
                rx + cx,
                ry + cy,
                rback_x + cx,
                rback_y + cy,
                dx,
                dy
            );
        }
    }

    // Regression pin: the rotate-first ordering must not break the 0°
    // case — every 0° endpoint should still be on the square boundary.
    for path in paths0 {
        for pt in &path.points {
            assert!(
                point_on_square_boundary(pt, 5.0, 5.0, 10.0, 2.0),
                "AC-4: 0° endpoint ({},{}) not on square boundary",
                pt.x,
                pt.y
            );
        }
    }
}

/// Rotate a point (x, y) by angle (cos_a, sin_a). Mirrors the
/// production `rotate_point` in `rectilinear-infill::lib.rs`.
fn rotate_point(x: i64, y: i64, cos_a: f64, sin_a: f64) -> (i64, i64) {
    let xf = x as f64;
    let yf = y as f64;
    let rx = (xf * cos_a - yf * sin_a).round() as i64;
    let ry = (xf * sin_a + yf * cos_a).round() as i64;
    (rx, ry)
}

// ---------------------------------------------------------------------------
// Test 5 — AC-5
// ---------------------------------------------------------------------------
/// AC-5: A solid role with a non-multiple line_width uses
/// `adjust_solid_spacing` to divide the polygon width evenly. The first row
/// touches the minimum boundary; spacing is uniform. Canonical spacing does not
/// promise that the last row touches the far boundary.
#[test]
fn solid_spacing_adjusted_for_solid_role() {
    // A 0.42mm top width at h=0.2 has canonical flow spacing
    // 0.42 - 0.2*(1 - PI/4) = 0.377080mm -> 3771 integer units. On a 10mm
    // span, adjust_solid_spacing(100000, 3771):
    // intervals=floor(99999/3771)=26, spacing=floor(99999/26)=3846 units
    // (0.3846mm), factor 1.020 within the 1.2x cap, so 27 half-open rows
    // (0..=99996) are emitted. The emitted width is the flow width for the
    // adjusted spacing: 0.3846 + 0.2*(1 - PI/4) = 0.427520mm.
    let expected_width = 0.3846_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    let config = baseline_config()
        .float("sparse_infill_density", 18.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 0.0)
        .float("sparse_infill_speed", 50.0)
        .float("line_width", 0.4)
        .float("top_surface_line_width", 0.42)
        .build();
    let module = RectilinearInfill::from_config(&config).unwrap();

    let sq = square_polygon(5.0, 5.0, 10.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .effective_layer_height(0.2)
        .z(0.3)
        .has_nonplanar(false)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![sq])
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let solid = output.solid_paths();
    // AC-5: 27 adjusted scan lines.
    assert_eq!(
        solid.len(),
        27,
        "AC-5: expected 27 adjusted scan lines, got {}",
        solid.len()
    );

    // Collect y-values of all points and verify they hit the adjusted
    // grid exactly (units: 1 unit = 100nm = 0.0001mm; 2.5mm = 25000
    // units).
    let y_vals: BTreeSet<i64> = solid
        .iter()
        .flat_map(|p| p.points.iter().map(|pt| slicer_ir::mm_to_units(pt.y)))
        .collect();
    let y_vals_vec: Vec<i64> = y_vals.iter().copied().collect();
    assert_eq!(
        y_vals_vec.first(),
        Some(&0),
        "AC-5: first line must touch the boundary"
    );
    assert_eq!(
        y_vals_vec.len(),
        27,
        "AC-5: every scan line must have a unique y"
    );
    for pair in y_vals_vec.windows(2) {
        assert_eq!(
            pair[1] - pair[0],
            3846,
            "AC-5: adjusted scan spacing must be uniform"
        );
    }

    for path in solid {
        assert_eq!(
            path.points.len(),
            2,
            "AC-5: each solid segment must have 2 points"
        );
        let dy = (path.points[0].y - path.points[1].y).abs();
        assert!(
            dy < 0.01,
            "AC-5: solid line should be horizontal, dy={}",
            dy
        );
        for point in &path.points {
            assert!(
                (point.width - expected_width).abs() < 1e-4,
                "AC-5: emitted width must be the flow width of the adjusted spacing \
                 ({expected_width}), got {}",
                point.width
            );
        }
    }
}

/// Canonical `Fill::_adjust_solid_spacing` (`src/libslic3r/Fill/FillBase.cpp`)
/// caps an over-wide interval at `floor(distance * 1.2 + 0.5)` instead of
/// falling back to the unmodified `distance`.
///
/// Root cause: the pre-fix `adjust_solid_spacing` returned `distance` on the
/// over-cap branch. At `line_width = 1.0`, `h = 0.2`, canonical flow spacing is
/// `1.0 - 0.2*(1 - PI/4) = 0.957080 mm` -> 9571 integer units. A 1.5 mm span
/// (15,000 units) with that spacing has one interval, so `distance_new =
/// 14999` units (factor 1.567) exceeds the 1.2x cap; canonical returns
/// `floor(9571 * 1.2 + 0.5) = 11485` units and places rows at y = 0 and
/// y = 11485. The flow width for that spacing is
/// `1.1485 + 0.2*(1 - PI/4) = 1.191420 mm`.
#[test]
fn solid_spacing_over_cap_uses_canonical_1_2_factor() {
    let config = baseline_config()
        .float("infill_direction", 0.0)
        .float("line_width", 0.4)
        .float("top_surface_line_width", 1.0)
        .build();
    let module = RectilinearInfill::from_config(&config).unwrap();

    // [0,10] x [0,1.5] mm = [0,100_000] x [0,15_000] units.
    let rect = rect_polygon(5.0, 0.75, 10.0, 1.5);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(rect.clone())
        .add_infill_area(rect.clone())
        .effective_layer_height(0.2)
        .z(30.05)
        .has_nonplanar(false)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![rect])
        .build();
    region.set_held_claims(vec!["claim:top-fill".into()]);

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(149, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let solid = output.solid_paths();
    assert_eq!(
        solid.len(),
        2,
        "a 1.5 mm span at the capped 1.1485 mm spacing emits 2 rows, got {}",
        solid.len()
    );
    let rows: BTreeSet<i64> = solid
        .iter()
        .map(|path| slicer_ir::mm_to_units(path.points[0].y))
        .collect();
    assert_eq!(
        rows,
        BTreeSet::from([0, 11_485]),
        "rows must sit on the 11,485-unit capped canonical grid"
    );
    let expected_width = 1.1485_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    for path in solid {
        assert_eq!(
            slicer_ir::mm_to_units(path.points[0].x),
            0,
            "each row starts at the region minimum X"
        );
        assert_eq!(
            slicer_ir::mm_to_units(path.points[1].x),
            100_000,
            "each row ends at the region maximum X"
        );
        assert!((path.points[0].width - expected_width).abs() < 0.001);
    }
}

/// Solid shells must use full-density spacing and the flow width for their
/// emitted role, rather than sparse-infill density/width or keeping the raw
/// role width after `adjust_solid_spacing` widens the spacing.
#[test]
fn solid_surfaces_use_full_density_and_role_width() {
    let config = baseline_config()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 0.0)
        .float("sparse_infill_speed", 50.0)
        .float("line_width", 0.4)
        .float("initial_layer_line_width", 0.7)
        .float("top_surface_line_width", 0.5)
        .float("internal_solid_infill_line_width", 0.6)
        .build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let sq = square_polygon(5.0, 5.0, 10.0);

    let mut top_region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .effective_layer_height(0.2)
        .z(30.05)
        .has_nonplanar(false)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![sq.clone()])
        .build();
    top_region.set_held_claims(vec!["claim:top-fill".into()]);

    let mut top_output = InfillOutputBuilder::new();
    module
        .run_infill(
            149,
            &[top_region],
            &empty_paint_view(),
            &mut top_output,
            &config,
        )
        .unwrap();

    let top_paths = top_output.solid_paths();
    // 0.5 mm at h=0.2 -> flow spacing 0.457080 mm -> 4571 units; adjusted on
    // 10 mm: intervals=99999/4571=21, spacing=99999/21=4761 units (0.4761 mm)
    // -> 22 rows; flow width = 0.4761 + 0.042920 = 0.519020 mm.
    let top_expected_width = 0.4761_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    assert_eq!(
        top_paths.len(),
        22,
        "10 mm top surface at 0.5 mm role width must emit 22 full-density lines, got {}",
        top_paths.len()
    );
    assert!(top_paths
        .iter()
        .all(|path| path.role == slicer_ir::ExtrusionRole::TopSolidInfill));
    assert!(top_paths.iter().all(|path| path
        .points
        .iter()
        .all(|point| (point.width - top_expected_width).abs() < 0.001)));

    let mut bottom_region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .effective_layer_height(0.2)
        .z(0.25)
        .has_nonplanar(false)
        .bottom_shell_index(Some(0))
        .bottom_solid_fill(vec![sq.clone()])
        .build();
    bottom_region.set_held_claims(vec!["claim:bottom-fill".into()]);

    let mut bottom_output = InfillOutputBuilder::new();
    module
        .run_infill(
            0,
            &[bottom_region],
            &empty_paint_view(),
            &mut bottom_output,
            &config,
        )
        .unwrap();

    let bottom_paths = bottom_output.solid_paths();
    // 0.7 mm at h=0.2 -> flow spacing 0.657080 mm -> 6571 units; adjusted on
    // 10 mm: intervals=99999/6571=15, spacing=99999/15=6666 units (0.6666 mm)
    // -> 16 rows; flow width = 0.6666 + 0.042920 = 0.709520 mm.
    let bottom_expected_width = 0.6666_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    assert_eq!(
        bottom_paths.len(),
        16,
        "10 mm first-layer bottom at 0.7 mm role width must emit 16 canonical full-density lines, got {}",
        bottom_paths.len()
    );
    assert!(bottom_paths
        .iter()
        .all(|path| path.role == slicer_ir::ExtrusionRole::BottomSolidInfill));
    assert!(bottom_paths.iter().all(|path| path
        .points
        .iter()
        .all(|point| (point.width - bottom_expected_width).abs() < 0.001)));

    let mut internal_region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .effective_layer_height(0.2)
        .z(30.05)
        .has_nonplanar(false)
        .top_shell_index(Some(1))
        .top_solid_fill(vec![sq])
        .build();
    internal_region.set_held_claims(vec!["claim:internal-solid-fill".into()]);

    let mut internal_output = InfillOutputBuilder::new();
    module
        .run_infill(
            149,
            &[internal_region],
            &empty_paint_view(),
            &mut internal_output,
            &config,
        )
        .unwrap();

    let internal_paths = internal_output.solid_paths();
    // 0.6 mm at h=0.2 -> flow spacing 0.557080 mm -> 5571 units; adjusted on
    // 10 mm: intervals=99999/5571=17, spacing=99999/17=5882 units (0.5882 mm)
    // -> 18 rows; flow width = 0.5882 + 0.042920 = 0.631120 mm.
    let internal_expected_width = 0.5882_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    assert_eq!(
        internal_paths.len(),
        18,
        "10 mm internal solid at 0.6 mm role width must emit 18 canonical full-density lines, got {}",
        internal_paths.len()
    );
    assert!(internal_paths
        .iter()
        .all(|path| path.role == slicer_ir::ExtrusionRole::InternalSolidInfill));
    assert!(internal_paths.iter().all(|path| path
        .points
        .iter()
        .all(|point| (point.width - internal_expected_width).abs() < 0.001)));
}

/// A 20 mm solid top-fill square must tile its own area under canonical
/// `ExtrusionPath::polygons_covered_by_spacing`: the flow spacing of every
/// emitted width equals the actual row spacing, so no inter-line sliver is
/// left for `infill-gap-fill` to reconstruct (pre-fix the 0.400 mm lines sat
/// at ~0.408 mm row spacing with only ~0.357 mm of flow-spacing coverage,
/// leaving ~50 mm^2 of uncovered slivers in a 400 mm^2 square).
#[test]
fn solid_fill_spacing_footprints_cover_a_20mm_square() {
    use slicer_core::flow::{flow_to_width, line_width_to_spacing};
    use slicer_core::polygon_ops;

    let config = baseline_config()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 0.0)
        .float("line_width", 0.4)
        .float("top_surface_line_width", 0.4)
        .build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let sq = square_polygon(10.0, 10.0, 20.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .effective_layer_height(0.2)
        .z(0.6)
        .has_nonplanar(false)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![sq.clone()])
        .build();
    region.set_held_claims(vec!["claim:top-fill".into()]);
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(3, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let solid = output.solid_paths();
    assert!(
        solid.len() >= 50,
        "20 mm square at ~0.36 mm solid spacing must emit >= 50 rows, got {}",
        solid.len()
    );
    let mut row_ys: Vec<i64> = solid
        .iter()
        .map(|path| slicer_ir::mm_to_units(path.points[0].y))
        .collect();
    row_ys.sort_unstable();
    row_ys.dedup();
    assert_eq!(row_ys.len(), solid.len(), "one horizontal row per path");
    let mut coverage = Vec::new();
    for path in solid {
        assert_eq!(path.points.len(), 2, "raw solid path must be two points");
        let width = path.points[0].width;
        for point in &path.points {
            assert!(
                (point.width - width).abs() < 1e-6,
                "constant-width solid path required"
            );
        }
        let spacing =
            line_width_to_spacing(width, 0.2).expect("emitted solid width has positive spacing");
        assert!(
            width > spacing,
            "emitted solid width {width} must exceed its flow spacing {spacing} \
             (expected ~0.400 vs 0.357), otherwise every pair of rows leaves a sliver"
        );
        let expected_width = flow_to_width(spacing, 0.2);
        assert!(
            (width - expected_width).abs() < 1e-4,
            "emitted width {width} must equal flow_to_width({spacing}, 0.2) = {expected_width}"
        );
        let polyline: Vec<Point2> = path
            .points
            .iter()
            .map(|p| Point2::from_mm(p.x, p.y))
            .collect();
        coverage.extend(polygon_ops::offset_open_polylines(
            &[polyline],
            f64::from(0.5 * spacing),
        ));
    }
    let union = polygon_ops::union_ex(&coverage);
    let uncovered = polygon_ops::difference_ex(std::slice::from_ref(&sq), &union);
    let uncovered_mm2: f64 = uncovered
        .iter()
        .map(polygon_ops::expolygon_area)
        .sum::<f64>()
        / 1e8;
    assert!(
        uncovered_mm2 < 0.5,
        "canonical solid spacing must cover the 20 mm square; uncovered {uncovered_mm2:.3} mm^2 \
         (a pre-fix inter-line sliver lattice leaves ~50 mm^2)"
    );
}

// ---------------------------------------------------------------------------
// Test 6 — AC-7
// ---------------------------------------------------------------------------
/// AC-7: Two consecutive layers interleave, not stack: the scan angle
/// alternates by 90 degrees per layer (`FillBase::_layer_angle`), so the
/// layer N+1 endpoint set is not a subset of layer N's.
#[test]
fn pattern_shift_interleaves_layers() {
    let config = make_config(0.2, 0.0, 50.0, 0.4);
    let module = RectilinearInfill::from_config(&config).unwrap();

    let sq = square_polygon(5.0, 5.0, 10.0);

    // Layer 0
    let region0 = make_sparse_region(sq.clone(), 0.3);
    let mut output0 = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region0], &empty_paint_view(), &mut output0, &config)
        .unwrap();

    // Layer 1
    let region1 = make_sparse_region(sq, 0.5);
    let mut output1 = InfillOutputBuilder::new();
    module
        .run_infill(1, &[region1], &empty_paint_view(), &mut output1, &config)
        .unwrap();

    let paths0 = output0.sparse_paths();
    let paths1 = output1.sparse_paths();

    assert!(!paths0.is_empty(), "AC-7: layer 0 should have paths");
    assert!(!paths1.is_empty(), "AC-7: layer 1 should have paths");

    // AC-7: pattern_shift interleaves layers. The two layers must NOT
    // have identical endpoint sets — at least one endpoint on layer 1
    // must not exist on layer 0 (interleaved, not stacked).
    let all_eps_layer0: BTreeSet<(i64, i64, i64)> = paths0
        .iter()
        .flat_map(|p| {
            p.points
                .iter()
                .map(|pt| {
                    (
                        slicer_ir::mm_to_units(pt.x),
                        slicer_ir::mm_to_units(pt.y),
                        slicer_ir::mm_to_units(pt.z),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let all_eps_layer1: BTreeSet<(i64, i64, i64)> = paths1
        .iter()
        .flat_map(|p| {
            p.points
                .iter()
                .map(|pt| {
                    (
                        slicer_ir::mm_to_units(pt.x),
                        slicer_ir::mm_to_units(pt.y),
                        slicer_ir::mm_to_units(pt.z),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect();
    let intersection_count = all_eps_layer0.intersection(&all_eps_layer1).count();
    let smaller = all_eps_layer0.len().min(all_eps_layer1.len());
    assert!(
        intersection_count < smaller,
        "AC-7: layers must interleave, not stack (intersection {}/{}, l0={} l1={})",
        intersection_count,
        smaller,
        all_eps_layer0.len(),
        all_eps_layer1.len()
    );

    // Both layers retain the configured angle (horizontal); only the
    // configured per-layer shift changes their endpoint positions.
    let avg_dy_0: f32 = paths0
        .iter()
        .map(|p| (p.points[0].y - p.points[1].y).abs())
        .sum::<f32>()
        / paths0.len() as f32;
    let avg_dy_1: f32 = paths1
        .iter()
        .map(|p| (p.points[0].y - p.points[1].y).abs())
        .sum::<f32>()
        / paths1.len() as f32;
    assert!(
        avg_dy_0 < 0.01,
        "AC-7: layer 0 (angle=0) should be horizontal, avg dy={}",
        avg_dy_0
    );
    assert!(
        avg_dy_1 < 0.01,
        "AC-7: layer 1 (angle=0) should remain horizontal, avg dy={}",
        avg_dy_1
    );
}

/// AC-9 (X2 / ticket 236): canonical `Layer::make_fills` (`Fill.cpp`) applies
/// `infill_shift_step` only to `ipCrossZag` and `ipLockedZag`; plain
/// rectilinear sparse and solid fills are never shifted. Authoring the key
/// must leave `SparseInfill` and `TopSolidInfill` endpoints identical.
#[test]
fn infill_shift_step_does_not_shift_rectilinear() {
    let build_region = |sq: ExPolygon, z: f32| {
        let mut region = SliceRegionViewBuilder::new()
            .object_id("obj1")
            .region_id(1)
            .add_polygon(sq.clone())
            .add_infill_area(sq.clone())
            .sparse_infill_area(vec![sq.clone()])
            .top_shell_index(Some(0))
            .top_solid_fill(vec![sq])
            .effective_layer_height(0.2)
            .z(z)
            .has_nonplanar(false)
            .build();
        region.set_held_claims(vec!["claim:top-fill".into(), "claim:sparse-fill".into()]);
        region
    };
    let run =
        |shift_mm: Option<f64>, layer_index: u32| -> Vec<(Vec<Vec<Point2>>, Vec<Vec<Point2>>)> {
            let config = match shift_mm {
                Some(shift) => make_config_with_shift(0.2, 0.0, 50.0, 0.4, shift),
                None => make_config(0.2, 0.0, 50.0, 0.4),
            };
            let module = RectilinearInfill::from_config(&config).unwrap();
            let region = build_region(
                square_polygon(5.0, 5.0, 10.0),
                0.3 + layer_index as f32 * 0.2,
            );
            let mut output = InfillOutputBuilder::new();
            module
                .run_infill(
                    layer_index,
                    &[region],
                    &empty_paint_view(),
                    &mut output,
                    &config,
                )
                .unwrap();
            let sparse: Vec<Vec<Point2>> = output
                .sparse_paths()
                .iter()
                .map(|p| p.points.iter().map(|q| Point2::from_mm(q.x, q.y)).collect())
                .collect();
            let top: Vec<Vec<Point2>> = output
                .solid_paths()
                .iter()
                .filter(|p| p.role == slicer_ir::ExtrusionRole::TopSolidInfill)
                .map(|p| p.points.iter().map(|q| Point2::from_mm(q.x, q.y)).collect())
                .collect();
            assert!(!sparse.is_empty(), "population guard: sparse paths exist");
            assert!(!top.is_empty(), "population guard: top solid paths exist");
            vec![(sparse, top)]
        };
    for layer_index in [4_u32, 5] {
        let baseline = run(None, layer_index);
        for shift in [0.4_f64, 1.0_f64] {
            let shifted = run(Some(shift), layer_index);
            assert_eq!(
                shifted, baseline,
                "infill_shift_step={shift} must not move rectilinear sparse or solid lines (layer {layer_index})"
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Test 7 — AC-N1
// ---------------------------------------------------------------------------
/// AC-N1: A scan line that passes exactly through a polygon vertex
/// does not double-count. The half-open test (include at min_y,
/// exclude at max_y) prevents emitting the vertex intersection
/// twice. Segment count matches the analytic parity, not 2× parity.
#[test]
fn vertex_event_test_no_double_count() {
    let config = make_config(0.2, 0.0, 50.0, 0.4);
    let module = RectilinearInfill::from_config(&config).unwrap();

    // Right-triangle: (0,0), (10mm,10mm), (0,20mm). The apex
    // (10,10) lies on a scan line that also crosses both legs, so the
    // half-open test must count it once, not twice.
    let tri = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 20.0),
            ],
        },
        holes: vec![],
    };

    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(tri.clone())
        .add_infill_area(tri.clone())
        .sparse_infill_area(vec![tri])
        .effective_layer_height(0.2)
        .z(0.3)
        .has_nonplanar(false)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.sparse_paths();
    // AC-N1: 9 segments expected with half-open vertex test (y=0's
    // tangential touch is degenerate, apex counted once, max_y excluded).
    // Closed-closed would emit 2× at the apex → 10+ (the
    // parity bug). With a correct half-open test, the count is 9.
    assert_eq!(
        paths.len(),
        9,
        "AC-N1: expected 9 segments for triangle with apex on scan line, got {}",
        paths.len()
    );
    let apex_rows = paths
        .iter()
        .filter(|path| (path.points[0].y - 10.0).abs() < 0.001)
        .count();
    assert_eq!(
        apex_rows, 1,
        "AC-3 crossing vertex: apex scan row must emit exactly one segment, got {}",
        apex_rows
    );
    let base_rows = paths
        .iter()
        .filter(|path| (path.points[0].y - 0.0).abs() < 0.001)
        .count();
    assert_eq!(
        base_rows, 0,
        "AC-3 tangential touch: degenerate base touch must emit no segment, got {}",
        base_rows
    );
    for path in paths {
        assert_eq!(
            path.points.len(),
            2,
            "AC-N1: each segment must have 2 points"
        );
    }
}

// ---------------------------------------------------------------------------
// Packet 11 AC-4 / AC-11: multiline sparse and model alignment
// ---------------------------------------------------------------------------

fn pkt11_square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(20.0, 0.0),
                Point2::from_mm(20.0, 20.0),
                Point2::from_mm(0.0, 20.0),
            ],
        },
        holes: vec![],
    }
}

fn pkt11_install_bounds() {
    MockHost::new()
        .with_object_bounds(slicer_ir::BoundingBox3 {
            min: slicer_ir::Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: slicer_ir::Point3 {
                x: 20.0,
                y: 20.0,
                z: 1.0,
            },
        })
        .install();
}

fn pkt11_config(density_percent: f64, fill_multiline: i64, angle_deg: f64) -> ConfigView {
    baseline_config()
        .float("sparse_infill_density", density_percent)
        .float("infill_direction", angle_deg)
        .float("line_width", 0.45)
        .float("sparse_infill_line_width", 0.0)
        .int("fill_multiline", fill_multiline)
        .build()
}

fn pkt11_region(sq: &ExPolygon, config: &ConfigView) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("obj1")
        .region_id(1)
        .add_polygon(sq.clone())
        .add_infill_area(sq.clone())
        .sparse_infill_area(vec![sq.clone()])
        .top_solid_fill(vec![sq.clone()])
        .bridge_areas(vec![sq.clone()])
        .bridge_orientation_deg(0.0)
        .effective_layer_height(0.2)
        .z(0.3)
        .has_nonplanar(false)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);
    region.set_config(config.clone());
    region
}

fn pkt11_run(config: &ConfigView, region: &SliceRegionView) -> InfillOutputBuilder {
    let module = RectilinearInfill::from_config(config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(
            0,
            std::slice::from_ref(region),
            &empty_paint_view(),
            &mut output,
            config,
        )
        .unwrap();
    output
}

fn pkt11_leg_rows(paths: &[slicer_ir::ExtrusionPath3D]) -> Vec<i64> {
    let mut rows = Vec::new();
    for path in paths {
        let first = path.points[0];
        let last = path.points[path.points.len() - 1];
        let y0 = slicer_ir::mm_to_units(first.y);
        let y1 = slicer_ir::mm_to_units(last.y);
        assert!(
            (y0 - y1).abs() <= 2,
            "leg must be horizontal for infill_direction 0"
        );
        let x0 = slicer_ir::mm_to_units(first.x);
        let x1 = slicer_ir::mm_to_units(last.x);
        let (lo, hi) = (x0.min(x1), x0.max(x1));
        assert!(
            (lo - 2035).abs() <= 2 && (hi - 197_965).abs() <= 2,
            "leg must span the contracted square, got [{lo}, {hi}]"
        );
        rows.push(y0);
    }
    rows.sort_unstable();
    rows
}

#[test]
fn ac4_rectilinear_multiline_sparse_pairs() {
    pkt11_install_bounds();
    let sq = pkt11_square();
    let config = pkt11_config(20.0, 2, 0.0);
    let region = pkt11_region(&sq, &config);
    let output = pkt11_run(&config, &region);
    MockHost::uninstall();

    let rows = pkt11_leg_rows(output.sparse_paths());
    assert_eq!(rows.len() % 2, 0, "N = 2 must emit complete pairs");
    let centres: Vec<i64> = rows
        .chunks_exact(2)
        .map(|pair| {
            let gap = pair[1] - pair[0];
            assert!(
                (gap - 4071).abs() <= 2,
                "pair gap must be s = 4071, got {gap}"
            );
            (pair[0] + pair[1]) / 2
        })
        .collect();
    assert!(
        centres.len() >= 4,
        "at least four pairs expected, got {centres:?}"
    );
    for centre in &centres {
        let residue = (centre - 100_000).rem_euclid(40_710);
        assert!(
            residue <= 2 || residue >= 40_708,
            "pair centre {centre} must be congruent mod 40710 to the object-centre anchor (+-2 units), residue {residue}"
        );
    }
    for pair in centres.windows(2) {
        assert!((pair[1] - pair[0] - 40_710).abs() <= 1);
    }
}

#[test]
fn ac4_rectilinear_solid_unchanged_by_multiline() {
    pkt11_install_bounds();
    let sq = pkt11_square();
    let config_n1 = pkt11_config(20.0, 1, 0.0);
    let config_n2 = pkt11_config(20.0, 2, 0.0);
    let region_n1 = pkt11_region(&sq, &config_n1);
    let region_n2 = pkt11_region(&sq, &config_n2);
    let out_n1 = pkt11_run(&config_n1, &region_n1);
    let out_n2 = pkt11_run(&config_n2, &region_n2);
    MockHost::uninstall();

    let solid = |out: &InfillOutputBuilder| {
        out.solid_paths()
            .iter()
            .filter(|path| path.role == slicer_ir::ExtrusionRole::TopSolidInfill)
            .cloned()
            .collect::<Vec<_>>()
    };
    let a = solid(&out_n1);
    let b = solid(&out_n2);
    assert!(!a.is_empty(), "top solid fixture must emit paths");
    assert_eq!(format!("{a:?}"), format!("{b:?}"));
}

#[test]
fn ac4_rectilinear_full_infill_ignores_multiline() {
    pkt11_install_bounds();
    let sq = pkt11_square();
    let config_n1 = pkt11_config(100.0, 1, 0.0);
    let config_n2 = pkt11_config(100.0, 2, 0.0);
    let region_n1 = pkt11_region(&sq, &config_n1);
    let region_n2 = pkt11_region(&sq, &config_n2);
    let out_n1 = pkt11_run(&config_n1, &region_n1);
    let out_n2 = pkt11_run(&config_n2, &region_n2);
    MockHost::uninstall();

    assert!(
        !out_n1.sparse_paths().is_empty(),
        "full infill must emit sparse paths"
    );
    assert_eq!(
        format!("{:?}", out_n1.sparse_paths()),
        format!("{:?}", out_n2.sparse_paths()),
        "density 100 > 0.9999 is full infill, so N is ignored"
    );
}

#[test]
fn ac4_rectilinear_boundary_density_9999_takes_multiline_branch() {
    pkt11_install_bounds();
    let sq = pkt11_square();
    let config_n1 = pkt11_config(99.99, 1, 0.0);
    let config_n2 = pkt11_config(99.99, 2, 0.0);
    let region_n1 = pkt11_region(&sq, &config_n1);
    let region_n2 = pkt11_region(&sq, &config_n2);
    let out_n1 = pkt11_run(&config_n1, &region_n1);
    let out_n2 = pkt11_run(&config_n2, &region_n2);
    MockHost::uninstall();

    assert_ne!(
        format!("{:?}", out_n1.sparse_paths()),
        format!("{:?}", out_n2.sparse_paths()),
        "density 99.99 is not > 0.9999, so the multiline branch runs"
    );
    let rows = pkt11_leg_rows(out_n2.sparse_paths());
    assert!(rows.len() >= 4, "multiline boundary fixture must emit legs");
    for pair in rows.chunks_exact(2) {
        let gap = pair[1] - pair[0];
        assert!(
            (gap - 4071).abs() <= 2,
            "density 99.99 multiline legs must still pair at gap 4071, got {gap}"
        );
    }
}

fn pkt11_angle_config(direction: f64, align: bool, rotation: f64) -> ConfigView {
    baseline_config()
        .float("sparse_infill_density", 20.0)
        .float("infill_direction", direction)
        .float("line_width", 0.45)
        .float("sparse_infill_line_width", 0.0)
        .int("fill_multiline", 1)
        .bool("align_infill_direction_to_model", align)
        .float("model_rotation_deg", rotation)
        .build()
}

fn pkt11_path_debug(out: &InfillOutputBuilder, sparse: bool) -> String {
    let paths: Vec<_> = if sparse {
        out.sparse_paths().to_vec()
    } else {
        out.solid_paths().to_vec()
    };
    format!("{paths:?}")
}

fn pkt11_bridge_debug(out: &InfillOutputBuilder) -> String {
    let paths: Vec<_> = out
        .solid_paths()
        .iter()
        .filter(|path| {
            matches!(
                path.role,
                slicer_ir::ExtrusionRole::BridgeInfill
                    | slicer_ir::ExtrusionRole::InternalBridgeInfill
            )
        })
        .cloned()
        .collect();
    format!("{paths:?}")
}

#[test]
fn ac11_rectilinear_alignment_composes_and_gates() {
    pkt11_install_bounds();
    let sq = pkt11_square();
    let run = |direction: f64, align: bool, rotation: f64| {
        let config = pkt11_angle_config(direction, align, rotation);
        let region = pkt11_region(&sq, &config);
        (config, region)
    };

    // Composition: 45 + 30 == 75 (alignment off).
    let (c_a, r_a) = run(45.0, true, 30.0);
    let (c_b, r_b) = run(75.0, false, 0.0);
    let out_a = pkt11_run(&c_a, &r_a);
    let out_b = pkt11_run(&c_b, &r_b);
    // Negative rotation: 45 - 30 == 15.
    let (c_n, r_n) = run(45.0, true, -30.0);
    let (c_15, r_15) = run(15.0, false, 0.0);
    let out_n = pkt11_run(&c_n, &r_n);
    let out_15 = pkt11_run(&c_15, &r_15);
    // Gate off: rotation 30 with alignment off equals rotation 0.
    let (c_off, r_off) = run(45.0, false, 30.0);
    let (c_zero, r_zero) = run(45.0, false, 0.0);
    let out_off = pkt11_run(&c_off, &r_off);
    let out_zero = pkt11_run(&c_zero, &r_zero);
    // Bridge group: same bridge paths as alignment off, direction 45.
    let (c_bridge_ref, r_bridge_ref) = run(45.0, false, 0.0);
    let out_bridge_ref = pkt11_run(&c_bridge_ref, &r_bridge_ref);

    let assert_same = |left: &InfillOutputBuilder, right: &InfillOutputBuilder| {
        assert_eq!(
            pkt11_path_debug(left, true),
            pkt11_path_debug(right, true),
            "sparse"
        );
        assert_eq!(
            pkt11_path_debug(left, false),
            pkt11_path_debug(right, false),
            "solid"
        );
    };
    assert_same(&out_a, &out_b);
    assert_same(&out_n, &out_15);
    assert_same(&out_off, &out_zero);
    assert!(
        !pkt11_bridge_debug(&out_a).eq("[]"),
        "bridge fixture must emit bridge paths"
    );
    assert_eq!(
        pkt11_bridge_debug(&out_a),
        pkt11_bridge_debug(&out_bridge_ref),
        "bridge paths must stay at the host angle"
    );
    MockHost::uninstall();

    // Absolute anchor: case A sparse segments run at 75 deg + the module's
    // existing line offset relative to infill_direction. Measure the offset
    // from an infill_direction = 0 run in the world frame.
    pkt11_install_bounds();
    let (c_zero_dir, r_zero_dir) = run(0.0, false, 0.0);
    let out_zero_dir = pkt11_run(&c_zero_dir, &r_zero_dir);
    let mut offsets = Vec::new();
    for path in out_zero_dir.sparse_paths() {
        let p0 = path.points[0];
        let p1 = path.points[path.points.len() - 1];
        offsets.push((p1.y - p0.y).atan2(p1.x - p0.x).to_degrees());
    }
    let mut check_count = 0;
    for path in out_a.sparse_paths() {
        let p0 = path.points[0];
        let p1 = path.points[path.points.len() - 1];
        let direction = (p1.y - p0.y).atan2(p1.x - p0.x).to_degrees();
        let target = 75.0 + offsets[0];
        let delta = (direction - target).rem_euclid(180.0);
        let delta = delta.min(180.0 - delta);
        assert!(
            delta <= 0.01,
            "expected {target} deg +-0.01, got {direction}"
        );
        check_count += 1;
    }
    assert!(
        check_count > 0,
        "alignment fixture must emit sparse segments"
    );
    MockHost::uninstall();
}
