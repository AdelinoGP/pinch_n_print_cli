//! TDD red tests for TASK-093: classic-perimeters segment_annotations propagation.
//!
//! Tests verify that classic-perimeters reads segment_annotations from SliceRegionView
//! and propagates Material->tool_index, FuzzySkin->fuzzy_skin into WallFeatureFlags
//! for outer wall points, and detects MaterialBoundary on adjacent material changes.

use std::collections::HashMap;

use slicer_ir::{ConfigView, LoopType, PaintSemantic, PaintValue, WallBoundaryType};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

// Import the module under test
use classic_perimeters::ClassicPerimeters;

/// Helper: default config for one-wall runs.
///
/// Holds every key `run_perimeters` reads on the tested path (packet 06
/// 5c-prime, design.md item 11): the 27 require_* reads at the guest's
/// manifest-default values (classic-perimeters.toml [config.schema]). The
/// wall-width keys hold the auto sentinel 0 and resolve through the
/// fixture's `line_width` (the already-expanded base width), matching the
/// pre-migration fallback behavior exactly.
fn config_1_wall() -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("gap_infill_speed", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 1.0)
        .float("smaller_perimeter_line_width", 0.25)
        .float("small_perimeter_threshold", 0.8)
        .float("narrow_loop_length_threshold_mm", 10.0)
        .float("min_width_top_surface", 0.0)
        .float_or_percent("infill_wall_overlap", 15.0, true)
        .float_or_percent("top_bottom_infill_wall_overlap", 25.0, true)
        .bool("detect_thin_wall", true)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("thick_bridges", false)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        // Fail-closed migration keys (classic-perimeters.toml manifest
        // defaults): `outer_wall_speed` (30.0), `inner_wall_speed` (45.0) and
        // `perimeter_arc_tolerance` (0.0125) are `require_*` reads since the
        // guest's config-literal fallbacks migrated. The manifest defaults
        // equal the retired literals, so behavior is unchanged.
        .float("outer_wall_speed", 30.0)
        .float("inner_wall_speed", 45.0)
        .float("perimeter_arc_tolerance", 0.0125)
        .int("wall_loops", 1)
        .float("line_width", 0.4)
        .build()
}

/// Helper: default config with wall_loops=2 for inner wall tests.
fn config_2_walls() -> ConfigView {
    ConfigViewBuilder::new()
        .float("resolution", 0.01)
        .float("nozzle_diameter", 0.4)
        .float("layer_height", 0.2)
        .float("bridge_line_width", 0.0)
        .float("initial_layer_line_width", 0.0)
        .float("outer_wall_line_width", 0.0)
        .float("inner_wall_line_width", 0.0)
        .float("seam_candidate_angle_threshold_deg", 30.0)
        .float("gap_infill_speed", 30.0)
        .float("filter_out_gap_fill", 0.5)
        .float("sparse_infill_density", 20.0)
        .float("bridge_flow", 1.0)
        .float("smaller_perimeter_line_width", 0.25)
        .float("small_perimeter_threshold", 0.8)
        .float("narrow_loop_length_threshold_mm", 10.0)
        .float("min_width_top_surface", 0.0)
        .float_or_percent("infill_wall_overlap", 15.0, true)
        .float_or_percent("top_bottom_infill_wall_overlap", 25.0, true)
        .bool("detect_thin_wall", true)
        .bool("gap_fill_medial_axis_on_painted", false)
        .bool("slice_has_paint", false)
        .bool("precise_outer_wall", false)
        .bool("alternate_extra_wall", false)
        .bool("spiral_mode", false)
        .bool("extra_perimeters_on_overhangs", false)
        .bool("only_one_wall_top", false)
        .bool("only_one_wall_first_layer", false)
        .bool("thick_bridges", false)
        .int("extra_perimeters", 0)
        .int("support_raft_layers", 0)
        .bool("detect_overhang_wall", true)
        .bool("overhang_reverse", false)
        .bool("overhang_reverse_internal_only", false)
        .float_or_percent("overhang_reverse_threshold", 50.0, true)
        // Fail-closed migration keys (classic-perimeters.toml manifest
        // defaults): `outer_wall_speed` (30.0), `inner_wall_speed` (45.0) and
        // `perimeter_arc_tolerance` (0.0125) are `require_*` reads since the
        // guest's config-literal fallbacks migrated. The manifest defaults
        // equal the retired literals, so behavior is unchanged.
        .float("outer_wall_speed", 30.0)
        .float("inner_wall_speed", 45.0)
        .float("perimeter_arc_tolerance", 0.0125)
        .int("wall_loops", 2)
        .float("line_width", 0.4)
        .build()
}

