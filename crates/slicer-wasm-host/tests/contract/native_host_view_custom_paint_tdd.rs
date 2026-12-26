#![allow(missing_docs)]
//! Host-to-guest `PaintValue::Custom` parity on the native leg.
//!
//! The WIT `paint-value` variant has no `custom` case, so every WASM view the
//! host builds degrades `Custom` to `ToolIndex(0)` (`ir_to_wit_paint_value`,
//! `crates/slicer-wasm-host/src/marshal/leaf.rs`). Native views must show a
//! module the same value: otherwise a native module that echoes a view's chain
//! back emits `Custom` and fails with the code-12 output rule
//! (`slicer_sdk::paint_wire`), while the same module on WASM succeeds.
//!
//! Each test feeds a `Custom` value into one native host-to-guest view that
//! previously passed it through verbatim, and asserts the module observes
//! `ToolIndex(0)` while non-`Custom` values cross unchanged.

use std::collections::HashMap;
use std::sync::Arc;

use slicer_ir::slice_ir::{SupportCandidate, SupportCandidateSource};
use slicer_ir::{
    ConfigView, ExPolygon, PaintSemantic, PaintValue, Point2, Polygon, SliceIR, SlicedRegion,
    SupportAnalysisIR,
};
use slicer_wasm_host::binding::LayerStageInput;
use slicer_wasm_host::marshal::native::{
    build_native_layer_request, support_analysis_view_from_ir,
};
use slicer_wasm_host::{CompiledModuleLive, WasmInstancePool};

const CUSTOM_SEMANTIC: &str = "third_party_route";

fn square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: Vec::new(),
    }
}

fn custom_chain() -> Vec<(String, PaintValue)> {
    vec![
        ("material".to_owned(), PaintValue::ToolIndex(3)),
        (
            CUSTOM_SEMANTIC.to_owned(),
            PaintValue::Custom("payload".into()),
        ),
    ]
}

fn degraded_chain() -> Vec<(String, PaintValue)> {
    vec![
        ("material".to_owned(), PaintValue::ToolIndex(3)),
        (CUSTOM_SEMANTIC.to_owned(), PaintValue::ToolIndex(0)),
    ]
}

#[test]
fn native_slice_region_view_degrades_custom_chain_and_annotations() {
    let mut region = SlicedRegion {
        object_id: "obj-0".to_owned(),
        region_id: 7,
        variant_chain: custom_chain(),
        polygons: vec![square()],
        ..Default::default()
    };
    region.segment_annotations.insert(
        PaintSemantic::Custom("annotation_probe".into()),
        vec![vec![
            Some(PaintValue::Custom("annotation".into())),
            None,
            Some(PaintValue::Scalar(0.5)),
            Some(PaintValue::Flag(true)),
        ]],
    );
    let slice = SliceIR {
        global_layer_index: 0,
        z: 0.2,
        regions: vec![region],
        ..Default::default()
    };
    let module_id = "custom-degrade".to_owned();
    let module = CompiledModuleLive::new(
        &module_id,
        WasmInstancePool::placeholder(),
        None,
        &[],
        Arc::new(ConfigView::from_map(HashMap::new())),
    );
    // exhaustive: LayerStageInput has no Default; the fixture supplies every field
    let input = LayerStageInput {
        mesh: Arc::new(slicer_ir::MeshIR::default()),
        paint_regions: None,
        seam_plan: None,
        support_plan: None,
        region_map: None,
        slice: Some(&slice),
        perimeter: None,
        layer_collection: None,
        surface_classification: None,
        prepared_regions: None,
        prepared_perimeter_source_regions: None,
        infill: None,
        selection: None,

        support: None,
    };
    let native = build_native_layer_request("Layer::Infill", 0, &input, &module, &HashMap::new());

    assert_eq!(native.regions.len(), 1, "one slice region, one view");
    let view = &native.regions[0];
    assert_eq!(view.variant_chain(), degraded_chain().as_slice());
    assert_eq!(
        view.segment_annotations()
            .get(&PaintSemantic::Custom("annotation_probe".into())),
        Some(&vec![vec![
            Some(PaintValue::ToolIndex(0)),
            None,
            Some(PaintValue::Scalar(0.5)),
            Some(PaintValue::Flag(true)),
        ]]),
        "Custom annotation degrades; None/Scalar/Flag cross unchanged"
    );
}

#[test]
fn native_support_analysis_view_degrades_custom_source_chain() {
    let analysis = SupportAnalysisIR {
        // exhaustive: SupportCandidate has no Default; every field is the fixture
        candidates: vec![SupportCandidate {
            id: 1,
            geometry: vec![square()],
            // exhaustive: SupportCandidateSource has no Default; every field is the fixture
            source: SupportCandidateSource {
                object_id: "obj-0".to_owned(),
                region_id: 7,
                global_layer_index: 2,
                z_units: 6_000,
                variant_chain: custom_chain(),
            },
            enforced: false,
            blocked: false,
        }],
        ..Default::default()
    };
    let view = support_analysis_view_from_ir(&analysis);
    assert_eq!(view.candidates.len(), 1);
    assert_eq!(view.candidates[0].variant_chain, degraded_chain());
}
