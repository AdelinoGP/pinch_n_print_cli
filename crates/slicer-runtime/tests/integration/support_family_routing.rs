//! Behavioral contracts for host-owned mixed support-family routing.

use std::sync::Arc;

use slicer_ir::slice_ir::SupportSourceKey;
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, ExtrusionRole, LayerStageCommit, Point2, Point3WithWidth, Polygon,
    SupportAnalysisIR, SupportEntry, SupportGeometryKey, SupportIR, SupportPlanDeclineReason,
    SupportPlanEntry, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion, SupportRole,
};
use slicer_runtime::{
    layer_executor::{apply_for_test, StageApplyContext},
    LayerArena,
};
use slicer_wasm_host::{
    exact_z_query::ExactZQueryService,
    support_aggregation::{
        aggregate_support_plan_irs_with_policy_attributed, try_aggregate_support_plans,
        FamilyConflictPolicy, OwnershipReason, SupportAggregationInput, SupportPlanProducer,
    },
};

fn polygon(x0: i64, y0: i64, x1: i64, y1: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: x0, y: y0 },
                Point2 { x: x1, y: y0 },
                Point2 { x: x1, y: y1 },
                Point2 { x: x0, y: y1 },
            ],
        },
        holes: Vec::new(),
    }
}

fn entry(
    family_id: &str,
    body_id: &str,
    demand_id: &str,
    object_id: &str,
    region_id: u64,
    body: Option<ExPolygon>,
) -> SupportPlanEntry {
    // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
    SupportPlanEntry {
        global_layer_index: 0,
        object_id: object_id.into(),
        region_id,
        family_id: family_id.into(),
        demand_ids: vec![demand_id.into()],
        body_ids: vec![body_id.into()],
        anchor_layer_index: 0,
        anchor_z: 0,
        roles: body
            .into_iter()
            .map(|region| SupportPlanRoleRegion {
                role: SupportPlanRole::SupportBody,
                regions: vec![region],
            })
            .collect(),
        skeleton: None,
        capabilities: Vec::new(),
        provenance: vec![family_id.into()],
        decline_reason: None,
        variant_chain: Vec::new(),
    }
}

fn plan(entries: Vec<SupportPlanEntry>) -> SupportPlanIR {
    SupportPlanIR {
        entries,
        ..SupportPlanIR::default()
    }
}

/// Fixture model for exact-Z occupancy queries: a closed 10 x 10 mm box
/// spanning z = 50..150 mm.
///
/// It used to be a single triangle lying flat at z = 100 mm. A coplanar
/// triangle has no cross-section at any Z, so `ExactZSupportQuery::occupancy`
/// was empty for every query and the exact-Z occupancy rejection in
/// `validate_entry` could never fire. `invalid_body_degraded`'s occupancy case
/// therefore passed only because the pre-packet-224 `in_routing_cell` rejected
/// any body straddling an absolute grid line — including a 3-unit body at the
/// origin. A solid is required for occupancy to be exercised at all.
///
/// The solid deliberately starts at z = 50 mm: every other test in this file
/// anchors at z = 0, where the cross-section is still empty, so their
/// behaviour is unchanged.
fn exact_z() -> ExactZQueryService {
    let corners = [(0.0_f32, 0.0_f32), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)];
    let mut vertices = Vec::new();
    for z in [50.0_f32, 150.0] {
        for (x, y) in corners {
            vertices.push(slicer_ir::Point3 { x, y, z });
        }
    }
    ExactZQueryService::new(Arc::new(slicer_ir::MeshIR {
        objects: vec![slicer_ir::ObjectMesh {
            id: "object".into(),
            mesh: slicer_ir::IndexedTriangleSet {
                vertices,
                // Winding matches the closed-cube fixture in
                // `slicer_core::algos::mesh_cross_section`'s own tests. The
                // slicer needs consistently wound faces to close a loop; an
                // inconsistently wound box yields an empty cross-section and
                // silently disables the occupancy check this test relies on.
                #[rustfmt::skip]
                indices: vec![
                    0, 1, 2,  0, 2, 3,
                    4, 5, 6,  4, 6, 7,
                    0, 1, 5,  0, 5, 4,
                    1, 2, 6,  1, 6, 5,
                    2, 3, 7,  2, 7, 6,
                    3, 0, 4,  3, 4, 7,
                ],
            },
            // `Transform3d::default()` is the identity since packet 10 step 3;
            // this fixture keeps an explicit diagonal literal so it does not
            // depend on that default (the all-zeros default it once avoided
            // collapsed every vertex onto the origin — the second reason this
            // fixture produced no occupancy).
            transform: slicer_ir::Transform3d {
                matrix: [
                    1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
                ],
            },
            ..slicer_ir::ObjectMesh::default()
        }],
        ..slicer_ir::MeshIR::default()
    }))
}

