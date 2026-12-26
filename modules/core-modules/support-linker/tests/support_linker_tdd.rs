#![allow(missing_docs)]

//! AC-7: `support-linker` links traditional `SupportBody` paths along their
//! half-spacing-inset `SupportPlanIR` boundary and forwards every other entry.

use std::sync::Arc;

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    Polygon, SupportEntry, SupportPlanEntry, SupportPlanIR, SupportPlanRole, SupportPlanRoleRegion,
    SupportRole,
};
use slicer_sdk::builders::SupportOutputBuilder;
use slicer_sdk::test_prelude::*;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SupportPlanView;
use support_linker::SupportLinker;

fn config() -> ConfigView {
    config_with(&[
        ("line_width", ConfigValue::Float(0.4)),
        ("support_line_width", ConfigValue::Float(0.0)),
        ("nozzle_diameter", ConfigValue::Float(0.4)),
        ("layer_height", ConfigValue::Float(0.2)),
    ])
}

fn square(size_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(size_mm, 0.0),
                Point2::from_mm(size_mm, size_mm),
                Point2::from_mm(0.0, size_mm),
            ],
        },
        holes: vec![],
    }
}

fn plan(region_1_size_mm: Option<f32>) -> SupportPlanIR {
    let entries = region_1_size_mm
        .map(|size| {
            vec![
                // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
                SupportPlanEntry {
                    global_layer_index: 0,
                    object_id: "obj1".into(),
                    region_id: 1,
                    family_id: "traditional".into(),
                    demand_ids: vec!["demand-1".into()],
                    body_ids: vec!["body-1".into()],
                    anchor_layer_index: 0,
                    anchor_z: 3000,
                    roles: vec![SupportPlanRoleRegion {
                        role: SupportPlanRole::SupportBody,
                        regions: vec![square(size)],
                    }],
                    skeleton: None,
                    capabilities: vec![],
                    provenance: vec!["test".into()],
                    decline_reason: None,
                    variant_chain: Vec::new(),
                },
            ]
        })
        .unwrap_or_default();
    SupportPlanIR {
        entries,
        ..Default::default()
    }
}

fn path(points: Vec<(f32, f32, f32)>, role: ExtrusionRole, width: f32) -> ExtrusionPath3D {
    // exhaustive: support-linker path fixture pins every ExtrusionPath3D contract field
    ExtrusionPath3D {
        points: points
            .into_iter()
            .map(|(x, y, z)| Point3WithWidth {
                x,
                y,
                z,
                width,
                flow_factor: 1.0,
                ..Default::default()
            })
            .collect(),
        role,
        speed_factor: 1.0,
        tool_index: None,
        order_lock: None,
    }
}

fn raw_honeycomb_paths() -> Vec<ExtrusionPath3D> {
    let s_mm = slicer_core::flow::line_width_to_spacing(0.4, 0.2).unwrap();
    let density = (s_mm / (2.5 + s_mm)).min(1.0) as f64;
    let polygon = square(20.0);
    let closed = slicer_core::polygon_ops::closing_ex(
        std::slice::from_ref(&polygon),
        0.0001_f64,
        slicer_core::polygon_ops::OffsetJoinType::Square,
    );
    let inset = slicer_core::polygon_ops::offset(
        &closed,
        -0.5 * s_mm,
        slicer_core::polygon_ops::OffsetJoinType::Square,
        0.0,
    );
    let mut paths = Vec::new();
    for expoly in &inset {
        for polyline in slicer_core::fill_honeycomb::fill_honeycomb(
            expoly,
            slicer_ir::mm_to_units(s_mm),
            density,
            0.0,
        ) {
            if polyline.len() < 2 {
                continue;
            }
            let points: Vec<(f32, f32, f32)> = polyline
                .iter()
                .map(|p| {
                    (
                        slicer_ir::units_to_mm(p.x),
                        slicer_ir::units_to_mm(p.y),
                        0.3,
                    )
                })
                .collect();
            paths.push(path(points, ExtrusionRole::SupportMaterial, 0.4));
        }
    }
    paths
}

fn entry(family: &str, body: &str, role: SupportRole, paths: Vec<ExtrusionPath3D>) -> SupportEntry {
    // exhaustive: support identity contract fixture pins the full family/body/demand/object/region/role tuple
    SupportEntry {
        family_id: family.into(),
        body_id: body.into(),
        demand_ids: vec!["demand-1".into()],
        object_id: "obj1".into(),
        region_id: 1,
        role,
        paths,
        variant_chain: Vec::new(),
    }
}

#[test]
fn support_linker_manifest_declares_postprocess_stage_and_claim() {
    let manifest = include_str!("../support-linker.toml");
    assert!(manifest.contains("Layer::SupportPostProcess"));
    assert!(manifest.contains("claim:support-link"));
    assert!(manifest.contains("SupportIR"));
    assert!(manifest.contains("SupportPlanIR"));
}

