//! Top/bottom/bridge surface fill role tests for rectilinear-infill.
//!
//! These tests verify that the rectilinear-infill module correctly emits
//! ExtrusionRole variants based on SliceRegionView surface classification signals.
//!
//! All four tests are intentionally FAILING (TDD approach) because the role
//! logic is not yet implemented in the module.

use slicer_ir::{ExPolygon, ExtrusionRole};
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
fn baseline_config() -> ConfigViewBuilder {
    ConfigViewBuilder::new()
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

/// Create a minimal rectangular ExPolygon: 10mm x 10mm square from (0,0) to (10,10).
/// Using mm_to_units ensures scan-line intersections occur.
fn make_square_expolygon() -> ExPolygon {
    square_polygon(5.0, 5.0, 10.0)
}

// Post-host-partition fixture: each role's canonical polygon is populated
// independently of the others. The host's `sync_perimeter_infill_areas_into_slice`
// already enforces the bridge > bottom > top > internal > sparse precedence and
// the pairwise-disjoint invariant, so this fixture mirrors what the modules see
// AFTER that hook runs. `sparse_infill_area` is only populated when neither
// top/bottom nor bridge applies — matching the post-partition remainder.
fn make_test_region(is_top: bool, is_bottom: bool, is_bridge: bool) -> SliceRegionView {
    let s = square_polygon(5.0, 5.0, 10.0);
    let sparse = if !is_top && !is_bottom && !is_bridge {
        vec![s.clone()]
    } else {
        Vec::new()
    };
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(s.clone())
        .sparse_infill_area(sparse)
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .top_shell_index(if is_top { Some(0) } else { None })
        .top_solid_fill(if is_top { vec![s.clone()] } else { vec![] })
        .bottom_shell_index(if is_bottom { Some(0) } else { None })
        .bottom_solid_fill(if is_bottom { vec![s] } else { vec![] })
        .is_bridge(is_bridge)
        .build();
    // Rectilinear manifest declares all five fill claims.
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
        "claim:internal-solid-fill".into(),
    ]);
    region
}

/// Helper: returns true if any path in `paths` has the given role AND > 1 point.
fn has_path_with_role(paths: &[slicer_ir::ExtrusionPath3D], role: ExtrusionRole) -> bool {
    paths.iter().any(|p| p.role == role && p.points.len() > 1)
}

/// Helper: returns true if NO path in `paths` uses any of the three surface roles.
fn no_surface_fill_roles(paths: &[slicer_ir::ExtrusionPath3D]) -> bool {
    !paths.iter().any(|p| {
        matches!(
            p.role,
            ExtrusionRole::TopSolidInfill
                | ExtrusionRole::BottomSolidInfill
                | ExtrusionRole::BridgeInfill
        )
    })
}

/// Add the five rectilinear held claims to a region built inline.
fn with_rectilinear_claims(mut region: SliceRegionView) -> SliceRegionView {
    region.set_held_claims(vec![
        "claim:top-fill".into(),
        "claim:bottom-fill".into(),
        "claim:bridge-fill".into(),
        "claim:sparse-fill".into(),
        "claim:internal-solid-fill".into(),
    ]);
    region
}

// ---------------------------------------------------------------------------
// Test 1: top_surface_region_emits_top_solid_infill
// ---------------------------------------------------------------------------
#[test]
fn top_surface_region_emits_top_solid_infill() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_test_region(true, false, false);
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

    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::TopSolidInfill),
        "expected at least one path with role=TopSolidInfill, got paths: {:?}",
        all_paths
    );
}

// ---------------------------------------------------------------------------
// Test 2: bottom_surface_region_emits_bottom_solid_infill
// ---------------------------------------------------------------------------
#[test]
fn bottom_surface_region_emits_bottom_solid_infill() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_test_region(false, true, false);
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

    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::BottomSolidInfill),
        "expected at least one path with role=BottomSolidInfill, got paths: {:?}",
        all_paths
    );
}

// ---------------------------------------------------------------------------
// Test 3: bridge_surface_region_emits_bridge_infill_role
// ---------------------------------------------------------------------------
#[test]
fn bridge_surface_region_emits_bridge_infill_role() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    // rev1 contract: is_bridge requires non-empty bridge_areas to emit BridgeInfill.
    let region = with_rectilinear_claims(
        SliceRegionViewBuilder::new()
            .object_id("test_object")
            .region_id(0)
            .add_infill_area(make_square_expolygon())
            .effective_layer_height(0.2)
            .z(1.0)
            .has_nonplanar(false)
            .is_bridge(true)
            .bridge_areas(vec![make_square_expolygon()])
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

    // Must use BridgeInfill, NOT downgraded to SparseInfill
    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::BridgeInfill),
        "expected at least one path with role=BridgeInfill (not SparseInfill), got paths: {:?}",
        all_paths
    );
}