/// Ownership at the merge point is default-deny: a region with no
/// `family_assignments` row has no owner, so a fixture that expects retention
/// must say who owns what. This grants each entry's
/// `(object_id, region_id, ordered variant_chain)` origin to that entry's own
/// family -- the "no contested region" baseline these routing fixtures assumed
/// before ownership became a declared property. It publishes no
/// `support_territory`, so the territory clipper stays disarmed and the legacy
/// routing/overlap guards are exercised unchanged.
fn family_assignments_for(entries: &[SupportPlanEntry]) -> SupportAnalysisIR {
    SupportAnalysisIR {
        family_assignments: entries
            .iter()
            .map(|entry| {
                (
                    SupportSourceKey {
                        object_id: entry.object_id.clone(),
                        region_id: entry.region_id,
                        variant_chain: entry.variant_chain.clone(),
                    },
                    entry.family_id.clone(),
                )
            })
            .collect(),
        ..SupportAnalysisIR::default()
    }
}

/// One producer per plan, holding the `support-family:<id>` claim for every
/// family that plan writes. Index-parallel to `plans` by construction.
fn producers_for(plans: &[SupportPlanIR]) -> Vec<SupportPlanProducer> {
    plans
        .iter()
        .map(|plan| SupportPlanProducer {
            module_id: "test.support-writer".into(),
            claims: plan
                .entries
                .iter()
                .map(|entry| format!("support-family:{}", entry.family_id))
                .collect(),
        })
        .collect()
}

/// Every entry across `plans`, in plan order.
fn all_entries(plans: &[SupportPlanIR]) -> Vec<SupportPlanEntry> {
    plans
        .iter()
        .flat_map(|plan| plan.entries.iter().cloned())
        .collect()
}

fn aggregate(plans: Vec<SupportPlanIR>) -> (SupportPlanIR, Vec<slicer_ir::Diagnostic>) {
    let exact_z = exact_z();
    let owned = family_assignments_for(&all_entries(&plans));
    let producers = producers_for(&plans);
    aggregate_support_plan_irs_with_policy_attributed(
        plans,
        producers,
        &exact_z,
        Some(&owned),
        FamilyConflictPolicy::Fail,
    )
    .map(|(plan, attributed)| {
        (
            plan,
            attributed
                .into_iter()
                .map(|entry| entry.diagnostic)
                .collect(),
        )
    })
    .unwrap_or_else(|error| {
        (
            SupportPlanIR::default(),
            // exhaustive: mirrors the host wrapper's own 1204 fallback diagnostic; Diagnostic has no Default and FRU would let a new field drift away from the shape under test
            vec![slicer_ir::Diagnostic {
                severity: slicer_ir::DiagnosticSeverity::Error,
                code: 1204,
                layer: None,
                object_id: None,
                message: format!("support family routing mismatch: {error:?}"),
            }],
        )
    })
}

fn support_entry(
    family: &str,
    body: &str,
    demand: &str,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
) -> SupportEntry {
    // exhaustive: support identity contract fixture pins the full family/body/demand/object/region/role tuple
    SupportEntry {
        family_id: family.into(),
        body_id: body.into(),
        demand_ids: vec![demand.into()],
        object_id: "object".into(),
        region_id: 0,
        role: SupportRole::SupportBody,
        // exhaustive: support routing fixture pins the complete IR path
        paths: vec![ExtrusionPath3D {
            points: vec![
                Point3WithWidth {
                    x: x0,
                    y: y0,
                    z: 0.2,
                    width: 1.0,
                    ..Default::default()
                },
                Point3WithWidth {
                    x: x1,
                    y: y1,
                    z: 0.2,
                    width: 1.0,
                    ..Default::default()
                },
            ],
            role: ExtrusionRole::SupportMaterial,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        }],
        variant_chain: Vec::new(),
    }
}

