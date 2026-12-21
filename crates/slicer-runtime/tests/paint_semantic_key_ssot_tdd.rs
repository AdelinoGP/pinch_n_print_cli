//! Cross-mapping SSOT test (packet 14, AC-2): every surviving `PaintSemantic`
//! mapping entry point must emit one identical string per semantic, pinned
//! against a hand-written literal table — never against `PaintSemantic::key()`
//! itself, so a drift in any one owner fails here.
//!
//! Entry points covered, per semantic:
//! - `PaintSemantic::key()` (`crates/slicer-ir/src/paint_wire.rs`)
//! - `slicer_wasm_host::marshal::ir_to_wit_paint_layer_view` /
//!   `ir_to_wit_paint_stroke_view` (the guest-facing wire spelling)
//! - `slicer_scheduler::paint_semantic_namespace_key` (the kept-`pub` delegate)
//! - the chain name `execute_region_mapping_inner` emits
//!   (`crates/slicer-core/src/algos/region_mapping.rs`)
//! - `compose_variants`' chain name
//!   (`crates/slicer-core/src/algos/paint_segmentation/compose_variants.rs`)
//!
//! The region-mapping leg is not circular: `scan_paint_data` gates each paint
//! layer on `aggregated_region_split.contains_key(layer.semantic.key())`, so
//! keying the aggregate by the hand-written literal means a wrong `key()`
//! spelling drops the semantic entirely and no painted chain is emitted.

#![allow(missing_docs)]

use std::collections::BTreeMap;

use slicer_core::algos::paint_segmentation::compose_variants::{compose_variants, SemanticOutput};
use slicer_core::algos::region_mapping::{
    execute_region_mapping_inner, RegionMappingPlanProjection, DEFAULT_REGION_MAP_CAP,
};
use slicer_ir::{
    ActiveRegion, ExPolygon, FacetPaintData, GlobalLayer, LayerPlanIR, ObjectMesh, PaintLayer,
    PaintSemantic, PaintStroke, PaintValue, Point2, Polygon, ResolvedConfig, SemVer,
};
use slicer_scheduler::manifest::RegionSplitValueType;
use slicer_scheduler::region_split::AggregatedRegionSplitEntry;

/// AC-2's hand-written literal oracle: `(expected key, semantic)`. The
/// expected strings live only in this table; no entry point under test may
/// feed them.
fn cases() -> Vec<(&'static str, PaintSemantic)> {
    vec![
        ("material", PaintSemantic::Material),
        ("fuzzy_skin", PaintSemantic::FuzzySkin),
        ("support_enforcer", PaintSemantic::SupportEnforcer),
        ("support_blocker", PaintSemantic::SupportBlocker),
        (
            "third_party_route",
            PaintSemantic::Custom("third_party_route".to_string()),
        ),
        (
            "seam_enforcer",
            PaintSemantic::Custom("seam_enforcer".to_string()),
        ),
    ]
}

fn paint_layer(semantic: &PaintSemantic) -> PaintLayer {
    PaintLayer {
        semantic: semantic.clone(),
        facet_values: vec![Some(PaintValue::Flag(true))],
        strokes: vec![],
    }
}

fn paint_stroke(semantic: &PaintSemantic) -> PaintStroke {
    PaintStroke {
        triangles: vec![],
        semantic: semantic.clone(),
        value: PaintValue::Flag(true),
    }
}

/// One-layer, one-object, one-region plan (mirrors the region-mapping test
/// idiom in `crates/slicer-core/tests/algo_region_mapping_tdd.rs`).
fn single_region_plan(object_id: &str) -> LayerPlanIR {
    LayerPlanIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layers: vec![GlobalLayer {
            index: 0,
            z: 0.0,
            active_regions: vec![ActiveRegion {
                object_id: object_id.to_string(),
                region_id: 0,
                resolved_config: ResolvedConfig::default(),
                effective_layer_height: 0.2,
                ..Default::default()
            }],
            ..Default::default()
        }],
        object_participation: Default::default(),
    }
}

fn painted_object(object_id: &str, semantic: &PaintSemantic) -> ObjectMesh {
    ObjectMesh {
        id: object_id.to_string(),
        paint_data: Some(FacetPaintData {
            layers: vec![paint_layer(semantic)],
        }),
        ..Default::default()
    }
}

/// The aggregate keyed by the hand-written literal, so the region-mapping
/// leg can only emit a painted chain when `key()` spells the semantic
/// exactly as the literal table says.
fn aggregated_for(expected_key: &str) -> BTreeMap<String, AggregatedRegionSplitEntry> {
    BTreeMap::from([(
        expected_key.to_string(),
        AggregatedRegionSplitEntry {
            priority: 100,
            value_type: RegionSplitValueType::ToolIndex,
            declaring_modules: Vec::new(),
        },
    )])
}

