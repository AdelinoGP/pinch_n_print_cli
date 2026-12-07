//! Compatibility-matrix and scenario-trace coverage for the docs/10
//! scenario traces and docs/11 / docs/12 acceptance-gate categories.
//!
//! These tests are explicit executable specs for previously-implicit
//! contracts; no production code is changed.
//!
//! Doc map:
//! - docs/10_scenario_traces.md Â§Scenario Traces 1/2/3
//! - docs/11_operational_governance_and_acceptance_gate.md Â§2 Compatibility
//!   Policy + Â§3 Gate Rubric (Determinism / Recoverability / Compatibility)
//! - docs/12_architecture_gate_metrics.md Â§Reference Fixture Set + Â§Resource
//!   Bounds + Â§Compatibility

#![allow(missing_docs)]

use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

// paint_region module removed in packet 95 sub-step 16
use slicer_ir::{
    ActiveRegion, BoundingBox3, ConfigValue, IndexedTriangleSet, MeshIR, NonPlanarShellRef,
    ObjectConfig, ObjectMesh, Point3, ResolvedConfig, SemVer, SurfaceGroupId, Transform3d,
};
use slicer_runtime::progress_events::{
    ProgressError, ProgressEvent, ProgressPhase, SliceEventCollector,
};
use slicer_runtime::run::prepare_prepass_context;
use slicer_runtime::{
    build_intra_stage_dag, validate_startup_dag, DagValidationPass, DagValidationRequest,
    LoadedModule, LoadedModuleBuilder, Producer, SchedulerError, StageDag,
};

// â”€â”€ Helpers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn loaded_module_for_compat(id: &str, min_ir: SemVer, max_ir: SemVer) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        "Layer::Support",
        slicer_schema::TIER_LAYER,
        PathBuf::from(format!("fixtures/{id}.wasm")),
    )
    .ir_writes(vec!["SharedIR.placeholder".to_string()])
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(min_ir)
    .max_ir_schema(max_ir)
    .layer_parallel_safe(true)
    .build()
}

// exhaustive: DagValidationRequest explicit test fixture preserves boundary data
fn dag_request_for(host_ir: SemVer, modules: Vec<LoadedModule>) -> DagValidationRequest {
    let stage = "Layer::Support".to_string();
    let producers: Vec<&dyn Producer> = modules.iter().map(|m| m as &dyn Producer).collect();
    let nodes = build_intra_stage_dag(stage.clone(), &producers).expect("DAG should build");
    // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
    DagValidationRequest {
        modules,
        stage_dags: vec![StageDag { stage, nodes }],
        host_ir_schema_version: host_ir,
        host_version: semver(0, 1, 0),
        claim_holders: Vec::new(),
        access_audits: Vec::new(),
        // exhaustive: DagValidationRequest boundary/test fixture requires explicit field construction
        // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
    }
    // exhaustive: DagValidationRequest explicit test fixture preserves boundary data
}

fn count_ir_version_errors(report: &slicer_runtime::DagValidationReport) -> usize {
    report
        .errors
        .iter()
        .filter(|d| {
            d.pass == DagValidationPass::IrVersionCompatibility
                && matches!(d.detail, SchedulerError::IrVersionIncompatible { .. })
        })
        .count()
}

// â”€â”€ Compatibility matrix (docs/11 Â§2, docs/12 Â§Compatibility) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn ir_version_at_min_boundary_is_compatible() {
    let m = loaded_module_for_compat("com.test.at-min", semver(1, 0, 0), semver(2, 0, 0));
    let report = validate_startup_dag(&dag_request_for(semver(1, 0, 0), vec![m]));
    assert_eq!(
        count_ir_version_errors(&report),
        0,
        "host IR exactly at module min_ir_schema must be accepted: {report:?}"
    );
}

