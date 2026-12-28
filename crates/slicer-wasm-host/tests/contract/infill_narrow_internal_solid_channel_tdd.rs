#![allow(missing_docs)]
//! Packet 64 AC-10: the `narrow_internal_solid_fill` polygon bucket travels the
//! whole infill channel — both producer legs, the emptiness predicates, and the
//! `prior-infill-region` round trip.

use slicer_ir::{ExPolygon, LayerStageCommit, Point2, Polygon};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::native::NativeLayerResponse;
use slicer_wasm_host::dispatch::deconstruct_layer_ctx;
use slicer_wasm_host::host::HostExecutionContextBuilder;
use slicer_wasm_host::marshal::native::commit_native_layer_response;
use slicer_wasm_host::marshal::origin::OriginId;
use slicer_wasm_host::marshal::out::infill_ir_to_prior_regions;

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

fn origin() -> OriginId {
    OriginId {
        object_id: "obj-a".to_string(),
        region_id: 7,
        variant_chain: Vec::new(),
    }
}

fn native_response_with_narrow() -> NativeLayerResponse {
    let mut builder = InfillOutputBuilder::new();
    builder.begin_region("obj-a", 7, &[]);
    builder
        .push_narrow_internal_solid_fill(vec![rib()])
        .expect("narrow push must succeed");
    // exhaustive: producer-boundary fixture names every response slot explicitly
    NativeLayerResponse {
        infill: Some(builder),
        perimeters: None,
        support: None,
        path_optimization: None,
        anchored_events: None,
    }
}

/// Both legs commit the same `InfillRegion.narrow_internal_solid_fill`.
#[test]
fn infill_narrow_internal_solid_channel_commits_on_both_legs() {
    let mut ctx = HostExecutionContextBuilder::new("pkt64-channel", 0.2, 0.2).build();
    ctx.infill_output_mut()
        .narrow_internal_solid_fill
        .push(vec![slicer_wasm_host::marshal::leaf::ir_to_wit_expolygon(
            &rib(),
        )]);
    ctx.infill_output_mut()
        .narrow_internal_solid_fill_origins
        .push(Some(origin()));

    let wasm = deconstruct_layer_ctx("Layer::Infill", "pkt64-channel", 3, None, ctx, None)
        .expect("the wasm leg must accept the narrow bucket")
        .expect("a narrow-only Layer::Infill output is a real contribution");
    let LayerStageCommit::Infill(wasm_ir) = &wasm else {
        panic!("expected Infill, got {wasm:?}");
    };

    let native =
        commit_native_layer_response(&native_response_with_narrow(), "Layer::Infill", 3, None)
            .expect("the native leg must accept the narrow bucket")
            .expect("a narrow-only Layer::Infill output is a real contribution");
    let LayerStageCommit::Infill(native_ir) = &native else {
        panic!("expected Infill, got {native:?}");
    };

    assert_eq!(
        wasm_ir.regions.len(),
        1,
        "the narrow polygons mint the region on the wasm leg"
    );
    assert_eq!(
        wasm_ir.regions[0].narrow_internal_solid_fill,
        vec![rib()],
        "the wasm leg must commit the polygons verbatim"
    );
    assert_eq!(
        wasm_ir.regions, native_ir.regions,
        "the two legs must commit identical regions"
    );
}

/// A `Layer::InfillPostProcess` output that carries only narrow polygons is not
/// the empty case on either leg.
#[test]
fn infill_narrow_internal_solid_channel_is_not_the_empty_case() {
    let mut ctx = HostExecutionContextBuilder::new("pkt64-empty", 0.2, 0.2).build();
    ctx.infill_output_mut()
        .narrow_internal_solid_fill
        .push(vec![slicer_wasm_host::marshal::leaf::ir_to_wit_expolygon(
            &rib(),
        )]);
    ctx.infill_output_mut()
        .narrow_internal_solid_fill_origins
        .push(Some(origin()));
    let wasm = deconstruct_layer_ctx(
        "Layer::InfillPostProcess",
        "pkt64-empty",
        5,
        None,
        ctx,
        None,
    )
    .expect("the wasm leg must accept the narrow bucket")
    .expect("a polygon-only postprocess output must commit");
    let LayerStageCommit::InfillPostProcess(wasm_ir) = &wasm else {
        panic!("expected InfillPostProcess, got {wasm:?}");
    };
    assert_eq!(
        wasm_ir.regions.len(),
        1,
        "an all-empty paths + narrow-polygon output is not the empty replacement set"
    );
    assert_eq!(wasm_ir.regions[0].narrow_internal_solid_fill, vec![rib()]);

    let native = commit_native_layer_response(
        &native_response_with_narrow(),
        "Layer::InfillPostProcess",
        5,
        None,
    )
    .expect("the native leg must accept the narrow bucket")
    .expect("a polygon-only postprocess output must commit");
    let LayerStageCommit::InfillPostProcess(native_ir) = &native else {
        panic!("expected InfillPostProcess, got {native:?}");
    };
    assert_eq!(wasm_ir.regions, native_ir.regions);
}

/// `prior-infill-region` round-trips the bucket to the post-process stage.
#[test]
fn infill_narrow_internal_solid_channel_round_trips_through_prior_infill() {
    let commit =
        commit_native_layer_response(&native_response_with_narrow(), "Layer::Infill", 3, None)
            .expect("the native leg must accept the narrow bucket")
            .expect("a narrow-only Layer::Infill output is a real contribution");
    let LayerStageCommit::Infill(ir) = &commit else {
        panic!("expected Infill, got {commit:?}");
    };

    let prior = infill_ir_to_prior_regions(ir);
    assert_eq!(prior.len(), 1);
    assert_eq!(
        slicer_wasm_host::marshal::leaf::wit_to_ir_expolygons(&prior[0].narrow_internal_solid_fill),
        vec![rib()],
        "prior-infill-region must carry the bucket verbatim"
    );
}
