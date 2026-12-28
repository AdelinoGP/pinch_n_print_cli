//! Packet 64 AC-8, AC-N1, AC-N2 and AC-N3 for `rectilinear-infill`.
//!
//! The fixture is canonical `split_solid_surface`'s AC domain: the square
//! `[0,20]²` plus a rib `[20,30] × [9.7, 10.3]` (0.6 mm, narrower than
//! `2·s = 0.814`). With `detect_narrow_internal_solid_infill` on, the rib is
//! narrow and filled concentrically; with it off, the rib keeps the rectilinear
//! scan.

use slicer_core::polygon_ops::union_ex;
use slicer_ir::{
    BoundingBox3, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3, Point3WithWidth,
    Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

use rectilinear_infill::RectilinearInfill;

/// Module-local fatal code for a missing `object_bounds` read.
const ERR_OBJECT_BOUNDS_UNAVAILABLE: u32 = 1;
/// One unit on the port's 100 nm grid, in millimetres.
const ONE_UNIT_MM: f64 = 0.0001;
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

/// The AC fixture `T`: the square unioned with the 0.6 mm rib.
fn t_fixture() -> Vec<ExPolygon> {
    union_ex(&[square(), rib()])
}

fn config(detect_narrow: bool) -> slicer_ir::ConfigView {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 45.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.45)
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
    let module = RectilinearInfill::from_config(config).unwrap();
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

/// Distance in mm from `point` to the segment `a`–`b`.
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

/// Whether `point` lies in the swept footprint (round caps on the point width)
/// of some path in `paths`.
fn in_swept_footprint(paths: &[ExtrusionPath3D], point: (f64, f64)) -> bool {
    paths.iter().any(|path| {
        let half = path
            .points
            .iter()
            .map(|p| f64::from(p.width))
            .fold(0.0_f64, f64::max)
            / 2.0;
        if path.points.len() == 1 {
            let p = path.points[0];
            let distance =
                ((point.0 - f64::from(p.x)).powi(2) + (point.1 - f64::from(p.y)).powi(2)).sqrt();
            return distance <= half + FOOTPRINT_TOLERANCE_MM;
        }
        path.points
            .windows(2)
            .any(|pair| segment_distance(point, pair[0], pair[1]) <= half + FOOTPRINT_TOLERANCE_MM)
    })
}

fn internal_paths(output: &InfillOutputBuilder) -> Vec<&ExtrusionPath3D> {
    output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::InternalSolidInfill)
        .collect()
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons
        .iter()
        .map(slicer_core::polygon_ops::expolygon_area)
        .sum::<f64>()
        / (slicer_ir::UNITS_PER_MM * slicer_ir::UNITS_PER_MM)
}

// ── AC-8 coverage ──────────────────────────────────────────────────────────

/// The rib centreline is covered by locked concentric paths, and the square is
/// covered by unlocked scan segments: no area is unclaimed.
#[test]
fn coverage_rib_centreline_locked_and_square_unlocked() {
    let region = region_with_internal(t_fixture());
    let output = run(&region, true);
    let internal = internal_paths(&output);
    let locked: Vec<ExtrusionPath3D> = internal
        .iter()
        .filter(|path| path.order_lock.is_some())
        .map(|path| (*path).clone())
        .collect();
    let unlocked: Vec<ExtrusionPath3D> = internal
        .iter()
        .filter(|path| path.order_lock.is_none())
        .map(|path| (*path).clone())
        .collect();
    assert!(!locked.is_empty(), "the rib must be filled concentrically");
    assert!(!unlocked.is_empty(), "the square must keep scan lines");

    for step in 0..=16 {
        let x = 21.0 + f64::from(step) * 0.5;
        assert!(
            in_swept_footprint(&locked, (x, 10.0)),
            "rib centreline sample ({x}, 10.0) is unclaimed"
        );
    }

    for x in 1..=19 {
        for y in 1..=19 {
            let point = (f64::from(x), f64::from(y));
            assert!(
                in_swept_footprint(&unlocked, point),
                "square sample {point:?} is unclaimed by the normal scan"
            );
        }
    }
}

