//! R3 (P105): medial-axis failures MUST be observable (not silently swallowed).
//!
//! ## Design
//!
//! ADR-0010 (Typed Diagnostic Channel) is still "Proposed" — the typed channel
//! has not landed yet. The current diagnostic mechanism is the log channel in
//! `slicer_sdk::host::{log, log_warn}`. Tests install a per-thread capture sink
//! via `slicer_sdk::host::test_support::{install_log_capture, take_log_messages}`
//! and assert the formatted message appears.
//!
//! ## Reaching a real `Err` through the module
//!
//! `slicer_core::medial_axis::medial_axis` validates its input before it builds
//! the Voronoi diagram: fewer than 3 distinct contour points is
//! `MedialAxisError::DegenerateInput`, and any coordinate outside
//! `[i32::MIN, i32::MAX]` is `MedialAxisError::CoordinateOverflow`. The
//! Clipper-backed operations feeding the thin-wall and gap-fill paths
//! (`difference_ex`, `opening_ex`) always hand it well-formed polygons, so
//! `DegenerateInput` is not reachable from realistic coordinates.
//!
//! The reachable route to a real `Err` is an extreme-coordinate polygon, not a
//! degenerate one. The thin-protrusion fixture shifted by `+2_200_000_000`
//! units in X keeps its 8 distinct contour points — so the degenerate guard
//! does not fire — while every coordinate lands past `i32::MAX`
//! (2_147_483_647). The module's own thin-wall branch then logs
//! `medial-axis-failed region={region_id} fixture=thin_wall error={e}` from
//! `modules/core-modules/classic-perimeters/src/lib.rs`. The test observes that
//! message on the production path; it authors no warning itself.
//!
//! Two test cases:
//!
//! 1. `medial_axis_err_produces_warn_log` — runs `run_perimeters` on the
//!    extreme-coordinate fixture and asserts every `medial-axis-failed`
//!    message is a `Warn` from the thin-wall branch carrying `region=42`,
//!    `fixture=thin_wall` and `CoordinateOverflow`. The branch logs once per
//!    protrusion the cascade produced, so the pinned count is the number of
//!    thin protrusions, not one per region.
//!
//! 2. `no_spurious_diagnostics_on_happy_path` — runs `run_perimeters` on valid
//!    geometry that triggers the same thin-wall path, installs log capture, and
//!    asserts zero `medial-axis-failed` messages appear. This proves the emit
//!    gate is tied to `Err` only and never fires on success.

