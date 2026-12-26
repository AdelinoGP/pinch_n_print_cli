//! Integration TDD tests: live layer-support on the production host path.
//!
//! Verifies that the live `Layer::Support` stage commits non-empty
//! `SupportIR.support_paths` with exact `ExtrusionRole::SupportMaterial` roles.
//!
//! The path being tested:
//!   `dispatch_layer_call("Layer::Support")` â†’ guest module emits support paths
//!   â†’ `commit_layer_outputs` â†’ `convert_support_output` â†’ `SupportIR`
//!   â†’ `arena.set_support` â†’ `assemble_ordered_entities` â†’ `ordered_entities`
//!
//! Key invariants verified:
//!   - Tree-support dispatch commits non-empty SupportIR with SupportMaterial roles
//!   - Traditional-support dispatch commits non-empty SupportIR with SupportMaterial roles
//!   - SupportBlocker paint suppresses the planned tree-support paths
//!   - SupportEnforcer paint classifies `Enforced` and renders the planned paths
//!   - Repeated identical runs produce byte-deterministic output
//!   - Disabled/ineligible support produces empty SupportIR

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ExtrusionPath3D, ExtrusionRole as IrExtrusionRole, LayerStageCommit, PaintSemantic, PaintValue,
    Point3WithWidth, SemVer, SupportEntry, SupportIR, SupportPlanIR, SupportRole,
    CURRENT_SUPPORT_IR_SCHEMA_VERSION,
};
use slicer_runtime::{apply_for_test, StageApplyContext};
use slicer_sdk::traits::{PaintRegionLayerView, SupportPaintPolicy};

use crate::common::wasm_cache;