#[test]
fn declared_identity_is_input_order_independent() {
    let plans = vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(1_100_000, 100, 1_100_200, 200)),
        )]),
    ];
    let (forward, diagnostics) = aggregate(plans.clone());
    let (reverse, reverse_diagnostics) = aggregate(plans.into_iter().rev().collect());
    assert!(diagnostics.is_empty());
    assert!(reverse_diagnostics.is_empty());
    let mut forward_entries = forward.entries.clone();
    let mut reverse_entries = reverse.entries.clone();
    forward_entries.sort_by_key(|entry| entry.region_id);
    reverse_entries.sort_by_key(|entry| entry.region_id);
    assert_eq!(
        forward_entries, reverse_entries,
        "routing output must be input-order independent"
    );
    assert_eq!(forward.entries.len(), 2);
    assert!(forward
        .entries
        .iter()
        .any(|e| e.family_id == "tree" && e.demand_ids == ["tree-demand"]));
    assert!(forward
        .entries
        .iter()
        .any(|e| e.family_id == "traditional" && e.demand_ids == ["normal-demand"]));

    let collision = vec![
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(200, 100, 400, 300)),
        )]),
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            2,
            Some(polygon(100, 100, 300, 300)),
        )]),
    ];
    let (collision_forward, diagnostics_forward) = aggregate(collision.clone());
    let (collision_reverse, diagnostics_reverse) = aggregate(collision.into_iter().rev().collect());
    assert_eq!(collision_forward.entries, collision_reverse.entries);
    assert_eq!(diagnostics_forward, diagnostics_reverse);
    assert!(collision_forward.entries.is_empty());
    assert!(diagnostics_forward
        .iter()
        .all(|d| d.code == 1200 || d.code == 1203));
}

#[test]
fn family_attribution() {
    let (output, diagnostics) = aggregate(vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(300, 100, 400, 200)),
        )]),
    ]);
    assert!(diagnostics.is_empty());
    assert_eq!(output.entries.len(), 2);
    for retained in &output.entries {
        assert_eq!(retained.object_id, "object");
        assert_eq!(retained.roles[0].role, SupportPlanRole::SupportBody);
        assert_eq!(retained.demand_ids.len(), 1);
        assert_eq!(retained.body_ids.len(), 1);
    }
    assert!(output
        .entries
        .iter()
        .any(|e| e.family_id == "tree" && e.region_id == 0));
    assert!(output
        .entries
        .iter()
        .any(|e| e.family_id == "traditional" && e.region_id == 1));
}