use classic_perimeters::ClassicPerimeters;
use slicer_ir::{mm_to_units, ExPolygon, LoopType, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::host;
use slicer_sdk::host::LogLevel;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

/// `region_id` the shared fixture builder stamps on its single region.
const FIXTURE_REGION_ID: u64 = 42;

/// `+2_200_000_000` units in X: every fixture coordinate lands past
/// `i32::MAX` (2_147_483_647) after the shift, which is what makes
/// `medial_axis` return `MedialAxisError::CoordinateOverflow`.
const OVERFLOW_SHIFT_X_UNITS: i64 = 2_200_000_000;

/// The thin-protrusion fixture's contour, in millimeters.
fn thin_protrusion_points_mm() -> [(f32, f32); 8] {
    let half_w = 0.22_f32 / 2.0;
    [
        (-5.0, -5.0),
        (5.0, -5.0),
        (5.0, 5.0),
        (half_w, 5.0),
        (half_w, 8.0),
        (-half_w, 8.0),
        (-half_w, 5.0),
        (-5.0, 5.0),
    ]
}

/// Build a region with a thin protrusion (0.22 mm wide) that exercises
/// the thin-wall medial-axis path on a valid, non-degenerate polygon.
/// Same fixture as `thin_wall_emission_tdd`.
fn make_thin_protrusion_region(z: f32) -> SliceRegionView {
    let pts = thin_protrusion_points_mm()
        .into_iter()
        .map(|(x, y)| Point2::from_mm(x, y))
        .collect();
    let poly = ExPolygon {
        contour: Polygon { points: pts },
        holes: Vec::new(),
    };
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(FIXTURE_REGION_ID)
        .z(z)
        .add_polygon(poly)
        .build()
}

/// The same fixture built in integer units and shifted along X.
///
/// Built in units rather than by offsetting an `f32` millimeter value:
/// `Point2::from_mm` rounds through `f32` mm (`* 10_000.0`), which cannot
/// represent 220_000 mm at unit precision, so a mm-level shift would lose the
/// units the overflow route depends on.
fn make_shifted_thin_protrusion_region(z: f32, shift_x_units: i64) -> SliceRegionView {
    let pts = thin_protrusion_points_mm()
        .into_iter()
        .map(|(x, y)| Point2 {
            x: mm_to_units(x) + shift_x_units,
            y: mm_to_units(y),
        })
        .collect();
    let poly = ExPolygon {
        contour: Polygon { points: pts },
        holes: Vec::new(),
    };
    SliceRegionViewBuilder::new()
        .object_id("obj-1")
        .region_id(FIXTURE_REGION_ID)
        .z(z)
        .add_polygon(poly)
        .build()
}

/// R3 (P105): an extreme-coordinate polygon makes `medial_axis` return
/// `Err(CoordinateOverflow)` inside the module's thin-wall branch, and the
/// module's own `log_warn` reports it as a `Warn`-level message containing:
///   - the token `"medial-axis-failed"`
///   - `"region="` followed by the region id
///   - `"fixture=thin_wall"`
///   - `"CoordinateOverflow"` (the `MedialAxisError` variant, via its `Debug`)
///
/// The config is the `no_spurious_diagnostics_on_happy_path` config: the same
/// polygon without the shift runs the same branch and succeeds there, so the
/// only variable between the two tests is the coordinate magnitude.
#[test]
fn medial_axis_err_produces_warn_log() {
    let inner_w = 0.4_f32;
    let nozzle_d = 0.4_f32;

    // Bound-view baseline (packet 06 5c-prime): contract-required `require_*`
    // reads need the full classic surface; the fixture's own keys override it.
    let config = crate::common::classic_perimeters_baseline()
        .int("wall_loops", 2)
        .float("outer_wall_line_width", inner_w as f64)
        .float("inner_wall_line_width", inner_w as f64)
        .float("nozzle_diameter", nozzle_d as f64)
        .bool("detect_thin_wall", true)
        .build();

    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_shifted_thin_protrusion_region(
        0.2,
        OVERFLOW_SHIFT_X_UNITS,
    )];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    // Install capture before running the module so the module's own log call
    // is what lands in the sink.
    host::test_support::install_log_capture();
    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();
    let messages = host::test_support::take_log_messages();

    let all_medial_axis_failures: Vec<&String> = messages
        .iter()
        .filter(|(_, message)| message.contains("medial-axis-failed"))
        .map(|(_, message)| message)
        .collect();

    let required = [
        "medial-axis-failed",
        &format!("region={FIXTURE_REGION_ID}"),
        "fixture=thin_wall",
        "CoordinateOverflow",
    ];
    let matching: Vec<&String> = messages
        .iter()
        .filter(|(level, message)| {
            *level == LogLevel::Warn && required.iter().all(|token| message.contains(*token))
        })
        .map(|(_, message)| message)
        .collect();

    // `opening_ex(polygons, nozzle_diameter / 3)` miter-limit-squares the
    // square body's four corners, so `clip_polygons(polygons, thick_core,
    // Difference)` returns the 0.22 mm protrusion *plus* a sliver at each
    // corner: five separate `medial_axis` calls. All five coordinates are past
    // `i32::MAX`, so all five fail, and the thin-wall branch logs once per
    // protrusion — not once per region. Pinned rather than bounded: a change in
    // the thin-wall cascade changes this number and must be seen.
    const EXPECTED_THIN_WALL_FAILURES: usize = 5;

    assert_eq!(
        all_medial_axis_failures.len(),
        EXPECTED_THIN_WALL_FAILURES,
        "expected one medial-axis-failed Warn per failing protrusion \
         ({EXPECTED_THIN_WALL_FAILURES}); got {:?}",
        all_medial_axis_failures
    );
    // The 0.22 mm protrusion's own right edge sits at `shift + 1100` units. The
    // assertion above would also pass if only the body's four corner slivers
    // failed, so pin the protrusion's coordinate as one of the failing inputs:
    // this is what makes the test a witness for the thin protrusion and not
    // just for the fixture's corners.
    let protrusion_edge_x = OVERFLOW_SHIFT_X_UNITS + mm_to_units(0.11);
    assert!(
        all_medial_axis_failures
            .iter()
            .any(|message| message.contains(&protrusion_edge_x.to_string())),
        "the thin protrusion's own coordinate ({protrusion_edge_x}) must appear \
         among the failed inputs; captured: {all_medial_axis_failures:?}"
    );
    assert_eq!(
        matching.len(),
        EXPECTED_THIN_WALL_FAILURES,
        "every medial-axis-failed message must be a Warn carrying all of {:?}; \
         captured medial-axis-failed messages (any fixture): {:?}; \
         all captured levels: {:?}",
        required,
        all_medial_axis_failures,
        messages.iter().map(|(level, _)| level).collect::<Vec<_>>()
    );
}

/// R3 (P105) negative gate: `run_perimeters` on valid thin-wall geometry must
/// emit zero `medial-axis-failed` messages.
///
/// The thin protrusion (0.22 mm) produces a valid thin-wall polygon; `medial_axis`
/// succeeds on it.  The log channel must stay clean — no spurious diagnostics.
#[test]
fn no_spurious_diagnostics_on_happy_path() {
    let inner_w = 0.4_f32;
    let nozzle_d = 0.4_f32;

    // Bound-view baseline (packet 06 5c-prime): contract-required `require_*`
    // reads need the full classic surface; the fixture's own keys override it.
    let config = crate::common::classic_perimeters_baseline()
        .int("wall_loops", 2)
        .float("outer_wall_line_width", inner_w as f64)
        .float("inner_wall_line_width", inner_w as f64)
        .float("nozzle_diameter", nozzle_d as f64)
        .bool("detect_thin_wall", true)
        .build();

    let module = ClassicPerimeters::from_config(&config).unwrap();
    let regions = vec![make_thin_protrusion_region(0.2)];
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    // Install capture before running the module.
    host::test_support::install_log_capture();

    module
        .run_perimeters(0, &regions, &paint, &mut output, &config)
        .unwrap();

    let messages = host::test_support::take_log_messages();

    // No `medial-axis-failed` message must appear on a successful run.
    let failures: Vec<_> = messages
        .iter()
        .filter(|(_, m)| m.contains("medial-axis-failed"))
        .collect();

    assert!(
        failures.is_empty(),
        "Expected zero medial-axis-failed diagnostics on valid geometry, got: {:?}",
        failures
    );

    // The module should have produced at least one ThinWall loop (proves the path ran).
    let thin_loops = output
        .wall_loops()
        .iter()
        .filter(|w| w.loop_type == LoopType::ThinWall)
        .count();
    assert!(
        thin_loops > 0,
        "Expected ≥1 ThinWall loop (confirms the thin-wall medial_axis path was exercised), got 0"
    );
}
