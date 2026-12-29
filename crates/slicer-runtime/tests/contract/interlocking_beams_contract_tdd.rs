//! Packet 52 contract tests for `com.core.interlocking-beams`.
//!
//! - AC-16: registry reconciliation emits no warnings for the six
//!   `interlocking_*` keys (and adds none for the co-declared wall-width
//!   readers); a second dummy `PrePass::SlicePostProcess` module coexists with
//!   zero scheduler cycles.
//! - AC-19: native and WASM integrated dispatch commit identical `SliceIR`
//!   polygons on a two-tool fixture with `interlocking_beam = true`.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use interlocking_beams::InterlockingBeams;
use slicer_config::{assemble_registry, HostChannels, ModuleDeclaration, RegistryWarning};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, LayerPlanIR, MeshIR, PaintValue, Point2, Polygon,
    RegionKey, RegionMapIR, SemVer, SliceIR, SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{
    build_intra_stage_dag, load_modules_from_roots, manifest::LoadedModuleBuilder,
    validate_startup_dag, Blackboard, ClaimHolder, ConflictScope, DagValidationPass,
    DagValidationRequest, LoadedModule, PrepassStageOutput, PrepassStageRunner, Producer, StageDag,
};

use crate::common::integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec};
use crate::common::prepass_input;

const MODULE_ID: &str = "com.core.interlocking-beams";
const STAGE_ID: &str = "PrePass::SlicePostProcess";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn warning_key(warning: &RegistryWarning) -> Option<&str> {
    match warning {
        RegistryWarning::ModuleDefaultForHostKey { key, .. } => Some(key.as_str()),
        RegistryWarning::BoundsIntersection { key, .. } => Some(key.as_str()),
        _ => None,
    }
}

