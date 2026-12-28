//! Packet 64 AC-8 (and the identity/fatal arms that need a line-based holder)
//! for `monotonic-infill`.
//!
//! `monotonic-infill` is line-based in canonical (`ipMonotonic`), so it takes
//! `SplitBranch::LineBased` with the direction of its own scan lines
//! (`solid_infill_direction` plus the per-layer alternation). Its fill kernel
//! self-clips (`ExPolygonWithOffset`), so the normal part is emitted over
//! `split.normal` directly.

use slicer_core::polygon_ops::{difference_ex, union_ex};
use slicer_ir::{
    BoundingBox3, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use monotonic_infill::MonotonicInfill;

/// Footprint tolerance: one unit plus the flow model's own rounding.
const FOOTPRINT_TOLERANCE_MM: f64 = 0.01;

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

fn square() -> ExPolygon {
    rect(0.0, 0.0, 20.0, 20.0)
}

fn rib() -> ExPolygon {
    rect(20.0, 9.7, 30.0, 10.3)
}

fn t_fixture() -> Vec<ExPolygon> {
    union_ex(&[square(), rib()])
}

fn base_builder() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("solid_infill_direction", 45.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.45)
        .float("sparse_infill_line_width", 0.0)
}

fn config(detect_narrow: bool) -> slicer_ir::ConfigView {
    base_builder()
        .bool("detect_narrow_internal_solid_infill", detect_narrow)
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

fn region_with_internal(polys: Vec<ExPolygon>) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .build();
    region.set_internal_solid_fill(polys);
    region.set_held_claims(vec!["claim:internal-solid-fill".to_string()]);
    region
}

fn run_with(region: &SliceRegionView, config: &slicer_ir::ConfigView) -> InfillOutputBuilder {
    let module = MonotonicInfill::from_config(config).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(0, std::slice::from_ref(region), &paint, &mut output, config)
        .unwrap();
    output
}

fn run(region: &SliceRegionView, detect_narrow: bool) -> InfillOutputBuilder {
    install_bounds();
    run_with(region, &config(detect_narrow))
}

fn segment_distance(point: (f64, f64), a: Point3WithWidth, b: Point3WithWidth) -> f64 {
    let (ax, ay) = (f64::from(a.x), f64::from(a.y));
    let (bx, by) = (f64::from(b.x), f64::from(b.y));
    let (dx, dy) = (bx - ax, by - ay);
    let len_squared = dx * dx + dy * dy;
    if len_squared <= 0.0 {
        return ((point.0 - ax).powi(2) + (point.1 - ay).powi(2)).sqrt();
    }
    let t = (((point.0 - ax) * dx + (point.1 - ay) * dy) / len_squared).clamp(0.0, 1.0);
    let (px, py) = (ax + t * dx, ay + t * dy);
    ((point.0 - px).powi(2) + (point.1 - py).powi(2)).sqrt()
}

fn in_swept_footprint(paths: &[&ExtrusionPath3D], point: (f64, f64)) -> bool {
    paths.iter().any(|path| {
        let half = path
            .points
            .iter()
            .map(|p| f64::from(p.width))
            .fold(0.0_f64, f64::max)
            / 2.0;
        path.points
            .windows(2)
            .any(|pair| segment_distance(point, pair[0], pair[1]) <= half + FOOTPRINT_TOLERANCE_MM)
    })
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons
        .iter()
        .map(slicer_core::polygon_ops::expolygon_area)
        .sum::<f64>()
        / (slicer_ir::UNITS_PER_MM * slicer_ir::UNITS_PER_MM)
}

fn internal_paths(output: &InfillOutputBuilder) -> Vec<&ExtrusionPath3D> {
    output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::InternalSolidInfill)
        .collect()
}

// ── AC-8 coverage ──────────────────────────────────────────────────────────

/// Whether every point of `path` lies inside `domain` (10 µm slack).
fn inside_domain(path: &ExtrusionPath3D, domain: &[ExPolygon]) -> bool {
    !path.points.is_empty()
        && path.points.iter().all(|point| {
            let probe = rect(
                f64::from(point.x) - 0.01,
                f64::from(point.y) - 0.01,
                f64::from(point.x) + 0.01,
                f64::from(point.y) + 0.01,
            );
            !slicer_core::polygon_ops::intersection_ex(std::slice::from_ref(&probe), domain)
                .is_empty()
        })
}

