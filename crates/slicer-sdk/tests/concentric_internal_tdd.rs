// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillConcentricInternal.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Packet 64 AC-4/AC-5: `slicer_sdk::concentric_internal::fill_concentric_internal`
//! (port of canonical `FillConcentricInternal::fill_surface_extrusion`).
//!
//! Every case uses the canonical narrow strip `[100, 110] × [100, 100 + W]` at a
//! non-zero world offset. The object's XY bbox centre — canonical
//! `last_pos = (0, 0)` in the centred object frame (`Print.hpp`
//! `trafo_centered()`, `PrintObject.cpp` `m_center_offset`) — is declared as a
//! literal `(115, 130)` / `(95, 130)` because this fill performs no host read.

use slicer_ir::{ExPolygon, ExtrusionRole, Point2, Polygon};
use slicer_sdk::concentric_internal::{fill_concentric_internal, ConcentricInternalParams};

/// Canonical `flow.spacing()` for `w = 0.45`, `h = 0.2`.
const SPACING_MM: f64 = 0.40708;
const LAYER_HEIGHT_MM: f64 = 0.2;
const NOZZLE_MM: f64 = 0.4;
/// Canonical `seam_gap` default (`10%` of a 0.4 mm nozzle).
const SEAM_GAP_MM: f64 = 0.04;
/// Spacing-to-width overhang of one bead: `h·(1 − π/4)`.
const OVERHANG_MM: f64 = 0.2 * (1.0 - std::f64::consts::FRAC_PI_4);

fn rect(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(min_x as f32, min_y as f32),
                Point2::from_mm(max_x as f32, min_y as f32),
                Point2::from_mm(max_x as f32, max_y as f32),
                Point2::from_mm(min_x as f32, max_y as f32),
            ],
        },
        holes: Vec::new(),
    }
}

struct Strip {
    polygon: ExPolygon,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

impl Strip {
    fn new(width_mm: f64) -> Self {
        Self {
            polygon: rect(100.0, 100.0, 110.0, 100.0 + width_mm),
            min_x: 100.0,
            min_y: 100.0,
            max_x: 110.0,
            max_y: 100.0 + width_mm,
        }
    }

