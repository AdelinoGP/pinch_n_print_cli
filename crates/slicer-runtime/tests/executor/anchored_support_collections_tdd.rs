//! AC-8: off-grid anchored collections from two `Layer::Support` writers
//! (`traditional-support` interfaces and a body holder) accumulate in one layer
//! in commit order instead of the second writer replacing the first.

#![allow(missing_docs)]

use slicer_ir::{
    AnchoredEntity, AnchoredEntityProvenance, AnchoredEventRuntimeHooks, AnchoredGeometryContract,
    ExtrusionRole, LayerStageCommit, OrderedEventCollection, Point3WithWidth, SupportEntry,
    SupportIR, SupportRole,
};
use slicer_runtime::{apply_for_test, LayerArena, StageApplyContext};

fn anchored_entity(local_id: u64, feature: &str, source: &str) -> AnchoredEntity {
    // exhaustive: anchored entity fixture pins every field so transport widening fails here.
    AnchoredEntity {
        local_id,
        anchor_global_layer_index: 3,
        geometry: AnchoredGeometryContract::Planar { z: 2600 },
        input_capabilities: Vec::new(),
        output_capabilities: Vec::new(),
        provenance: AnchoredEntityProvenance {
            requesting_feature: feature.to_string(),
            source_plan_entry: source.to_string(),
        },
        path_points: vec![Point3WithWidth {
            x: 0.0,
            y: 0.0,
            z: 0.26,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        }],
        role: ExtrusionRole::SupportMaterial,
    }
}

fn collection(local_id: u64, feature: &str, source: &str) -> OrderedEventCollection {
    OrderedEventCollection {
        anchor_global_layer_index: 3,
        events: vec![anchored_entity(local_id, feature, source)],
        runtime_hooks: AnchoredEventRuntimeHooks::default(),
    }
}

fn support_commit(family: &str, role: SupportRole) -> LayerStageCommit {
    LayerStageCommit::Support(SupportIR {
        global_layer_index: 3,
        entries: vec![SupportEntry {
            family_id: family.to_string(),
            role,
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn context(module_id: &'static str) -> StageApplyContext<'static> {
    // exhaustive: the apply context pins every field for this commit fixture.
    StageApplyContext {
        stage_id: "Layer::Support",
        module_id,
        layer_index: 3,
        seam_plan: None,
        config_view: None,
        committed_slices: None,
    }
}

#[test]
fn anchored_collections_accumulate_across_support_modules() {
    let mut arena = LayerArena::new();

    let traditional = LayerStageCommit::SupportWithAnchoredEvents {
        support: match support_commit("traditional", SupportRole::TopInterface) {
            LayerStageCommit::Support(support) => support,
            other => unreachable!("fixture must be a Support commit, got {other:?}"),
        },
        anchored_events: vec![collection(
            10,
            "traditional-support-interface",
            "obj1:1:traditional-interface",
        )],
    };
    apply_for_test(
        &mut arena,
        traditional,
        &context("com.core.traditional-support"),
    )
    .expect("traditional-support support+anchored commit must apply");

    let body = LayerStageCommit::SupportWithAnchoredEvents {
        support: match support_commit("traditional", SupportRole::SupportBody) {
            LayerStageCommit::Support(support) => support,
            other => unreachable!("fixture must be a Support commit, got {other:?}"),
        },
        anchored_events: vec![collection(
            20,
            "traditional-support-body-honeycomb",
            "obj1:1:honeycomb-body",
        )],
    };
    apply_for_test(
        &mut arena,
        body,
        &context("com.core.traditional-support-body-honeycomb"),
    )
    .expect("body-holder support+anchored commit must apply");

    let collected = arena
        .take_anchored_event_collections()
        .expect("both commits must leave anchored collections in the arena");
    assert_eq!(
        collected.len(),
        2,
        "the second Support writer must accrete its collection instead of replacing the first"
    );
    let features: Vec<&str> = collected
        .iter()
        .flat_map(|collection| collection.events.iter())
        .map(|event| event.provenance.requesting_feature.as_str())
        .collect();
    assert_eq!(
        features,
        vec![
            "traditional-support-interface",
            "traditional-support-body-honeycomb"
        ],
        "collections must accumulate in commit order"
    );
}