/// The narrow bucket carries the rib and the bucket is the only narrow carrier:
/// the same polygons the concentric paths were generated over.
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
    assert!(!pushed.is_empty(), "the rib must be published as narrow");
    // The rib is wholly inside the published bucket. The line-based branch's
    // narrow part is larger than the rib alone: at the 45° default the
    // anti-vibration filter removes the square's corner tips too, exactly as
    // canonical `filter_vibrating_extrusions` does.
    let rib_missing = area_mm2(&slicer_core::polygon_ops::difference_ex(
        std::slice::from_ref(&rib()),
        &pushed,
    ));
    assert!(
        rib_missing <= 0.01,
        "the rib must lie inside the narrow bucket, missing {rib_missing} mm²"
    );
}

// ── AC-N1 identity ─────────────────────────────────────────────────────────

/// A plain square has no narrow part, so the key changes nothing.
///
/// The scan direction is pinned axis-aligned (`infill_direction = 0`): at the
/// 45° default canonical `filter_vibrating_extrusions` removes the square's two
/// short corner-tip section runs, so the tips legitimately become narrow. That
/// is the split working, not an empty narrow part.
#[test]
fn identity_key_on_matches_key_off_on_a_plain_square() {
    let region = region_with_internal(vec![square()]);
    // `base_builder` already carries `infill_direction`; rebuild without it so
    // the axis-aligned value is the only one set.
    let axis_config = |detect| {
        ConfigViewBuilder::new()
            .float("sparse_infill_density", 20.0)
            .int("fill_multiline", 1)
            .float("infill_direction", 0.0)
            .float("line_width", 0.45)
            .float("nozzle_diameter", 0.4)
            .float("bridge_line_width", 0.0)
            .float("initial_layer_line_width", 0.0)
            .float("top_surface_line_width", 0.0)
            .float("internal_solid_infill_line_width", 0.45)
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
            .bool("detect_narrow_internal_solid_infill", detect)
            .float("seam_gap", 0.04)
            .build()
    };
    install_bounds();
    let with_key = run_with(&region, &axis_config(true));
    let without_key = run_with(&region, &axis_config(false));
    assert!(
        with_key.narrow_internal_solid_fill().is_empty(),
        "an axis-aligned scan of a square has no narrow part"
    );
    assert_eq!(with_key.solid_paths(), without_key.solid_paths());
}

/// Depth-0 top/bottom surfaces are never split (canonical `group_fills`'
/// `surface_type != stInternalSolid` guard), so the key changes nothing there.
#[test]
fn identity_key_on_matches_key_off_for_exposed_shells_only() {
    let mut region = SliceRegionViewBuilder::new()
        .object_id("object")
        .region_id(0)
        .effective_layer_height(0.2)
        .z(1.0)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![rect(0.0, 0.0, 1.0, 10.0)])
        .bottom_shell_index(Some(0))
        .bottom_solid_fill(vec![rect(0.0, 10.0, 1.0, 20.0)])
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ]);
    let with_key = run(&region, true);
    let without_key = run(&region, false);
    assert_eq!(with_key.solid_paths(), without_key.solid_paths());
    assert!(with_key.narrow_internal_solid_fill().is_empty());
}

/// The key is a real gate: off, the rib keeps scan lines and no polygon is
/// published.
#[test]
fn identity_key_off_leaves_the_rib_scanned() {
    let region = region_with_internal(t_fixture());
    let output = run(&region, false);
    assert!(
        output.narrow_internal_solid_fill().is_empty(),
        "the key is off, so nothing may be published"
    );
    assert!(
        output
            .solid_paths()
            .iter()
            .all(|path| path.order_lock.is_none()),
        "no path may be order-locked when the split is off"
    );
    let rib_scanned = output.solid_paths().iter().any(|path| {
        path.points
            .iter()
            .any(|p| p.x >= 20.0 && (9.7..=10.3).contains(&p.y))
    });
    assert!(
        rib_scanned,
        "the rib must carry scan segments with the key off"
    );
}

// ── AC-N2 fatal value contract ─────────────────────────────────────────────

fn base_builder() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 45.0)
        .float("line_width", 0.45)
        .float("nozzle_diameter", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("top_surface_line_width", 0.0)
        .float("internal_solid_infill_line_width", 0.45)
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
}