    /// Signed distance to the rectangle boundary, positive inside.
    fn inside_distance(&self, x: f64, y: f64) -> f64 {
        (x - self.min_x)
            .min(self.max_x - x)
            .min(y - self.min_y)
            .min(self.max_y - y)
    }
}

fn params(seam_origin: (f64, f64), nozzle_mm: f64, seam_gap_mm: f64) -> ConcentricInternalParams {
    // exhaustive: the fixture pins the whole parameter set the fill reads.
    ConcentricInternalParams {
        spacing_mm: SPACING_MM,
        layer_height_mm: LAYER_HEIGHT_MM,
        nozzle_diameter_mm: nozzle_mm,
        loop_clipping_mm: seam_gap_mm,
        seam_origin: Point2::from_mm(seam_origin.0 as f32, seam_origin.1 as f32),
        z: 0.4,
    }
}

fn fill(strip: &Strip, params: &ConcentricInternalParams) -> Vec<slicer_ir::ExtrusionPath3D> {
    fill_concentric_internal(&strip.polygon, params).expect("arachne fill must succeed")
}

/// One unit on the port's 100 nm grid, in millimetres.
const ONE_UNIT_MM: f64 = 0.0001;

// ── AC-4 concentric footprint ──────────────────────────────────────────────

/// Every junction lies in the strip, every swept footprint (round caps on the
/// point width) stays inside `strip ⊕ (0.5·h·(1 − π/4) + 1 unit)`, and every
/// path is an `InternalSolidInfill` path awaiting its order-lock tag.
#[test]
fn footprint_stays_inside_the_strip_and_carries_the_internal_solid_role() {
    let strip = Strip::new(0.80);
    let paths = fill(&strip, &params((115.0, 130.0), NOZZLE_MM, SEAM_GAP_MM));
    assert!(!paths.is_empty(), "the 0.80 mm strip must produce paths");

    let margin = 0.5 * OVERHANG_MM + ONE_UNIT_MM;
    for path in &paths {
        assert_eq!(path.role, ExtrusionRole::InternalSolidInfill);
        assert!(
            path.order_lock.is_none(),
            "the caller assigns one order-lock tag per ExPolygon (spec D4)"
        );
        assert!(path.points.len() >= 2);
        for point in &path.points {
            assert_eq!(point.z, 0.4);
            let inside = strip.inside_distance(f64::from(point.x), f64::from(point.y));
            assert!(
                inside >= -ONE_UNIT_MM,
                "path point ({}, {}) left the strip by {}",
                point.x,
                point.y,
                -inside
            );
            let overshoot = f64::from(point.width) / 2.0 - inside;
            assert!(
                overshoot <= margin,
                "swept footprint overshoots the strip by {overshoot} (margin {margin})"
            );
        }
        // Sample each segment as well: round caps at the vertices alone do not
        // cover a bowed segment.
        for pair in path.points.windows(2) {
            let width = f64::from(pair[0].width).max(f64::from(pair[1].width));
            for step in 1..8 {
                let t = f64::from(step) / 8.0;
                let x = f64::from(pair[0].x) + t * f64::from(pair[1].x - pair[0].x);
                let y = f64::from(pair[0].y) + t * f64::from(pair[1].y - pair[0].y);
                let overshoot = width / 2.0 - strip.inside_distance(x, y);
                assert!(
                    overshoot <= margin,
                    "segment sample ({x}, {y}) overshoots by {overshoot}"
                );
            }
        }
    }
}

/// Arachne fills the thickness exactly: at the cross-section `x = 105` the
/// spacing-domain widths of the crossing paths sum to `W ± 0.05`. A fixed-pitch
/// offset fill fails this.
#[test]
fn footprint_widths_sum_to_the_strip_thickness() {
    let strip = Strip::new(0.80);
    let paths = fill(&strip, &params((115.0, 130.0), NOZZLE_MM, SEAM_GAP_MM));
    let mut crossing = Vec::new();
    for path in &paths {
        for pair in path.points.windows(2) {
            let (a, b) = (pair[0], pair[1]);
            if (f64::from(a.x) - 105.0) * (f64::from(b.x) - 105.0) <= 0.0 && (a.x - b.x).abs() > 0.0
            {
                crossing.push(f64::from(a.width).max(f64::from(b.width)));
            }
        }
    }
    assert!(
        !crossing.is_empty(),
        "at least one path must cross the x = 105 section"
    );
    let spacing_domain: f64 = crossing.iter().map(|width| width - OVERHANG_MM).sum();
    assert!(
        (spacing_domain - 0.80).abs() <= 0.05,
        "spacing-domain widths at x = 105 sum to {spacing_domain}, expected 0.80 ± 0.05"
    );
}

// ── AC-5 seam start, seam gap and parameters ───────────────────────────────

fn first_loop_start(paths: &[slicer_ir::ExtrusionPath3D]) -> (f64, f64) {
    let first = paths.first().expect("at least one path");
    let point = first.points[0];
    (f64::from(point.x), f64::from(point.y))
}

fn nearest_point(paths: &[slicer_ir::ExtrusionPath3D], target: (f64, f64)) -> (f64, f64) {
    let mut best = (f64::MAX, f64::MAX);
    let mut best_distance = f64::MAX;
    for path in paths {
        for point in &path.points {
            let (x, y) = (f64::from(point.x), f64::from(point.y));
            let distance = (x - target.0).powi(2) + (y - target.1).powi(2);
            if distance < best_distance {
                best_distance = distance;
                best = (x, y);
            }
        }
    }
    best
}

/// Canonical `last_pos` is fixed at `(0, 0)` in the centred object frame, which
/// is the object's XY bbox centre in world coordinates. Moving the object's
/// bounds moves that point and the loop's start vertex with it.
#[test]
fn params_seam_start_follows_the_object_bbox_centre() {
    let strip = Strip::new(0.80);

    // (a) bounds min (100, 100) / max (130, 160) → seam origin (115, 130).
    let paths = fill(&strip, &params((115.0, 130.0), NOZZLE_MM, SEAM_GAP_MM));
    assert!(!paths.is_empty());
    let (start_x, start_y) = first_loop_start(&paths);
    let nearest_seam = nearest_point(&paths, (115.0, 130.0));
    assert!(
        (start_x - nearest_seam.0).abs() <= ONE_UNIT_MM
            && (start_y - nearest_seam.1).abs() <= ONE_UNIT_MM,
        "the loop must start at its vertex nearest (115, 130): start ({start_x}, {start_y}) \
         vs nearest ({}, {})",
        nearest_seam.0,
        nearest_seam.1
    );
    assert!(
        start_x >= 109.0,
        "seam origin (115, 130) is nearest the x = 110 end, start was x = {start_x}"
    );
    let nearest_bed_origin = nearest_point(&paths, (0.0, 0.0));
    assert!(
        (nearest_bed_origin.0 - start_x).abs() > ONE_UNIT_MM,
        "the start vertex must differ from the vertex nearest world (0, 0)"
    );
    let nearest_strip_centre = nearest_point(&paths, (105.0, 100.4));
    assert!(
        (nearest_strip_centre.0 - start_x).abs() > ONE_UNIT_MM
            || (nearest_strip_centre.1 - start_y).abs() > ONE_UNIT_MM,
        "the start vertex must differ from the vertex nearest the strip bbox centre"
    );

    // (b) bounds min (80, 100) / max (110, 160) → seam origin (95, 130).
    let flipped = fill(&strip, &params((95.0, 130.0), NOZZLE_MM, SEAM_GAP_MM));
    let (flipped_x, flipped_y) = first_loop_start(&flipped);
    let nearest_flipped = nearest_point(&flipped, (95.0, 130.0));
    assert!(
        (flipped_x - nearest_flipped.0).abs() <= ONE_UNIT_MM
            && (flipped_y - nearest_flipped.1).abs() <= ONE_UNIT_MM,
        "the loop must start at its vertex nearest (95, 130)"
    );
    assert!(
        flipped_x <= 101.0,
        "seam origin (95, 130) is nearest the x = 100 end, start was x = {flipped_x}"
    );
}

/// `clip_end(loop_clipping)` trims only the end; the end-to-start Euclidean gap
/// equals the resolved `seam_gap` ± 1 unit, at both the `10%` default and an
/// explicit `0.2` mm.
#[test]
fn params_loop_clipping_opens_the_seam_gap() {
    let strip = Strip::new(0.80);
    for seam_gap in [SEAM_GAP_MM, 0.2] {
        let paths = fill(&strip, &params((115.0, 130.0), NOZZLE_MM, seam_gap));
        let path = paths.first().expect("at least one path");
        let first = path.points.first().unwrap();
        let last = path.points.last().unwrap();
        let gap = ((f64::from(last.x) - f64::from(first.x)).powi(2)
            + (f64::from(last.y) - f64::from(first.y)).powi(2))
        .sqrt();
        assert!(
            (gap - seam_gap).abs() <= ONE_UNIT_MM,
            "seam gap {gap} must equal the resolved {seam_gap} ± 1 unit"
        );
    }
}

/// A single-bead sliver yields a point width of `w̄ + h·(1 − π/4)` with
/// `w̄ ∈ [0.34, 0.38]`: the spacing-to-width conversion applied exactly once.
/// Applying it twice adds another `0.0429`.
#[test]
fn params_width_conversion_applies_once() {
    let strip = Strip::new(0.38);
    let paths = fill(&strip, &params((115.0, 130.0), NOZZLE_MM, SEAM_GAP_MM));
    assert!(!paths.is_empty(), "the 0.38 mm sliver must produce a bead");
    for path in &paths {
        for point in &path.points {
            let spacing_domain = f64::from(point.width) - OVERHANG_MM;
            assert!(
                (0.34..=0.38).contains(&spacing_domain),
                "spacing-domain width {spacing_domain} must lie in [0.34, 0.38]"
            );
        }
    }
}

/// `nozzle_diameter` drives `min_feature_size = 0.25·d`: a 0.12 mm sliver is
/// filled at a 0.4 mm nozzle (0.10 < 0.12) and dropped at 0.6 mm (0.15 > 0.12).
#[test]
fn params_nozzle_diameter_gates_thin_features() {
    let strip = Strip::new(0.12);
    let fine = fill(&strip, &params((115.0, 130.0), 0.4, SEAM_GAP_MM));
    assert!(
        !fine.is_empty(),
        "a 0.12 mm sliver survives min_feature_size = 0.10 at a 0.4 mm nozzle"
    );
    let coarse = fill(&strip, &params((115.0, 130.0), 0.6, SEAM_GAP_MM));
    assert!(
        coarse.is_empty(),
        "a 0.12 mm sliver must be dropped at min_feature_size = 0.15, got {} paths",
        coarse.len()
    );
}

/// Canonical `WallToolPaths::generate` returns empty toolpaths when the
/// preprocessed outline has non-positive area (`if (area(prepared_outline) <= 0)
/// return toolpaths;`). A tiny opening sliver from `split_solid_surface` (e.g.
/// the rounded T-junction fillets of a sliced mesh) must therefore yield no
/// paths, never a fatal module error.
#[test]
fn params_degenerate_sliver_yields_no_paths_not_an_error() {
    let tiny = rect(100.0, 100.0, 100.002, 100.002);
    let result = fill_concentric_internal(&tiny, &params((115.0, 130.0), 0.4, SEAM_GAP_MM));
    let paths = result.expect("a degenerate sliver must produce empty toolpaths, not an error");
    assert!(
        paths.is_empty(),
        "a 0.002 mm square has non-positive preprocessed area and must emit no paths, got {}",
        paths.len()
    );
}