#[test]
fn interlocking_registry_and_scheduler_clean() {
    let root = workspace_root().join("modules").join("core-modules");
    let report = load_modules_from_roots(&[root]).expect("all core module manifests must load");
    let interlocking = report
        .modules
        .iter()
        .find(|module| module.id() == MODULE_ID)
        .unwrap_or_else(|| panic!("{MODULE_ID} must be discovered among core modules"));
    assert_eq!(interlocking.stage(), STAGE_ID);
    assert_eq!(interlocking.ir_reads(), ["SliceIR".to_owned()]);
    assert_eq!(
        interlocking.ir_writes(),
        ["SliceIR.regions.polygons".to_owned()]
    );

    let declarations: Vec<ModuleDeclaration> = report
        .modules
        .iter()
        .map(|module| ModuleDeclaration {
            module_id: module.id().to_owned(),
            schema: module.config_schema().clone(),
            claim_exclusive_group: None,
        })
        .collect();
    let baseline_declarations: Vec<ModuleDeclaration> = declarations
        .iter()
        .filter(|declaration| declaration.module_id != MODULE_ID)
        .cloned()
        .collect();
    assert_eq!(
        baseline_declarations.len() + 1,
        declarations.len(),
        "baseline must drop exactly the interlocking-beams declaration"
    );
    let outcome = assemble_registry(&declarations, &HostChannels::from_live())
        .expect("all core-module manifests must reconcile");
    let baseline = assemble_registry(&baseline_declarations, &HostChannels::from_live())
        .expect("baseline manifests must reconcile");

    let interlocking_only = [
        "interlocking_beam",
        "interlocking_beam_width",
        "interlocking_beam_layer_count",
        "interlocking_depth",
        "interlocking_orientation",
        "interlocking_boundary_avoidance",
    ];
    let co_declared = ["line_width", "nozzle_diameter", "outer_wall_line_width"];
    for key in interlocking_only.into_iter().chain(co_declared) {
        assert!(
            outcome.registry.entry(key).is_some(),
            "registry must carry {key}"
        );
        let with: Vec<&RegistryWarning> = outcome
            .warnings
            .iter()
            .filter(|warning| warning_key(warning) == Some(key))
            .collect();
        let without: Vec<&RegistryWarning> = baseline
            .warnings
            .iter()
            .filter(|warning| warning_key(warning) == Some(key))
            .collect();
        assert_eq!(
            with.len(),
            without.len(),
            "adding interlocking-beams must introduce zero warnings for {key}: with {with:?}, without {without:?}"
        );
        for warning in &with {
            if let RegistryWarning::ModuleDefaultForHostKey {
                module_id: module, ..
            } = warning
            {
                assert_ne!(
                    module, MODULE_ID,
                    "interlocking-beams must not declare a default for host key {key}"
                );
            }
        }
        if interlocking_only.contains(&key) {
            assert!(
                with.is_empty(),
                "{key} must have zero registry warnings: {with:?}"
            );
        } else if !with.is_empty() {
            // Pre-existing co-declared wall-width warnings from other modules
            // must retain the exact same reconciled bounds after adding
            // interlocking-beams.
            let bounds_with = with.iter().find_map(|warning| match warning {
                RegistryWarning::BoundsIntersection {
                    effective_min,
                    effective_max,
                    ..
                } => Some((*effective_min, *effective_max)),
                _ => None,
            });
            let bounds_without = without.iter().find_map(|warning| match warning {
                RegistryWarning::BoundsIntersection {
                    effective_min,
                    effective_max,
                    ..
                } => Some((*effective_min, *effective_max)),
                _ => None,
            });
            assert_eq!(
                bounds_with, bounds_without,
                "{key}: interlocking-beams must not change reconciled bounds"
            );
        }
    }

    let dummy = LoadedModuleBuilder::new(
        "com.test.second-slice-postprocess",
        SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        },
        STAGE_ID,
        PathBuf::from("fixtures/second-slice-postprocess.wasm"),
    )
    .ir_reads(vec!["SliceIR".to_owned()])
    .ir_writes(vec!["SliceIR.regions.polygons".to_owned()])
    .claims(Vec::new())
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
        major: 5,
        minor: 0,
        patch: 0,
    })
    .layer_parallel_safe(false)
    .build();
    let producers: Vec<&dyn Producer> = vec![interlocking, &dummy];
    let nodes = build_intra_stage_dag(STAGE_ID.to_owned(), &producers)
        .expect("two PrePass::SlicePostProcess modules must form an acyclic soft-ordered DAG");
    assert_eq!(
        nodes.len(),
        2,
        "both slice-postprocess modules must be nodes"
    );
    let modules: Vec<LoadedModule> = vec![interlocking.clone(), dummy];
    let claim_holders: Vec<ClaimHolder> = modules
        .iter()
        .flat_map(|module| {
            module.claims().iter().map(|claim| ClaimHolder {
                claim: claim.clone(),
                module_id: module.id().to_owned(),
                scope: ConflictScope::Global,
            })
        })
        .collect();
    // exhaustive: this contract test intentionally supplies the complete validation request boundary.
    let request = DagValidationRequest {
        modules,
        stage_dags: vec![StageDag {
            stage: STAGE_ID.to_owned(),
            nodes,
        }],
        host_ir_schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        host_version: slicer_runtime::manifest::parse_semver(env!("CARGO_PKG_VERSION"))
            .expect("slicer-runtime version must be valid semver"),
        claim_holders,
        access_audits: Vec::new(),
    };
    let dag_report = validate_startup_dag(&request);
    let cycle_errors: Vec<_> = dag_report
        .errors
        .iter()
        .filter(|diagnostic| diagnostic.pass == DagValidationPass::CycleDetection)
        .collect();
    assert!(
        cycle_errors.is_empty(),
        "soft-ordered slice-postprocess modules must have zero cycles: {cycle_errors:?}"
    );
}

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn parity_fixture() -> Vec<SliceIR> {
    (0..8_u32)
        .map(|layer| {
            let a_polygons = vec![rect_mm(0.0, 0.0, 10.0, 20.0)];
            let b_polygons = vec![rect_mm(10.0, 0.0, 20.0, 20.0)];
            SliceIR {
                global_layer_index: layer,
                z: 0.2 * (layer + 1) as f32,
                regions: vec![
                    SlicedRegion {
                        object_id: "obj".to_owned(),
                        region_id: 0,
                        variant_chain: Vec::new(),
                        polygons: a_polygons.clone(),
                        infill_areas: a_polygons,
                        effective_layer_height: 0.2,
                        ..SlicedRegion::default()
                    },
                    SlicedRegion {
                        object_id: "obj".to_owned(),
                        region_id: 1,
                        variant_chain: vec![("material".to_owned(), PaintValue::ToolIndex(1))],
                        polygons: b_polygons.clone(),
                        infill_areas: b_polygons,
                        effective_layer_height: 0.2,
                        ..SlicedRegion::default()
                    },
                ],
                ..Default::default()
            }
        })
        .collect()
}

