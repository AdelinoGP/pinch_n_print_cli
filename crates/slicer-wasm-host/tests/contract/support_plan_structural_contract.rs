// Structural SupportPlanIR contract: plans carry analysis geometry and metadata,
// never printable nozzle-width paths.

use slicer_wasm_host::host::prepass_support_geometry::SupportPlanEntry;
use slicer_wasm_host::host::prepass_support_geometry::slicer::prepass_support_geometry::support_geometry_types::{
    SupportPlanRole, SupportPlanRoleRegion, SupportPlanSkeleton,
};
use slicer_wasm_host::host::{prepass_support_geometry, HostExecutionContextBuilder};

use slicer_ir::{
    Point3 as IrPoint3, SupportPlanEntry as IrSupportPlanEntry,
    SupportPlanSkeleton as IrSupportPlanSkeleton,
};
use slicer_wasm_host::host::layer_infill::slicer::support_queries::support_queries::HostSupportQueryView as InfillWorldQueryView;
use slicer_wasm_host::host::layer_support::slicer::support_queries::support_queries::HostSupportQueryView as SupportWorldQueryView;
use slicer_wasm_host::host::SupportQueryViewData;
use std::collections::HashMap;

fn structural_entry() -> SupportPlanEntry {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    SupportPlanEntry {
        global_layer_index: 3,
        object_id: "object-a".into(),
        region_id: "7".into(),
        // empty is exact, never a wildcard
        variant_chain: Vec::new(),
        family_id: "tree".into(),
        demand_ids: vec!["demand-1".into()],
        body_ids: vec!["body-1".into()],
        anchor_layer_index: 3,
        anchor_z: 42_000,
        roles: vec![
            SupportPlanRoleRegion {
                role: SupportPlanRole::SupportBody,
                regions: vec![],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::TopInterface,
                regions: vec![],
            },
            SupportPlanRoleRegion {
                role: SupportPlanRole::BottomInterface,
                regions: vec![],
            },
        ],
        skeleton: Some(SupportPlanSkeleton {
            points: vec![],
            wall_counts: vec![],
        }),
        capabilities: vec!["anchored-entity".into()],
        provenance: vec!["support-analysis".into()],
        decline_reason: None,
    }
}

#[test]
pub fn support_plan_structural_contract() {
    let mut ctx = HostExecutionContextBuilder::new("test.prepass", 0.2, 0.2).build();
    let handle = ctx
        .push_support_geometry_output()
        .expect("support output handle");
    let entry = structural_entry();
    prepass_support_geometry::HostSupportGeometryOutput::push_support_plan_entry(
        &mut ctx,
        handle,
        entry.clone(),
    )
    .expect("wasmtime call")
    .expect("valid structural entry");

    let entries = ctx.support_plan_entries();
    assert_eq!(entries.len(), 1);
    let harvested = &entries[0];
    assert_eq!(harvested.family_id, entry.family_id);
    assert_eq!(harvested.demand_ids, entry.demand_ids);
    assert_eq!(harvested.body_ids, entry.body_ids);
    assert_eq!(harvested.anchor_layer_index, entry.anchor_layer_index);
    assert_eq!(harvested.anchor_z, entry.anchor_z);
    assert_eq!(harvested.roles.len(), 3);
    assert!(harvested.skeleton.is_some());
    assert_eq!(harvested.capabilities, entry.capabilities);
    assert_eq!(harvested.provenance, entry.provenance);
    assert!(harvested.decline_reason.is_none());
    // The structural WIT record has no ExtrusionPath3D/nozzle-width field.
}

// ── AC-N4 (packet 11, step 2): a malformed skeleton reaching the host→guest
// marshal is a typed error the guest sees at the call, never a host panic ──