#[test]
fn ir_version_at_max_boundary_is_rejected_as_exclusive_upper_bound() {
    // Per docs/11 Â§2: max-ir-schema is the exclusive upper bound. The current
    // implementation enforces `host < max`; equality fails.
    let m = loaded_module_for_compat("com.test.at-max", semver(1, 0, 0), semver(2, 0, 0));
    let report = validate_startup_dag(&dag_request_for(semver(2, 0, 0), vec![m]));
    assert!(
        count_ir_version_errors(&report) >= 1,
        "host IR equal to max_ir_schema must be rejected (exclusive upper bound)"
    );
}

#[test]
fn ir_version_below_min_is_rejected() {
    let m = loaded_module_for_compat("com.test.below-min", semver(2, 0, 0), semver(3, 0, 0));
    let report = validate_startup_dag(&dag_request_for(semver(1, 5, 0), vec![m]));
    assert!(count_ir_version_errors(&report) >= 1);
}

#[test]
fn ir_version_above_max_is_rejected() {
    let m = loaded_module_for_compat("com.test.above-max", semver(1, 0, 0), semver(2, 0, 0));
    let report = validate_startup_dag(&dag_request_for(semver(3, 0, 0), vec![m]));
    assert!(count_ir_version_errors(&report) >= 1);
}

#[test]
fn ir_version_inside_range_emits_no_compat_errors() {
    let modules = vec![
        loaded_module_for_compat("com.test.a", semver(1, 0, 0), semver(2, 0, 0)),
        loaded_module_for_compat("com.test.b", semver(1, 5, 0), semver(2, 0, 0)),
    ];
    let report = validate_startup_dag(&dag_request_for(semver(1, 5, 0), modules));
    assert_eq!(count_ir_version_errors(&report), 0);
}

// â”€â”€ Scenario 1 â€” Mixed Layer Heights + Catch-Up â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// docs/10 Â§31-53. The trace's sync-marker expectation is not part of the
// production contract (`slicer-wasm-host`'s `marshal::in_` always writes the
// sync flag as `false`), so this test pins the plan the real planner emits and
// asserts nothing about sync markers.

const SCENARIO_A_ID: &str = "scenario-a";
const SCENARIO_B_ID: &str = "scenario-b";

/// The global schedule: the sorted union of both objects' native tops. Object
/// A steps 0.2 mm, object B steps 0.3 mm, and both share a 0.2 mm first layer.
const SCENARIO_ZS: [f32; 7] = [0.2, 0.4, 0.5, 0.6, 0.8, 1.0, 1.1];
/// Object A's native (non-catch-up) planes.
const SCENARIO_A_NATIVE_ZS: [f32; 5] = [0.2, 0.4, 0.6, 0.8, 1.0];
/// Object B's native (non-catch-up) planes.
const SCENARIO_B_NATIVE_ZS: [f32; 4] = [0.2, 0.5, 0.8, 1.1];
/// `(object_id, z, catchup_z_bottom, effective_layer_height)` for every
/// catch-up row, in `(object_id, z)` order.
const SCENARIO_CATCHUPS: [(&str, f32, f32, f32); 4] = [
    (SCENARIO_A_ID, 0.5, 0.4, 0.1),
    (SCENARIO_B_ID, 0.4, 0.2, 0.2),
    (SCENARIO_B_ID, 0.6, 0.5, 0.1),
    (SCENARIO_B_ID, 1.0, 0.8, 0.2),
];

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root must resolve")
}

fn core_modules_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

