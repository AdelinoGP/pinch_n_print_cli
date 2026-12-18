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
