//! Contract tests for the canonical `PaintSemantic` key spelling on the
//! host↔guest wire (packet 14, paint-semantic-ssot).
//!
//! AC-3: `ir_to_wit_paint_layer_view` / `ir_to_wit_paint_stroke_view` emit
//! `PaintSemantic::key()` — the registry snake_case spelling — never the
//! hyphenated spelling the deleted `paint_semantic_to_string` produced.
//! AC-N4: `marshal::leaf::convert_paint_semantic` rejects a colliding
//! `Custom` on the guest→host way back.
//!
//! The expected strings are hand-written literals (packet AC-2's oracle
//! rule): they never come from `PaintSemantic::key()` itself.

use slicer_ir::{PaintLayer, PaintSemantic, PaintStroke, PaintValue};

#[test]
fn paint_layer_view_uses_the_registry_key() {
    let layer = |semantic: PaintSemantic| PaintLayer {
        semantic,
        facet_values: vec![Some(PaintValue::Flag(true))],
        strokes: vec![],
    };
    let stroke = |semantic: PaintSemantic| PaintStroke {
        triangles: vec![],
        semantic,
        value: PaintValue::Flag(true),
    };

    // AC-3: built-ins cross with their registry keys, never hyphenated
    // aliases, on both the layer and the stroke view path.
    for (semantic, expected) in [
        (PaintSemantic::Material, "material"),
        (PaintSemantic::FuzzySkin, "fuzzy_skin"),
        (PaintSemantic::SupportEnforcer, "support_enforcer"),
        (PaintSemantic::SupportBlocker, "support_blocker"),
    ] {
        let view = slicer_wasm_host::marshal::ir_to_wit_paint_layer_view(&layer(semantic.clone()));
        assert_eq!(
            view.semantic, expected,
            "layer view must carry the registry key for {semantic:?}"
        );
        let stroke_view =
            slicer_wasm_host::marshal::ir_to_wit_paint_stroke_view(&stroke(semantic.clone()));
        assert_eq!(
            stroke_view.semantic, expected,
            "stroke view must carry the registry key for {semantic:?}"
        );
    }

    // A community name crosses verbatim: key() returns the Custom name as-is.
    let view = slicer_wasm_host::marshal::ir_to_wit_paint_layer_view(&layer(
        PaintSemantic::Custom("third_party_route".to_string()),
    ));
    assert_eq!(view.semantic, "third_party_route");

    assert_preparation_transport_uses_registry_key();
}

