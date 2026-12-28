#![allow(missing_docs)]
//! Packet 64 AC-11 (first half): `infill-linker` honours ADR-0028's full
//! re-emit contract for the `narrow_internal_solid_fill` polygon bucket, and
//! passes order-locked concentric paths through unchanged.

use infill_linker::InfillLinker;
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, ExtrusionRole, InfillRegion, Point2, Point3WithWidth, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::ConfigViewBuilder;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::traits::LayerModule;

/// One locked concentric path: the shape `fill_concentric_internal` returns
/// once the caller has assigned its tag.
fn locked_path(tag: u64, width: f32, x_offset: f32) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: x_offset,
                y: 0.0,
                z: 0.2,
                width,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_offset + 0.4,
                y: 0.6,
                z: 0.2,
                width,
                ..Default::default()
            },
            Point3WithWidth {
                x: x_offset + 0.8,
                y: 0.0,
                z: 0.2,
                width,
                ..Default::default()
            },
        ],
        order_lock: Some(tag),
        ..extrusion_path3d_base(ExtrusionRole::InternalSolidInfill)
    }
}

fn rib() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(20.0, 9.7),
                Point2::from_mm(30.0, 9.7),
                Point2::from_mm(30.0, 10.3),
                Point2::from_mm(20.0, 10.3),
            ],
        },
        holes: Vec::new(),
    }
}

fn prior(narrow: Vec<ExPolygon>, solid: Vec<ExtrusionPath3D>) -> Vec<InfillRegion> {
    vec![
        // exhaustive: this fixture pins every InfillRegion field the passthrough assertion reads.
        InfillRegion {
            object_id: "object-a".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
            sparse_infill: Vec::new(),
            solid_infill: solid,
            ironing: Vec::new(),
            internal_bridge_infill: Vec::new(),
            narrow_internal_solid_fill: narrow,
        },
    ]
}

fn config() -> slicer_ir::ConfigView {
    ConfigViewBuilder::new()
        .float("infill_overlap", 0.45)
        .float("line_width", 0.4)
        .float("sparse_infill_density", 0.2)
        .float("layer_height", 0.2)
        .float_or_percent("infill_anchor_max", 20.0, false)
        .build()
}

fn run(prior: &[InfillRegion]) -> InfillOutputBuilder {
    let module_config = config();
    let module = InfillLinker::from_config(&module_config).unwrap();
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill_postprocess(0, &[], prior, &mut output, &module_config)
        .unwrap();
    output
}

/// The bucket comes back exactly as it went in, and it reaches the builder with
/// the region's own origin tag.
#[test]
fn narrow_internal_solid_bucket_round_trips_verbatim() {
    let narrow = vec![rib()];
    let output = run(&prior(narrow.clone(), Vec::new()));

    assert_eq!(
        output.narrow_internal_solid_fill(),
        &[narrow],
        "the linker must re-emit the narrow bucket verbatim (ADR-0028)"
    );
    assert_eq!(
        output.narrow_internal_solid_fill_origins(),
        &[Some(slicer_sdk::builders::RegionOrigin {
            object_id: "object-a".to_string(),
            region_id: 7,
            variant_chain: Vec::new(),
        })]
    );
}

/// Locked concentric paths keep their points, widths, order and tag (ADR-0063:
/// the linker neither clips nor links order-locked paths).
#[test]
fn locked_concentric_paths_pass_through_unchanged() {
    let first = locked_path(11, 0.42, 20.0);
    let second = locked_path(11, 0.38, 21.0);
    let solid = vec![first.clone(), second.clone()];
    let output = run(&prior(vec![rib()], solid.clone()));

    assert_eq!(
        output.solid_paths(),
        solid.as_slice(),
        "locked paths must keep points, widths, order and tag"
    );
    for path in output.solid_paths() {
        assert_eq!(path.order_lock, Some(11));
    }
}

/// The bucket is re-emitted even when the region's paths moved to another
/// owner: a region with no matching perimeter view still carries its polygons.
#[test]
fn narrow_bucket_survives_a_region_with_no_view() {
    let narrow = vec![rib()];
    let output = run(&prior(narrow.clone(), vec![locked_path(3, 0.4, 20.0)]));
    assert_eq!(output.narrow_internal_solid_fill(), &[narrow]);
}

/// A region without narrow polygons makes no `push_narrow_internal_solid_fill`
/// call, so the bucket stays empty rather than minting a phantom group.
#[test]
fn empty_narrow_bucket_makes_no_push() {
    let output = run(&prior(Vec::new(), vec![locked_path(3, 0.4, 20.0)]));
    assert!(output.narrow_internal_solid_fill().is_empty());
    assert!(output.narrow_internal_solid_fill_origins().is_empty());
}