/// A closed 1 x 1 x 1 mm cube sitting on the bed at `x_offset`, so the two
/// scenario objects occupy separate footprints.
fn closed_unit_cube(x_offset: f32) -> IndexedTriangleSet {
    let (x0, x1) = (x_offset, x_offset + 1.0);
    let (y0, y1) = (0.0, 1.0);
    let (z0, z1) = (0.0, 1.0);
    IndexedTriangleSet {
        vertices: vec![
            Point3 {
                x: x0,
                y: y0,
                z: z0,
            },
            Point3 {
                x: x1,
                y: y0,
                z: z0,
            },
            Point3 {
                x: x1,
                y: y1,
                z: z0,
            },
            Point3 {
                x: x0,
                y: y1,
                z: z0,
            },
            Point3 {
                x: x0,
                y: y0,
                z: z1,
            },
            Point3 {
                x: x1,
                y: y0,
                z: z1,
            },
            Point3 {
                x: x1,
                y: y1,
                z: z1,
            },
            Point3 {
                x: x0,
                y: y1,
                z: z1,
            },
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn scenario_object(id: &str, x_offset: f32, layer_height: f64) -> ObjectMesh {
    ObjectMesh {
        id: id.to_string(),
        mesh: closed_unit_cube(x_offset),
        // A real identity-diagonal matrix: `Transform3d::default()` is the
        // all-zeros matrix and would collapse the cube to the origin.
        transform: Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        },
        // The per-object scope `merge_model_scopes` ingests as
        // `ConfigScope::Object`; B plans on a 0.3 mm step.
        config: ObjectConfig {
            data: HashMap::from([("layer_height".to_string(), ConfigValue::Float(layer_height))]),
        },
        // The extent the loader caches for a 1 mm tall cube on the bed.
        world_z_extent: Some((0.0, 1.0)),
        ..Default::default()
    }
}

fn scenario_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects: vec![
            scenario_object(SCENARIO_A_ID, 0.0, 0.2),
            scenario_object(SCENARIO_B_ID, 5.0, 0.3),
        ],
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 200.0,
                y: 200.0,
                z: 200.0,
            },
        },
        ..Default::default()
    })
}

fn scenario_config() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        (
            "initial_layer_print_height".to_string(),
            ConfigValue::Float(0.2),
        ),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "wall_generator".to_string(),
            ConfigValue::String("classic".to_string()),
        ),
        ("enable_support".to_string(), ConfigValue::Bool(false)),
        ("sparse_infill_density".to_string(), ConfigValue::Float(0.2)),
    ])
}

fn assert_close(actual: f32, expected: f32, label: &str) {
    assert!(
        (actual - expected).abs() < 1.0e-5,
        "{label} must be {expected}, got {actual}"
    );
}

fn assert_z_list(actual: &[f32], expected: &[f32], label: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{label}: plane count must match; got {actual:?}, expected {expected:?}"
    );
    for (index, (value, expected)) in actual.iter().zip(expected).enumerate() {
        assert_close(
            *value,
            *expected,
            &format!("{label}: plane {index} (full schedule {actual:?})"),
        );
    }
}

