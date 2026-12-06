//! TDD tests for the 8 new `SliceRegionViewBuilder` setter methods that
//! collapse rectilinear-infill's `make_test_region` / `make_bridge_region`
//! post-build `set_*` chains into single-expression builder chains.
//!
//! Invariant G: the default-built `SliceRegionView` (no setter calls) must
//! match its prior baseline — locked by `default_builder_matches_baseline`
//! BEFORE exercising any new setter.

use slicer_ir::slice_ir::QuartileBand;
use slicer_ir::SurfaceGroup;
use slicer_sdk::test_support::fixtures::{rect_polygon, SliceRegionViewBuilder};

#[test]
fn default_builder_matches_baseline() {
    // Invariant G: shapes added by these 7 setters MUST default to today's
    // SliceRegionView default values when the corresponding setter is not
    // called. If this assertion ever changes, packet 78 callers using
    // `SliceRegionViewBuilder::new().build()` may silently shift behavior.
    let view = SliceRegionViewBuilder::new().build();
    assert_eq!(view.top_shell_index(), None);
    assert!(view.top_solid_fill().is_empty());
    assert_eq!(view.bottom_shell_index(), None);
    assert!(view.bottom_solid_fill().is_empty());
    assert!(!view.is_bridge());
    assert!(view.bridge_areas().is_empty());
    assert!(view.internal_bridge_areas().is_empty());
    assert!((view.bridge_orientation_deg() - 0.0).abs() < f32::EPSILON);
}

#[test]
fn setter_chain_threads_all_eight_settable_fields() {
    // The four Vec fields hold pairwise-different vectors, so a setter wired
    // to the wrong field cannot pass.
    let top_fill = vec![rect_polygon(0.0, 0.0, 4.0, 6.0)];
    let bottom_fill = vec![
        rect_polygon(0.0, 0.0, 4.0, 6.0),
        rect_polygon(5.0, 5.0, 2.0, 3.0),
    ];
    let bridge_areas = vec![rect_polygon(0.0, 0.0, 10.0, 2.0)];
    let internal_bridge_areas = vec![
        rect_polygon(20.0, 0.0, 6.0, 2.0),
        rect_polygon(30.0, 0.0, 4.0, 2.0),
    ];
    let view = SliceRegionViewBuilder::new()
        .top_shell_index(Some(2))
        .bottom_shell_index(Some(3))
        .top_solid_fill(top_fill.clone())
        .bottom_solid_fill(bottom_fill.clone())
        .is_bridge(true)
        .bridge_areas(bridge_areas.clone())
        .internal_bridge_areas(internal_bridge_areas.clone())
        .bridge_orientation_deg(45.0)
        .build();
    assert_eq!(view.top_shell_index(), Some(2));
    assert_eq!(view.bottom_shell_index(), Some(3));
    assert_eq!(view.top_solid_fill(), top_fill.as_slice());
    assert_eq!(view.bottom_solid_fill(), bottom_fill.as_slice());
    assert!(view.is_bridge());
    assert_eq!(view.bridge_areas(), bridge_areas.as_slice());
    assert_eq!(
        view.internal_bridge_areas(),
        internal_bridge_areas.as_slice()
    );
    assert!((view.bridge_orientation_deg() - 45.0).abs() < f32::EPSILON);
}

#[test]
fn unset_setters_leave_other_fields_at_default() {
    // Setting only one new field MUST NOT perturb any of the other seven.
    let view = SliceRegionViewBuilder::new().is_bridge(true).build();
    assert!(view.is_bridge());
    // The other seven remain at default.
    assert_eq!(view.top_shell_index(), None);
    assert!(view.top_solid_fill().is_empty());
    assert_eq!(view.bottom_shell_index(), None);
    assert!(view.bottom_solid_fill().is_empty());
    assert!(view.bridge_areas().is_empty());
    assert!(view.internal_bridge_areas().is_empty());
    assert!((view.bridge_orientation_deg() - 0.0).abs() < f32::EPSILON);

    // Mirror probe: setting only `internal_bridge_areas` must not write into
    // `bridge_areas` or the bridge flag.
    let internal_bridge_areas = vec![rect_polygon(20.0, 0.0, 6.0, 2.0)];
    let view = SliceRegionViewBuilder::new()
        .internal_bridge_areas(internal_bridge_areas.clone())
        .build();
    assert_eq!(
        view.internal_bridge_areas(),
        internal_bridge_areas.as_slice()
    );
    assert!(view.bridge_areas().is_empty());
    assert!(!view.is_bridge());
    assert_eq!(view.top_shell_index(), None);
    assert!(view.top_solid_fill().is_empty());
    assert_eq!(view.bottom_shell_index(), None);
    assert!(view.bottom_solid_fill().is_empty());
    assert!((view.bridge_orientation_deg() - 0.0).abs() < f32::EPSILON);
}

