//! AC-4: rectilinear-infill gates every `InternalSolidInfill` path on
//! `claim:internal-solid-fill`, independently of the exposed top/bottom
//! surfaces.

use slicer_ir::{ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::prelude::LayerModule;
use slicer_sdk::test_prelude::*;
use slicer_sdk::views::SliceRegionView;

use rectilinear_infill::RectilinearInfill;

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

fn fixture_region(held: &[&str]) -> (SliceRegionView, ExPolygon, ExPolygon, ExPolygon) {
    let top = square_polygon(5.0, 5.0, 4.0);
    let internal = square_polygon(15.0, 15.0, 4.0);
    let bottom = square_polygon(25.0, 5.0, 4.0);
    let mut region = SliceRegionViewBuilder::new()
        .object_id("test_object")
        .region_id(0)
        .add_infill_area(top.clone())
        .effective_layer_height(0.2)
        .z(1.0)
        .has_nonplanar(false)
        .top_shell_index(Some(1))
        .top_solid_fill(vec![top.clone()])
        .bottom_shell_index(Some(0))
        .bottom_solid_fill(vec![bottom.clone()])
        .build();
    region.set_internal_solid_fill(vec![internal.clone()]);
    region.set_held_claims(held.iter().map(|claim| (*claim).to_string()).collect());
    assert_eq!(region.top_shell_index(), Some(1));
    assert_eq!(region.bottom_shell_index(), Some(0));
    assert!(!region.top_solid_fill().is_empty());
    assert!(!region.internal_solid_fill().is_empty());
    assert!(!region.bottom_solid_fill().is_empty());
    (region, top, internal, bottom)
}

fn run(region: &SliceRegionView) -> InfillOutputBuilder {
    let config = baseline_config().build();
    let module = RectilinearInfill::from_config(&config).unwrap();
    let mut output = InfillOutputBuilder::new();
    let paint = slicer_sdk::traits::PaintRegionLayerView::new(0);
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

fn paths_as_polylines(paths: &[ExtrusionPath3D]) -> Vec<Vec<Point2>> {
    paths
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|p| Point2::from_mm(p.x, p.y))
                .collect()
        })
        .collect()
}

#[test]
fn exposed_claims_only_emit_bottom_and_no_internal_solid() {
    let (region, _top, _internal, _bottom) =
        fixture_region(&["claim:top-fill", "claim:bottom-fill"]);
    let output = run(&region);
    assert!(
        !output.solid_paths().is_empty(),
        "population guard: the bottom surface must emit paths"
    );
    assert!(
        !output
            .solid_paths()
            .iter()
            .any(|path| path.role == ExtrusionRole::InternalSolidInfill),
        "holding only top/bottom claims must emit zero InternalSolidInfill paths"
    );
    assert!(
        output
            .solid_paths()
            .iter()
            .any(|path| path.role == ExtrusionRole::BottomSolidInfill),
        "the exposed bottom surface must still emit BottomSolidInfill"
    );
}

#[test]
fn internal_solid_claim_emits_only_internal_solid_and_covers_both_polygons() {
    let (region, top, internal, _bottom) = fixture_region(&["claim:internal-solid-fill"]);
    let output = run(&region);
    assert!(
        !output.solid_paths().is_empty(),
        "population guard: the internal-solid holder must emit paths"
    );
    assert!(
        output
            .solid_paths()
            .iter()
            .all(|path| path.role == ExtrusionRole::InternalSolidInfill),
        "holding only claim:internal-solid-fill must emit only InternalSolidInfill paths"
    );

    let source = vec![top.clone(), internal.clone()];
    let polylines = paths_as_polylines(output.solid_paths());
    let clipped = slicer_core::polygon_ops::clip_polylines(&polylines, &source);
    let raw_points: usize = polylines.iter().map(Vec::len).sum();
    let clipped_points: usize = clipped.iter().map(Vec::len).sum();
    assert_eq!(
        clipped_points, raw_points,
        "every swept extent must lie inside top_solid_fill union internal_solid_fill"
    );

    let top_clipped =
        slicer_core::polygon_ops::clip_polylines(&polylines, std::slice::from_ref(&top));
    let internal_clipped =
        slicer_core::polygon_ops::clip_polylines(&polylines, std::slice::from_ref(&internal));
    assert!(
        !top_clipped.is_empty(),
        "the deep top_solid_fill polygon must receive at least one path"
    );
    assert!(
        !internal_clipped.is_empty(),
        "the internal_solid_fill bucket must receive at least one path"
    );
}