/// Helper: make a 2-point horizontal support path in mm units (IR type).
fn make_support_path(
    layer_z: f32,
    x1: f32,
    y1: f32,
    x2: f32,
    y2: f32,
    width: f32,
) -> ExtrusionPath3D {
    ExtrusionPath3D {
        points: vec![
            // exhaustive: Point3WithWidth support-path fixture specifies every point field.
            Point3WithWidth {
                x: x1,
                y: y1,
                z: layer_z,
                width,
                flow_factor: 1.0,
                ..Default::default()
            },
            // exhaustive: Point3WithWidth support-path fixture specifies every point field.
            Point3WithWidth {
                x: x2,
                y: y2,
                z: layer_z,
                width,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        ..extrusion_path3d_base(IrExtrusionRole::SupportMaterial)
    }
}

/// Helper: make a `LayerStageCommit` with support paths.
/// Returns `None` when the path list is empty (no commit needed).
fn support_commit(paths: Vec<ExtrusionPath3D>) -> Option<LayerStageCommit> {
    if paths.is_empty() {
        return None;
    }
    // exhaustive: SupportIR support-commit fixture specifies every commit field.
    Some(LayerStageCommit::Support(SupportIR {
        // Owned by SupportIR, not an OLD codec control: this is a current-behavior commit fixture.
        schema_version: CURRENT_SUPPORT_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        // exhaustive: support identity contract fixture pins the full family/body/demand/object/region/role tuple
        entries: vec![SupportEntry {
            family_id: "fixture-family".into(),
            body_id: "fixture-body".into(),
            demand_ids: vec!["fixture-demand".into()],
            object_id: "".into(),
            region_id: 0,
            role: SupportRole::SupportBody,
            paths,
            // Genuinely chain-empty source: the fixture support row is an unpainted base region.
            variant_chain: Vec::new(),
        }],
    }))
}

// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
// SECTION A â€” support-decision tier
// (disabled / blocker / enforcer decisions exercised at their real decision
//  sites; the remaining commit-helper tests simulate module output at commit level)
// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•

/// Test that `commit_layer_outputs` for "Layer::Support" commits non-empty
/// `SupportIR.support_paths` with exact `ExtrusionRole::SupportMaterial`.
#[test]
fn tree_support_dispatch_commits_support_material_paths() {
    let module_id = "com.test.tree-support";
    let layer_index = 0u32;

    // Simulate tree-support module output: 3 branch paths.
    let commit = support_commit(vec![
        make_support_path(0.2, 0.0, 0.0, 10.0, 0.0, 0.4),
        make_support_path(0.2, 0.0, 2.0, 10.0, 2.0, 0.4),
        make_support_path(0.2, 0.0, 4.0, 10.0, 4.0, 0.4),
    ]);

    let mut arena = slicer_runtime::LayerArena::new();
    if let Some(c) = commit {
        apply_for_test(
            &mut arena,
            c,
            // exhaustive: support fixture explicitly pins all apply context metadata.
            &StageApplyContext {
                stage_id: "Layer::Support",
                module_id,
                layer_index,
                seam_plan: None,
                config_view: None,
                committed_slices: None,
            },
        )
        .expect("commit must succeed");
    }

    let support_ir = arena
        .support()
        .expect("SupportIR must be set after Layer::Support commit");

    assert!(
        !support_ir.entries[0].paths.is_empty(),
        "SupportIR.support_paths must be non-empty after tree-support commit"
    );
    assert_eq!(
        support_ir.entries[0].paths.len(),
        3,
        "tree-support must produce 3 support paths, got {}",
        support_ir.entries[0].paths.len()
    );

    for path in &support_ir.entries[0].paths {
        assert_eq!(
            path.role,
            IrExtrusionRole::SupportMaterial,
            "all tree-support paths must have ExtrusionRole::SupportMaterial, got {:?}",
            path.role
        );
    }
}

/// Test that `commit_layer_outputs` for "Layer::Support" with traditional-support
/// output also commits non-empty `SupportIR.support_paths` with SupportMaterial.
#[test]
fn traditional_support_dispatch_commits_support_material_paths() {
    let module_id = "com.test.traditional-support";
    let layer_index = 0u32;

    // Traditional-support emits 4 parallel scan lines.
    let commit = support_commit(vec![
        make_support_path(0.2, 0.0, 0.0, 10.0, 0.0, 0.4),
        make_support_path(0.2, 0.0, 2.0, 10.0, 2.0, 0.4),
        make_support_path(0.2, 0.0, 4.0, 10.0, 4.0, 0.4),
        make_support_path(0.2, 0.0, 6.0, 10.0, 6.0, 0.4),
    ]);

    let mut arena = slicer_runtime::LayerArena::new();
    if let Some(c) = commit {
        apply_for_test(
            &mut arena,
            c,
            // exhaustive: support fixture explicitly pins all apply context metadata.
            &StageApplyContext {
                stage_id: "Layer::Support",
                module_id,
                layer_index,
                seam_plan: None,
                config_view: None,
                committed_slices: None,
            },
        )
        .expect("commit must succeed");
    }

    let support_ir = arena
        .support()
        .expect("SupportIR must be set after traditional-support commit");

    assert!(
        !support_ir.entries[0].paths.is_empty(),
        "SupportIR.support_paths must be non-empty after traditional-support commit"
    );
    assert_eq!(
        support_ir.entries[0].paths.len(),
        4,
        "traditional-support must produce 4 support paths, got {}",
        support_ir.entries[0].paths.len()
    );

    for path in &support_ir.entries[0].paths {
        assert_eq!(
            path.role,
            IrExtrusionRole::SupportMaterial,
            "all traditional-support paths must have ExtrusionRole::SupportMaterial"
        );
    }
}

/// Paint `semantic` onto every contour edge of every region in `slice`.
///
/// `segment_annotations` is `HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>`:
/// one inner `Vec` per polygon, one `Some(PaintValue::Flag(true))` per contour
/// edge — the same shape `annotations_with` builds in
/// `crates/slicer-core/tests/paint_policy.rs`. `has_support_paint` only looks
/// for a `Some(_)` entry, so the flag's boolean value itself is not read.
fn paint_slice(mut slice: SliceIR, semantic: PaintSemantic) -> SliceIR {
    for region in &mut slice.regions {
        let per_polygon: Vec<Vec<Option<PaintValue>>> = region
            .polygons
            .iter()
            .map(|polygon| {
                polygon
                    .contour
                    .points
                    .iter()
                    .map(|_| Some(PaintValue::Flag(true)))
                    .collect()
            })
            .collect();
        let annotations: HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>> =
            HashMap::from([(semantic.clone(), per_polygon)]);
        region.segment_annotations.extend(annotations);
    }
    slice
}

/// Enforcer paint: `PaintRegionLayerView::paint_policy_for` classifies the
/// painted region `Enforced` (the unpainted control stays `DefaultEligible`),
/// and tree-support's `Enforced | DefaultEligible => {}` arm renders the
/// planned tree-support paths for the painted slice.
///
/// No `needs_support` flag is set on the region: the module ignores it in both
/// arms, so a variant that set it could not fail.
#[test]
fn enforcer_paint_is_classified_enforced_and_renders_planned_paths() {
    let layer_z = 0.2f32;
    let layer_index = 0u32;

    let painted_slice = paint_slice(
        make_slice_ir(layer_index, layer_z, 1),
        PaintSemantic::SupportEnforcer,
    );
    let painted_view =
        PaintRegionLayerView::new(layer_index).with_slice_ir(Arc::new(painted_slice.clone()));
    assert_eq!(
        painted_view.paint_policy_for(&body_region_expoly()),
        SupportPaintPolicy::Enforced,
        "a region painted SupportEnforcer on every contour edge must classify Enforced"
    );

    let unpainted_view = PaintRegionLayerView::new(layer_index)
        .with_slice_ir(Arc::new(make_slice_ir(layer_index, layer_z, 1)));
    assert_eq!(
        unpainted_view.paint_policy_for(&body_region_expoly()),
        SupportPaintPolicy::DefaultEligible,
        "the unpainted control region must classify DefaultEligible"
    );

    let paths = planner_consuming_tier::render_plan_directly(
        plan_for_obj0("tree", layer_index, layer_z),
        layer_index,
        layer_z,
        painted_slice,
    );
    assert!(
        !paths.is_empty(),
        "enforcer-painted planned region must render at least one tree-support path, got 0"
    );
    for path in &paths {
        assert_eq!(
            path.role,
            IrExtrusionRole::SupportMaterial,
            "every enforcer-painted path must carry ExtrusionRole::SupportMaterial, got {:?}",
            path.role
        );
    }
}

/// Disabled/ineligible support: the planner commits an explicit **empty**
/// `SupportPlanIR` when `enable_support = false` (pinned by
/// `support_disabled_produces_explicit_empty_plan`), and live dispatch of that
/// empty plan commits no `SupportIR` at all.
///
/// Contrast in the same test: the same dispatch over a plan carrying a planned
/// body region commits non-empty path lists.
#[test]
fn disabled_or_ineligible_support_stage_commits_empty_support_ir() {
    let reads = vec![
        "SliceIR",
        "SurfaceClassificationIR",
        "PaintRegionIR",
        "SupportPlanIR",
    ];

    let disabled = planner_consuming_tier::dispatch_support_opt(
        planner_consuming_tier::traditional_support_wasm(),
        "com.core.traditional-support",
        reads.clone(),
        Some(Arc::new(SupportPlanIR::default())),
    );
    assert!(
        disabled.is_none(),
        "an empty SupportPlanIR (what the planner commits when enable_support=false) \
         must commit no SupportIR"
    );

    let enabled = planner_consuming_tier::dispatch_support_opt(
        planner_consuming_tier::traditional_support_wasm(),
        "com.core.traditional-support",
        reads,
        Some(plan_for_obj0("traditional", 0, 0.2)),
    )
    .expect("a plan with a planned body region must commit SupportIR");
    let nonempty_path_lists = enabled
        .entries
        .iter()
        .filter(|entry| !entry.paths.is_empty())
        .count();
    assert!(
        nonempty_path_lists >= 1,
        "the same dispatch with a planned body region must commit at least one \
         non-empty path list, got 0 across {} entries",
        enabled.entries.len()
    );
    for path in enabled.entries.iter().flat_map(|entry| &entry.paths) {
        assert_eq!(
            path.role,
            IrExtrusionRole::SupportMaterial,
            "all rendered paths must carry ExtrusionRole::SupportMaterial, got {:?}",
            path.role
        );
    }
}

/// Test determinism: running the same support stage twice with identical input
/// produces byte-identical SupportIR.
#[test]
fn live_support_dispatch_is_deterministic_across_repeated_runs() {
    let module_id = "com.test.deterministic-support";
    let layer_index = 0u32;

    // First run - identical to second run
    let make_two_paths = || {
        support_commit(vec![
            make_support_path(0.2, 0.0, 0.0, 10.0, 0.0, 0.4),
            make_support_path(0.2, 0.0, 3.0, 10.0, 3.0, 0.4),
        ])
    };

    let mut arena1 = slicer_runtime::LayerArena::new();
    if let Some(c) = make_two_paths() {
        apply_for_test(
            &mut arena1,
            c,
            // exhaustive: support fixture explicitly pins all apply context metadata.
            &StageApplyContext {
                stage_id: "Layer::Support",
                module_id,
                layer_index,
                seam_plan: None,
                config_view: None,
                committed_slices: None,
            },
        )
        .expect("first commit must succeed");
    }

    // Second run — identical input
    let mut arena2 = slicer_runtime::LayerArena::new();
    if let Some(c) = make_two_paths() {
        apply_for_test(
            &mut arena2,
            c,
            // exhaustive: support fixture explicitly pins all apply context metadata.
            &StageApplyContext {
                stage_id: "Layer::Support",
                module_id,
                layer_index,
                seam_plan: None,
                config_view: None,
                committed_slices: None,
            },
        )
        .expect("second commit must succeed");
    }

    // Compare SupportIR outputs
    let ir1 = arena1.support().expect("first run must produce SupportIR");
    let ir2 = arena2.support().expect("second run must produce SupportIR");

    assert_eq!(
        ir1.entries[0].paths.len(),
        ir2.entries[0].paths.len(),
        "path count must be identical across runs"
    );

    for (i, (p1, p2)) in ir1.entries[0]
        .paths
        .iter()
        .zip(ir2.entries[0].paths.iter())
        .enumerate()
    {
        assert_eq!(
            p1.points.len(),
            p2.points.len(),
            "run 1 path {} point count must match run 2",
            i
        );
        for (j, (pt1, pt2)) in p1.points.iter().zip(p2.points.iter()).enumerate() {
            assert!(
                (pt1.x - pt2.x).abs() < 0.001
                    && (pt1.y - pt2.y).abs() < 0.001
                    && (pt1.z - pt2.z).abs() < 0.001
                    && (pt1.width - pt2.width).abs() < 0.001,
                "run 1 path {} point {} coord mismatch: ({:?}, {:?})",
                i,
                j,
                pt1,
                pt2
            );
        }
        assert_eq!(
            p1.role, p2.role,
            "path {} role must match across runs: {:?} vs {:?}",
            i, p1.role, p2.role
        );
    }
}

/// Blocker paint: `SupportBlocker` on every contour edge of region 0 drives
/// `PaintRegionLayerView::paint_policy_for` to `Blocked`, which hits the
/// `SupportPaintPolicy::Blocked => continue` arm in
/// `modules/core-modules/tree-support/src/lib.rs` `run_support`, so the planned
/// tree-support region renders **zero** paths.
///
/// Unpainted control in the same test: the identical plan renders at least one
/// path. The decision therefore comes from the paint, not from the plan.
#[test]
fn blocker_paint_suppresses_planned_tree_support_paths() {
    let layer_z = 0.2f32;
    let layer_index = 0u32;

    let painted_slice = paint_slice(
        make_slice_ir(layer_index, layer_z, 1),
        PaintSemantic::SupportBlocker,
    );
    let blocked = planner_consuming_tier::render_plan_directly(
        plan_for_obj0("tree", layer_index, layer_z),
        layer_index,
        layer_z,
        painted_slice,
    );
    assert!(
        blocked.is_empty(),
        "SupportBlocker paint must suppress every planned tree-support path, got {}",
        blocked.len()
    );

    let unpainted = planner_consuming_tier::render_plan_directly(
        plan_for_obj0("tree", layer_index, layer_z),
        layer_index,
        layer_z,
        make_slice_ir(layer_index, layer_z, 1),
    );
    assert!(
        !unpainted.is_empty(),
        "the unpainted control must render the planned SupportBody role region, got 0 paths"
    );
}

// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
// SECTION B â€” real live-dispatch tier
// (loads real tree-support.wasm / traditional-support.wasm, dispatches via
//  WasmRuntimeDispatcher::dispatch_layer_call, asserts real SupportIR output)
// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•

use crate::common::{layer_input, run_layer_and_commit_with_bundle, TestModuleBundle};
use slicer_ir::{BoundingBox3, ExPolygon, GlobalLayer, Point2, Polygon, SliceIR, SlicedRegion};
use slicer_runtime::instance_pool::build_wasm_instance_pool;
use slicer_runtime::manifest::{LoadedModule, LoadedModuleBuilder};
use slicer_runtime::{
    Blackboard, CompiledModuleBuilder, LayerArena, LayerStageRunner, WasmEngine,
    WasmRuntimeDispatcher,
};
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use std::sync::Arc;

/// Returns the path to the tree-support.wasm module, panicking if not found.
fn tree_support_wasm_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/core-modules/tree-support/tree-support.wasm")
}

/// Returns the path to the traditional-support.wasm module, panicking if not found.
fn traditional_support_wasm_path() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/core-modules/traditional-support/traditional-support.wasm")
}