fn assert_preparation_transport_uses_registry_key() {
    use preparation_visual_guest::PreparationVisualGuest;
    use slicer_ir::{
        ConfigView, FacetPaintData, GlobalLayer, IndexedTriangleSet, LayerPlanIR, MeshIR,
        ObjectMesh, PaintLayer, PaintSemantic, PaintStroke, PaintValue, Point3, RegionMapIR,
        RegionPlan, ResolvedConfig, SliceIR, SlicedRegion,
    };
    use slicer_schema::preparation::PreparationDeclaration;
    use slicer_wasm_host::preparation::{
        freeze_native, CommittedPreparationInputs, NativePreparationArtifact, PreparationInputData,
        PreparationSelectionContext, PreparedOwnerStore,
    };
    use std::sync::Arc;

    const MODULE: &str = "test.preparation-visual";
    const STAGE: &str = "Layer::PathOptimization";

    let declaration = PreparationDeclaration::new(
        "slicer:layer-preparation/prepare@1.0.0",
        vec![
            "layer_plan".into(),
            "slices".into(),
            "region_map".into(),
            "mesh".into(),
            "selected_targets".into(),
        ],
        vec!["probe_xy".into()],
    );
    let binding = freeze_native(
        MODULE.into(),
        Some(declaration),
        NativePreparationArtifact::Prepared {
            entry: PreparationVisualGuest::__slicer_prepared_native_entry(),
            schema: PreparationVisualGuest::__SLICER_PREPARATION_SCHEMA,
        },
    )
    .expect("freeze the native preparation fixture");
    let store = PreparedOwnerStore::new();
    let owner = store
        .create_owner(&binding)
        .expect("create preparation owner");

    let point = |x, y, z| Point3 { x, y, z };
    let triangle = [
        point(0.0, 0.0, 0.2),
        point(1.0, 0.0, 0.2),
        point(0.0, 1.0, 0.2),
    ];
    let cases = [
        (PaintSemantic::Material, "material"),
        (PaintSemantic::FuzzySkin, "fuzzy_skin"),
        (PaintSemantic::SupportEnforcer, "support_enforcer"),
        (PaintSemantic::SupportBlocker, "support_blocker"),
        (
            PaintSemantic::Custom("third_party_route".to_string()),
            "third_party_route",
        ),
    ];
    let paint_layers = cases
        .iter()
        .map(|(semantic, _)| PaintLayer {
            semantic: semantic.clone(),
            facet_values: vec![Some(PaintValue::Flag(true))],
            strokes: vec![PaintStroke {
                triangles: vec![triangle],
                semantic: semantic.clone(),
                value: PaintValue::Flag(true),
            }],
        })
        .collect();
    let object = ObjectMesh {
        id: "probe-object".into(),
        mesh: IndexedTriangleSet {
            vertices: triangle.to_vec(),
            indices: vec![0, 1, 2],
        },
        paint_data: Some(FacetPaintData {
            layers: paint_layers,
        }),
        ..Default::default()
    };

    let region = SlicedRegion {
        object_id: "probe-object".into(),
        region_id: 7,
        effective_layer_height: 0.2,
        ..Default::default()
    };
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(ResolvedConfig::default());
    let key = slicer_wasm_host::selection::region_map_key_for_sliced_region(0, &region);
    region_map.entries.insert(
        key,
        RegionPlan {
            config,
            ..Default::default()
        },
    );
    let committed = CommittedPreparationInputs::new(
        Arc::new(MeshIR {
            objects: vec![object],
            ..Default::default()
        }),
        Arc::new(LayerPlanIR {
            global_layers: vec![GlobalLayer {
                index: 0,
                z: 0.2,
                ..Default::default()
            }],
            ..Default::default()
        }),
        Arc::new(vec![SliceIR {
            global_layer_index: 0,
            z: 0.2,
            regions: vec![region],
            ..Default::default()
        }]),
        Arc::new(region_map),
        None,
        None,
        None,
        None,
        None,
    )
    .expect("commit the literal preparation inputs");
    let input = PreparationInputData::from_committed(
        &owner,
        Arc::new(committed),
        PreparationSelectionContext::new(
            STAGE.into(),
            MODULE.into(),
            vec!["path-optimizer".into()],
            Default::default(),
            Arc::new(ConfigView::from_map(Default::default())),
        ),
    )
    .expect("bind the frozen native preparation input");
    let reader = input
        .typed_reader(&owner, &binding)
        .expect("open the real preparation reader");
    let objects = reader
        .mesh_objects(0, u64::MAX)
        .expect("read preparation mesh objects");

    assert_eq!(objects.len(), 1);
    assert_eq!(objects[0].paint_layers.len(), cases.len());
    for (index, (_, expected)) in cases.iter().enumerate() {
        let layer = &objects[0].paint_layers[index];
        assert_eq!(
            layer.semantic.as_str(),
            *expected,
            "preparation paint layer must carry the literal registry key"
        );
        assert_eq!(layer.strokes.len(), 1);
        assert_eq!(
            layer.strokes[0].semantic.as_str(),
            *expected,
            "preparation paint stroke must carry the literal registry key"
        );
    }
}

#[test]
fn convert_paint_semantic_rejects_a_builtin_key_collision() {
    use slicer_wasm_host::host::PaintSemantic as WitPaintSemantic;

    // AC-N4: a colliding Custom name is rejected with an Err naming the
    // collision, for every built-in registry key.
    for key in [
        "material",
        "fuzzy_skin",
        "support_enforcer",
        "support_blocker",
    ] {
        let err = slicer_wasm_host::marshal::leaf::convert_paint_semantic(
            &WitPaintSemantic::Custom(key.to_string()),
        )
        .expect_err("a colliding Custom name must be rejected on the way back");
        assert!(
            err.contains(key),
            "Err for {key:?} must name the collision: {err}"
        );
    }

    // AC-N4: a community name still converts, verbatim.
    let ok = slicer_wasm_host::marshal::leaf::convert_paint_semantic(&WitPaintSemantic::Custom(
        "seam_enforcer".to_string(),
    ))
    .expect("a community name must convert");
    assert_eq!(ok, PaintSemantic::Custom("seam_enforcer".to_string()));

    // AC-N4: the four built-in tags convert to their IR variants, unchanged.
    for (wit, expected) in [
        (WitPaintSemantic::Material, PaintSemantic::Material),
        (WitPaintSemantic::FuzzySkin, PaintSemantic::FuzzySkin),
        (
            WitPaintSemantic::SupportEnforcer,
            PaintSemantic::SupportEnforcer,
        ),
        (
            WitPaintSemantic::SupportBlocker,
            PaintSemantic::SupportBlocker,
        ),
    ] {
        let ok = slicer_wasm_host::marshal::leaf::convert_paint_semantic(&wit)
            .expect("a built-in tag must convert");
        assert_eq!(ok, expected, "built-in tag must map to its IR variant");
    }
}