// ---------------------------------------------------------------------------
// Test 3b: bottom_wins_over_top_on_overlap (host-enforced precedence)
//
// Original (pre-partition refactor) intent: when both top_shell_index and
// bottom_shell_index = Some(0), BottomSolidInfill should win on overlap to
// match OrcaSlicer's `detect_surfaces_type`. That precedence is now enforced
// HOST-SIDE in `sync_perimeter_infill_areas_into_slice` (see
// `crates/slicer-runtime/src/region_partition.rs` and
// `crates/slicer-runtime/tests/integration/region_partition_tdd.rs::ac2_*`),
// so by the time a fixture reaches the module, `top_solid_fill` has already
// been subtracted by `bottom_solid_fill`. This test reflects that: when the
// post-host state has bottom populated and top empty, only BottomSolidInfill
// is emitted — exactly the parity behaviour, just enforced one stage earlier.
// ---------------------------------------------------------------------------
#[test]
fn bottom_wins_over_top_on_overlap() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    // Post-host-partition state for a layer-0 region (both shell zones touch
    // it): bottom polygon is populated, top has been subtracted to empty.
    let s = square_polygon(5.0, 5.0, 10.0);
    let region = with_rectilinear_claims(
        SliceRegionViewBuilder::new()
            .object_id("test_object")
            .region_id(0)
            .add_infill_area(s.clone())
            .effective_layer_height(0.2)
            .z(1.0)
            .has_nonplanar(false)
            .top_shell_index(Some(0))
            .bottom_shell_index(Some(0))
            // top_solid_fill empty post-precedence-dedup; bottom carries the area.
            .top_solid_fill(Vec::new())
            .bottom_solid_fill(vec![s])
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

    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::BottomSolidInfill),
        "expected BottomSolidInfill (bottom wins on overlap, host-enforced), got paths: {:?}",
        all_paths
    );
    assert!(
        !has_path_with_role(&all_paths, ExtrusionRole::TopSolidInfill),
        "expected NO TopSolidInfill after host precedence dedup; got paths: {:?}",
        all_paths
    );
}

// ---------------------------------------------------------------------------
// Test 3c/3d (RC4/G4): deeper top/bottom shell layers (depth >= 1) emit
// InternalSolidInfill, NOT the exposed-surface role. Depth 0 stays Top/Bottom
// surface (covered by tests 1/2); depth >= 1 is the solid shell beneath the
// surface and must become ;TYPE:Internal solid infill so the surface is
// supported by solid layers (OrcaSlicer stInternalSolid).
// ---------------------------------------------------------------------------
fn make_shell_region(top_index: Option<u8>, bottom_index: Option<u8>) -> SliceRegionView {
    let s = square_polygon(5.0, 5.0, 10.0);
    let region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(s.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .top_shell_index(top_index)
        .top_solid_fill(if top_index.is_some() {
            vec![s.clone()]
        } else {
            vec![]
        })
        .bottom_shell_index(bottom_index)
        .bottom_solid_fill(if bottom_index.is_some() {
            vec![s]
        } else {
            vec![]
        })
        .build();
    with_rectilinear_claims(region)
}

#[test]
fn deep_top_shell_emits_internal_solid_infill() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_shell_region(Some(1), None);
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

    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::InternalSolidInfill),
        "depth-1 top shell must emit InternalSolidInfill, got: {:?}",
        all_paths
    );
    assert!(
        !has_path_with_role(&all_paths, ExtrusionRole::TopSolidInfill),
        "depth-1 top shell must NOT emit TopSolidInfill (that is depth 0 only), got: {:?}",
        all_paths
    );
}

#[test]
fn deep_bottom_shell_emits_internal_solid_infill() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_shell_region(None, Some(2));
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

    assert!(
        has_path_with_role(&all_paths, ExtrusionRole::InternalSolidInfill),
        "depth-2 bottom shell must emit InternalSolidInfill, got: {:?}",
        all_paths
    );
    assert!(
        !has_path_with_role(&all_paths, ExtrusionRole::BottomSolidInfill),
        "depth-2 bottom shell must NOT emit BottomSolidInfill (depth 0 only), got: {:?}",
        all_paths
    );
}

// ---------------------------------------------------------------------------
// Test 4: sparse_only_region_does_not_fabricate_surface_fill_roles
// ---------------------------------------------------------------------------
#[test]
fn sparse_only_region_does_not_fabricate_surface_fill_roles() {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let region = make_test_region(false, false, false);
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

    // Solid paths must be empty
    assert!(
        output.solid_paths().is_empty(),
        "expected solid_paths to be empty for sparse-only region, got {:?}",
        output.solid_paths()
    );

    // No path may use TopSolidInfill, BottomSolidInfill, or BridgeInfill
    assert!(
        no_surface_fill_roles(&all_paths),
        "expected NO surface fill roles (TopSolidInfill/BottomSolidInfill/BridgeInfill) \
         for sparse-only region, got paths: {:?}",
        all_paths
    );
}