/// The real layer planner and region mapper produce the two-object schedule,
/// its catch-up rows, and a region map that is stable across layers.
#[test]
fn scenario_1_mixed_heights_real_plan_has_exact_union_and_catchups() {
    let context = prepare_prepass_context(
        scenario_mesh(),
        scenario_config(),
        Vec::new(),
        &[core_modules_dir()],
        true,
        false,
    )
    .expect("prepare_prepass_context must plan the two-cube fixture");

    let layers = &context.plan.global_layers;
    assert!(!layers.is_empty(), "the planner must emit global layers");

    // (1) `index` equals the layer's position in the global sequence.
    let indices: Vec<u32> = layers.iter().map(|layer| layer.index).collect();
    assert_eq!(
        indices,
        (0..layers.len() as u32).collect::<Vec<_>>(),
        "global layer indices must be their position in the plan"
    );

    // (2) Z strictly increases and equals the union of both native schedules.
    let zs: Vec<f32> = layers.iter().map(|layer| layer.z).collect();
    for pair in zs.windows(2) {
        assert!(pair[0] < pair[1], "plan Z must strictly increase: {zs:?}");
    }
    assert_z_list(&zs, &SCENARIO_ZS, "global plan");

    // (3) Each object's native (non-catch-up) planes.
    let native_zs = |object_id: &str| -> Vec<f32> {
        layers
            .iter()
            .filter(|layer| {
                layer
                    .active_regions
                    .iter()
                    .any(|region| region.object_id == object_id && !region.is_catchup_layer)
            })
            .map(|layer| layer.z)
            .collect()
    };
    assert_z_list(
        &native_zs(SCENARIO_A_ID),
        &SCENARIO_A_NATIVE_ZS,
        "object A native",
    );
    assert_z_list(
        &native_zs(SCENARIO_B_ID),
        &SCENARIO_B_NATIVE_ZS,
        "object B native",
    );

    // The global first layer credits both objects the first-layer height.
    let first_layer = &layers[0];
    assert_eq!(
        first_layer.active_regions.len(),
        2,
        "the first layer must carry both objects"
    );
    for region in &first_layer.active_regions {
        assert!(!region.is_catchup_layer, "the first layer is native");
        assert_close(
            region.effective_layer_height,
            0.2,
            "first-layer effective height",
        );
    }

    // (4) Catch-ups are exactly A{0.5} and B{0.4, 0.6, 1.0}.
    let mut catchups: Vec<(String, f32, f32, f32)> = layers
        .iter()
        .flat_map(|layer| {
            layer
                .active_regions
                .iter()
                .filter(|region| region.is_catchup_layer)
                .map(move |region| {
                    (
                        region.object_id.clone(),
                        layer.z,
                        region.catchup_z_bottom,
                        region.effective_layer_height,
                    )
                })
        })
        .collect();
    catchups.sort_by(|a, b| {
        a.0.cmp(&b.0)
            .then(a.1.partial_cmp(&b.1).expect("catch-up Z must be finite"))
    });
    assert_eq!(catchups.len(), SCENARIO_CATCHUPS.len(), "got {catchups:?}");
    for (observed, expected) in catchups.iter().zip(SCENARIO_CATCHUPS) {
        assert_eq!(observed.0, expected.0, "catch-up object: {observed:?}");
        assert_close(observed.1, expected.1, "catch-up layer Z");
        assert_close(observed.2, expected.2, "catch-up bottom Z");
        assert_close(observed.3, expected.3, "catch-up effective layer height");
        assert!(
            observed.2 < observed.1,
            "catchup_z_bottom must be below the layer Z: {observed:?}"
        );
        assert_close(
            observed.3,
            observed.1 - observed.2,
            "catch-up effective height must span bottom..Z",
        );
    }

    // (5) Region mapping: every active (layer, object) pair has a key, and a
    // region's per-stage module-id lists never change across layers.
    let region_map = context
        .blackboard
        .region_map()
        .expect("prepass must commit the region map");
    assert!(
        !region_map.entries.is_empty(),
        "the region map must not be empty"
    );
    for layer in layers.iter() {
        for region in &layer.active_regions {
            assert!(
                region_map
                    .entries
                    .keys()
                    .any(|key| key.global_layer_index == layer.index
                        && key.object_id == region.object_id
                        && key.region_id == region.region_id),
                "layer {} object {} region {} must have a region-map entry",
                layer.index,
                region.object_id,
                region.region_id
            );
        }
    }

    let mut module_lists: BTreeMap<(String, u64), BTreeMap<u32, BTreeMap<String, Vec<String>>>> =
        BTreeMap::new();
    for (key, plan) in &region_map.entries {
        let stages: BTreeMap<String, Vec<String>> = plan
            .stage_modules
            .iter()
            .map(|(stage, invocations)| {
                (
                    stage.clone(),
                    invocations
                        .iter()
                        .map(|invocation| invocation.module_id.clone())
                        .collect(),
                )
            })
            .collect();
        module_lists
            .entry((key.object_id.clone(), key.region_id))
            .or_default()
            .insert(key.global_layer_index, stages);
    }
    assert!(
        !module_lists.is_empty(),
        "the region map must group into at least one (object, region)"
    );
    assert!(
        module_lists.values().any(|per_layer| per_layer
            .values()
            .any(|stages| stages.values().any(|ids| !ids.is_empty()))),
        "the region plans must carry the plan's stage/module invocations"
    );
    for ((object_id, region_id), per_layer) in &module_lists {
        let (first_layer, first_stages) = per_layer
            .iter()
            .next()
            .expect("a (object, region) group must not be empty");
        for (layer_index, stages) in per_layer {
            assert_eq!(
                stages, first_stages,
                "object {object_id} region {region_id}: stage module lists on layer \
                 {layer_index} must match layer {first_layer}"
            );
        }
    }
}