#[test]
fn same_family_union() {
    let (output, diagnostics) = aggregate(vec![plan(vec![
        entry(
            "tree",
            "shared-body",
            "demand-a",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        ),
        entry(
            "tree",
            "shared-body",
            "demand-b",
            "object",
            1,
            Some(polygon(300, 100, 400, 200)),
        ),
    ])]);
    assert!(diagnostics.is_empty());

    let demands: Vec<_> = output
        .entries
        .iter()
        .flat_map(|e| e.demand_ids.iter())
        .collect();
    assert_eq!(demands, [&"demand-a".to_string(), &"demand-b".to_string()]);
    assert_eq!(
        demands
            .iter()
            .collect::<std::collections::HashSet<_>>()
            .len(),
        2
    );

    let (output, diagnostics) = aggregate(vec![plan(vec![
        entry(
            "tree",
            "cross-cell-body",
            "demand-a",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        ),
        entry(
            "tree",
            "cross-cell-body",
            "demand-b",
            "object",
            1,
            Some(polygon(1_100_000, 100, 1_100_200, 200)),
        ),
    ])]);
    // Both entries are the same planner-emitted complete body (`cross-cell-body`)
    // seen from two demands that happen to sit far apart on the plate. Each is
    // individually well inside one routing cell, so both pass the per-body
    // territory gate; the union then combines them into a single entry carrying
    // both demands. The merged envelope is wider than one cell, but the group is
    // by construction not one planner-emitted body, so the per-body bound does
    // not apply to it — canonical support-island merging (`union_` in
    // OrcaSlicer's `SupportCommon.cpp` / `SupportMaterial.cpp`) caps no size.
    // Previously this asserted `entries.is_empty()` plus two code-1200 unmet
    // diagnostics, which captured the host re-validating merged groups and
    // dropping legitimately-merged demands wholesale.
    //
    // Packet 241b: union is now keyed by DECLARED IDENTITY -- family, layer,
    // object, region and anchor plane -- not by `body_id`. These two entries
    // name regions 0 and 1, which are two owned identities, so they stay two
    // entries. What this fixture pins is unchanged and is still the point:
    // neither demand is dropped, and neither is rejected for the merged
    // envelope spanning more than one cell.
    assert_eq!(output.entries.len(), 2);
    assert!(output
        .entries
        .iter()
        .all(|entry| entry.body_ids == ["cross-cell-body"]));
    assert_eq!(
        output
            .entries
            .iter()
            .flat_map(|entry| entry.demand_ids.iter().cloned())
            .collect::<std::collections::BTreeSet<_>>(),
        ["demand-a".to_string(), "demand-b".to_string()]
            .into_iter()
            .collect()
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");

    let (output, diagnostics) = aggregate(vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(1_100_000, 100, 1_200_000, 200)),
        )]),
    ]);
    assert_eq!(output.entries.len(), 2);
    assert!(diagnostics.is_empty());

    let exact_z = exact_z();
    let plans = vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, (1 << 22) + 101, 200)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(1_100_000, 100, 1_100_200, 200)),
        )]),
    ];
    let owned = family_assignments_for(&all_entries(&plans));
    let structured = try_aggregate_support_plans(SupportAggregationInput {
        producers: producers_for(&plans),
        plans,
        exact_z: &exact_z,
        territory: Some(&owned),
    })
    .expect("structured aggregation");
    assert_eq!(structured.retained.len(), 1);
    assert_eq!(structured.retained[0].family_id, "traditional");
    assert!(structured.retained.iter().all(|e| e.family_id != "tree"));
    let extent_violation: Vec<_> = structured
        .unmet
        .iter()
        .filter(|d| d.reason == "body rejected: max-body-extent violation")
        .collect();
    assert_eq!(extent_violation.len(), 1);
    assert_eq!(extent_violation[0].demand_id, "tree-demand");
    assert_eq!(extent_violation[0].body_id, "tree-body");
    let routing: Vec<_> = structured
        .diagnostics
        .iter()
        .filter(|d| d.reason == "body rejected: max-body-extent violation")
        .collect();
    assert_eq!(routing.len(), 1);
    assert_eq!(routing[0].family_id, "tree");
    assert_eq!(routing[0].body_id, "tree-body");
    assert_eq!(routing[0].demand_id, "tree-demand");
}

// KEEP-review (runtime-reg-merges): pins same-object, same-layer scope; the two-object case is owned by support_cross_family_scope_tdd::different_objects_choosing_different_families_both_survive_xy_overlap (crates/slicer-wasm-host/tests/unit/support_cross_family_scope_tdd.rs).
#[test]
fn cross_family_body_overlap() {
    let (overlap, diagnostics) = aggregate(vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 300, 300)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(200, 200, 400, 400)),
        )]),
    ]);
    assert!(overlap.entries.is_empty());
    assert!(diagnostics.iter().any(|d| d.code == 1200));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == 1200 && d.message.contains("tree-body")));

    let exact_z = exact_z();
    let plans = vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 300, 300)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(200, 200, 400, 400)),
        )]),
    ];
    let owned = family_assignments_for(&all_entries(&plans));
    let structured = try_aggregate_support_plans(SupportAggregationInput {
        producers: producers_for(&plans),
        plans,
        exact_z: &exact_z,
        territory: Some(&owned),
    })
    .expect("structured aggregation");
    let cross_family: Vec<_> = structured
        .diagnostics
        .iter()
        .filter(|d| d.reason == "body rejected: cross-family positive-area overlap")
        .collect();
    assert_eq!(cross_family.len(), 2);
    assert!(cross_family.iter().any(|d| d.family_id == "tree"
        && d.body_id == "tree-body"
        && d.demand_id == "tree-demand"));
    assert!(cross_family.iter().any(|d| d.family_id == "traditional"
        && d.body_id == "normal-body"
        && d.demand_id == "normal-demand"));

    // Ticket 19: the same overlap with host-published territory for region 1
    // is arbitrated by clipping, not by rejecting both sides.
    let analysis = SupportAnalysisIR {
        family_assignments: std::collections::BTreeMap::from([
            (
                SupportSourceKey {
                    object_id: "object".into(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                "tree".to_string(),
            ),
            (
                SupportSourceKey {
                    object_id: "object".into(),
                    region_id: 1,
                    variant_chain: Vec::new(),
                },
                "traditional".to_string(),
            ),
        ]),
        support_territory: std::collections::HashMap::from([(
            SupportGeometryKey {
                global_support_layer_index: 0,
                object_id: "object".into(),
                region_id: 1,
                variant_chain: Vec::new(),
            },
            vec![polygon(200, 200, 400, 400)],
        )]),
        ..SupportAnalysisIR::default()
    };
    let territory_plans = vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 300, 300)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(200, 200, 400, 400)),
        )]),
    ];
    let with_territory = try_aggregate_support_plans(SupportAggregationInput {
        producers: producers_for(&territory_plans),
        plans: territory_plans,
        exact_z: &exact_z,
        territory: Some(&analysis),
    })
    .expect("structured aggregation");
    assert_eq!(with_territory.retained.len(), 2);
    assert!(with_territory.unmet.is_empty());
    assert!(!with_territory.degraded);
    assert!(!with_territory
        .diagnostics
        .iter()
        .any(|d| d.reason == "body rejected: cross-family positive-area overlap"));
    assert_eq!(with_territory.clipped.len(), 1);
    assert_eq!(with_territory.clipped[0].family_id, "tree");

    let (touching, diagnostics) = aggregate(vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 300, 300)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            1,
            Some(polygon(300, 100, 500, 300)),
        )]),
    ]);
    assert_eq!(touching.entries.len(), 2);
    assert!(diagnostics.is_empty());
}