/// Build a TestModuleBundle for a given LoadedModule with the WASM bytes at wasm_path.
/// Configures enable_support=true so modules actually emit paths.
fn compile_support_module(
    engine: &Arc<WasmEngine>,
    loaded: LoadedModule,
    wasm_path: &std::path::Path,
) -> TestModuleBundle {
    let bytes = std::fs::read(wasm_path).unwrap_or_else(|_| {
        panic!(
            "support module not found at {}. Build with: \
             `cargo xtask build-guests`",
            wasm_path.display()
        )
    });
    let component = Arc::new(
        engine
            .compile_component(&bytes)
            .expect("support module must compile"),
    );
    let pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            slicer_runtime::instance_pool::WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("instance pool must build"),
    );
    let mut config_map = std::collections::HashMap::new();
    config_map.insert(
        "enable_support".to_string(),
        slicer_ir::ConfigValue::Bool(true),
    );
    // Also set density to a non-zero value to avoid early-exit in modules
    config_map.insert(
        "support_density".to_string(),
        slicer_ir::ConfigValue::Float(20.0),
    );
    // Contract-required reads (packet 06): `run-support` `require_float`s
    // `nozzle_diameter`, `support_base_pattern_spacing` and `layer_height` —
    // bound-view values per `integrated_parity_tree_support_tdd`'s fixture.
    config_map.insert(
        "nozzle_diameter".to_string(),
        slicer_ir::ConfigValue::Float(0.4),
    );
    config_map.insert(
        "support_base_pattern_spacing".to_string(),
        slicer_ir::ConfigValue::Float(2.5),
    );
    config_map.insert(
        "layer_height".to_string(),
        slicer_ir::ConfigValue::Float(0.2),
    );
    // Fail-closed migration keys (tree-support.toml / traditional-support.toml
    // manifest defaults — both support guests dispatch through this helper).
    config_map.insert(
        "support_speed".to_string(),
        slicer_ir::ConfigValue::Float(50.0),
    );
    config_map.insert(
        "support_angle".to_string(),
        slicer_ir::ConfigValue::Float(60.0),
    );
    config_map.insert(
        "support_interface_spacing".to_string(),
        slicer_ir::ConfigValue::Float(0.4),
    );
    config_map.insert(
        "support_bottom_interface_spacing".to_string(),
        slicer_ir::ConfigValue::Float(0.4),
    );
    config_map.insert(
        "support_interface_flow".to_string(),
        slicer_ir::ConfigValue::Percent(100.0),
    );
    config_map.insert(
        "tree_support_wall_count".to_string(),
        slicer_ir::ConfigValue::Int(1),
    );
    config_map.insert(
        "support_line_width".to_string(),
        slicer_ir::ConfigValue::FloatOrPercent {
            value: 0.0,
            is_percent: false,
        },
    );
    config_map.insert(
        "support_style".to_string(),
        slicer_ir::ConfigValue::String("default".into()),
    );
    config_map.insert(
        "support_interface_loop_pattern".to_string(),
        slicer_ir::ConfigValue::Bool(false),
    );
    config_map.insert("line_width".to_string(), slicer_ir::ConfigValue::Float(0.4));
    config_map.insert(
        "support_base_pattern".to_string(),
        slicer_ir::ConfigValue::String("rectilinear".into()),
    );
    config_map.insert(
        "support_top_z_distance_mm".to_string(),
        slicer_ir::ConfigValue::Float(0.2),
    );
    config_map.insert(
        "support_object_xy_distance".to_string(),
        slicer_ir::ConfigValue::Float(0.35),
    );
    config_map.insert(
        "support_base_pattern_spacing".to_string(),
        slicer_ir::ConfigValue::Float(2.5),
    );
    let module = CompiledModuleBuilder::new(loaded.id().to_string())
        .config_view(Arc::new(slicer_ir::ConfigView::from_map(config_map)))
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(component),
    }
}

