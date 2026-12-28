//! Packet 64 AC-6, AC-7 and AC-8 for `gyroid-infill`.
//!
//! `gyroid-infill` takes the canonical geometric-core branch of
//! `split_solid_surface`: an area narrower than `2·s = 0.814 mm` is wholly
//! narrow. The fixture is the square `[0,20]²` plus a 0.6 mm rib
//! `[20,30] × [9.7, 10.3]` (6.0 mm²).

use slicer_core::polygon_ops::union_ex;
use slicer_ir::{
    BoundingBox3, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use gyroid_infill::GyroidInfill;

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

fn config(detect_narrow: bool) -> slicer_ir::ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 45.0)
        .float("sparse_infill_speed", 100.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.45)
        .float("top_surface_line_width", 0.0)
        .float("sparse_infill_line_width", 0.0)
        .float("bridge_density", 1.0)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("internal_bridge_density", 1.0)
        .float("internal_bridge_flow", 1.0)
        .bool("thick_internal_bridges", true)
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

fn run(region: &SliceRegionView, detect_narrow: bool) -> InfillOutputBuilder {
    install_bounds();
    let config = config(detect_narrow);
    let module = GyroidInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    module
        .run_infill(
            0,
            std::slice::from_ref(region),
            &paint,
            &mut output,
            &config,
        )
        .unwrap();
    output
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

fn rib_region(internal: Vec<ExPolygon>) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .build();
    region.set_internal_solid_fill(internal);
    region.set_held_claims(vec!["claim:internal-solid-fill".to_string()]);
    region
}

// ── AC-6 gyroid core branch ────────────────────────────────────────────────

/// The narrow rib is the only place the locked paths go, no unlocked path
/// crosses it, and the published bucket is the 6.0 mm² rib.
#[test]
fn core_branch_fills_the_rib_concentrically_and_publishes_it() {
    let region = rib_region(t_fixture());
    let output = run(&region, true);
    let internal = internal_paths(&output);
    let locked: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| path.order_lock.is_some())
        .collect();
    let unlocked: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| path.order_lock.is_none())
        .collect();
    assert!(!locked.is_empty(), "the rib must be filled concentrically");

    for path in &locked {
        for point in &path.points {
            assert!(
                f64::from(point.x) >= 20.0 - FOOTPRINT_TOLERANCE_MM,
                "a locked concentric point left the rib: ({}, {})",
                point.x,
                point.y
            );
        }
    }
    for path in &unlocked {
        for point in &path.points {
            let inside_rib = point.x > 20.0 && (9.7..10.3).contains(&point.y);
            assert!(
                !inside_rib,
                "an unlocked InternalSolidInfill point crossed the rib: ({}, {})",
                point.x, point.y
            );
        }
    }

    let pushed: Vec<ExPolygon> = output
        .narrow_internal_solid_fill()
        .iter()
        .flatten()
        .cloned()
        .collect();
    assert_eq!(output.narrow_internal_solid_fill().len(), 1);
    let pushed_area = area_mm2(&pushed);
    assert!(
        (pushed_area - 6.0).abs() <= 0.01,
        "the published bucket must be the 6.0 mm² rib, measured {pushed_area}"
    );
}

// ── AC-7 domain union ──────────────────────────────────────────────────────

fn shell_region(top_shell_index: u8) -> SliceRegionView {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .top_shell_index(Some(top_shell_index))
        .top_solid_fill(vec![rect(0.0, 0.0, 0.6, 10.0)])
        .build();
    region.set_internal_solid_fill(vec![rect(0.6, 0.0, 1.2, 10.0)]);
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    region
}

/// Two adjacent 0.6 mm strips are 1.2 mm together: canonical unions
/// same-parameter `stInternalSolid` surfaces before splitting, so the union is
/// normal and nothing is narrow.
#[test]
fn domain_union_of_two_strips_is_not_narrow() {
    let output = run(&shell_region(1), true);
    assert!(
        output.narrow_internal_solid_fill().is_empty(),
        "a 1.2 mm union must not be split"
    );
    assert!(
        output.narrow_internal_solid_fill().is_empty()
            && output
                .solid_paths()
                .iter()
                .all(|path| path.order_lock.is_none()),
        "no concentric paths and no bucket for a 1.2 mm union"
    );
}

