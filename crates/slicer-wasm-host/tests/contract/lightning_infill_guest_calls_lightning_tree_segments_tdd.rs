//! Guest export/import linkage through selected, prepared region queries.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, GlobalLayer, Point2, Polygon, RegionKey, RegionMapIR,
    RegionPlan, ResolvedConfig, SemVer, SliceIR, SlicedRegion,
};
use slicer_wasm_host::selection::{
    build_layer_selection_index, LayerSelectionIndexInput, LayerSelectionModuleInput, STAGES,
};
use slicer_wasm_host::{
    binding::LayerStageInput, CompiledModuleLive, LayerStageRunner, WasmInstancePool,
};

#[test]
fn lightning_infill_guest_calls_prepared_region_queries() {
    let engine = crate::common::wasm_cache::shared_engine();
    let dispatcher = slicer_wasm_host::WasmRuntimeDispatcher::new(engine);

    let object_id = "lightning-fixture";
    let region_id = 7;
    let mut region_map = RegionMapIR::default();
    let config_id = region_map.intern_config(ResolvedConfig {
        sparse_fill_holder: "lightning-infill".to_string(),
        ..ResolvedConfig::default()
    });
    region_map.entries.insert(
        RegionKey {
            global_layer_index: 0,
            object_id: object_id.to_string(),
            region_id,
            variant_chain: Vec::new(),
        },
        RegionPlan {
            config: config_id,
            ..RegionPlan::default()
        },
    );

    let slice_ir = SliceIR {
        schema_version: SemVer {
            major: 4,
            minor: 1,
            patch: 0,
        },
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: object_id.to_string(),
            region_id,
            effective_layer_height: 0.2,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2::from_mm(0.0, 0.0),
                        Point2::from_mm(1.0, 0.0),
                        Point2::from_mm(0.0, 1.0),
                    ],
                },
                holes: Vec::new(),
            }],
            ..SlicedRegion::default()
        }],
    };

    let module_id = "lightning-infill".to_string();
    let claims = vec!["claim:sparse-fill".to_string()];
    let config = Arc::new(ConfigView::from_map(HashMap::from([(
        "infill-spacing".to_string(),
        ConfigValue::Float(2.0),
    )])));
    let module = CompiledModuleLive::new(
        &module_id,
        WasmInstancePool::placeholder(),
        Some(crate::common::wasm_cache::compiled_guest(
            "layer-infill-guest",
        )),
        &claims,
        config,
    );

    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..GlobalLayer::default()
    };
    // exhaustive: committed snapshot pins every selection authority channel.
    let selection_index = build_layer_selection_index(LayerSelectionIndexInput {
        stage_roster: STAGES,
        global_layers: std::slice::from_ref(&layer),
        // exhaustive: binding supplies all static module metadata.
        modules: &[LayerSelectionModuleInput {
            stage_id: "Layer::Infill",
            module_id: &module_id,
            claims: &claims,
            paint_semantics: None,
            invocation_config: &module.config_view,
        }],
        slices: std::slice::from_ref(&slice_ir),
        region_map: Some(&region_map),
        support_plan: None,
        perimeters: &[],
        scoped_config: None,
    })
    .expect("lightning selection index");
    // exhaustive: LayerStageInput has no Default and this test supplies the complete stage input
    let input = LayerStageInput {
        mesh: Arc::new(slicer_ir::MeshIR::default()),
        paint_regions: None,
        seam_plan: None,
        support_plan: None,
        region_map: Some(Arc::new(region_map)),
        slice: Some(&slice_ir),
        perimeter: None,
        layer_collection: None,
        surface_classification: None,
        prepared_regions: None,
        prepared_perimeter_source_regions: None,
        infill: None,
        selection: Some(
            selection_index
                .selection_for(layer.index, &module_id)
                .expect("bound lightning module"),
        ),

        support: None,
    };

    let commit = LayerStageRunner::run_stage(
        &dispatcher,
        &"Layer::Infill".to_string(),
        &layer,
        &module,
        input,
    )
    .expect("lightning infill dispatch must succeed")
    .expect("guest must emit infill output");

    let sparse_paths = match commit {
        slicer_ir::LayerStageCommit::Infill(ir) => {
            assert_eq!(ir.regions[0].object_id, object_id);
            assert_eq!(ir.regions[0].region_id, region_id);
            assert!(ir.regions[0].variant_chain.is_empty());
            ir.regions
                .into_iter()
                .flat_map(|region| region.sparse_infill)
                .collect::<Vec<_>>()
        }
        other => panic!("expected Layer::Infill commit, got {other:?}"),
    };
    // The retired transport's segment witness no longer exists. The surviving
    // guest reads region polygons/Z and config via host imports, then commits
    // this payload through the infill output import: linkage must still work.
    assert_eq!(sparse_paths.len(), 1);
    let witness = &sparse_paths[0];
    assert_eq!(witness.points.len(), 2);
    assert_eq!(witness.points[0].width, 1.0);
    assert_eq!(witness.points[0].flow_factor, 1.0);
    assert_eq!(witness.points[0].z, 0.2);
    assert_eq!(witness.points[1].x, 20.0);
}