fn ir_support_entry(skeleton: IrSupportPlanSkeleton) -> IrSupportPlanEntry {
    // exhaustive: support-plan identity fixture; slicer_ir::SupportPlanEntry has
    // no Default impl and FRU would let a new plan field default silently
    IrSupportPlanEntry {
        global_layer_index: 3,
        object_id: "object-a".into(),
        region_id: 7,
        family_id: "tree".into(),
        demand_ids: vec!["demand-1".into()],
        body_ids: vec!["body-1".into()],
        anchor_layer_index: 3,
        anchor_z: 42_000,
        roles: Vec::new(),
        skeleton: Some(skeleton),
        capabilities: Vec::new(),
        provenance: Vec::new(),
        decline_reason: None,
        variant_chain: Vec::new(),
    }
}

#[test]
fn support_plan_query_view_rejects_a_mismatched_skeleton() {
    // One map holding both the malformed entry (key "7") and a well-formed
    // entry (key "8"); `Resource` handles are neither Copy nor Clone, so each
    // accessor call pushes its own copy of this view.
    fn query_view_data() -> SupportQueryViewData {
        let point = |z: f32| IrPoint3 { x: 0.0, y: 0.0, z };
        let mut entries: HashMap<
            (String, String, Vec<(String, slicer_ir::PaintValue)>),
            Vec<IrSupportPlanEntry>,
        > = HashMap::new();
        // Two points against one wall count: the paired vectors disagree.
        entries.insert(
            ("object-a".to_string(), "7".to_string(), Vec::new()),
            vec![ir_support_entry(IrSupportPlanSkeleton {
                points: vec![point(0.1), point(0.2)],
                wall_counts: vec![1],
            })],
        );
        // Same shape with agreeing lengths: two points, two wall counts.
        entries.insert(
            ("object-a".to_string(), "8".to_string(), Vec::new()),
            vec![ir_support_entry(IrSupportPlanSkeleton {
                points: vec![point(0.1), point(0.2)],
                wall_counts: vec![1, 2],
            })],
        );
        SupportQueryViewData {
            support_plan_entries: entries,
            ..Default::default()
        }
    }

    let mut ctx = HostExecutionContextBuilder::new("test.support-query-view", 0.2, 0.2).build();

    // Both world impls share the projection macro: the mismatch must surface
    // as a typed Err carrying both lengths, not a panic.
    let handle = ctx
        .push_support_query_view(query_view_data())
        .expect("push support query view");
    let err = SupportWorldQueryView::support_plan_entries(
        &mut ctx,
        handle,
        "object-a".to_string(),
        "7".to_string(),
        Vec::new(),
    )
    .expect_err("a mismatched skeleton must be an Err, not a panic");
    let message = err.to_string();
    assert!(
        message.contains("wall-counts length 1"),
        "error must carry the wall-count-side length, got: {message}"
    );
    assert!(
        message.contains("points length 2"),
        "error must carry the point-side length, got: {message}"
    );

    let handle = ctx
        .push_support_query_view(query_view_data())
        .expect("push support query view");
    let infill_err = InfillWorldQueryView::support_plan_entries(
        &mut ctx,
        handle,
        "object-a".to_string(),
        "7".to_string(),
        Vec::new(),
    )
    .expect_err("the infill world impl must also reject, not panic");
    assert!(
        infill_err.to_string().contains("points length 2"),
        "infill world error must carry both lengths, got: {infill_err}"
    );

    // A well-formed entry in the same map still projects with matching
    // points / wall_counts lengths.
    let handle = ctx
        .push_support_query_view(query_view_data())
        .expect("push support query view");
    let views = SupportWorldQueryView::support_plan_entries(
        &mut ctx,
        handle,
        "object-a".to_string(),
        "8".to_string(),
        Vec::new(),
    )
    .expect("a well-formed skeleton must still project");
    assert_eq!(views.len(), 1);
    let skeleton = views[0].skeleton.as_ref().expect("skeleton projected");
    assert_eq!(skeleton.points.len(), 2);
    assert_eq!(skeleton.wall_counts.len(), 2);
}