/// Chain names `execute_region_mapping_inner` emits for this semantic:
/// every `variant_chain` name across the region map's painted keys.
fn region_mapping_chain_names(semantic: &PaintSemantic, expected_key: &str) -> Vec<String> {
    let plan = single_region_plan("obj-a");
    let stage_invocations: Vec<(slicer_ir::StageId, Vec<slicer_ir::ModuleInvocation>)> = vec![];
    let projection = RegionMappingPlanProjection {
        stage_invocations: &stage_invocations,
    };
    let objects = vec![painted_object("obj-a", semantic)];
    let region_map = execute_region_mapping_inner(
        &plan,
        &projection,
        &BTreeMap::new(),
        &aggregated_for(expected_key),
        &objects,
        None,
        DEFAULT_REGION_MAP_CAP,
        None,
    )
    .expect("region mapping must succeed");
    let mut names: Vec<String> = region_map
        .entries
        .keys()
        .flat_map(|key| key.variant_chain.iter().map(|(name, _)| name.clone()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// One axis-aligned rectangle as an `ExPolygon` (mm in, internal units out).
fn rect(x0_mm: f32, y0_mm: f32, x1_mm: f32, y1_mm: f32) -> ExPolygon {
    let p = |x: f32, y: f32| Point2::from_mm(x, y);
    ExPolygon {
        contour: Polygon {
            points: vec![
                p(x0_mm, y0_mm),
                p(x1_mm, y0_mm),
                p(x1_mm, y1_mm),
                p(x0_mm, y1_mm),
            ],
        },
        holes: vec![],
    }
}

/// Chain names `compose_variants` emits for this semantic: every chain-key
/// name across the per-layer maps, excluding the empty BASE chain.
fn compose_variants_chain_names(semantic: &PaintSemantic) -> Vec<String> {
    let output = SemanticOutput {
        semantic: semantic.clone(),
        value: PaintValue::Flag(true),
        per_layer: vec![vec![rect(0.0, 0.0, 0.5, 1.0)]],
    };
    let result = compose_variants(&[vec![rect(0.0, 0.0, 1.0, 1.0)]], &[output]);
    assert_eq!(result.len(), 1, "one layer in, one layer map out");
    let mut names: Vec<String> = result[0]
        .keys()
        .flat_map(|chain| chain.iter().map(|(name, _)| name.clone()))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// Every mapping entry point's emitted string(s) for one semantic, labelled
/// by entry point so a failure names the drifting owner.
fn all_mapping_strings(
    semantic: &PaintSemantic,
    expected_key: &str,
) -> Vec<(&'static str, String)> {
    let mut out: Vec<(&'static str, String)> = vec![
        ("PaintSemantic::key", semantic.key().to_owned()),
        (
            "ir_to_wit_paint_layer_view",
            slicer_wasm_host::marshal::ir_to_wit_paint_layer_view(&paint_layer(semantic)).semantic,
        ),
        (
            "ir_to_wit_paint_stroke_view",
            slicer_wasm_host::marshal::ir_to_wit_paint_stroke_view(&paint_stroke(semantic))
                .semantic,
        ),
        (
            "paint_semantic_namespace_key",
            slicer_scheduler::paint_semantic_namespace_key(semantic),
        ),
    ];
    for name in region_mapping_chain_names(semantic, expected_key) {
        out.push(("execute_region_mapping_inner chain", name));
    }
    for name in compose_variants_chain_names(semantic) {
        out.push(("compose_variants chain", name));
    }
    out
}

#[test]
fn every_mapping_agrees_with_the_registry() {
    for (expected, semantic) in cases() {
        let strings = all_mapping_strings(&semantic, expected);
        // Non-vacuous: all six entry points produced at least one string,
        // and both chain-emitting legs produced a painted chain.
        assert!(
            strings.len() >= 6,
            "{semantic:?}: expected all six entry points to emit, got {strings:?}"
        );
        for (entry_point, emitted) in &strings {
            assert_eq!(
                emitted, expected,
                "{semantic:?}: {entry_point} emitted {emitted:?} but the registry \
                 literal is {expected:?}"
            );
        }
    }

    // AC-2's aliasing pin: `SupportEnforcer` and `Custom("seam_enforcer")`
    // must never collapse onto each other's spelling on any entry point.
    let enforcer = all_mapping_strings(&PaintSemantic::SupportEnforcer, "support_enforcer");
    let seam = all_mapping_strings(
        &PaintSemantic::Custom("seam_enforcer".to_string()),
        "seam_enforcer",
    );
    assert!(
        enforcer.iter().all(|(_, s)| s == "support_enforcer"),
        "SupportEnforcer must map only to \"support_enforcer\": {enforcer:?}"
    );
    assert!(
        seam.iter().all(|(_, s)| s == "seam_enforcer"),
        "Custom(\"seam_enforcer\") must map only to \"seam_enforcer\": {seam:?}"
    );
    assert!(
        !enforcer.iter().any(|(_, s)| s == "seam_enforcer"),
        "SupportEnforcer must never emit the seam_enforcer spelling: {enforcer:?}"
    );
    assert!(
        !seam.iter().any(|(_, s)| s == "support_enforcer"),
        "Custom(\"seam_enforcer\") must never emit the support_enforcer spelling: {seam:?}"
    );
}