fn parity_blackboard() -> Blackboard {
    let layers = parity_fixture();
    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), layers.len());
    blackboard
        .commit_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(RegionMapIR::default()))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(layers))
        .expect("commit slice IR");
    blackboard
}

fn slice_updates(
    output: PrepassStageOutput,
) -> (
    Vec<(RegionKey, Vec<ExPolygon>)>,
    Vec<slicer_core::stage_io::SlicePathZUpdate>,
    Vec<(RegionKey, Vec<ExPolygon>)>,
) {
    match output {
        PrepassStageOutput::SlicePostProcess {
            polygon_updates,
            path_z_updates,
            uncompensated_updates,
        } => (polygon_updates, path_z_updates, uncompensated_updates),
        other => panic!("expected SlicePostProcess output, got {other:?}"),
    }
}

fn committed_polygons(blackboard: &Blackboard) -> Vec<(RegionKey, Vec<ExPolygon>)> {
    let mut result = Vec::new();
    for layer in blackboard.slice_ir().expect("committed SliceIR").iter() {
        for region in &layer.regions {
            result.push((
                RegionKey {
                    global_layer_index: layer.global_layer_index,
                    object_id: region.object_id.clone(),
                    region_id: region.region_id,
                    variant_chain: region.variant_chain.clone(),
                },
                region.polygons.clone(),
            ));
        }
    }
    result.sort_by(|left, right| left.0.cmp(&right.0));
    result
}

#[test]
fn integrated_parity_interlocking_beams() {
    let stage = STAGE_ID.to_owned();
    let config = Arc::new(ConfigView::from_map(HashMap::from([
        ("interlocking_beam".to_owned(), ConfigValue::Bool(true)),
        (
            "interlocking_beam_width".to_owned(),
            ConfigValue::Float(0.8),
        ),
        (
            "interlocking_beam_layer_count".to_owned(),
            ConfigValue::Int(2),
        ),
        ("interlocking_depth".to_owned(), ConfigValue::Int(2)),
        (
            "interlocking_orientation".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "interlocking_boundary_avoidance".to_owned(),
            ConfigValue::Int(0),
        ),
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
    ])));
    let bb_native = parity_blackboard();
    let bb_wasm = parity_blackboard();
    let (native_updates, wasm_updates) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: MODULE_ID.to_owned(),
            wasm_path: workspace_root()
                .join("modules/core-modules/interlocking-beams/interlocking-beams.wasm"),
            stage: STAGE_ID.to_owned(),
            version: SemVer {
                major: 0,
                minor: 1,
                patch: 0,
            },
            min_ir_schema: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            max_ir_schema: SemVer {
                major: 5,
                minor: 0,
                patch: 0,
            },
            tier: slicer_schema::TIER_PREPASS.to_owned(),
            claims: Vec::new(),
            config: Arc::clone(&config),
            native_entry: InterlockingBeams::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let native_output = PrepassStageRunner::run_stage(
                dispatcher,
                &stage,
                native_live,
                prepass_input(&bb_native),
            )
            .expect("native slice-postprocess dispatch");
            let wasm_output = PrepassStageRunner::run_stage(
                dispatcher,
                &stage,
                wasm_live,
                prepass_input(&bb_wasm),
            )
            .expect("wasm slice-postprocess dispatch");
            (slice_updates(native_output), slice_updates(wasm_output))
        },
    );
    assert_eq!(
        native_updates, wasm_updates,
        "native and WASM legs must produce identical SlicePostProcess outputs"
    );
    let (polygon_updates, path_z_updates, uncompensated_updates) = native_updates;
    assert!(
        !polygon_updates.is_empty(),
        "interlocking_beam=true must produce polygon updates"
    );
    assert!(path_z_updates.is_empty());
    assert!(uncompensated_updates.is_empty());

    let mut bb_native = parity_blackboard();
    let mut bb_wasm = parity_blackboard();
    for blackboard in [&mut bb_native, &mut bb_wasm] {
        apply_slice_mutator_output(
            blackboard,
            SliceMutatorStage::SlicePostProcess,
            polygon_updates.clone(),
            Vec::new(),
            Vec::new(),
        )
        .expect("commit slice-postprocess output");
    }
    let native_polygons = committed_polygons(&bb_native);
    let wasm_polygons = committed_polygons(&bb_wasm);
    assert!(!native_polygons.is_empty());
    assert_eq!(
        native_polygons, wasm_polygons,
        "native and WASM dispatch must commit identical SliceIR polygons"
    );
}