// test-quality: source guard — one get_regions lookup cannot observe a one-shot
// Box::leak, so the leak's absence is pinned at the source; protects the BUG-14
// fix (packet 14 step 5) that routes the lookup through wit_paint_semantic_key.
#[test]
fn get_regions_resolves_the_registry_key_without_leaking() {
    use slicer_wasm_host::host::layer::slicer::ir_handles::ir_handles::HostPaintRegionLayerView;
    use slicer_wasm_host::host::PaintSemantic as WitPaintSemantic;
    use slicer_wasm_host::host::PaintValue as WitPaintValue;
    use slicer_wasm_host::host::{
        HostExecutionContextBuilder, PaintRegionLayerData, SemanticRegion,
    };
    use std::collections::HashMap;
    use wasmtime::component::Resource;

    fn own<T>(rep: u32) -> Resource<T> {
        Resource::new_own(rep)
    }

    let host_src = std::fs::read_to_string(
        std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src/host.rs"),
    )
    .expect("read slicer-wasm-host src/host.rs");
    assert!(
        !host_src.contains("Box::leak"),
        "host.rs must not Box::leak a String per get_regions lookup (BUG-14)"
    );

    // AC-4: the context is built directly; no Store is needed for a table lookup.
    let mut ctx = HostExecutionContextBuilder::new("paint-key-probe", 0.0, 0.2).build();
    let region = |object_id: &str| SemanticRegion {
        object_id: object_id.to_string(),
        polygons: vec![],
        value: WitPaintValue::Flag(true),
    };
    let data = PaintRegionLayerData {
        regions_by_semantic: HashMap::from([
            (
                "support_enforcer".to_string(),
                vec![region("enforcer-region")],
            ),
            (
                "third_party_route".to_string(),
                vec![region("route-region")],
            ),
        ]),
        ..Default::default()
    };
    let rep = ctx.push_paint_region_layer_view(data).unwrap().rep();

    // A built-in resolves through the registry spelling.
    let regions = HostPaintRegionLayerView::get_regions(
        &mut ctx,
        own(rep),
        WitPaintSemantic::SupportEnforcer,
    )
    .unwrap();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].object_id, "enforcer-region");

    // A Custom name borrows its own payload — the same string the map holds.
    let regions = HostPaintRegionLayerView::get_regions(
        &mut ctx,
        own(rep),
        WitPaintSemantic::Custom("third_party_route".to_owned()),
    )
    .unwrap();
    assert_eq!(regions.len(), 1);
    assert_eq!(regions[0].object_id, "route-region");

    // An unregistered name resolves to no regions.
    let regions = HostPaintRegionLayerView::get_regions(
        &mut ctx,
        own(rep),
        WitPaintSemantic::Custom("unregistered".to_owned()),
    )
    .unwrap();
    assert!(regions.is_empty());
}

#[test]
fn get_regions_rejects_custom_builtin_key_collision() {
    use slicer_wasm_host::host::layer::slicer::ir_handles::ir_handles::HostPaintRegionLayerView;
    use slicer_wasm_host::host::PaintSemantic as WitPaintSemantic;
    use slicer_wasm_host::host::PaintValue as WitPaintValue;
    use slicer_wasm_host::host::{
        HostExecutionContextBuilder, PaintRegionLayerData, SemanticRegion,
    };
    use std::collections::HashMap;
    use wasmtime::component::Resource;

    fn own<T>(rep: u32) -> Resource<T> {
        Resource::new_own(rep)
    }

    let mut ctx = HostExecutionContextBuilder::new("paint-key-collision-probe", 0.0, 0.2).build();
    let region = |object_id: &str| SemanticRegion {
        object_id: object_id.to_string(),
        polygons: vec![],
        value: WitPaintValue::Flag(true),
    };
    let data = PaintRegionLayerData {
        regions_by_semantic: HashMap::from([(
            "support_enforcer".to_string(),
            vec![region("enforcer-region")],
        )]),
        ..Default::default()
    };
    let rep = ctx.push_paint_region_layer_view(data).unwrap().rep();

    for key in [
        "material",
        "fuzzy_skin",
        "support_enforcer",
        "support_blocker",
    ] {
        let error = HostPaintRegionLayerView::get_regions(
            &mut ctx,
            own(rep),
            WitPaintSemantic::Custom(key.to_owned()),
        )
        .expect_err("a Custom name colliding with a built-in registry key must be rejected");
        let message = error.to_string();
        assert!(
            message.contains(key),
            "the rejection for {key:?} must name the colliding key: {message}"
        );
        assert!(
            message.contains("built-in"),
            "the rejection for {key:?} must explain the built-in collision: {message}"
        );
    }

    // A genuine community key still resolves verbatim and repeatedly (no
    // per-lookup leak).
    let community = PaintRegionLayerData {
        regions_by_semantic: HashMap::from([(
            "third_party_route".to_string(),
            vec![region("route-region")],
        )]),
        ..Default::default()
    };
    let community_rep = ctx.push_paint_region_layer_view(community).unwrap().rep();
    for _ in 0..64 {
        let regions = HostPaintRegionLayerView::get_regions(
            &mut ctx,
            own(community_rep),
            WitPaintSemantic::Custom("third_party_route".to_owned()),
        )
        .expect("a genuine non-builtin custom key must be accepted");
        assert_eq!(regions.len(), 1);
        assert_eq!(regions[0].object_id, "route-region");
    }
}