fn config_with_seam_gap(value: slicer_ir::ConfigValue) -> slicer_ir::ConfigView {
    let builder = base_builder().bool("detect_narrow_internal_solid_infill", true);
    match value {
        slicer_ir::ConfigValue::Float(value) => builder.float("seam_gap", value),
        slicer_ir::ConfigValue::FloatOrPercent { value, is_percent } => {
            builder.float_or_percent("seam_gap", value, is_percent)
        }
        slicer_ir::ConfigValue::String(value) => builder.string("seam_gap", value),
        other => panic!("unsupported seam_gap fixture: {other:?}"),
    }
    .build()
}

/// A percent `seam_gap` is fatal and names the key; absolute spellings pass.
#[test]
fn fatal_percent_seam_gap_is_rejected() {
    for spelling in [
        slicer_ir::ConfigValue::FloatOrPercent {
            value: 10.0,
            is_percent: true,
        },
        slicer_ir::ConfigValue::String("10%".to_string()),
    ] {
        let config = config_with_seam_gap(spelling.clone());
        let error = match RectilinearInfill::from_config(&config) {
            Ok(_) => panic!("a percent seam_gap must fail fatally: {spelling:?}"),
            Err(error) => error,
        };
        assert!(error.fatal, "the error must be fatal for {spelling:?}");
        assert!(
            error.message.contains("seam_gap"),
            "the error must name seam_gap, got {}",
            error.message
        );
    }
    for accepted in [
        slicer_ir::ConfigValue::Float(0.04),
        slicer_ir::ConfigValue::String("0.04".to_string()),
    ] {
        let config = config_with_seam_gap(accepted.clone());
        assert!(
            RectilinearInfill::from_config(&config).is_ok(),
            "absolute seam_gap spelling {accepted:?} must be accepted"
        );
    }
}

/// A non-bool `detect_narrow_internal_solid_infill` is fatal and names the key,
/// both from the module config and from the region view.
#[test]
fn fatal_int_detect_key_is_rejected() {
    let module_config = base_builder()
        .int("detect_narrow_internal_solid_infill", 1)
        .float("seam_gap", 0.04)
        .build();
    let error = match RectilinearInfill::from_config(&module_config) {
        Ok(_) => panic!("a non-bool detect key must fail fatally"),
        Err(error) => error,
    };
    assert!(error.fatal);
    assert!(
        error
            .message
            .contains("detect_narrow_internal_solid_infill"),
        "the error must name the key, got {}",
        error.message
    );

    // Region-scoped: the module config is valid and the region view is not.
    install_bounds();
    let region_config = base_builder()
        .int("detect_narrow_internal_solid_infill", 1)
        .float("seam_gap", 0.04)
        .build();
    let mut region = region_with_internal(t_fixture());
    region.set_config(region_config);
    let valid = config(true);
    let module = RectilinearInfill::from_config(&valid).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    let error = match module.run_infill(
        0,
        std::slice::from_ref(&region),
        &paint,
        &mut output,
        &valid,
    ) {
        Ok(()) => panic!("a non-bool region-scoped detect key must fail fatally"),
        Err(error) => error,
    };
    assert!(error.fatal);
    assert!(error
        .message
        .contains("detect_narrow_internal_solid_infill"));
}

// ── AC-N3 fatal seam origin ────────────────────────────────────────────────

/// With no `object_bounds` the narrow branch is fatal and emits nothing; the
/// control with bounds succeeds, so the arm fails for the missing read.
#[test]
fn object_bounds_missing_is_fatal() {
    MockHost::new().install();
    let region = region_with_internal(t_fixture());
    let module = RectilinearInfill::from_config(&config(true)).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = PaintRegionLayerView::new(0);
    let error = module
        .run_infill(
            0,
            std::slice::from_ref(&region),
            &paint,
            &mut output,
            &config(true),
        )
        .expect_err("a missing object_bounds must be fatal");
    assert!(error.fatal);
    assert_eq!(error.code, ERR_OBJECT_BOUNDS_UNAVAILABLE);
    assert!(
        error.message.contains("object_bounds"),
        "the error must name object_bounds, got {}",
        error.message
    );
    assert!(output.solid_paths().is_empty());
    assert!(output.narrow_internal_solid_fill().is_empty());

    let control = run(&region, true);
    assert!(
        !control.narrow_internal_solid_fill().is_empty(),
        "the same fixture with bounds must succeed"
    );
    let _ = ONE_UNIT_MM;
}
