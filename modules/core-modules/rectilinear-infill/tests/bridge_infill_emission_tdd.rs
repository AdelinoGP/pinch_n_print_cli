//! TDD tests for packet 36: Bridge Infill Emission (Orca Parity).
//!
//! AC-5: When `SliceRegionView.bridge_areas` is non-empty and
//! `bridge_orientation_deg` is set, the rectilinear-infill module must emit
//! `InfillIR` paths with `role == ExtrusionRole::BridgeInfill` and direction
//! within ±1° of `bridge_orientation_deg`.
//!
//! Coordinate system: 1 unit = 100 nm (10⁻⁴ mm) per docs/08_coordinate_system.md.

use std::collections::HashMap;

use slicer_core::flow::bridging_flow;
use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, Point2, Polygon};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::prelude::LayerModule;
use slicer_sdk::test_prelude::*;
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
fn baseline_config_unseeded() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
        .float("sparse_infill_density", 20.0)
        .int("fill_multiline", 1)
        .float("infill_direction", 45.0)
        .float("line_width", 0.45)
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

/// Seed the newly declared required nozzle for every existing bound-view
/// fixture. The unseeded wrapper remains available for the fatal-missing-read
/// regression below.
fn baseline_config() -> ConfigViewBuilder {
    baseline_config_unseeded().float("nozzle_diameter", 0.4)
}

/// Create a region with bridge areas and orientation set.
fn make_bridge_region(bridge_orientation_deg: f32) -> SliceRegionView {
    let s = square_polygon(5.0, 5.0, 10.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(s.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .is_bridge(true)
        .bridge_areas(vec![s])
        .bridge_orientation_deg(bridge_orientation_deg)
        .build();
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);
    region
}

/// Add the four rectilinear held claims to a region built inline.
fn with_rectilinear_claims(mut region: SliceRegionView) -> SliceRegionView {
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
    ]);
    region
}

/// Compute the direction angle (degrees, 0-360) of a path from its first two points.
fn path_direction_deg(path: &slicer_ir::ExtrusionPath3D) -> f32 {
    assert!(
        path.points.len() >= 2,
        "path must have at least 2 points to compute direction"
    );
    let p1 = &path.points[0];
    let p2 = &path.points[1];
    let dx = p2.x - p1.x;
    let dy = p2.y - p1.y;
    let angle = dy.atan2(dx).to_degrees();
    // Normalize to [0, 360)
    if angle < 0.0 {
        angle + 360.0
    } else {
        angle
    }
}

/// Returns the smallest angular difference between `actual` and `expected` in degrees.
/// Accounts for wrap-around at 0/360.
fn angle_diff_deg(actual: f32, expected: f32) -> f32 {
    let mut diff = (actual - expected).abs();
    if diff > 180.0 {
        diff = 360.0 - diff;
    }
    diff
}

/// Helper: create a rectangular ExPolygon in mm-unit coordinates.
fn rect_expoly_mm(x0: i32, y0: i32, x1: i32, y1: i32) -> slicer_ir::ExPolygon {
    let u = slicer_ir::mm_to_units;
    let contour = Polygon {
        points: vec![
            Point2 {
                x: u(x0 as f32),
                y: u(y0 as f32),
            },
            Point2 {
                x: u(x1 as f32),
                y: u(y0 as f32),
            },
            Point2 {
                x: u(x1 as f32),
                y: u(y1 as f32),
            },
            Point2 {
                x: u(x0 as f32),
                y: u(y1 as f32),
            },
        ],
    };
    slicer_ir::ExPolygon {
        contour,
        holes: vec![],
    }
}

/// AC-5: bridge_areas_emit_bridge_infill_at_oriented_angle
///
/// A `SliceRegionView` with non-empty `bridge_areas` and a known
/// `bridge_orientation_deg`. When rectilinear-infill runs, the emitted
/// `InfillIR` must contain at least one path with:
///   - `role == ExtrusionRole::BridgeInfill`
///   - direction within ±1° of `bridge_orientation_deg`
#[test]
fn bridge_areas_emit_bridge_infill_at_oriented_angle() {
    let bridge_angle = 45.0_f32;
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_bridge_region(bridge_angle);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let all_paths: Vec<_> = output
        .sparse_paths()
        .iter()
        .chain(output.solid_paths().iter())
        .cloned()
        .collect();

    // Must have at least one BridgeInfill path
    let bridge_paths: Vec<_> = all_paths
        .iter()
        .filter(|p| p.role == ExtrusionRole::BridgeInfill && p.points.len() >= 2)
        .collect();

    assert!(
        !bridge_paths.is_empty(),
        "expected at least one BridgeInfill path, got none. All paths: {:?}",
        all_paths
    );

    // At least one BridgeInfill path must be within ±1° of bridge_angle
    let any_within_tolerance = bridge_paths.iter().any(|p| {
        let dir = path_direction_deg(p);
        angle_diff_deg(dir, bridge_angle) <= 1.0
    });

    assert!(
        any_within_tolerance,
        "expected at least one BridgeInfill path within ±1° of {}°, \
         but none matched. Bridge paths: {:?}",
        bridge_angle, bridge_paths
    );
}