// â”€â”€ Scenario 2 â€” Paint overlap precedence (docs/10 Â§57-77) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

// paint_ir_with_two_custom_regions removed: PaintRegionIR/SemanticRegion deleted in packet 95

// â”€â”€ Scenario 3 â€” Mid-layer module failure (docs/10 Â§80-101) â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn make_module_error(slice: &str, code: u32, fatal: bool) -> ProgressEvent {
    ProgressEvent::module_error(
        slice.to_string(),
        ProgressPhase::PerLayer,
        "Layer::PerimetersPostProcess".to_string(),
        Some(42),
        "com.community.fuzzy-skin".to_string(),
        1_000,
        // exhaustive: ProgressError scenario fixture explicitly sets the failure payload
        ProgressError {
            code,
            message: "feature_flags cardinality mismatch".to_string(),
            fatal,
            suggestion: None,
            reason: None,
        },
    )
}

#[test]
fn scenario_3_non_fatal_module_failure_marks_slice_degraded_not_aborted() {
    let mut collector = SliceEventCollector::new();
    collector.record(make_module_error("slice-1", 601, false));
    assert!(collector.is_degraded(), "non-fatal must flip degraded=true");
    assert_eq!(collector.non_fatal_count(), 1);
    assert_eq!(collector.fatal_count(), 0);
}

#[test]
fn scenario_3_fatal_module_failure_increments_fatal_count_and_does_not_set_degraded() {
    let mut collector = SliceEventCollector::new();
    collector.record(make_module_error("slice-2", 700, true));
    // docs/10 Â§92-95: fatal failures abort; they are not "degraded" successes.
    assert_eq!(collector.fatal_count(), 1);
    assert_eq!(collector.non_fatal_count(), 0);
    assert!(
        !collector.is_degraded(),
        "fatal failure must not be reported as a degraded success"
    );
}

#[test]
fn scenario_3_mixed_fatal_and_non_fatal_counts_are_independent() {
    let mut c = SliceEventCollector::new();
    c.record(make_module_error("s", 601, false));
    c.record(make_module_error("s", 602, false));
    c.record(make_module_error("s", 700, true));
    assert_eq!(c.non_fatal_count(), 2);
    assert_eq!(c.fatal_count(), 1);
    assert!(c.is_degraded());
}

// â”€â”€ Manifest/model edge case (docs/12 Â§Reference Fixture Set governance) â”€

#[test]
fn surface_group_id_round_trips_through_active_region_serde() {
    // SurfaceGroupId is a doc-required handle for non-planar shells (docs/02
    // Â§IR 2). Confirm serde round-trip so manifests/blackboard payloads
    // referencing non-planar surfaces remain stable.
    let r = ActiveRegion {
        object_id: "obj".to_string(),
        region_id: 7,
        resolved_config: ResolvedConfig::default(),
        effective_layer_height: 0.2,
        nonplanar_shell: Some(NonPlanarShellRef {
            surface_group_id: SurfaceGroupId::default(),
            shell_index: 3,
        }),
        is_catchup_layer: false,
        catchup_z_bottom: 0.0,
        ..Default::default()
    };
    let json = serde_json::to_string(&r).expect("ActiveRegion serializes");
    let back: ActiveRegion = serde_json::from_str(&json).expect("ActiveRegion round-trips");
    assert_eq!(back, r);
}