/// With `top_shell_index = Some(0)` the top strip is an exposed surface and is
/// never split, so the remaining 0.6 mm internal strip is narrow on its own:
/// the same key and the same strip are narrow alone but normal when the exposed
/// top strip is unioned in.
#[test]
fn domain_exposed_shell_leaves_the_single_strip_narrow() {
    let output = run(&shell_region(0), true);
    let pushed: Vec<ExPolygon> = output
        .narrow_internal_solid_fill()
        .iter()
        .flatten()
        .cloned()
        .collect();
    let pushed_area = area_mm2(&pushed);
    assert!(
        (pushed_area - 6.0).abs() <= 0.01,
        "the 0.6 mm internal strip must be published as narrow, measured {pushed_area}"
    );
    let internal = internal_paths(&output);
    let locked: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| path.order_lock.is_some())
        .collect();
    assert!(!locked.is_empty(), "concentric paths must fill the strip");
    for path in &locked {
        for point in &path.points {
            assert!(
                (0.6..=1.2).contains(&point.x),
                "a locked point left the strip: ({}, {})",
                point.x,
                point.y
            );
        }
    }
    for path in &internal {
        if path.order_lock.is_some() {
            continue;
        }
        for point in &path.points {
            assert!(
                !(point.x > 0.6 && point.x < 1.2),
                "an unlocked path crossed the narrow strip: ({}, {})",
                point.x,
                point.y
            );
        }
    }
}

// ── AC-8 coverage ──────────────────────────────────────────────────────────

/// The rib centreline is covered by locked paths, and the split loses no
/// coverage: every 1 mm grid sample the key-off run covers is still covered by
/// some key-on path (locked or unlocked).
///
/// The per-class split (square by unlocked, rib by locked) is asserted for the
/// line-based holders; gyroid's wave pattern at solid density leaves ~10 % of a
/// 1 mm grid between waves with the key OFF as well, so the honest claim here is
/// that the split removes nothing that was covered before.
#[test]
fn coverage_rib_centreline_locked_and_no_square_area_lost() {
    let region = rib_region(t_fixture());
    let output = run(&region, true);
    let internal = internal_paths(&output);
    let locked: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| path.order_lock.is_some())
        .collect();
    let unlocked: Vec<&ExtrusionPath3D> = internal
        .iter()
        .copied()
        .filter(|path| path.order_lock.is_none())
        .collect();
    assert!(!locked.is_empty());
    assert!(!unlocked.is_empty());

    for step in 0..=16 {
        let x = 21.0 + f64::from(step) * 0.5;
        assert!(
            in_swept_footprint(&locked, (x, 10.0)),
            "rib centreline sample ({x}, 10.0) is unclaimed"
        );
    }

    let baseline = run(&region, false);
    let baseline_paths: Vec<&ExtrusionPath3D> = internal_paths(&baseline);
    assert!(!baseline_paths.is_empty());

    let mut all: Vec<&ExtrusionPath3D> = locked.clone();
    all.extend(unlocked.iter().copied());
    let mut lost = Vec::new();
    for x in 1..=19 {
        for y in 1..=19 {
            let point = (f64::from(x), f64::from(y));
            if in_swept_footprint(&baseline_paths, point) && !in_swept_footprint(&all, point) {
                lost.push(point);
            }
        }
    }
    assert!(
        lost.is_empty(),
        "the split must not lose coverage the key-off run had: {lost:?}"
    );
}

/// Nothing is narrow, so the key changes nothing: identity with key off.
#[test]
fn identity_key_on_matches_key_off_without_narrow_area() {
    let region = rib_region(vec![square()]);
    let with_key = run(&region, true);
    let without_key = run(&region, false);
    assert!(with_key.narrow_internal_solid_fill().is_empty());
    assert_eq!(with_key.solid_paths(), without_key.solid_paths());
}

/// With the key off the rib keeps its scan-like waves and nothing is published.
#[test]
fn identity_key_off_leaves_the_rib_unlocked() {
    let region = rib_region(t_fixture());
    let output = run(&region, false);
    assert!(output.narrow_internal_solid_fill().is_empty());
    assert!(output
        .solid_paths()
        .iter()
        .all(|path| path.order_lock.is_none()));
    assert!(area_mm2(&[rib()]) > 0.0, "the rib fixture must have area");
}
