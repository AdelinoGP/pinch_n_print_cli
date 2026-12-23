#![allow(missing_docs)]
//! Regression guard: the native `Layer::Infill` dispatch must resolve each
//! region's held fill-claim set per-region (against the configured fill
//! holder), not hand every module its full declared claim set.
//!
//! Root cause (fixed): `build_native_layer_request` set `held_claims =
//! module.claims` (the module's *declared* claims) for every region. Since
//! `should_emit(role)` gates on the held set, every infill module then saw
//! itself as holding all its fill claims on every region and emitted over
//! areas claimed by other modules. The wasm leg already resolved held claims
//! per-region via `held_claims_for`; the native leg now shares the same
//! `resolve_layer_held_claims_map`.

use std::sync::Arc;

use gyroid_infill::GyroidInfill;
use rectilinear_infill::RectilinearInfill;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, LayerStageCommit, Point2, Polygon, SliceIR, SlicedRegion,
    StageId,
};
use slicer_runtime::{
    Blackboard, CompiledModuleBuilder, CompiledModuleLive, LayerArena, LayerStageRunner,
    WasmInstancePool, WasmRuntimeDispatcher,
};

use crate::common::wasm_cache;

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

fn config() -> Arc<ConfigView> {
    // Bound-view shape (packet 06 5c-prime): this view feeds both the
    // gyroid and rectilinear native entries, so it carries the union of
    // their contract-required reads at manifest defaults
    // (`make_config` in
    // `modules/core-modules/gyroid-infill/tests/gyroid_infill_tdd.rs` and
    // `baseline_config` in
    // `modules/core-modules/rectilinear-infill/tests/rectilinear_infill_tdd.rs`),
    // with this test's density/line_width winning.
    Arc::new(ConfigView::from_map(
        [
            ("sparse_infill_density".into(), ConfigValue::Float(50.0)),
            // Declared required reads since the guests' config-literal
            // fallbacks migrated to `require_*` (gyroid-infill.toml /
            // rectilinear-infill.toml manifest defaults). Density stays the
            // canonical percent key (50 = 50%); the angle/speed keys carry
            // their canonical Orca names.
            ("infill_direction".into(), ConfigValue::Float(45.0)),
            ("sparse_infill_speed".into(), ConfigValue::Float(60.0)),
            ("bridge_speed".into(), ConfigValue::Float(25.0)),
            ("top_surface_speed".into(), ConfigValue::Float(60.0)),
            (
                "internal_solid_infill_speed".into(),
                ConfigValue::Float(60.0),
            ),
            ("internal_bridge_angle".into(), ConfigValue::Float(0.0)),
            ("infill_shift_step".into(), ConfigValue::Float(0.0)),
            ("line_width".into(), ConfigValue::Float(0.4)),
            ("nozzle_diameter".into(), ConfigValue::Float(0.4)),
            ("bridge_line_width".into(), ConfigValue::Float(0.0)),
            ("initial_layer_line_width".into(), ConfigValue::Float(0.0)),
            ("bridge_density".into(), ConfigValue::Float(1.0)),
            ("bridge_flow".into(), ConfigValue::Float(1.0)),
            ("thick_bridges".into(), ConfigValue::Bool(false)),
            ("internal_bridge_density".into(), ConfigValue::Float(1.0)),
            ("internal_bridge_flow".into(), ConfigValue::Float(1.0)),
            ("thick_internal_bridges".into(), ConfigValue::Bool(true)),
            (
                "dont_filter_internal_bridges".into(),
                ConfigValue::Bool(false),
            ),
            ("enable_extra_bridge_layer".into(), ConfigValue::Bool(false)),
        ]
        .into_iter()
        .collect(),
    ))
}

fn slice_with_sparse_region() -> SliceIR {
    let sq = square();
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj".into(),
            region_id: 0,
            polygons: vec![sq.clone()],
            infill_areas: vec![sq.clone()],
            sparse_infill_area: vec![sq.clone()],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

/// Run the native `Layer::Infill` dispatch for `module_id` with the given
/// declared claims, returning the total sparse-path count emitted.
fn native_sparse_count(module_id: &str, claims: Vec<String>) -> usize {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let mut blackboard = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    let mut arena = LayerArena::new();
    arena
        .set_slice(slice_with_sparse_region())
        .expect("set slice");

    let cfg = config();
    let slice = arena.slice().expect("staged slice");
    let mut map = slicer_ir::RegionMapIR::default();
    let config = map.intern_config(slicer_ir::ResolvedConfig {
        sparse_fill_holder: "rectilinear-infill".into(),
        extensions: cfg
            .iter_entries()
            .map(|(k, v)| (k.to_owned(), v.clone()))
            .collect(),
        ..Default::default()
    });
    let region = &slice.regions[0];
    map.entries.insert(
        slicer_ir::RegionKey {
            global_layer_index: slice.global_layer_index,
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
        },
        slicer_ir::RegionPlan {
            config,
            ..Default::default()
        },
    );
    blackboard
        .commit_region_map(Arc::new(map))
        .expect("commit exact sparse holder config");
    blackboard
        .commit_slice_ir(Arc::new(vec![slice.clone()]))
        .expect("commit selection slice");
    let module = CompiledModuleBuilder::new(module_id)
        .claims(claims)
        .config_view(Arc::clone(&cfg))
        .build();
    let live = CompiledModuleLive::new(
        module.module_id(),
        WasmInstancePool::placeholder(),
        None,
        module.claims(),
        Arc::clone(module.config_view()),
    )
    .with_native_entry(match module_id {
        "com.core.gyroid-infill" => GyroidInfill::__slicer_native_entry(),
        "com.core.rectilinear-infill" => RectilinearInfill::__slicer_native_entry(),
        other => panic!("unhandled module {other}"),
    });

    let layer = slicer_ir::GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".into();
    let index =
        crate::common::selection_for_module(&stage, &layer, &module, &blackboard, None, None)
            .expect("build fixture selection");
    let selection = index
        .selection_for(layer.index, module.module_id())
        .expect("fixture selection");
    let input = crate::common::layer_input(&blackboard, &arena, selection);
    let result = LayerStageRunner::run_stage(&dispatcher, &stage, &layer, &live, input)
        .expect("native dispatch");
    match result {
        None => 0,
        Some(LayerStageCommit::Infill(infill)) => {
            infill.regions.iter().map(|r| r.sparse_infill.len()).sum()
        }
        Some(other) => panic!("unexpected commit {other:?}"),
    }
}

/// Negative: gyroid declares `claim:sparse-fill` but the default region's
/// `sparse_fill_holder` is `rectilinear-infill`, so gyroid holds nothing and
/// must emit zero sparse paths. Pre-fix this emitted 21 paths (the bug).
#[test]
fn native_gyroid_holds_nothing_by_default() {
    let count = native_sparse_count(
        "com.core.gyroid-infill",
        vec!["claim:sparse-fill".to_string()],
    );
    assert_eq!(
        count, 0,
        "gyroid holds no fill claim on a default region (sparse_fill_holder=rectilinear), \
         but native dispatch emitted {count} sparse paths — held_claims not resolved"
    );
}

/// Positive: rectilinear is the default `sparse_fill_holder`, so it holds the
/// claim and must still emit sparse paths. Guards against the fix over-suppressing.
#[test]
fn native_rectilinear_holds_sparse_by_default() {
    let count = native_sparse_count(
        "com.core.rectilinear-infill",
        vec!["claim:sparse-fill".to_string()],
    );
    assert!(
        count > 0,
        "rectilinear is the default sparse_fill_holder; expected ≥1 sparse path, got {count}"
    );
}
