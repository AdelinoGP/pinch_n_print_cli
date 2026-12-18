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
