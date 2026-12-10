//! AC-N2: disabled support produces no support artifacts or paths.
//!
//! Evidence-bearing absence: the same wedge fixture, planner and real
//! `Layer::Support` renderer run twice — once with `enable_support = true` and
//! once with `false`. The enabled run proves this fixture can grow candidates,
//! plan entries and rendered support geometry, so the disabled run's silence is
//! attributable to the flag rather than to a fixture that never had anything to
//! emit.

use slicer_ir::{ExtrusionRole, LayerCollectionIR};
use slicer_runtime::run::PrepassContext;
use slicer_runtime::{
    execute_per_layer_with_anchored_events, ExecutionPlan, NoopLayerProgressSink,
};

use crate::common::support_wedge;

/// Clone the context's real plan and keep only the per-layer `Layer::Support`
/// stage, so the run exercises the renderer that consumes the planner's
/// entries instead of a hand-built stage.
fn support_only_plan(ctx: &PrepassContext) -> ExecutionPlan {
    let mut plan = ctx.plan.clone();
    plan.per_layer_stages
        .retain(|stage| stage.stage_id == "Layer::Support");
    assert!(
        !plan.per_layer_stages.is_empty(),
        "the loaded core modules must provide a Layer::Support stage"
    );
    plan
}

fn support_material_entities(layers: &[LayerCollectionIR]) -> usize {
    layers
        .iter()
        .flat_map(|layer| layer.ordered_entities.iter())
        .filter(|entity| entity.role == ExtrusionRole::SupportMaterial)
        .count()
}

pub fn support_disabled_no_output() {
    let enabled = support_wedge::prepare_wedge_context(true);
    let enabled_candidates = enabled
        .blackboard
        .support_analysis()
        .expect("support analysis must be committed")
        .candidates
        .len();
    let enabled_entries = enabled
        .blackboard
        .support_plan()
        .expect("SupportPlanIR must be committed")
        .entries
        .len();
    assert!(
        enabled_candidates > 0,
        "enable_support=true must produce support candidates on the wedge"
    );
    assert!(
        enabled_entries > 0,
        "enable_support=true must produce support plan entries on the wedge"
    );

    let enabled_plan = support_only_plan(&enabled);
    let (enabled_layers, _enabled_audits, enabled_events) = execute_per_layer_with_anchored_events(
        &enabled_plan,
        &enabled.blackboard,
        &enabled.layer_runner,
        &NoopLayerProgressSink,
        &enabled.wasm_handles,
        &[],
    )
    .expect("enabled support layer execution must succeed");
    assert!(
        !enabled_layers.is_empty(),
        "the wedge must execute at least one global layer"
    );
    let enabled_support_entities = support_material_entities(&enabled_layers);
    assert!(
        enabled_support_entities > 0,
        "enable_support=true must render at least one SupportMaterial entity; \
         observed {enabled_support_entities} over {} layers \
         (candidates: {enabled_candidates}, plan entries: {enabled_entries})",
        enabled_layers.len()
    );

    let disabled = support_wedge::prepare_wedge_context(false);
    let disabled_candidates = disabled
        .blackboard
        .support_analysis()
        .expect("support analysis must be committed")
        .candidates
        .len();
    let disabled_entries = disabled
        .blackboard
        .support_plan()
        .expect("SupportPlanIR must be committed")
        .entries
        .len();
    let disabled_plan = support_only_plan(&disabled);
    let (disabled_layers, _disabled_audits, disabled_events) =
        execute_per_layer_with_anchored_events(
            &disabled_plan,
            &disabled.blackboard,
            &disabled.layer_runner,
            &NoopLayerProgressSink,
            &disabled.wasm_handles,
            &[],
        )
        .expect("disabled support layer execution must succeed");
    assert_eq!(
        disabled_candidates, 0,
        "enable_support=false must produce no support candidates"
    );
    assert_eq!(
        disabled_entries, 0,
        "enable_support=false must produce no support plan entries"
    );
    let disabled_support_entities = support_material_entities(&disabled_layers);
    assert_eq!(
        disabled_support_entities,
        0,
        "enable_support=false must render no SupportMaterial entity; \
         observed {disabled_support_entities} over {} layers",
        disabled_layers.len()
    );
    // Anchored events are structurally empty on this fixture: the enabled run
    // emits none either (2158 SupportMaterial entities, 0 anchored events). This
    // pair therefore documents a structural property rather than a contrast;
    // the enabled/disabled distinction is carried by the entity counts above.
    assert!(
        enabled_events.is_empty(),
        "the wedge fixture must not emit anchored events; observed {}",
        enabled_events.len()
    );
    assert!(
        disabled_events.is_empty(),
        "enable_support=false must emit no anchored events; observed {}",
        disabled_events.len()
    );
    assert_eq!(
        enabled_layers.len(),
        disabled_layers.len(),
        "both runs must execute every global layer"
    );
}