#[test]
fn repeated_setter_calls_last_write_wins() {
    // Scalar: last write wins.
    let view = SliceRegionViewBuilder::new()
        .bridge_orientation_deg(15.0)
        .bridge_orientation_deg(90.0)
        .build();
    assert!((view.bridge_orientation_deg() - 90.0).abs() < f32::EPSILON);

    // Optional indices: the retired chain's `Some(0)` / `Some(1)` boundary
    // values are real values distinct from the `None` default, and a second
    // write to the same setter wins.
    let view = SliceRegionViewBuilder::new()
        .top_shell_index(Some(2))
        .top_shell_index(Some(0))
        .bottom_shell_index(Some(1))
        .build();
    assert_eq!(view.top_shell_index(), Some(0));
    assert_eq!(view.bottom_shell_index(), Some(1));

    // Same value twice leaves the same state as once.
    let view = SliceRegionViewBuilder::new()
        .is_bridge(true)
        .is_bridge(true)
        .build();
    assert!(view.is_bridge());

    // A later write can also clear the flag.
    let view = SliceRegionViewBuilder::new()
        .is_bridge(true)
        .is_bridge(false)
        .build();
    assert!(!view.is_bridge());

    // Vec: the second call replaces the first vector, it does not append.
    let first = vec![rect_polygon(0.0, 0.0, 10.0, 2.0)];
    let second = vec![rect_polygon(20.0, 0.0, 6.0, 2.0)];
    let view = SliceRegionViewBuilder::new()
        .bridge_areas(first)
        .bridge_areas(second.clone())
        .build();
    assert_eq!(view.bridge_areas(), second.as_slice());
}

#[test]
fn remaining_setters_round_trip_exact_values() {
    // Every value below differs from the builder default, so a setter wired to
    // the wrong field cannot pass.
    let angles = vec![0.0_f32, 90.0, 45.0];
    let sparse = vec![rect_polygon(1.0, 0.0, 2.0, 2.0)];
    let raft = vec![rect_polygon(2.0, 0.0, 3.0, 3.0)];
    // exhaustive: pins every SurfaceGroup field intentionally
    let group = SurfaceGroup {
        id: 9,
        facet_indices: vec![1, 2],
        z_min: 0.2,
        z_max: 0.4,
        area_mm2: 5.5,
        printable: true,
        shell_count: 2,
    };
    let overhang = vec![rect_polygon(3.0, 0.0, 4.0, 4.0)];
    let bands = vec![
        QuartileBand {
            quartile: 1,
            polygons: vec![rect_polygon(4.0, 0.0, 1.0, 1.0)],
        },
        QuartileBand {
            quartile: 4,
            polygons: vec![],
        },
    ];
    let prev = vec![rect_polygon(5.0, 0.0, 2.0, 2.0)];
    let view = SliceRegionViewBuilder::new()
        .internal_bridge_angles_deg(angles.clone())
        .sparse_infill_area(sparse.clone())
        .raft_fill(raft.clone())
        .surface_group(group.clone())
        .overhang_areas(overhang.clone())
        .overhang_quartile_polygons(bands.clone())
        .overhang_band_width_mm(2.5)
        .previous_layer_boundary(prev.clone())
        .build();
    assert_eq!(view.internal_bridge_angles_deg(), angles.as_slice());
    assert_eq!(view.sparse_infill_area(), sparse.as_slice());
    assert_eq!(view.raft_fill(), raft.as_slice());
    assert_eq!(view.surface_group(), Some(&group));
    assert_eq!(view.overhang_areas(), overhang.as_slice());
    assert_eq!(view.overhang_quartile_polygons(), bands.as_slice());
    assert!((view.overhang_band_width_mm() - 2.5).abs() < f32::EPSILON);
    assert_eq!(view.prev_layer_boundary(), prev.as_slice());

    // Default probe: none of these setters were called, so every field stays
    // at its pristine default.
    let view = SliceRegionViewBuilder::new().build();
    assert!(view.internal_bridge_angles_deg().is_empty());
    assert!(view.sparse_infill_area().is_empty());
    assert!(view.raft_fill().is_empty());
    assert_eq!(view.surface_group(), None);
    assert!(view.overhang_areas().is_empty());
    assert!(view.overhang_quartile_polygons().is_empty());
    assert!((view.overhang_band_width_mm() - 0.0).abs() < f32::EPSILON);
    assert!(view.prev_layer_boundary().is_empty());
}