/// The rib centreline is covered by the concentric paths and the square by the
/// monotonic sweep; the concentric tags are distinct from the sweep's tags.
///
/// `monotonic-infill` order-locks every path it emits (ADR-0062, one unit per
/// expolygon), so the families are told apart by whether a path lies inside the
/// published narrow bucket.
#[test]
fn coverage_rib_centreline_concentric_and_square_swept() {
    let region = region_with_internal(t_fixture());
    let output = run(&region, true);
    let bucket: Vec<ExPolygon> = output
        .narrow_internal_solid_fill()
        .iter()
        .flatten()
        .cloned()
        .collect();
    assert!(!bucket.is_empty(), "the rib must be published as narrow");

    let internal = internal_paths(&output);
    let concentric: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| inside_domain(path, &bucket))
        .collect();
    let sweeps: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| !inside_domain(path, &bucket))
        .collect();
    assert!(!concentric.is_empty(), "the narrow part must be filled");
    assert!(!sweeps.is_empty(), "the normal part must keep its sweep");

    let rib_paths: Vec<&ExtrusionPath3D> = concentric
        .iter()
        .copied()
        .filter(|path| path.points.iter().all(|point| point.x >= 20.0))
        .collect();
    assert!(
        !rib_paths.is_empty(),
        "the rib must be filled concentrically"
    );
    for step in 0..=16 {
        let x = 21.0 + f64::from(step) * 0.5;
        assert!(
            in_swept_footprint(&rib_paths, (x, 10.0)),
            "rib centreline sample ({x}, 10.0) is unclaimed"
        );
    }
    for x in 1..=19 {
        for y in 1..=19 {
            let point = (f64::from(x), f64::from(y));
            assert!(
                in_swept_footprint(&sweeps, point),
                "square sample {point:?} is unclaimed by the monotonic sweep"
            );
        }
    }

    let concentric_tags: std::collections::BTreeSet<u64> = concentric
        .iter()
        .filter_map(|path| path.order_lock)
        .collect();
    let sweep_tags: std::collections::BTreeSet<u64> =
        sweeps.iter().filter_map(|path| path.order_lock).collect();
    assert!(
        concentric_tags.is_disjoint(&sweep_tags),
        "the concentric tags {concentric_tags:?} must be distinct from the sweep tags {sweep_tags:?}"
    );
}

/// The published bucket contains the rib (the line-based branch's narrow part
/// also carries the corner tips its anti-vibration filter removes).
#[test]
fn coverage_publishes_the_narrow_polygon_bucket() {
    let region = region_with_internal(t_fixture());
    let output = run(&region, true);
    let pushed: Vec<ExPolygon> = output
        .narrow_internal_solid_fill()
        .iter()
        .flatten()
        .cloned()
        .collect();
    assert_eq!(output.narrow_internal_solid_fill().len(), 1);
    let rib_missing = area_mm2(&difference_ex(std::slice::from_ref(&rib()), &pushed));
    assert!(
        rib_missing <= 0.01,
        "the rib must lie inside the narrow bucket, missing {rib_missing} mm²"
    );
}

// ── identity / fatal arms ──────────────────────────────────────────────────

/// An axis-aligned plain square has no narrow part, so the key changes nothing.
#[test]
fn identity_key_on_matches_key_off_on_a_plain_square() {
    let region = region_with_internal(vec![square()]);
    install_bounds();
    let axis = |detect| {
        base_builder()
            .float("solid_infill_direction", 0.0)
            .bool("detect_narrow_internal_solid_infill", detect)
            .float("seam_gap", 0.04)
            .build()
    };
    let with_key = run_with(&region, &axis(true));
    let without_key = run_with(&region, &axis(false));
    assert!(with_key.narrow_internal_solid_fill().is_empty());
    assert_eq!(with_key.solid_paths(), without_key.solid_paths());
}

/// The key is a real gate: off, the rib keeps monotonic scans (no path stays
/// inside it), no bucket appears and no extra tag is allocated for it.
#[test]
fn identity_key_off_leaves_the_rib_scanned() {
    let region = region_with_internal(t_fixture());
    let output = run(&region, false);
    assert!(output.narrow_internal_solid_fill().is_empty());
    // The control proving the gate is real: a scan line crosses the rib (it has
    // points inside and outside it) instead of the rib being filled as its own
    // concentric unit.
    let crossing = output.solid_paths().iter().any(|path| {
        let inside_rib = path
            .points
            .iter()
            .any(|p| p.x > 20.0 && (9.7..10.3).contains(&p.y));
        let outside_rib = path.points.iter().any(|p| p.x < 19.0);
        inside_rib && outside_rib
    });
    assert!(
        crossing,
        "the rib must carry a crossing scan segment with the key off"
    );
}