/// Canonical `Fill::make_fills` uses bridge flow and full density for a bridge
/// surface; it must not reuse sparse infill's density or line width.
#[test]
fn bridge_fill_uses_bridge_width_and_full_density() {
    let config = baseline_config()
        .float("line_width", 0.4)
        .float("bridge_line_width", 0.8)
        .float("bridge_flow", 0.7)
        .float("bridge_speed", 25.0)
        .build();
    let bridge = rect_expoly_mm(0, 0, 10, 10);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(bridge.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .is_bridge(true)
        .bridge_areas(vec![bridge])
        .bridge_orientation_deg(0.0)
        .build();
    region.set_held_claims(vec!["claim:bridge-fill".into()]);

    let module = RectilinearInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let bridge_paths: Vec<_> = output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::BridgeInfill)
        .collect();
    assert!(
        bridge_paths.len() > 6,
        "bridge fill must use full density, got only {} paths",
        bridge_paths.len()
    );
    assert!(
        bridge_paths
            .iter()
            .flat_map(|path| path.points.iter())
            .all(|point| (point.width - 0.8).abs() < 1e-5),
        "bridge fill must use bridge_line_width rather than sparse line_width"
    );
    assert!(
        bridge_paths
            .iter()
            .all(|path| (path.speed_factor - 1.0).abs() < 1e-5),
        "bridge fill must use bridge_speed rather than sparse_infill_speed"
    );
    assert!(
        bridge_paths
            .iter()
            .flat_map(|path| path.points.iter())
            .all(|point| (point.flow_factor - 0.7).abs() < 1e-5),
        "thin bridge fill must use bridge_flow"
    );
}

