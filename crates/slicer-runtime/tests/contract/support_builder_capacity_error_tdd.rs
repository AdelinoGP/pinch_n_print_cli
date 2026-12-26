//! support_builder_capacity_error_tdd.rs — AC-14 / AC-N9 (packet 09 step 16).
//!
//! Negative-path TDD: a capacity-rejecting `SupportOutputBuilder` must make
//! `SupportSurfaceIroning::run_support_postprocess` return a fatal
//! `ModuleError` instead of silently discarding the rejected push
//! (MX-012: the module used to bind `let _ = output.push_support_path(path)`).
//!
//! AC-N9 pins the once-per-region attribution contract of
//! `SupportOutputBuilder::begin_region` ("Call once per region before pushing
//! that region's support output") across the duplicate `begin_region` call
//! the module used to make after its `polygons.is_empty()` guard.

#![allow(missing_docs)]

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, PaintValue, Point2,
    Point3WithWidth, Polygon,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SliceRegionView;
use support_surface_ironing::SupportSurfaceIroning;

/// Module config fixture modelled on
/// `integrated_parity_support_surface_ironing_tdd.rs`: every key
/// `SupportSurfaceIroning::from_config` requires, at values that make
/// `fill_expolygon` emit scanlines for a 10 mm square (spacing 0.1 mm).
fn ironing_config() -> ConfigView {
    ConfigView::from_map(std::collections::HashMap::from([
        ("support_ironing".to_string(), ConfigValue::Bool(true)),
        (
            "support_ironing_speed".to_string(),
            ConfigValue::Float(30.0),
        ),
        (
            "support_ironing_flow".to_string(),
            ConfigValue::Percent(10.0),
        ),
        (
            "support_ironing_spacing".to_string(),
            ConfigValue::Float(0.1),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
    ]))
}

fn module() -> SupportSurfaceIroning {
    SupportSurfaceIroning::from_config(&ironing_config()).expect("from_config must succeed")
}

fn square_region(object_id: &str, region_id: u64, z: f32) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_object_id(object_id);
    region.set_region_id(region_id);
    region.set_z(z);
    region.set_polygons(vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![],
    }]);
    region
}

fn empty_region(object_id: &str, region_id: u64, z: f32) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_object_id(object_id);
    region.set_region_id(region_id);
    region.set_z(z);
    region
}

fn fixture_path() -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 0.1,
                ..Default::default()
            },
            Point3WithWidth {
                x: 10.0,
                y: 0.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 0.1,
                ..Default::default()
            },
        ],
        speed_factor: 0.6,
        ..slicer_sdk::test_support::fixtures::extrusion_path3d_base(ExtrusionRole::Ironing)
    }
}

/// AC-14 first half: a builder at `max_support_paths = 0` rejects the first
/// `push_support_path`, and the module must surface that rejection as a fatal
/// `ModuleError` naming the collection — where the pre-fix module returned
/// `Ok(())` and dropped every path (`let _ = output.push_support_path(..)`).
#[test]
fn capacity_zero_support_paths_is_fatal() {
    let module = module();
    let config = ironing_config();
    let region = square_region("object-a", 7, 0.2);

    let mut output = SupportOutputBuilder::with_capacity(Some(0), None, None);
    let result = module.run_support_postprocess(
        0,
        &[region],
        &[],
        &slicer_sdk::views::SupportPlanView::new(0),
        &mut output,
        &config,
    );

    let err = result.expect_err(
        "a capacity-zero support_paths builder must make run_support_postprocess \
         return Err, not silently drop the rejected push",
    );
    assert!(
        err.fatal,
        "the rejected push must surface as a fatal ModuleError, got: {err:?}"
    );
    assert!(
        err.message.contains("builder at capacity"),
        "error must name the capacity rejection, got: {}",
        err.message
    );
    assert!(
        err.message.contains("support_paths"),
        "error must name the limited collection, got: {}",
        err.message
    );
}

/// AC-14 second half: `push_interface_path` and `push_base_interface_path`
/// push into the same `interface_paths` / `interface_path_origins` vectors,
/// so a limit enforced on only one of them is a one-call bypass. Both must
/// reject with the same message shape.
#[test]
fn capacity_zero_interface_paths_rejects_both_interface_pushes() {
    let mut output = SupportOutputBuilder::with_capacity(None, Some(0), None);

    let err = output
        .push_interface_path(fixture_path(), true)
        .expect_err("interface_paths limit=0 must reject push_interface_path");
    assert_eq!(err, "builder at capacity: interface_paths (limit=0)");

    let err = output
        .push_base_interface_path(fixture_path(), false)
        .expect_err("interface_paths limit=0 must reject push_base_interface_path too");
    assert_eq!(err, "builder at capacity: interface_paths (limit=0)");

    assert!(
        output.interface_paths().is_empty(),
        "a rejected push must not land in the collection"
    );
}

/// AC-N9: region attribution survives the duplicate `begin_region` removal.
/// Two regions in one call — the first carrying a square polygon and a full
/// identity, the second empty — must leave every pushed path tagged with the
/// FIRST region's full `(object_id, region_id, variant_chain)`, with no path
/// attributed to the empty region. Pins `SupportOutputBuilder::begin_region`'s
/// once-per-region doc contract across the deletion.
#[test]
fn each_region_tags_only_its_own_paths() {
    let module = module();
    let config = ironing_config();

    let mut first = square_region("object-a", 7, 0.2);
    first.set_variant_chain(vec![("material".to_string(), PaintValue::ToolIndex(1))]);
    let second = empty_region("object-b", 9, 0.2);

    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(
            0,
            &[first, second],
            &[],
            &slicer_sdk::views::SupportPlanView::new(0),
            &mut output,
            &config,
        )
        .expect("an unbounded builder must accept every push");

    let paths = output.support_paths();
    assert!(
        !paths.is_empty(),
        "the polygon-carrying region must push ironing scanlines"
    );
    let origins = output.support_path_origins();
    assert_eq!(
        origins.len(),
        paths.len(),
        "every path must carry a parallel origin entry"
    );
    for origin in origins {
        let origin = origin
            .as_ref()
            .expect("every pushed path must carry an explicit region origin");
        assert_eq!(origin.object_id, "object-a");
        assert_eq!(origin.region_id, 7);
        assert_eq!(origin.variant_chain.len(), 1);
        assert_eq!(origin.variant_chain[0].0, "material");
        assert!(
            matches!(origin.variant_chain[0].1, PaintValue::ToolIndex(1)),
            "the full variant chain must survive, got: {:?}",
            origin.variant_chain
        );
    }
    assert!(
        output.support_path_origins().iter().all(|origin| {
            origin
                .as_ref()
                .map_or(true, |origin| origin.object_id != "object-b")
        }),
        "the empty region must leave no path attributed to it"
    );
}