#[test]
fn swept_path_overlap() {
    let mut arena = LayerArena::new();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Support(SupportIR {
            entries: vec![support_entry(
                "tree",
                "tree-body",
                "tree-demand",
                0.0,
                0.0,
                10.0,
                10.0,
            )],
            ..Default::default()
        }),
        // exhaustive: no Default exists; fixture pins every apply-context field
        &StageApplyContext {
            stage_id: "Layer::Support",
            module_id: "tree",
            layer_index: 0,
            seam_plan: None,
            config_view: None,
            committed_slices: None,
        },
    )
    .unwrap();
    apply_for_test(
        &mut arena,
        LayerStageCommit::Support(SupportIR {
            entries: vec![support_entry(
                "traditional",
                "normal-body",
                "normal-demand",
                0.0,
                10.0,
                10.0,
                0.0,
            )],
            ..Default::default()
        }),
        // exhaustive: no Default exists; fixture pins every apply-context field
        &StageApplyContext {
            stage_id: "Layer::Support",
            module_id: "traditional",
            layer_index: 0,
            seam_plan: None,
            config_view: None,
            committed_slices: None,
        },
    )
    .unwrap();
    assert!(arena
        .support()
        .expect("support arena slot")
        .entries
        .is_empty());
    let diagnostics = arena.support_routing_diagnostics();
    assert_eq!(diagnostics.len(), 2);
    assert!(diagnostics
        .iter()
        .all(|d| d.reason == "cross-family swept-path overlap"));
    assert!(diagnostics.iter().any(|d| d.family_id == "tree"
        && d.body_id == "tree-body"
        && d.demand_id == "tree-demand"));
    assert!(diagnostics.iter().any(|d| d.family_id == "traditional"
        && d.body_id == "normal-body"
        && d.demand_id == "normal-demand"));
}

#[test]
fn degraded_diagnostics() {
    for reason in [
        SupportPlanDeclineReason::DeclinedPolicy,
        SupportPlanDeclineReason::NoRoute,
        SupportPlanDeclineReason::Blocked,
        SupportPlanDeclineReason::UnsupportedMode,
    ] {
        let mut declined = entry(
            "tree",
            "declined-body",
            "declined-demand",
            "object",
            0,
            None,
        );
        declined.decline_reason = Some(reason);
        let (output, diagnostics) = aggregate(vec![plan(vec![declined])]);
        assert!(output.entries.is_empty());
        assert!(diagnostics
            .iter()
            .any(|d| d.code == 1201 && d.message.contains(&format!("{:?}", reason))));
    }
}