/// Internal bridge surfaces use the distinct Orca role and their own
/// density, flow, and speed settings while retaining the bridge claim.
#[test]
fn internal_bridge_uses_internal_role_settings() {
    let config = baseline_config()
        .float("line_width", 0.4)
        .float("bridge_line_width", 0.4)
        .float("bridge_speed", 25.0)
        .float_or_percent("internal_bridge_speed", 37.5, false)
        .float("internal_bridge_density", 0.5)
        .float("internal_bridge_flow", 0.8)
        .bool("thick_internal_bridges", false)
        .build();
    let bridge = rect_expoly_mm(0, 0, 10, 10);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(bridge.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .is_bridge(true)
        .internal_bridge_areas(vec![bridge.clone()])
        .bridge_areas(vec![bridge])
        .bridge_orientation_deg(0.0)
        .build();
    region.set_held_claims(vec!["claim:bridge-fill".into()]);

    let module = RectilinearInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.solid_paths();
    assert!(!paths.is_empty());
    assert!(paths.iter().all(|path| {
        path.role == ExtrusionRole::InternalBridgeInfill
            && (path.speed_factor - 1.0).abs() < 1e-5
            && path
                .points
                .iter()
                .all(|point| (point.flow_factor - 0.8).abs() < 1e-5)
    }));
    assert!(
        paths.len() < 30,
        "50% internal density should space bridge lines, got {}",
        paths.len()
    );
}

/// AC-8: straddling_expoly_partitioned_via_set_difference
///
/// infill_areas = [0,0]–[20,20], bridge_areas = [5,5]–[15,15].
/// BridgeInfill paths must lie inside [5,5]–[15,15]; SparseInfill paths
/// must lie inside [0,0]–[20,20] \ [5,5]–[15,15]; no overlap between roles.
#[test]
fn straddling_expoly_partitioned_via_set_difference() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();

    let outer = rect_expoly_mm(0, 0, 20, 20);
    let bridge = rect_expoly_mm(5, 5, 15, 15);

    let region = with_rectilinear_claims(
        SliceRegionViewBuilder::new()
            .object_id("test_object")
            .region_id(0)
            .add_infill_area(outer)
            .effective_layer_height(0.2)
            .z(1.0)
            .has_nonplanar(false)
            .is_bridge(true)
            .bridge_areas(vec![bridge])
            .bridge_orientation_deg(0.0)
            .build(),
    );

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let all_paths: Vec<_> = output
        .sparse_paths()
        .iter()
        .chain(output.solid_paths().iter())
        .cloned()
        .collect();

    let bridge_paths: Vec<_> = all_paths
        .iter()
        .filter(|p| p.role == ExtrusionRole::BridgeInfill)
        .collect();
    let sparse_paths: Vec<_> = all_paths
        .iter()
        .filter(|p| p.role == ExtrusionRole::SparseInfill)
        .collect();

    // Tolerance: 0.5 mm
    let tol = 0.5_f32;

    // All BridgeInfill midpoints must lie inside [5,5]–[15,15] ± tol
    for p in &bridge_paths {
        for seg in p.points.windows(2) {
            let mx = (seg[0].x + seg[1].x) / 2.0;
            let my = (seg[0].y + seg[1].y) / 2.0;
            assert!(
                mx >= 5.0 - tol && mx <= 15.0 + tol && my >= 5.0 - tol && my <= 15.0 + tol,
                "AC-8: BridgeInfill midpoint ({mx:.2},{my:.2}) outside [5,5]–[15,15] ± {tol}"
            );
        }
    }

    // All SparseInfill midpoints must lie inside [0,0]–[20,20] but outside [5,5]–[15,15] ± tol
    for p in &sparse_paths {
        for seg in p.points.windows(2) {
            let mx = (seg[0].x + seg[1].x) / 2.0;
            let my = (seg[0].y + seg[1].y) / 2.0;
            assert!(
                mx >= 0.0 - tol && mx <= 20.0 + tol && my >= 0.0 - tol && my <= 20.0 + tol,
                "AC-8: SparseInfill midpoint ({mx:.2},{my:.2}) outside [0,0]–[20,20] ± {tol}"
            );
            let in_bridge_zone =
                mx >= 5.0 - tol && mx <= 15.0 + tol && my >= 5.0 - tol && my <= 15.0 + tol;
            assert!(
                !in_bridge_zone,
                "AC-8: SparseInfill midpoint ({mx:.2},{my:.2}) overlaps bridge zone [5,5]–[15,15]"
            );
        }
    }
}

/// AC-9: bridge_paths_use_bridge_orientation_not_sparse_alternation
///
/// layer_index=1 would alternate sparse to 90°. bridge_orientation_deg=37°.
/// Every BridgeInfill path must be within ±1° of 37°, not 0° or 90°.
#[test]
fn bridge_paths_use_bridge_orientation_not_sparse_alternation() {
    let bridge_angle = 37.0_f32;
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();

    let outer = rect_expoly_mm(0, 0, 20, 20);
    let bridge_rect = rect_expoly_mm(2, 2, 18, 18);

    let region = with_rectilinear_claims(
        SliceRegionViewBuilder::new()
            .object_id("test_object")
            .region_id(0)
            .add_infill_area(outer)
            .effective_layer_height(0.2)
            .z(1.0)
            .has_nonplanar(false)
            .is_bridge(true)
            .bridge_areas(vec![bridge_rect])
            .bridge_orientation_deg(bridge_angle)
            .build(),
    );

    let mut output = InfillOutputBuilder::new();
    // layer_index=1 → sparse alternation would be 90°
    module
        .run_infill(1, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let all_paths: Vec<_> = output
        .sparse_paths()
        .iter()
        .chain(output.solid_paths().iter())
        .cloned()
        .collect();

    let bridge_paths: Vec<_> = all_paths
        .iter()
        .filter(|p| p.role == ExtrusionRole::BridgeInfill && p.points.len() >= 2)
        .collect();

    assert!(
        !bridge_paths.is_empty(),
        "AC-9: expected at least one BridgeInfill path, got none"
    );

    for p in &bridge_paths {
        let dir = path_direction_deg(p);
        assert!(
            angle_diff_deg(dir, bridge_angle) <= 1.0,
            "AC-9: BridgeInfill path direction {dir:.1}° is not within ±1° of {bridge_angle}°"
        );
        assert!(
            angle_diff_deg(dir, 0.0) > 1.0 || angle_diff_deg(dir, bridge_angle) <= 1.0,
            "AC-9: BridgeInfill path at sparse-alternation angle 0°"
        );
        assert!(
            angle_diff_deg(dir, 90.0) > 1.0,
            "AC-9: BridgeInfill path at sparse-alternation angle 90°"
        );
    }
}

/// NEG-2: empty_bridge_areas_emits_no_bridge_infill_even_when_is_bridge_true
///
/// is_bridge=true but bridge_areas is empty. Module must emit zero BridgeInfill paths.
#[test]
fn empty_bridge_areas_emits_no_bridge_infill_even_when_is_bridge_true() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();

    let region = with_rectilinear_claims(
        SliceRegionViewBuilder::new()
            .object_id("test_object")
            .region_id(0)
            .add_infill_area(rect_expoly_mm(0, 0, 20, 20))
            .effective_layer_height(0.2)
            .z(1.0)
            .has_nonplanar(false)
            .is_bridge(true)
            // bridge_areas intentionally left empty
            .build(),
    );

    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let all_paths: Vec<_> = output
        .sparse_paths()
        .iter()
        .chain(output.solid_paths().iter())
        .cloned()
        .collect();

    let bridge_count = all_paths
        .iter()
        .filter(|p| p.role == ExtrusionRole::BridgeInfill)
        .count();

    assert_eq!(
        bridge_count, 0,
        "NEG-2: expected zero BridgeInfill paths when bridge_areas is empty, got {bridge_count}"
    );
}