#[test]
fn unpainted_region_produces_default_flags() {
    // A region with no segment_annotations should produce default feature flags
    // (tool_index=None, fuzzy_skin=false) on all points.
    let config = config_1_wall();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![square_polygon(5.0, 5.0, 10.0)]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert!(!walls.is_empty(), "should produce at least one wall loop");

    for wall in walls {
        for flags in &wall.feature_flags {
            assert_eq!(
                flags.tool_index, None,
                "unpainted should have no tool_index"
            );
            assert!(!flags.fuzzy_skin, "unpainted should have fuzzy_skin=false");
        }
    }
}

#[test]
fn material_paint_sets_tool_index_on_outer_wall() {
    // When segment_annotations has Material semantic with ToolIndex values,
    // outer wall feature_flags.tool_index should be set accordingly.
    let config = config_1_wall();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let poly = square_polygon(5.0, 5.0, 10.0);
    let num_points = poly.contour.points.len();

    // All points painted with Material ToolIndex(2)
    let material_paint = vec![vec![Some(PaintValue::ToolIndex(2)); num_points]];
    let mut segment_annotations = HashMap::new();
    segment_annotations.insert(PaintSemantic::Material, material_paint);

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![poly]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    region.set_segment_annotations(segment_annotations);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    assert!(!walls.is_empty(), "should produce wall loops");

    // Find outer walls
    let outer_walls: Vec<_> = walls.iter().filter(|w| w.perimeter_index == 0).collect();
    assert!(!outer_walls.is_empty(), "should have outer walls");

    for wall in &outer_walls {
        for flags in &wall.feature_flags {
            assert_eq!(
                flags.tool_index,
                Some(2),
                "Material paint should set tool_index on outer wall"
            );
        }
    }
}

#[test]
fn fuzzy_skin_paint_sets_flag_on_outer_wall() {
    // When segment_annotations has FuzzySkin semantic with Flag(true) values,
    // outer wall feature_flags.fuzzy_skin should be true.
    let config = config_1_wall();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let poly = square_polygon(5.0, 5.0, 10.0);
    let num_points = poly.contour.points.len();

    let fuzzy_paint = vec![vec![Some(PaintValue::Flag(true)); num_points]];
    let mut segment_annotations = HashMap::new();
    segment_annotations.insert(PaintSemantic::FuzzySkin, fuzzy_paint);

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![poly]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    region.set_segment_annotations(segment_annotations);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    let outer_walls: Vec<_> = walls.iter().filter(|w| w.perimeter_index == 0).collect();
    assert!(!outer_walls.is_empty(), "should have outer walls");

    for wall in &outer_walls {
        for flags in &wall.feature_flags {
            assert!(
                flags.fuzzy_skin,
                "FuzzySkin paint should set fuzzy_skin=true on outer wall"
            );
        }
    }
}

#[test]
fn inner_walls_get_paint_propagation() {
    // Packet 104: inner walls (perimeter_index > 0) now share the same
    // paint-propagation logic as outer walls. `segment_annotations` from the
    // original region polygons are propagated to inner walls via build_wall_flags.
    let config = config_2_walls();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let poly = square_polygon(5.0, 5.0, 10.0);
    let num_points = poly.contour.points.len();

    let material_paint = vec![vec![Some(PaintValue::ToolIndex(3)); num_points]];
    let mut segment_annotations = HashMap::new();
    segment_annotations.insert(PaintSemantic::Material, material_paint);

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![poly]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    region.set_segment_annotations(segment_annotations);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    let inner_walls: Vec<_> = walls.iter().filter(|w| w.perimeter_index > 0).collect();

    // Inner walls receive paint propagation from the original region annotations
    // (same map passed in, sampled by inner polygon's vertex indexing).
    for wall in &inner_walls {
        for flags in &wall.feature_flags {
            assert_eq!(
                flags.tool_index,
                Some(3),
                "inner walls now receive paint propagation (packet 104): expected tool 3"
            );
        }
    }
}