#[test]
fn empty_prior_support_produces_zero_writes() {
    let config = config();
    let module = SupportLinker::from_config(&config).unwrap();
    let plan = SupportPlanView::new(0).with_support_plan(Arc::new(plan(Some(20.0))));
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(0, &[], &[], &plan, &mut output, &config)
        .unwrap();
    assert!(output.support_paths().is_empty());
    assert!(output.interface_paths().is_empty());
    assert!(output.raft_paths().is_empty());
}

#[test]
fn links_traditional_body_paths_along_inset_boundary() {
    let config = config();
    let module = SupportLinker::from_config(&config).unwrap();
    let plan = SupportPlanView::new(0).with_support_plan(Arc::new(plan(Some(20.0))));
    let raw = raw_honeycomb_paths();
    assert!(raw.len() > 2, "fixture needs a multi-cell raw wall set");
    let ironing_in_body = path(
        vec![(1.0, 1.0, 0.3), (2.0, 1.0, 0.3)],
        ExtrusionRole::Ironing,
        0.4,
    );
    let mut body_paths = raw.clone();
    body_paths.push(ironing_in_body.clone());
    let prior_support = vec![entry(
        "traditional",
        "body-1",
        SupportRole::SupportBody,
        body_paths,
    )];

    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(0, &[], &prior_support, &plan, &mut output, &config)
        .unwrap();

    let linked_support_material: Vec<&ExtrusionPath3D> = output
        .support_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::SupportMaterial)
        .collect();
    assert!(
        linked_support_material.len() < raw.len(),
        "boundary linking must strictly reduce path count: raw={} linked={}",
        raw.len(),
        linked_support_material.len()
    );
    assert!(
        !linked_support_material.is_empty(),
        "linked body paths must be re-emitted"
    );
    assert!(
        output.support_paths().contains(&ironing_in_body),
        "non-body paths in a traditional body entry must be preserved verbatim"
    );
    assert!(
        output.support_path_origins().iter().all(Option::is_some),
        "every pushed body path must keep its origin tag"
    );
}

#[test]
fn forwards_interface_raft_and_non_traditional_entries_verbatim() {
    let config = config();
    let module = SupportLinker::from_config(&config).unwrap();
    let plan = SupportPlanView::new(0).with_support_plan(Arc::new(plan(None)));
    let top = path(
        vec![(0.0, 0.0, 0.3), (1.0, 0.0, 0.3)],
        ExtrusionRole::SupportInterface,
        0.4,
    );
    let bottom = path(
        vec![(0.0, 2.0, 0.3), (1.0, 2.0, 0.3)],
        ExtrusionRole::SupportInterface,
        0.4,
    );
    let raft = path(
        vec![(0.0, 4.0, 0.3), (1.0, 4.0, 0.3)],
        ExtrusionRole::RaftInfill,
        0.4,
    );
    let tree = path(
        vec![(0.0, 6.0, 0.3), (1.0, 6.0, 0.3)],
        ExtrusionRole::SupportMaterial,
        0.4,
    );
    let tree2 = path(
        vec![(2.0, 6.0, 0.3), (3.0, 6.0, 0.3)],
        ExtrusionRole::SupportMaterial,
        0.4,
    );
    let traditional_missing_plan = path(
        vec![(0.0, 8.0, 0.3), (1.0, 8.0, 0.3)],
        ExtrusionRole::SupportMaterial,
        0.4,
    );
    let prior_support = vec![
        entry(
            "traditional",
            "body-1",
            SupportRole::TopInterface,
            vec![top.clone()],
        ),
        entry(
            "traditional",
            "body-1",
            SupportRole::BottomInterface,
            vec![bottom.clone()],
        ),
        entry(
            "traditional",
            "body-1",
            SupportRole::Raft,
            vec![raft.clone()],
        ),
        entry(
            "tree",
            "tree-1",
            SupportRole::SupportBody,
            vec![tree.clone(), tree2.clone()],
        ),
        entry(
            "traditional",
            "body-2",
            SupportRole::SupportBody,
            vec![traditional_missing_plan.clone()],
        ),
    ];
    let mut output = SupportOutputBuilder::new();
    module
        .run_support_postprocess(0, &[], &prior_support, &plan, &mut output, &config)
        .unwrap();
    assert_eq!(
        output.interface_paths(),
        &[(top, true), (bottom, false)],
        "top/bottom interface paths must be forwarded verbatim with their flag"
    );
    assert_eq!(output.raft_paths(), &[raft]);
    assert_eq!(
        output.support_paths(),
        &[tree, tree2, traditional_missing_plan],
        "non-traditional and plan-less entries must pass through verbatim"
    );
}