/// Run the module over a single 10×10 mm bridge region and return the bridge
/// paths it emitted, using the caller's config.
///
/// `internal` makes the region's bridge polygon a member of
/// `internal_bridge_areas`, which is what steers `internal_bridge_density` /
/// `thick_internal_bridges` against their external twins inside `run_infill`.
fn bridge_paths_for(config: &ConfigView, internal: bool) -> Vec<slicer_ir::ExtrusionPath3D> {
    let bridge = rect_expoly_mm(0, 0, 10, 10);
    let internal_areas = if internal {
        vec![bridge.clone()]
    } else {
        Vec::new()
    };
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(bridge.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .is_bridge(true)
        .bridge_areas(vec![bridge])
        .internal_bridge_areas(internal_areas)
        .bridge_orientation_deg(0.0)
        .build();
    region.set_held_claims(vec!["claim:bridge-fill".into()]);

    let module = RectilinearInfill::from_config(config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, config)
        .unwrap();

    let role = if internal {
        ExtrusionRole::InternalBridgeInfill
    } else {
        ExtrusionRole::BridgeInfill
    };
    output
        .solid_paths()
        .iter()
        .filter(|path| path.role == role)
        .cloned()
        .collect()
}

/// Canonical `Fill::make_fills` overrides an external bridge's fill density
/// with `bridge_density` (`params.density = bridge_density.get_abs_value(1.0)`),
/// and the filler divides line spacing by that density. Halving the key must
/// therefore roughly halve the number of external bridge lines.
#[test]
fn bridge_density_spaces_external_bridge_lines() {
    let full = baseline_config()
        .float("line_width", 0.4)
        .float("bridge_line_width", 0.4)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("bridge_density", 1.0)
        .build();
    let half = baseline_config()
        .float("line_width", 0.4)
        .float("bridge_line_width", 0.4)
        .float("bridge_flow", 1.0)
        .bool("thick_bridges", false)
        .float("bridge_density", 0.5)
        .build();

    let full_paths = bridge_paths_for(&full, false).len();
    let half_paths = bridge_paths_for(&half, false).len();

    assert!(
        full_paths > 4,
        "100% bridge density must emit a solid bridge, got {full_paths} paths"
    );
    let ratio = half_paths as f32 / full_paths as f32;
    assert!(
        (0.4..=0.65).contains(&ratio),
        "50% bridge_density must roughly halve the bridge line count: \
         {half_paths} of {full_paths} (ratio {ratio})"
    );
}

/// Canonical `Fill::make_fills` picks the bridging flow for an internal bridge
/// from `thick_internal_bridges` (`is_thick_bridge` → `layerm.bridging_flow`),
/// so the key changes bridge line *spacing*: the thick path uses the round
/// thread's diameter plus `BRIDGE_EXTRA_SPACING`, the thin path uses the
/// flattened extrusion's spacing, which is narrower. Fewer lines must therefore
/// be emitted with the key on than with it off, at identical density.
#[test]
fn thick_internal_bridges_widens_internal_bridge_spacing() {
    let make = |thick: bool| {
        baseline_config()
            .float("line_width", 0.4)
            .float("bridge_line_width", 0.4)
            .float("internal_bridge_flow", 1.0)
            .float("internal_bridge_density", 1.0)
            .bool("thick_internal_bridges", thick)
            .build()
    };

    let thick_paths = bridge_paths_for(&make(true), true).len();
    let thin_paths = bridge_paths_for(&make(false), true).len();

    assert!(
        thin_paths > 0 && thick_paths > 0,
        "both settings must still fill the bridge: thick {thick_paths}, thin {thin_paths}"
    );
    assert!(
        thick_paths < thin_paths,
        "thick_internal_bridges must widen bridge spacing (fewer lines): \
         thick {thick_paths} vs thin {thin_paths}"
    );
}

/// Line direction of a path folded into `[0, 180)`, from its first segment.
fn line_direction_mod180(path: &slicer_ir::ExtrusionPath3D) -> f32 {
    path_direction_deg(path).rem_euclid(180.0)
}

/// Smallest difference between two undirected line directions (degrees).
fn line_diff_mod180(actual: f32, expected: f32) -> f32 {
    let diff = (actual - expected).rem_euclid(180.0);
    diff.min(180.0 - diff)
}

/// Every internal-bridge polygon is filled at its own host-authored angle
/// (`internal_bridge_angles_deg[i]`, canonical per-surface `bridge_angle`);
/// external bridges keep the region's `bridge_orientation_deg`. With no
/// per-polygon angles the internal polygons fall back to
/// `bridge_orientation_deg`.
#[test]
fn internal_bridge_areas_emit_at_their_own_angle() {
    let external = rect_expoly_mm(0, 0, 10, 10);
    let first = rect_expoly_mm(20, 0, 30, 10);
    let second = rect_expoly_mm(40, 0, 50, 10);
    let region_with = |angles: Vec<f32>| {
        with_rectilinear_claims(
            SliceRegionViewBuilder::new()
                .object_id("test_object")
                .region_id(0)
                .add_infill_area(rect_expoly_mm(0, 0, 50, 10))
                .effective_layer_height(0.2)
                .z(1.0)
                .is_bridge(true)
                .bridge_areas(vec![external.clone(), first.clone(), second.clone()])
                .internal_bridge_areas(vec![first.clone(), second.clone()])
                .internal_bridge_angles_deg(angles)
                .bridge_orientation_deg(0.0)
                .build(),
        )
    };
    let emit = |region: SliceRegionView| {
        let config = baseline_config().build();
        let module = RectilinearInfill::from_config(&config).unwrap();
        let mut output = InfillOutputBuilder::new();
        module
            .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
            .unwrap();
        output.solid_paths().to_vec()
    };
    // Directions of the bridge paths whose first point lies in [x0, x1] mm.
    let directions = |paths: &[slicer_ir::ExtrusionPath3D], role: ExtrusionRole, x0, x1| {
        paths
            .iter()
            .filter(|path| path.role == role && path.points.len() >= 2)
            .filter(|path| (x0..=x1).contains(&path.points[0].x))
            .map(line_direction_mod180)
            .collect::<Vec<f32>>()
    };

    let paths = emit(region_with(vec![60.0, 120.0]));
    for (label, role, x0, x1, expected) in [
        ("external", ExtrusionRole::BridgeInfill, -0.1, 10.1, 0.0),
        (
            "first internal",
            ExtrusionRole::InternalBridgeInfill,
            19.9,
            30.1,
            60.0,
        ),
        (
            "second internal",
            ExtrusionRole::InternalBridgeInfill,
            39.9,
            50.1,
            120.0,
        ),
    ] {
        let found = directions(&paths, role, x0, x1);
        assert!(!found.is_empty(), "{label} bridge polygon emitted no paths");
        assert!(
            found
                .iter()
                .all(|dir| line_diff_mod180(*dir, expected) <= 1.0),
            "{label} bridge must run at {expected} deg, got {found:?}"
        );
    }

    let fallback = emit(region_with(Vec::new()));
    let found = directions(&fallback, ExtrusionRole::InternalBridgeInfill, 19.9, 50.1);
    assert!(
        !found.is_empty(),
        "fallback internal bridges emitted no paths"
    );
    assert!(
        found.iter().all(|dir| line_diff_mod180(*dir, 0.0) <= 1.0),
        "without per-polygon angles internal bridges use bridge_orientation_deg, got {found:?}"
    );
}

/// Run one rectilinear region through the module's own native entry point.
fn run_region(config: &ConfigView, region: &SliceRegionView) -> InfillOutputBuilder {
    let module = RectilinearInfill::from_config(config).expect("rectilinear config is valid");
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(
            0,
            std::slice::from_ref(region),
            &empty_paint_view(),
            &mut output,
            config,
        )
        .expect("rectilinear emission succeeds");
    output
}

/// Top-solid emission is the rectilinear path that consumes the initial-layer
/// width; sparse emission deliberately does not.
fn top_region() -> SliceRegionView {
    let square = rect_expoly_mm(0, 0, 10, 10);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(square.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .top_shell_index(Some(0))
        .top_solid_fill(vec![square])
        .build();
    region.set_held_claims(vec!["claim:top-fill".into()]);
    region
}

/// An unset-width thick internal bridge exposes the region nozzle as the
/// round-thread base while retaining the global 0.4 mm emitted bead width.
fn internal_bridge_region(nozzle: f32) -> SliceRegionView {
    let bridge = rect_expoly_mm(0, 0, 10, 10);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(bridge.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .is_bridge(true)
        .bridge_areas(vec![bridge.clone()])
        .internal_bridge_areas(vec![bridge])
        .bridge_orientation_deg(0.0)
        .build();
    region.set_held_claims(vec!["claim:bridge-fill".into()]);
    region.set_config(ConfigView::from_map(HashMap::from([(
        "nozzle_diameter".to_string(),
        ConfigValue::Float(f64::from(nozzle)),
    )])));
    region
}

/// Stable fingerprint of the complete solid-path debug representation. The
/// expected value is captured from the pre-MX-023 production path, making the
/// 0.4 control a byte-for-byte compatibility check rather than a new oracle.
fn solid_fingerprint(output: &InfillOutputBuilder) -> (usize, u64) {
    let debug = format!("{:?}", output.solid_paths());
    let hash = debug
        .as_bytes()
        .iter()
        .fold(0xcbf29ce484222325_u64, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3)
        });
    (debug.len(), hash)
}

/// Packet 05 (MX-023): the declared global nozzle is the base for both
/// float-or-percent width reads. Initial-layer percent is observed through
/// top-solid emission and bridge percent through bridge emission; sparse
/// emission cannot observe the initial-layer key in this module.
#[test]
fn declared_nozzle_drives_initial_and_bridge_absolute_widths() {
    let initial_config = baseline_config()
        .float("line_width", 0.4)
        .float("nozzle_diameter", 0.6)
        .float_or_percent("initial_layer_line_width", 150.0, true)
        .build();
    let initial = run_region(&initial_config, &top_region());
    let initial_paths = initial.solid_paths();
    assert!(!initial_paths.is_empty());
    // Resolved initial width 0.9 mm at h=0.2 -> canonical flow spacing
    // 0.9 - 0.2*(1 - PI/4) = 0.857080 mm -> 8571 units. The 45-degree scan
    // spans a 10*sqrt(2) mm rotated bbox (141421 units):
    // adjust_solid_spacing(141421, 8571) -> intervals=141420/8571=16,
    // spacing=141420/16=8838 units (0.8838 mm); emitted flow width =
    // 0.8838 + 0.042920 = 0.926720 mm.
    let expected_initial_width = 0.8838_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    for path in initial_paths {
        assert_eq!(path.role, ExtrusionRole::TopSolidInfill);
        for point in &path.points {
            assert!(
                (point.width - expected_initial_width).abs() < 1e-4,
                "initial_layer_line_width=150% at nozzle 0.6 must emit the flow width of the \
                 adjusted solid spacing ({expected_initial_width} mm), got {}",
                point.width
            );
        }
    }

    let bridge_config = baseline_config()
        .float("line_width", 0.4)
        .float("nozzle_diameter", 0.6)
        .float_or_percent("bridge_line_width", 150.0, true)
        .bool("thick_bridges", false)
        .build();
    let bridge_paths = bridge_paths_for(&bridge_config, false);
    assert!(!bridge_paths.is_empty());
    for path in &bridge_paths {
        assert_eq!(path.role, ExtrusionRole::BridgeInfill);
        for point in &path.points {
            assert!(
                (point.width - 0.9).abs() < 1e-4,
                "bridge_line_width=150% at nozzle 0.6 must emit 0.9 mm, got {}",
                point.width
            );
        }
    }
}

/// Packet 05 (MX-023): two region configs representing extruders [0.4, 0.6]
/// must discriminate through the exact per-region get_float read. Unset-width
/// thick internal bridges expose that nozzle as the canonical thread base.
#[test]
fn per_region_nozzle_discriminates_mixed_extruders() {
    let config = baseline_config()
        .float("line_width", 0.4)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("internal_bridge_density", 1.0)
        .float("internal_bridge_flow", 1.0)
        .bool("thick_internal_bridges", true)
        .build();
    let mut outputs = Vec::new();
    for nozzle in [0.4_f32, 0.6_f32] {
        let output = run_region(&config, &internal_bridge_region(nozzle));
        let paths: Vec<_> = output
            .solid_paths()
            .iter()
            .filter(|path| path.role == ExtrusionRole::InternalBridgeInfill)
            .cloned()
            .collect();
        assert!(!paths.is_empty(), "nozzle {nozzle} emitted no bridge paths");
        let expected_flow = std::f32::consts::PI * nozzle * nozzle / (4.0 * 0.4 * 0.2);
        for path in &paths {
            for point in &path.points {
                assert!(
                    (point.width - 0.4).abs() < 1e-4,
                    "unset bridge width must retain the 0.4 mm bead, got {}",
                    point.width
                );
                assert!(
                    (point.flow_factor - expected_flow).abs() < 1e-3,
                    "region nozzle {nozzle} must drive thread flow {expected_flow}, got {}",
                    point.flow_factor
                );
            }
        }
        outputs.push(paths);
    }
    assert_ne!(
        outputs[0], outputs[1],
        "mixed extruders [0.4, 0.6] must not collapse to one literal-nozzle output"
    );
}

/// Packet 05 (MX-023): Int is a valid float spelling for the declared nozzle
/// and must feed the same absolute-width base as Float.
#[test]
fn int_nozzle_spelling_drives_initial_percent_width() {
    let config = baseline_config()
        .float("line_width", 0.4)
        .int("nozzle_diameter", 1)
        .float_or_percent("initial_layer_line_width", 50.0, true)
        .build();
    let output = run_region(&config, &top_region());
    let paths = output.solid_paths();
    assert!(!paths.is_empty());
    // Resolved initial width 0.5 mm at h=0.2 -> flow spacing 0.457080 mm ->
    // 4571 units. On the 141421-unit rotated diagonal bbox:
    // adjust_solid_spacing(141421, 4571) -> intervals=141420/4571=30,
    // spacing=141420/30=4714 units (0.4714 mm); emitted flow width =
    // 0.4714 + 0.042920 = 0.514320 mm.
    let expected_width = 0.4714_f32 + 0.2_f32 * (1.0 - std::f32::consts::FRAC_PI_4);
    for path in paths {
        assert_eq!(path.role, ExtrusionRole::TopSolidInfill);
        for point in &path.points {
            assert!(
                (point.width - expected_width).abs() < 1e-4,
                "Int nozzle 1 at 50% must emit the flow width of the adjusted solid spacing \
                 ({expected_width} mm), got {}",
                point.width
            );
        }
    }
}

/// Packet 05 (MX-023): a bound view without the newly declared required nozzle
/// is a config defect, not permission to revive the old 0.4 literal.
#[test]
fn missing_nozzle_is_rejected() {
    let config = baseline_config_unseeded().build();
    let error = RectilinearInfill::from_config(&config)
        .err()
        .expect("missing declared nozzle_diameter must be fatal");
    assert!(error.fatal, "missing nozzle must be a fatal config error");
}

/// Packet 05 (MX-023): the 0.4 nozzle control pins the complete solid-path
/// output for the initial-layer percent width path. The expected fingerprint
/// was re-captured after packet 63's canonical solid flow-width coupling
/// (`width = adjusted_spacing + h*(1 - PI/4)`) changed the emitted rows.
#[test]
fn nozzle_04_control_matches_pre_fix_fingerprint() {
    let config = baseline_config()
        .float("line_width", 0.4)
        .float("nozzle_diameter", 0.4)
        .float_or_percent("initial_layer_line_width", 150.0, true)
        .build();
    let output = run_region(&config, &top_region());
    assert!(!output.solid_paths().is_empty());
    let fingerprint = solid_fingerprint(&output);
    eprintln!("P05-MX023-0.4-CONTROL fingerprint={fingerprint:?}");
    assert_eq!(
        fingerprint,
        (10_544, 15_235_863_533_334_467_638),
        "the 0.4 nozzle control moved from the canonical solid-width output"
    );
}

/// Canonical `FillRectilinear::fill_surface_by_lines` starts full-infill scan
/// lines at `bbox.min + spacing/2` (bridges run at 100% density), not on the
/// polygon boundary; a boundary row is discarded by the linker's overlap clip
/// and leaves the bridge fill short of the inner wall.
#[test]
fn bridge_scan_rows_start_half_spacing_inside_the_polygon_boundary() {
    let config = baseline_config()
        .float("line_width", 0.45)
        .float("bridge_line_width", 0.45)
        .build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_bridge_region(0.0);
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();
    let bridge_paths: Vec<_> = output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::BridgeInfill)
        .collect();
    assert!(bridge_paths.len() >= 20, "bridge fixture must emit rows");
    let spacing_mm = slicer_core::flow::line_width_to_spacing(0.45, 0.2).unwrap();
    let spacing_units = slicer_ir::mm_to_units(spacing_mm);
    let mut rows: Vec<i64> = Vec::new();
    for path in &bridge_paths {
        assert!(path.points.len() >= 2);
        for window in path.points.windows(2) {
            assert!(
                (window[0].y - window[1].y).abs() < 1e-4,
                "angle-0 bridge row must be horizontal"
            );
        }
        rows.push(slicer_ir::mm_to_units(path.points[0].y));
    }
    rows.sort_unstable();
    rows.dedup();
    assert!(
        (rows[0] - spacing_units / 2).abs() <= 2,
        "first bridge row {} must sit half a spacing ({}) inside the polygon boundary",
        rows[0],
        spacing_units / 2
    );
    for pair in rows.windows(2) {
        assert!(
            ((pair[1] - pair[0]) - spacing_units).abs() <= 2,
            "bridge rows must be one flow spacing apart, got {} vs {}",
            pair[1] - pair[0],
            spacing_units
        );
    }
}