#[test]
fn seam_aligned_default_e2e() {
    use slicer_sdk::traits::LayerModule;

    let config = slicer_ir::ConfigView::from_map(std::collections::HashMap::from([(
        slicer_ir::ConfigKey::from("seam_position"),
        slicer_ir::ConfigValue::String("aligned".to_string()),
    )]));
    let placer = seam_placer::SeamPlacer::from_config(&config).expect("start seam placer");
    let point = |x: f32, y: f32| slicer_ir::Point3WithWidth {
        x,
        y,
        width: 0.4,
        ..Default::default()
    };
    let make_region = |object_id: &str, region_id: u64, x0: f32, seam_x: Option<f32>| {
        let mut region = slicer_sdk::views::PerimeterRegionView::default();
        region.set_object_id(object_id);
        region.set_region_id(region_id);
        // exhaustive: WallLoop explicit test fixture preserves boundary data
        region.set_wall_loops(vec![slicer_ir::WallLoop {
            perimeter_index: 0,
            loop_type: slicer_ir::LoopType::Outer,
            path: slicer_ir::ExtrusionPath3D {
                points: vec![
                    point(x0, 0.0),
                    point(x0 + 1.0, 0.0),
                    point(x0 + 1.0, 1.0),
                    point(x0, 1.0),
                    point(x0, 0.0),
                ],
                ..extrusion_path3d_base(slicer_ir::ExtrusionRole::OuterWall)
            },
            width_profile: slicer_ir::WidthProfile { widths: vec![] },
            feature_flags: Default::default(),
            boundary_type: slicer_ir::WallBoundaryType::ExteriorSurface,
            // exhaustive: WallLoop fixture preserves the exact path/role test data
            // exhaustive: WallLoop explicit test fixture preserves boundary data
        }]);
        if let Some(x) = seam_x {
            region.set_resolved_seam(Some(slicer_ir::SeamPosition {
                point: point(x, 0.0),
                wall_index: 0,
            }));
        }
        region
    };
    let regions = vec![
        make_region("object-1", 1, 0.0, Some(0.5)),
        make_region("object-2", 2, 2.0, Some(2.5)),
        make_region("object-3", 3, 4.0, Some(4.5)),
    ];
    let mut output = slicer_sdk::builders::PerimeterOutputBuilder::new();
    placer
        .run_wall_postprocess(0, &regions, &mut output, &config)
        .expect("aligned seam placement");
    let rotated = output.rotated_wall_loops();
    assert_eq!(rotated.len(), 3, "every region must preserve its wall loop");
    for (wall, target_x) in rotated.iter().zip([0.5, 2.5, 4.5]) {
        let first_point = wall.2.path.points[0];
        assert!((first_point.x - target_x).abs() <= 0.05);
        assert!(first_point.y.abs() <= 0.05);
        assert!(
            (first_point.x - (target_x - 0.5)).abs() > 0.05 || first_point.y.abs() > 0.05,
            "aligned mode must not emit a pristine wall start"
        );
    }

    let missing_regions = vec![
        make_region("object-1", 1, 0.0, None),
        make_region("object-2", 2, 2.0, None),
        make_region("object-3", 3, 4.0, Some(4.5)),
    ];
    let mut degraded_output = slicer_sdk::builders::PerimeterOutputBuilder::new();
    let error = placer
        .run_wall_postprocess(0, &missing_regions, &mut degraded_output, &config)
        .expect_err("missing plans must use degraded fallback");
    assert_eq!(error.code, 6);
    assert!(!error.fatal);
    let degraded_walls = degraded_output.rotated_wall_loops();
    assert_eq!(degraded_walls.len(), 3);
    let third_first_point = degraded_walls[2].2.path.points[0];
    assert!((third_first_point.x - 4.5).abs() <= 0.05);
    assert!(third_first_point.y.abs() <= 0.05);
}