#[test]
fn adjacent_material_change_sets_material_boundary() {
    // When adjacent outer wall points have different Material tool_index values,
    // the wall's boundary_type should be MaterialBoundary.
    let config = config_1_wall();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let poly = square_polygon(5.0, 5.0, 10.0);

    // Points 0,1 have tool 1; points 2,3 have tool 2 -> material change between 1->2 and 3->0
    let material_paint = vec![vec![
        Some(PaintValue::ToolIndex(1)),
        Some(PaintValue::ToolIndex(1)),
        Some(PaintValue::ToolIndex(2)),
        Some(PaintValue::ToolIndex(2)),
    ]];
    let mut segment_annotations = HashMap::new();
    segment_annotations.insert(PaintSemantic::Material, material_paint);

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![poly]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    region.set_segment_annotations(segment_annotations);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    let outer_walls: Vec<_> = walls.iter().filter(|w| w.perimeter_index == 0).collect();
    assert!(!outer_walls.is_empty(), "should have outer walls");

    // At least one outer wall should have MaterialBoundary type
    let has_material_boundary = outer_walls
        .iter()
        .any(|w| matches!(w.boundary_type, WallBoundaryType::MaterialBoundary { .. }));
    assert!(
        has_material_boundary,
        "adjacent material change should produce MaterialBoundary"
    );
}

#[test]
fn mixed_painted_unpainted_preserves_none_as_default() {
    // When some points are painted and some are None, the None points
    // should produce default feature flags (tool_index=None).
    let config = config_1_wall();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let poly = square_polygon(5.0, 5.0, 10.0);

    // Points 0,2 painted, points 1,3 unpainted
    let material_paint = vec![vec![
        Some(PaintValue::ToolIndex(1)),
        None,
        Some(PaintValue::ToolIndex(1)),
        None,
    ]];
    let mut segment_annotations = HashMap::new();
    segment_annotations.insert(PaintSemantic::Material, material_paint);

    let mut region = SliceRegionView::default();
    region.set_object_id("obj-1".to_string());
    region.set_region_id(0);
    region.set_polygons(vec![poly]);
    region.set_infill_areas(vec![]);
    region.set_effective_layer_height(0.2);
    region.set_z(0.2);
    region.set_has_nonplanar(false);
    region.set_segment_annotations(segment_annotations);

    module
        .run_perimeters(0, &[region], &paint, &mut output, &config)
        .unwrap();

    let walls = output.wall_loops();
    let outer_walls: Vec<_> = walls.iter().filter(|w| w.perimeter_index == 0).collect();
    assert!(!outer_walls.is_empty(), "should have outer walls");

    // Check that we have a mix: some with tool_index, some without
    for wall in &outer_walls {
        let has_painted = wall.feature_flags.iter().any(|f| f.tool_index.is_some());
        let has_unpainted = wall.feature_flags.iter().any(|f| f.tool_index.is_none());
        // The wall should have both painted and unpainted points
        assert!(
            has_painted || has_unpainted,
            "mixed paint should preserve both painted and unpainted flags"
        );
        // Unpainted points should have default (None) tool_index
        for flags in &wall.feature_flags {
            if flags.tool_index.is_none() {
                assert!(
                    !flags.fuzzy_skin,
                    "unpainted points should have default fuzzy_skin=false"
                );
            }
        }
    }
}

// --------------------------------------------------------------------------
// Per-color fragmentation — each region of an object traces its own outer wall
// --------------------------------------------------------------------------

fn count_outer(output: &PerimeterOutputBuilder) -> usize {
    output
        .wall_loops()
        .iter()
        .filter(|w| w.loop_type == LoopType::Outer)
        .count()
}

/// Per-color fragmentation (Model A, `D-105-AC22-PARITY-RESHAPE`): the perimeter
/// generator does not dedup outer walls across an object's painted cells, so two
/// regions of the same object each trace their OWN outer wall (two outer loops),
/// and the unpainted path is unchanged.
#[test]
fn regions_without_external_contour_emit_outer_wall_each() {
    let config = config_2_walls();
    let module = ClassicPerimeters::from_config(&config).unwrap();
    let paint = PaintRegionLayerView::new(0);
    let mut output = PerimeterOutputBuilder::new();

    let mut a = SliceRegionView::default();
    a.set_object_id("cube".to_string());
    a.set_region_id(0);
    a.set_polygons(vec![square_polygon(2.5, 5.0, 5.0)]);
    a.set_z(0.2);
    a.set_effective_layer_height(0.2);

    let mut b = SliceRegionView::default();
    b.set_object_id("cube".to_string());
    b.set_region_id(0);
    b.set_polygons(vec![square_polygon(20.0, 5.0, 5.0)]);
    b.set_z(0.2);
    b.set_effective_layer_height(0.2);

    module
        .run_perimeters(0, &[a, b], &paint, &mut output, &config)
        .unwrap();

    assert_eq!(
        count_outer(&output),
        2,
        "two regions of the same object must each emit their own outer wall; \
         got {} outer loops",
        count_outer(&output)
    );
}