#[test]
fn mismatched_family_fatal() {
    let exact_z = exact_z();
    let plans = vec![
        plan(vec![entry(
            "tree",
            "tree-body",
            "tree-demand",
            "object",
            0,
            Some(polygon(100, 100, 200, 200)),
        )]),
        plan(vec![entry(
            "traditional",
            "normal-body",
            "normal-demand",
            "object",
            0,
            Some(polygon(300, 100, 400, 200)),
        )]),
    ];
    // The host assigned the single contested region to `traditional`, so the
    // `tree` write is a trespass -- and under `Fail` a trespass publishes
    // nothing at all.
    let owned = SupportAnalysisIR {
        family_assignments: std::collections::BTreeMap::from([(
            SupportSourceKey {
                object_id: "object".into(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            "traditional".to_string(),
        )]),
        ..SupportAnalysisIR::default()
    };
    let producers = producers_for(&plans);
    let result = aggregate_support_plan_irs_with_policy_attributed(
        plans,
        producers,
        &exact_z,
        Some(&owned),
        FamilyConflictPolicy::Fail,
    );
    let error = result.expect_err("two families cannot claim one source region");
    assert_eq!(error.global_layer_index, 0);
    assert_eq!(error.object_id, "object");
    assert_eq!(error.region_id, 0);
    assert_eq!(
        error.family_id, "tree",
        "the error must name the trespassing family"
    );
    assert_eq!(
        error.reason,
        OwnershipReason::WrongFamily {
            owner: "traditional".to_string()
        }
    );
}

#[test]
fn invalid_body_degraded() {
    // Oversized: spans one unit more than MAX_BODY_EXTENT_UNITS (1 << 22)
    // while straddling x = 0, pinning that the bound is size-only.
    let (output, diagnostics) = aggregate(vec![plan(vec![entry(
        "tree",
        "invalid-body",
        "unmet-demand",
        "object",
        0,
        Some(polygon(-((1 << 21) + 1), 0, 1 << 21, 10)),
    )])]);
    assert!(output.entries.is_empty());
    assert!(diagnostics
        .iter()
        .any(|d| d.code == 1200 && d.message.contains("unmet-demand")));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == 1203 && d.message.contains("invalid-body")));

    // Exact-Z occupancy. `anchor_z` = 1_000_000 units = 100 mm, which cuts the
    // fixture solid and yields a 10 x 10 mm occupancy square (0..100_000
    // units). The body sits at 1..2 mm, wholly inside that square, so it
    // collides. Its extent is 10_000 units, far under MAX_BODY_EXTENT_UNITS
    // (1 << 22), so max-body-extent rejection cannot be what drops it.
    let mut occupied = entry(
        "tree",
        "occupied-body",
        "occupied-demand",
        "object",
        1,
        Some(polygon(10_000, 10_000, 20_000, 20_000)),
    );
    occupied.anchor_z = 1_000_000;
    let (output, diagnostics) = aggregate(vec![plan(vec![occupied.clone()])]);
    assert!(output.entries.is_empty());
    assert!(diagnostics
        .iter()
        .any(|d| d.code == 1200 && d.message.contains("occupied-demand")));

    // Assert the *reason*, not merely the drop: the structured aggregation
    // reports why each body was rejected.
    let exact_z = exact_z();
    let plans = vec![plan(vec![occupied])];
    let owned = family_assignments_for(&all_entries(&plans));
    let structured = try_aggregate_support_plans(SupportAggregationInput {
        producers: producers_for(&plans),
        plans,
        exact_z: &exact_z,
        territory: Some(&owned),
    })
    .expect("structured aggregation");
    assert!(structured.retained.is_empty());
    assert_eq!(
        structured
            .unmet
            .iter()
            .map(|d| d.reason.as_str())
            .collect::<Vec<_>>(),
        ["body rejected: exact-Z occupancy"],
        "occupied body must be dropped for occupancy, not max-body-extent: {:?}",
        structured.unmet
    );

    // Control: the same body shape at the same Z but clear of the solid's
    // 0..10 mm footprint is retained. Without this, an unconditional rejection
    // would satisfy the assertions above.
    let mut clear = entry(
        "tree",
        "clear-body",
        "clear-demand",
        "object",
        2,
        Some(polygon(200_000, 200_000, 210_000, 210_000)),
    );
    clear.anchor_z = 1_000_000;
    let (output, diagnostics) = aggregate(vec![plan(vec![clear])]);
    assert_eq!(
        output.entries.len(),
        1,
        "body clear of occupancy must survive: {diagnostics:?}"
    );
    assert_eq!(output.entries[0].body_ids, ["clear-body"]);
    assert!(diagnostics.is_empty());
}