fn make_slice_ir(layer_index: u32, z: f32, region_count: usize) -> SliceIR {
    let regions = (0..region_count)
        .map(|i| {
            // exhaustive: SlicedRegion support fixture specifies every region field.
            SlicedRegion {
                object_id: format!("obj-{i}"),
                region_id: i as u64,
                polygons: vec![ExPolygon {
                    contour: Polygon {
                        points: vec![
                            Point2 { x: 0, y: 0 },
                            Point2 { x: 10_000, y: 0 },
                            Point2 {
                                x: 10_000,
                                y: 10_000,
                            },
                            Point2 { x: 0, y: 10_000 },
                        ],
                    },
                    holes: Vec::new(),
                }],
                effective_layer_height: 0.2,
                ..Default::default()
            }
        })
        .collect();

    SliceIR {
        global_layer_index: layer_index,
        z,
        regions,
        ..Default::default()
    }
}

fn commit_selection_products(
    blackboard: &mut Blackboard,
    slice: &SliceIR,
    config: &slicer_ir::ConfigView,
) {
    let mut map = slicer_ir::RegionMapIR::default();
    let config = map.intern_config(slicer_ir::ResolvedConfig {
        extensions: config
            .iter_entries()
            .map(|(k, v)| (k.to_owned(), v.clone()))
            .collect(),
        ..Default::default()
    });
    for region in &slice.regions {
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
    }
    blackboard
        .commit_region_map(Arc::new(map))
        .expect("commit exact region map");
    blackboard
        .commit_slice_ir(Arc::new(vec![slice.clone()]))
        .expect("commit selection slice");
}

/// A 10 mm square `ExPolygon` in canonical units, used as a planned
/// `SupportBody` role region that the tree-support renderer can fill.
fn body_region_expoly() -> ExPolygon {
    let extent = slicer_ir::mm_to_units(10.0);
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: 0, y: 0 },
                Point2 { x: extent, y: 0 },
                Point2 {
                    x: extent,
                    y: extent,
                },
                Point2 { x: 0, y: extent },
            ],
        },
        holes: Vec::new(),
    }
}

/// A one-entry `SupportPlanIR` for `obj-0` / region 0 carrying a single
/// `SupportBody` role region.
///
/// `family_id` must match the renderer under test: both `tree-support` and
/// `traditional-support` return a family-attribution `ModuleError` when an
/// entry's family is not theirs.
fn plan_for_obj0(
    family_id: &str,
    layer_index: u32,
    layer_z: f32,
) -> std::sync::Arc<slicer_ir::SupportPlanIR> {
    std::sync::Arc::new(slicer_ir::SupportPlanIR {
        // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
        entries: vec![slicer_ir::SupportPlanEntry {
            global_layer_index: layer_index as i32,
            object_id: "obj-0".to_string(),
            region_id: 0,
            family_id: family_id.to_string(),
            demand_ids: vec![],
            body_ids: vec![],
            anchor_layer_index: layer_index,
            anchor_z: slicer_ir::mm_to_units(layer_z),
            roles: vec![slicer_ir::SupportPlanRoleRegion {
                role: slicer_ir::SupportPlanRole::SupportBody,
                regions: vec![body_region_expoly()],
            }],
            skeleton: Some(slicer_ir::SupportPlanSkeleton {
                points: vec![
                    slicer_ir::Point3 {
                        x: 1.0,
                        y: 2.0,
                        z: layer_z,
                    },
                    slicer_ir::Point3 {
                        x: 7.0,
                        y: 8.0,
                        z: layer_z,
                    },
                ],
                wall_counts: vec![0, 0],
            }),
            capabilities: vec![],
            provenance: vec![],
            decline_reason: None,
            // Genuinely chain-empty source: the planned obj-0/region-0 row is an unpainted base region.
            variant_chain: Vec::new(),
        }],
        ..Default::default()
    })
}