/// Packet 17 Shape B (AC-N8): both rectilinear bridge arms derive the round
/// thread from the resolved 0.6 mm bridge bead, not the 0.4 mm nozzle. The
/// direct-call and absolute PI assertions are independent value anchors for
/// the behavior-preserving wrapper migration.
#[test]
#[allow(clippy::approx_constant)] // Absolute OrcaSlicer PI anchors, not approximations used as the formula.
fn thick_bridge_flow_uses_resolved_width_on_external_and_internal_arms() {
    let direct = bridging_flow(1.0, true, 0.6, 0.6, 0.2);
    let nozzle_drift = bridging_flow(1.0, true, 0.4, 0.6, 0.2);
    assert!((direct - 2.35619).abs() < 1e-5);
    assert!((nozzle_drift - 1.04720).abs() < 1e-5);
    assert!((direct - nozzle_drift).abs() > 1e-3);

    for internal in [false, true] {
        let config = baseline_config()
            .float("line_width", 0.4)
            .float("nozzle_diameter", 0.4)
            .float("bridge_line_width", 0.6)
            .float("bridge_flow", 1.0)
            .bool("thick_bridges", true)
            .float("internal_bridge_flow", 1.0)
            .bool("thick_internal_bridges", true)
            .build();
        let paths = bridge_paths_for(&config, internal);
        assert!(
            !paths.is_empty(),
            "internal={internal} bridge arm emitted no paths"
        );
        for path in &paths {
            assert!(!path.points.is_empty());
            for point in &path.points {
                assert!(
                    (point.width - 0.6).abs() < 1e-6,
                    "internal={internal} emitted bead must remain the local 0.6 mm binding, got {}",
                    point.width
                );
                assert!(
                    (point.flow_factor - direct).abs() < 1e-6,
                    "internal={internal} wrapper result must equal the direct canonical call: expected {direct}, got {}",
                    point.flow_factor
                );
                assert!(
                    (point.flow_factor - 2.35619).abs() < 1e-5,
                    "internal={internal} absolute PI anchor failed: {}",
                    point.flow_factor
                );
                assert!(
                    (point.flow_factor - nozzle_drift).abs() > 1e-3,
                    "internal={internal} must not drift to the literal-nozzle value {nozzle_drift}"
                );
            }
        }
    }
}