/// AC-2: Tree-support live dispatch emits no SupportIR when no plan is
/// committed (the legacy missing-plan grid-MST fallback filler was removed).
#[test]
fn tree_support_live_dispatch_emits_nothing_when_no_plan_committed() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));

    let loaded = LoadedModuleBuilder::new(
        "com.core.tree-support",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::Support",
        tree_support_wasm_path(),
    )
    .ir_reads(vec![
        "SliceIR".to_string(),
        "SurfaceClassificationIR".to_string(),
        "PaintRegionIR".to_string(),
    ])
    .ir_writes(vec!["SupportIR".to_string()])
    .claims(vec!["support-generator".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();

    let bundle = compile_support_module(&engine, loaded, &tree_support_wasm_path());

    let layer_z = 0.2;
    let layer_index = 0u32;
    let blackboard = Blackboard::new(
        Arc::new(slicer_ir::MeshIR {
            build_volume: BoundingBox3 {
                min: slicer_ir::Point3::default(),
                max: slicer_ir::Point3 {
                    x: 200.0,
                    y: 200.0,
                    z: 10.0,
                },
            },
            ..Default::default()
        }),
        1,
    );

    // exhaustive: GlobalLayer support fixture specifies every layer field.
    // exhaustive: GlobalLayer support fixture specifies every layer field.
    // exhaustive: GlobalLayer support fixture specifies every layer field.
    // exhaustive: GlobalLayer support fixture specifies every layer field.
    let layer = GlobalLayer {
        index: layer_index,
        z: layer_z,
        ..Default::default()
    };

    let mut arena = LayerArena::new();
    // Layer::Support requires a staged SliceIR (pushed via push_slice_regions).
    arena
        .set_slice(make_slice_ir(layer_index, layer_z, 1))
        .unwrap();
    let mut blackboard = blackboard;
    commit_selection_products(
        &mut blackboard,
        arena.slice().expect("staged slice"),
        bundle.module.config_view(),
    );
    run_layer_and_commit_with_bundle(
        &dispatcher,
        "Layer::Support",
        &layer,
        &bundle,
        &blackboard,
        &mut arena,
    )
    .expect("tree-support Layer::Support dispatch must succeed");

    // New contract: tree-support renders only validated planned role regions.
    // The structural plan does not cross the wasm layer-paint boundary, so a
    // live wasm dispatch with no committed plan emits no SupportIR at all.
    let support_ir = arena.support();
    assert!(
        support_ir.is_none(),
        "tree-support must emit no SupportIR when no plan is committed, got {:?}",
        support_ir
    );
}

/// AC-3: Traditional-support live dispatch produces non-empty SupportIR.
#[test]
fn traditional_support_live_dispatch_produces_non_empty_support_ir() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));

    let loaded = LoadedModuleBuilder::new(
        "com.core.traditional-support",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::Support",
        traditional_support_wasm_path(),
    )
    .ir_reads(vec![
        "SliceIR".to_string(),
        "SurfaceClassificationIR".to_string(),
        "PaintRegionIR".to_string(),
    ])
    .ir_writes(vec!["SupportIR".to_string()])
    .claims(vec!["support-generator".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();

    let bundle = compile_support_module(&engine, loaded, &traditional_support_wasm_path());

    let mut blackboard = Blackboard::new(
        Arc::new(slicer_ir::MeshIR {
            build_volume: BoundingBox3 {
                min: slicer_ir::Point3::default(),
                max: slicer_ir::Point3 {
                    x: 200.0,
                    y: 200.0,
                    z: 10.0,
                },
            },
            ..Default::default()
        }),
        1,
    );

    let layer_z = 0.2;
    let layer_index = 0u32;

    // Packet 222 removed traditional-support's missing-plan scan-line filler.
    // The renderer now `continue`s when `support_plan_entries_for` is empty, so
    // this fixture must commit the plan it is meant to render.
    blackboard
        .commit_support_plan(plan_for_obj0("traditional", layer_index, layer_z))
        .expect("commit_support_plan must succeed");
    let blackboard = blackboard;

    // exhaustive: GlobalLayer support fixture specifies every layer field.
    let layer = GlobalLayer {
        index: layer_index,
        z: layer_z,
        ..Default::default()
    };

    let mut arena = LayerArena::new();
    // Layer::Support requires a staged SliceIR (pushed via push_slice_regions).
    arena
        .set_slice(make_slice_ir(layer_index, layer_z, 1))
        .unwrap();
    let mut blackboard = blackboard;
    commit_selection_products(
        &mut blackboard,
        arena.slice().expect("staged slice"),
        bundle.module.config_view(),
    );
    run_layer_and_commit_with_bundle(
        &dispatcher,
        "Layer::Support",
        &layer,
        &bundle,
        &blackboard,
        &mut arena,
    )
    .expect("traditional-support Layer::Support dispatch must succeed");

    let support_ir = arena
        .support()
        .expect("SupportIR must be committed after traditional-support live dispatch");

    assert!(
        support_ir
            .entries
            .iter()
            .any(|entry| !entry.paths.is_empty()),
        "traditional-support must produce non-empty support_paths, got {} paths",
        support_ir
            .entries
            .iter()
            .map(|entry| entry.paths.len())
            .sum::<usize>()
    );

    for path in support_ir.entries.iter().flat_map(|entry| &entry.paths) {
        assert_eq!(
            path.role,
            slicer_ir::ExtrusionRole::SupportMaterial,
            "all traditional-support paths must have ExtrusionRole::SupportMaterial, got {:?}",
            path.role
        );
    }
}

/// AC-4: Identical Layer::Support dispatches are deterministic — with no
/// committed plan, every run emits no SupportIR (the legacy missing-plan
/// grid-MST fallback filler was removed).
#[test]
fn support_deterministic_across_repeated_runs() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));

    let loaded = LoadedModuleBuilder::new(
        "com.core.tree-support",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        "Layer::Support",
        tree_support_wasm_path(),
    )
    .ir_reads(vec![
        "SliceIR".to_string(),
        "SurfaceClassificationIR".to_string(),
        "PaintRegionIR".to_string(),
    ])
    .ir_writes(vec!["SupportIR".to_string()])
    .claims(vec!["support-generator".to_string()])
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    })
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(true)
    .build();

    let bundle = compile_support_module(&engine, loaded, &tree_support_wasm_path());

    let layer_index = 0u32;
    let layer_z = 0.2;
    let blackboard = || {
        let mut bb = Blackboard::new(
            Arc::new(slicer_ir::MeshIR {
                build_volume: BoundingBox3 {
                    min: slicer_ir::Point3::default(),
                    max: slicer_ir::Point3 {
                        x: 200.0,
                        y: 200.0,
                        z: 10.0,
                    },
                },
                ..Default::default()
            }),
            1,
        );
        commit_selection_products(
            &mut bb,
            &make_slice_ir(layer_index, layer_z, 1),
            bundle.module.config_view(),
        );
        bb
    };

    let layer = GlobalLayer {
        index: layer_index,
        z: layer_z,
        ..Default::default()
    };

    let run_dispatch = |bb: &Blackboard, layer: &GlobalLayer| {
        let mut arena = LayerArena::new();
        // Layer::Support requires a staged SliceIR (pushed via push_slice_regions).
        arena
            .set_slice(make_slice_ir(layer.index, layer.z, 1))
            .unwrap();
        let index = crate::common::selection_for_module(
            "Layer::Support",
            layer,
            &bundle.module,
            bb,
            None,
            None,
        )
        .expect("build fixture selection");
        let selection = index
            .selection_for(layer.index, bundle.module.module_id())
            .expect("fixture selection");
        let commit_data = LayerStageRunner::run_stage(
            &dispatcher,
            &"Layer::Support".to_string(),
            layer,
            &bundle.as_live(),
            layer_input(bb, &arena, selection),
        )
        .expect("support dispatch must succeed");
        if let Some(c) = commit_data {
            apply_for_test(
                &mut arena,
                c,
                // exhaustive: support fixture explicitly pins all apply context metadata.
                &StageApplyContext {
                    stage_id: "Layer::Support",
                    module_id: bundle.module.module_id(),
                    layer_index: layer.index,
                    seam_plan: None,
                    config_view: None,
                    committed_slices: None,
                },
            )
            .expect("commit must succeed");
        }
        arena.support().is_some()
    };

    // New contract: with no committed plan the wasm dispatch emits no
    // SupportIR, deterministically, on every identical run.
    let first = run_dispatch(&blackboard(), &layer);
    let second = run_dispatch(&blackboard(), &layer);

    assert!(
        !first && !second,
        "tree-support must emit no SupportIR on either run when no plan is committed \
         (first={first}, second={second})"
    );
}

// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•
// SECTION C â€” planner-consuming tier (TASK-161)
//
// Exercises the new `SupportPlanIR`-driven path added by packet
// 28_tree-support-multi-layer-propagation. Tree-support emits branches from
// a committed `SupportPlanIR` when one is present; traditional-support
// ignores the plan (it is inherently per-layer); tree-support falls back
// to its grid-MST filler when no plan is committed.
// â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•â•

/// Section C â€” planner-consuming tier (TASK-161), end-to-end live-dispatch.
///
/// These tests load the actual `tree-support.wasm` and `traditional-support.wasm`
/// components, commit a `SupportPlanIR` on the blackboard, dispatch through
/// wasmtime, and verify the resulting `SupportIR` reflects the plan-consuming
/// contract via the WIT `paint-region-layer-view::support-plan-segments`
/// accessor. No direct Rust trait calls into the modules.
mod planner_consuming_tier {
    use std::sync::Arc;

    use crate::common::{run_layer_and_commit_with_bundle, wasm_cache, TestModuleBundle};
    use slicer_ir::{
        BoundingBox3, ConfigValue, ConfigView, ExPolygon, ExtrusionRole, GlobalLayer, MeshIR,
        Point2, Point3, Polygon, SemVer, SlicedRegion, SupportPlanEntry, SupportPlanIR,
    };
    use slicer_runtime::{
        build_wasm_instance_pool, instance_pool::WasmArtifactMetadata, Blackboard,
        CompiledModuleBuilder, LayerArena, LoadedModule, LoadedModuleBuilder, WasmEngine,
        WasmRuntimeDispatcher,
    };

    fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
        SemVer {
            major,
            minor,
            patch,
        }
    }

    fn tree_support_wasm() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("modules/core-modules/tree-support/tree-support.wasm")
    }

    pub(super) fn traditional_support_wasm() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .parent()
            .unwrap()
            .join("modules/core-modules/traditional-support/traditional-support.wasm")
    }

    fn loaded_support_module(
        id: &str,
        wasm_path: std::path::PathBuf,
        reads: Vec<&str>,
    ) -> LoadedModule {
        LoadedModuleBuilder::new(id, semver(0, 1, 0), "Layer::Support", wasm_path)
            .ir_reads(reads.into_iter().map(String::from).collect())
            .ir_writes(vec!["SupportIR".to_string()])
            .claims(vec!["support-generator".to_string()])
            .min_host_version(semver(0, 1, 0))
            .min_ir_schema(semver(1, 0, 0))
            .max_ir_schema(semver(2, 0, 0))
            .layer_parallel_safe(true)
            .build()
    }

    fn compile_module(
        engine: &Arc<WasmEngine>,
        loaded: LoadedModule,
        wasm_path: &std::path::Path,
    ) -> TestModuleBundle {
        let bytes = std::fs::read(wasm_path).expect("wasm artifact must exist");
        let component = Arc::new(
            engine
                .compile_component(&bytes)
                .expect("wasm component must compile"),
        );
        let pool = Arc::new(
            build_wasm_instance_pool(
                loaded.id(),
                loaded.stage(),
                loaded.layer_parallel_safe(),
                1,
                WasmArtifactMetadata {
                    uses_shared_memory: false,
                },
            )
            .expect("instance pool must build"),
        );
        let mut config_map = std::collections::HashMap::new();
        config_map.insert("enable_support".to_string(), ConfigValue::Bool(true));
        config_map.insert("support_density".to_string(), ConfigValue::Float(20.0));
        // Contract-required reads (packet 06): `run-support` `require_float`s
        // `nozzle_diameter`, `support_base_pattern_spacing` and `layer_height`.
        config_map.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.4));
        config_map.insert(
            "support_base_pattern_spacing".to_string(),
            ConfigValue::Float(2.5),
        );
        config_map.insert("layer_height".to_string(), ConfigValue::Float(0.2));
        // Fail-closed migration keys (tree-support.toml / traditional-support.toml
        // manifest defaults — both support guests dispatch through this helper).
        config_map.insert("support_speed".to_string(), ConfigValue::Float(50.0));
        config_map.insert("support_angle".to_string(), ConfigValue::Float(60.0));
        config_map.insert(
            "support_interface_spacing".to_string(),
            ConfigValue::Float(0.4),
        );
        config_map.insert(
            "support_bottom_interface_spacing".to_string(),
            ConfigValue::Float(0.4),
        );
        config_map.insert(
            "support_interface_flow".to_string(),
            ConfigValue::Percent(100.0),
        );
        config_map.insert("tree_support_wall_count".to_string(), ConfigValue::Int(1));
        config_map.insert(
            "support_line_width".to_string(),
            ConfigValue::FloatOrPercent {
                value: 0.0,
                is_percent: false,
            },
        );
        // traditional-support keys (traditional-support.toml manifest
        // defaults) — the same helper dispatches both support guests.
        config_map.insert("support_angle".to_string(), ConfigValue::Float(60.0));
        config_map.insert("line_width".to_string(), ConfigValue::Float(0.4));
        config_map.insert(
            "support_style".to_string(),
            ConfigValue::String("default".into()),
        );
        config_map.insert(
            "support_interface_loop_pattern".to_string(),
            ConfigValue::Bool(false),
        );
        config_map.insert(
            "support_base_pattern".to_string(),
            ConfigValue::String("rectilinear".into()),
        );
        config_map.insert(
            "support_top_z_distance_mm".to_string(),
            ConfigValue::Float(0.2),
        );
        config_map.insert(
            "support_object_xy_distance".to_string(),
            ConfigValue::Float(0.35),
        );
        let module = CompiledModuleBuilder::new(loaded.id().to_string())
            .config_view(Arc::new(ConfigView::from_map(config_map)))
            .build();
        TestModuleBundle {
            module,
            pool,
            component: Some(component),
        }
    }

    fn make_slice_ir(layer_index: u32, z: f32) -> slicer_ir::SliceIR {
        let extent = slicer_ir::mm_to_units(10.0);
        // exhaustive: SlicedRegion support fixture specifies every region field.
        let region = SlicedRegion {
            object_id: "obj-0".to_string(),
            region_id: 0,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: extent, y: 0 },
                        Point2 {
                            x: extent,
                            y: extent,
                        },
                        Point2 { x: 0, y: extent },
                    ],
                },
                holes: vec![],
            }],
            effective_layer_height: 0.2,
            ..Default::default()
        };
        slicer_ir::SliceIR {
            global_layer_index: layer_index,
            z,
            regions: vec![region],
            ..Default::default()
        }
    }

    // exhaustive: Blackboard explicit test fixture preserves boundary data
    fn empty_blackboard_with_support_plan(plan: Option<Arc<SupportPlanIR>>) -> Blackboard {
        let mesh = Arc::new(MeshIR {
            build_volume: BoundingBox3 {
                min: Point3::default(),
                max: Point3 {
                    x: 200.0,
                    y: 200.0,
                    z: 10.0,
                },
            },
            ..Default::default()
        });
        let mut bb = Blackboard::new(mesh, 1);
        if let Some(p) = plan {
            bb.commit_support_plan(p)
                .expect("commit_support_plan must succeed");
        }
        bb
        // exhaustive: Blackboard explicit test fixture preserves boundary data
    }

    fn dispatch_support(
        wasm_path: std::path::PathBuf,
        manifest_id: &str,
        manifest_reads: Vec<&str>,
        plan: Option<Arc<SupportPlanIR>>,
        // exhaustive: SupportIR explicit test fixture preserves boundary data
    ) -> slicer_ir::SupportIR {
        dispatch_support_opt(wasm_path, manifest_id, manifest_reads, plan)
            .expect("SupportIR must be committed")
    }

    /// Like `dispatch_support` but returns `None` when the module commits no
    /// `SupportIR` (e.g. tree-support with no planned entries for the demand).
    pub(super) fn dispatch_support_opt(
        wasm_path: std::path::PathBuf,
        manifest_id: &str,
        manifest_reads: Vec<&str>,
        plan: Option<Arc<SupportPlanIR>>,
        // exhaustive: SupportIR explicit test fixture preserves boundary data
    ) -> Option<slicer_ir::SupportIR> {
        let engine = wasm_cache::shared_engine();
        let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
        let loaded = loaded_support_module(manifest_id, wasm_path.clone(), manifest_reads);
        let bundle = compile_module(&engine, loaded, &wasm_path);

        let blackboard = empty_blackboard_with_support_plan(plan);

        let layer_z = 0.2;
        let layer_index = 0u32;
        // exhaustive: GlobalLayer support fixture specifies every layer field.
        let layer = GlobalLayer {
            index: layer_index,
            z: layer_z,
            ..Default::default()
        };

        let mut arena = LayerArena::new();
        arena
            .set_slice(make_slice_ir(layer_index, layer_z))
            .unwrap();
        let mut blackboard = blackboard;
        super::commit_selection_products(
            &mut blackboard,
            arena.slice().expect("staged slice"),
            bundle.module.config_view(),
        );
        run_layer_and_commit_with_bundle(
            &dispatcher,
            "Layer::Support",
            &layer,
            &bundle,
            &blackboard,
            &mut arena,
        )
        .expect("Layer::Support dispatch must succeed");

        arena.take_support()
        // exhaustive: SupportIR explicit test fixture preserves boundary data
    }

    use super::plan_for_obj0;

    /// Drive the tree-support renderer directly (native `run_support`) with a
    /// plan-attached paint view. The structural plan does not cross the wasm
    /// layer-paint boundary, so the plan-consuming contract is exercised here
    /// rather than through a live wasm dispatch.
    pub(super) fn render_plan_directly(
        plan: Arc<SupportPlanIR>,
        layer_index: u32,
        layer_z: f32,
        slice_ir: slicer_ir::SliceIR,
    ) -> Vec<slicer_ir::ExtrusionPath3D> {
        use slicer_sdk::builders::SupportOutputBuilder;
        use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
        use slicer_sdk::views::SliceRegionView;
        use tree_support::TreeSupport;

        let config = slicer_ir::ConfigView::from_map(std::collections::HashMap::from([
            (
                "enable_support".to_string(),
                slicer_ir::ConfigValue::Bool(true),
            ),
            (
                "support_density".to_string(),
                slicer_ir::ConfigValue::Float(20.0),
            ),
            // Contract-required reads (packet 06): `TreeSupport::from_config`
            // / `run_support` `require_float`s `nozzle_diameter`,
            // `support_base_pattern_spacing` and `layer_height`.
            (
                "nozzle_diameter".to_string(),
                slicer_ir::ConfigValue::Float(0.4),
            ),
            (
                "support_base_pattern_spacing".to_string(),
                slicer_ir::ConfigValue::Float(2.5),
            ),
            (
                "layer_height".to_string(),
                slicer_ir::ConfigValue::Float(0.2),
            ),
            // Fail-closed migration keys (tree-support.toml manifest defaults).
            (
                "support_speed".to_string(),
                slicer_ir::ConfigValue::Float(50.0),
            ),
            (
                "support_interface_spacing".to_string(),
                slicer_ir::ConfigValue::Float(0.4),
            ),
            (
                "support_bottom_interface_spacing".to_string(),
                slicer_ir::ConfigValue::Float(0.4),
            ),
            (
                "support_interface_flow".to_string(),
                slicer_ir::ConfigValue::Percent(100.0),
            ),
            (
                "tree_support_wall_count".to_string(),
                slicer_ir::ConfigValue::Int(1),
            ),
            (
                "support_line_width".to_string(),
                slicer_ir::ConfigValue::FloatOrPercent {
                    value: 0.0,
                    is_percent: false,
                },
            ),
        ]));
        let module =
            TreeSupport::from_config(&config).expect("TreeSupport::from_config must succeed");

        let regions: Vec<SliceRegionView> = slice_ir
            .regions
            .iter()
            .map(|r| SliceRegionView::from_ir(r, layer_z, vec![]))
            .collect();
        let paint = PaintRegionLayerView::new(layer_index)
            .with_support_plan(plan)
            .with_slice_ir(Arc::new(slice_ir));
        let mut output = SupportOutputBuilder::new();
        let mut collection = slicer_sdk::LayerCollectionBuilder::new();
        module
            .run_support(
                layer_index,
                &regions,
                &paint,
                &mut output,
                &mut collection,
                &config,
            )
            .expect("run_support must succeed");
        output.support_paths().to_vec()
    }

    /// AC-7: `Layer::Support` (tree-support) consumes `SupportPlanIR` that was
    /// committed by the `PrePass::SupportGeometry` stage; the emitted `SupportIR`
    /// contains exactly the planner's branch segments as match results.
    #[test]
    fn tree_support_consumes_support_plan_ir_from_support_geometry_stage() {
        let layer_z = 0.2f32;
        let plan = plan_for_obj0("tree", 0, layer_z);

        let paths = render_plan_directly(plan, 0, layer_z, make_slice_ir(0, layer_z));

        assert!(
            !paths.is_empty(),
            "tree-support must render the planned SupportBody role region"
        );
        // The planned role region is `body_region_expoly()` — a 10 mm square at
        // the origin. Packet 224's `render_polygon` covers it with inset wall
        // loops plus a density-pitched scan fill, so path shape is no longer a
        // fixed vertex count (the old `== 2` snapshot predated walls). Assert
        // the structure instead: closed walls are closed, fill lines are
        // segments, and nothing escapes the region the planner declared.
        let bound_mm = 10.0f32;
        for path in paths {
            assert_eq!(path.role, ExtrusionRole::SupportMaterial);
            assert!(
                path.points.len() >= 2,
                "an extrusion path needs at least two vertices, got {}",
                path.points.len()
            );
            if path.points.len() > 2 {
                let first = &path.points[0];
                let last = &path.points[path.points.len() - 1];
                assert!(
                    (first.x - last.x).abs() < 1e-4 && (first.y - last.y).abs() < 1e-4,
                    "a multi-vertex wall pass must be a closed loop: {first:?} != {last:?}"
                );
            }
            assert!(path
                .points
                .iter()
                .all(|point| (point.z - layer_z).abs() < 1e-4));
            for point in &path.points {
                assert!(
                    point.x >= -1e-3
                        && point.x <= bound_mm + 1e-3
                        && point.y >= -1e-3
                        && point.y <= bound_mm + 1e-3,
                    "rendered vertex {point:?} escapes the planned SupportBody role region                      (0..{bound_mm} mm square)"
                );
            }
        }
    }

    /// AC-10: tree-support live dispatch â€” when no SupportPlanIR is
    /// committed (no planned entries for the demand), tree-support emits
    /// nothing: the legacy missing-plan grid-MST fallback filler was removed.
    #[test]
    fn tree_support_live_dispatch_emits_nothing_when_plan_absent() {
        let support_ir = dispatch_support_opt(
            tree_support_wasm(),
            "com.core.tree-support",
            vec![
                "SliceIR",
                "SurfaceClassificationIR",
                "PaintRegionIR",
                "SupportPlanIR",
            ],
            None,
        );
        assert!(
            support_ir.is_none(),
            "tree-support must emit no SupportIR when the plan has no entries for the demand"
        );
    }

    /// AC-9: traditional-support live dispatch is **plan-gated**.
    ///
    /// This test used to assert the opposite — that traditional-support emitted
    /// byte-identical `SupportIR` with and without a committed `SupportPlanIR`,
    /// because its scan-line filler ran off the slice contour and ignored the
    /// plan entirely. Packet 222 deleted that filler: `run_support` now
    /// `continue`s when `support_plan_entries_for` returns nothing, so the
    /// plan is the sole source of support geometry.
    #[test]
    fn traditional_support_live_dispatch_renders_only_the_planned_roles() {
        let layer_z = 0.2f32;
        let reads = vec![
            "SliceIR",
            "SurfaceClassificationIR",
            "PaintRegionIR",
            "SupportPlanIR",
        ];

        let no_plan = dispatch_support_opt(
            traditional_support_wasm(),
            "com.core.traditional-support",
            reads.clone(),
            None,
        );
        assert!(
            no_plan.is_none(),
            "traditional-support must commit no SupportIR when no plan is committed;              the missing-plan scan-line filler was removed in packet 222"
        );

        let with_plan = dispatch_support(
            traditional_support_wasm(),
            "com.core.traditional-support",
            reads,
            Some(plan_for_obj0("traditional", 0, layer_z)),
        );
        let paths: Vec<_> = with_plan
            .entries
            .iter()
            .flat_map(|entry| entry.paths.iter())
            .collect();
        assert!(
            !paths.is_empty(),
            "traditional-support must render the planned SupportBody role region"
        );
        // The plan's only role is `SupportBody` over `body_region_expoly()` —
        // a 10 mm square at the origin. Everything rendered must carry the body
        // role and stay inside that declared region.
        for entry in &with_plan.entries {
            assert_eq!(entry.role, slicer_ir::SupportRole::SupportBody);
        }
        for path in &paths {
            assert_eq!(path.role, ExtrusionRole::SupportMaterial);
            assert!(path.points.len() >= 2);
            assert!(path
                .points
                .iter()
                .all(|point| (point.z - layer_z).abs() < 1e-4));
            for point in &path.points {
                assert!(
                    point.x >= -1e-3
                        && point.x <= 10.0 + 1e-3
                        && point.y >= -1e-3
                        && point.y <= 10.0 + 1e-3,
                    "rendered vertex {point:?} escapes the planned SupportBody role region"
                );
            }
        }
    }

    /// AC-9: tree-support â€” when SupportPlanIR carries entries for multiple
    /// region_ids, rendering against a LayerView whose region_id matches a
    /// specific entry picks up only that entry's planned role regions.
    #[test]
    fn tree_support_live_dispatch_finds_branches_for_real_region_id() {
        use slicer_ir::{
            ExPolygon, ExtrusionRole as IrExtrusionRole, Point2, Polygon, SliceIR, SlicedRegion,
        };

        let layer_z = 0.2f32;
        let layer_index = 0u32;
        let target_region_id: u64 = 42;
        let other_region_id: u64 = 7;

        let plan = Arc::new(SupportPlanIR {
            entries: vec![
                // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
                SupportPlanEntry {
                    global_layer_index: layer_index as i32,
                    object_id: "obj-0".to_string(),
                    region_id: other_region_id,
                    family_id: "tree".into(),
                    demand_ids: vec![],
                    body_ids: vec![],
                    anchor_layer_index: 0,
                    anchor_z: slicer_ir::mm_to_units(layer_z),
                    roles: vec![],
                    skeleton: Some(slicer_ir::SupportPlanSkeleton {
                        points: vec![
                            slicer_ir::Point3 {
                                x: 1.0,
                                y: 2.0,
                                z: layer_z,
                            },
                            slicer_ir::Point3 {
                                x: 7.0,
                                y: 8.0,
                                z: layer_z,
                            },
                        ],
                        wall_counts: vec![0, 0],
                    }),
                    capabilities: vec![],
                    provenance: vec![],
                    decline_reason: None,
                    // Genuinely chain-empty source: this planned obj-0/region-7 sibling row is an unpainted base region.
                    variant_chain: Vec::new(),
                },
                // exhaustive: support-plan identity fixture; SupportPlanEntry has no Default impl and FRU would let a new plan field default silently
                SupportPlanEntry {
                    global_layer_index: layer_index as i32,
                    object_id: "obj-0".to_string(),
                    region_id: target_region_id,
                    family_id: "tree".into(),
                    demand_ids: vec![],
                    body_ids: vec![],
                    anchor_layer_index: 0,
                    anchor_z: slicer_ir::mm_to_units(layer_z),
                    roles: vec![slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::SupportBody,
                        regions: vec![super::body_region_expoly()],
                    }],
                    skeleton: Some(slicer_ir::SupportPlanSkeleton {
                        points: vec![
                            slicer_ir::Point3 {
                                x: 1.0,
                                y: 2.0,
                                z: layer_z,
                            },
                            slicer_ir::Point3 {
                                x: 7.0,
                                y: 8.0,
                                z: layer_z,
                            },
                        ],
                        wall_counts: vec![0, 0],
                    }),
                    capabilities: vec![],
                    provenance: vec![],
                    decline_reason: None,
                    // Genuinely chain-empty source: this planned obj-0/region-42 row is an unpainted base region.
                    variant_chain: Vec::new(),
                },
            ],
            ..Default::default()
        });

        // Build a SliceIR whose single region has region_id = 42.
        let extent = slicer_ir::mm_to_units(10.0);
        let slice_ir = SliceIR {
            global_layer_index: layer_index,
            z: layer_z,
            regions: vec![{
                // exhaustive: SlicedRegion support fixture specifies every region field.
                SlicedRegion {
                    object_id: "obj-0".to_string(),
                    region_id: target_region_id,
                    polygons: vec![ExPolygon {
                        contour: Polygon {
                            points: vec![
                                Point2 { x: 0, y: 0 },
                                Point2 { x: extent, y: 0 },
                                Point2 {
                                    x: extent,
                                    y: extent,
                                },
                                Point2 { x: 0, y: extent },
                            ],
                        },
                        holes: vec![],
                    }],
                    effective_layer_height: 0.2,
                    ..Default::default()
                }
            }],
            ..Default::default()
        };

        // Render the multi-region plan directly against the region-42 slice.
        let paths = render_plan_directly(plan, layer_index, layer_z, slice_ir);

        assert!(
            !paths.is_empty(),
            "tree-support must render the planned role region for region_id={target_region_id}; got 0 paths"
        );
        assert!(paths.iter().any(|path| path.points.len() == 2));
        for path in paths {
            assert_eq!(
                path.role,
                IrExtrusionRole::SupportMaterial,
                "all support paths must carry SupportMaterial role"
            );
        }
    }
}
