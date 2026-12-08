//! TDD tests for runtime wiring â€” manifest â†’ plan â†’ pipeline integration.
//!
//! These tests verify that the host can discover modules from manifests,
//! build an execution plan, and run the pipeline with real module metadata.

#![allow(missing_docs)]

use crate::common;
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::{
    BoundingBox3, ConfigView, GCodeIR, GlobalLayer, LayerCollectionIR, LayerPlanIR,
    LayerStageCommit, MeshIR, Point3, PrintMetadata, SemVer, StageId,
};
use slicer_runtime::pipeline::{run_pipeline, PipelineConfig, PipelineStageRunners};
use slicer_runtime::{
    build_config_schema_json, build_execution_plan, build_wasm_instance_pool,
    load_modules_from_roots, manifest::CONFIG_SCHEMA_WIRE_VERSION, CompiledModule,
    CompiledModuleBuilder, CompiledModuleLive, CompiledStage, ExecutionModuleBinding,
    ExecutionPlan, ExecutionPlanRequest, FinalizationError, FinalizationOutput,
    FinalizationStageInput, FinalizationStageRunner, GCodeEmitError, GCodeEmitter, GCodeSerializer,
    IrAccessMask, LayerStageError, LayerStageInput, LayerStageRunner, LoadDiagnostic,
    LoadedModuleBuilder, PostpassError, PostpassOutput, PostpassStageInput, PostpassStageRunner,
    PrepassRunnerError, PrepassStageInput, PrepassStageOutput, PrepassStageRunner,
    SortedStageModules, WasmArtifactMetadata,
};
use tempfile::TempDir;

// â”€â”€ Helpers â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn make_dummy_compiled_module(stage_id: &str, module_id: &str) -> CompiledModule {
    let loaded = LoadedModuleBuilder::new(
        module_id,
        semver(1, 0, 0),
        stage_id,
        String::new(),
        PathBuf::from(format!("fixtures/{module_id}.wasm")),
    )
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .build();
    let _pool = Arc::new(
        build_wasm_instance_pool(
            loaded.id(),
            loaded.stage(),
            loaded.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("fixture module should build a pool"),
    );
    CompiledModuleBuilder::new(module_id).build()
}

fn empty_mesh_ir() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        schema_version: semver(1, 0, 0),
        objects: Vec::new(),
        build_volume: BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
        },
    })
}

fn minimal_gcode_ir() -> GCodeIR {
    GCodeIR {
        schema_version: semver(1, 0, 0),
        commands: Vec::new(),
        metadata: PrintMetadata {
            slicer_version: "test".into(),
            estimated_print_time_s: 0,
            filament_used_mm: Vec::new(),
            layer_count: 0,
        },
    }
}

struct NoopLayerRunner;
impl LayerStageRunner for NoopLayerRunner {
    fn run_stage(
        &self,
        _stage_id: &StageId,
        _layer: &GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        _input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        Ok(None)
    }
}

struct NoopFinalizationRunner;
impl FinalizationStageRunner for NoopFinalizationRunner {
    fn run_stage(
        &self,
        _stage_id: &StageId,
        _module: &CompiledModuleLive<'_>,
        _input: FinalizationStageInput<'_>,
        _layers: &mut Vec<LayerCollectionIR>,
    ) -> Result<FinalizationOutput, FinalizationError> {
        Ok(FinalizationOutput::Success)
    }
}

struct NoopPostpassRunner;
impl PostpassStageRunner for NoopPostpassRunner {
    fn run_gcode_postprocess(
        &self,
        _stage_id: &StageId,
        _module: &CompiledModuleLive<'_>,
        _input: PostpassStageInput<'_>,
        _commands: &mut Vec<slicer_ir::GCodeCommand>,
    ) -> Result<PostpassOutput, PostpassError> {
        Ok(PostpassOutput::GCodeSuccess)
    }
    fn run_text_postprocess(
        &self,
        _stage_id: &StageId,
        _module: &CompiledModuleLive<'_>,
        _input: PostpassStageInput<'_>,
        text: String,
    ) -> Result<PostpassOutput, PostpassError> {
        Ok(PostpassOutput::TextSuccess { text })
    }
}

struct MinimalEmitter;
impl GCodeEmitter for MinimalEmitter {
    fn emit_gcode(&self, _layer_irs: &[LayerCollectionIR]) -> Result<GCodeIR, GCodeEmitError> {
        Ok(minimal_gcode_ir())
    }
}

struct MinimalSerializer;
impl GCodeSerializer for MinimalSerializer {
    fn serialize_gcode(&self, _gcode_ir: &GCodeIR) -> Result<String, GCodeEmitError> {
        Ok(String::new())
    }
}

fn write_module_fixture(
    root: &Path,
    dir_name: &str,
    stem: &str,
    module_id: &str,
    stage: &str,
    parallel_safe: bool,
) {
    let subdir = root.join(dir_name);
    fs::create_dir_all(&subdir).unwrap();
    let manifest = format!(
        r#"
[module]
id = "{module_id}"
version = "1.0.0"
display-name = "Test Module"
description = "fixture"
author = "test"
license = "MIT"
[stage]
id = "{stage}"

[ir-access]
reads = []
writes = []

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "2.0.0"

[config.schema]

[config.overridable-per-region]
keys = []

[config.overridable-per-layer]
keys = []

[hints]
estimated-ms-per-layer = 10
layer-parallel-safe = {parallel_safe}
"#
    );
    fs::write(subdir.join(format!("{stem}.toml")), manifest).unwrap();
    fs::write(
        subdir.join(format!("{stem}.wasm")),
        b"\x00asm\x01\x00\x00\x00",
    )
    .unwrap();
}

// â”€â”€ Tests â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

#[test]
fn manifest_driven_plan_has_correct_stage_buckets() {
    let tmp = TempDir::new().unwrap();

    write_module_fixture(
        tmp.path(),
        "infill-mod",
        "infill-mod",
        "com.test.infill",
        "Layer::Infill",
        true,
    );
    write_module_fixture(
        tmp.path(),
        "support-mod",
        "support-mod",
        "com.test.support",
        "Layer::Support",
        true,
    );
    write_module_fixture(
        tmp.path(),
        "mesh-mod",
        "mesh-mod",
        "com.test.mesh",
        "PrePass::MeshAnalysis",
        true,
    );
    write_module_fixture(
        tmp.path(),
        "wipe-mod",
        "wipe-mod",
        "com.test.wipe",
        "PostPass::LayerFinalization",
        false,
    );

    let report = load_modules_from_roots(&[tmp.path().to_path_buf()]).unwrap();
    assert_eq!(report.modules.len(), 4);

    // Build plan using build_execution_plan
    let sorted_stages = vec![
        SortedStageModules {
            stage_id: "PrePass::MeshAnalysis".into(),
            module_ids: vec!["com.test.mesh".into()],
        },
        SortedStageModules {
            stage_id: "Layer::Infill".into(),
            module_ids: vec!["com.test.infill".into()],
        },
        SortedStageModules {
            stage_id: "Layer::Support".into(),
            module_ids: vec!["com.test.support".into()],
        },
        SortedStageModules {
            stage_id: "PostPass::LayerFinalization".into(),
            module_ids: vec!["com.test.wipe".into()],
        },
    ];

    let bindings: Vec<ExecutionModuleBinding> = report
        .modules
        .iter()
        .map(|m| {
            let parallelism = if m.layer_parallel_safe() { 4 } else { 1 };
            let _pool = Arc::new(
                build_wasm_instance_pool(
                    m.id(),
                    m.stage(),
                    m.layer_parallel_safe(),
                    parallelism,
                    WasmArtifactMetadata {
                        uses_shared_memory: false,
                    },
                )
                .unwrap(),
            );
            ExecutionModuleBinding {
                module: m.clone(),
                config_view: Arc::new(ConfigView::from_map(HashMap::new())),
            }
        })
        .collect();

    let request = ExecutionPlanRequest {
        sorted_stages,
        module_bindings: bindings,
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(HashMap::new()),
    };

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_execution_plan(&request, &mut diagnostics).unwrap();

    assert_eq!(plan.prepass_stages.len(), 1);
    assert_eq!(plan.prepass_stages[0].stage_id, "PrePass::MeshAnalysis");

    // `build_execution_plan` auto-injects an always-on
    // `Layer::PaintRegionAnnotation` stage so the host annotator can run
    // before downstream stages need `segment_annotations` (packet-64). Filter
    // it out when validating the user-declared per-layer pipeline shape.
    let user_stage_ids: Vec<&str> = plan
        .per_layer_stages
        .iter()
        .map(|s| s.stage_id.as_str())
        .filter(|s| *s != "Layer::PaintRegionAnnotation")
        .collect();
    assert_eq!(user_stage_ids, vec!["Layer::Infill", "Layer::Support"]);

    assert!(plan.layer_finalization_stage.is_some());
    assert_eq!(
        plan.layer_finalization_stage.as_ref().unwrap().stage_id,
        "PostPass::LayerFinalization"
    );

    assert!(plan.postpass_stages.is_empty());
}

#[test]
fn manifest_driven_pipeline_runs_to_completion() {
    let tmp = TempDir::new().unwrap();

    write_module_fixture(
        tmp.path(),
        "infill-mod",
        "infill-mod",
        "com.test.infill",
        "Layer::Infill",
        true,
    );

    let report = load_modules_from_roots(&[tmp.path().to_path_buf()]).unwrap();
    assert_eq!(report.modules.len(), 1);

    // Build a minimal plan with the loaded module
    let m = &report.modules[0];
    let _pool = Arc::new(
        build_wasm_instance_pool(
            m.id(),
            m.stage(),
            m.layer_parallel_safe(),
            4,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .unwrap(),
    );
    let compiled_module = CompiledModuleBuilder::new(m.id().to_string())
        .ir_read_mask(IrAccessMask {
            paths: m.ir_reads().to_vec(),
        })
        .ir_write_mask(IrAccessMask {
            paths: m.ir_writes().to_vec(),
        })
        .config_view(Arc::new(ConfigView::from_map(HashMap::new())))
        .build();

    // Prepass runner that seeds slice_ir by emitting a 1-layer LayerPlan so
    // Phase-2 builtins (RegionMapping + Slice) run before per-layer executes.
    struct OneLayerPrepass;
    impl PrepassStageRunner for OneLayerPrepass {
        fn run_stage(
            &self,
            _stage_id: &StageId,
            _module: &CompiledModuleLive<'_>,
            _input: PrepassStageInput<'_>,
        ) -> Result<PrepassStageOutput, PrepassRunnerError> {
            Ok(PrepassStageOutput::LayerPlan(Arc::new(LayerPlanIR {
                global_layers: vec![GlobalLayer {
                    index: 0,
                    z: 0.2,
                    has_nonplanar: false,
                    is_sync_layer: false,

                    ..Default::default()
                }],
                ..Default::default()
            })))
        }
    }

    let plan = ExecutionPlan {
        prepass_stages: vec![CompiledStage {
            stage_id: "PrePass::LayerPlanning".into(),
            modules: vec![make_dummy_compiled_module(
                "PrePass::LayerPlanning",
                "layer-planner",
            )],
        }],
        per_layer_stages: vec![CompiledStage {
            stage_id: "Layer::Infill".into(),
            modules: vec![compiled_module],
        }],
        layer_finalization_stage: None,
        postpass_stages: Vec::new(),
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(HashMap::new()),
        module_region_index: HashMap::new(),

        ..Default::default()
    };

    let config = PipelineConfig {
        // exhaustive: PipelineStageRunners explicit boundary fixture for this integration test
        ..common::pipeline_config_base(
            empty_mesh_ir(),
            plan,
            // exhaustive: PipelineStageRunners explicit runner wiring boundary fixture
            PipelineStageRunners {
                prepass: Box::new(OneLayerPrepass),
                layer: Box::new(NoopLayerRunner),
                finalization: Box::new(NoopFinalizationRunner),
                postpass: Box::new(NoopPostpassRunner),
                emitter: Box::new(MinimalEmitter),
                serializer: Box::new(MinimalSerializer),
            },
        )
    };

    let result = run_pipeline(config);
    assert!(
        result.is_ok(),
        "manifest-driven pipeline should complete: {:?}",
        result.err()
    );
}

#[test]
fn config_schema_json_is_empty_array_for_modules_without_config() {
    let tmp = TempDir::new().unwrap();

    write_module_fixture(
        tmp.path(),
        "infill-mod",
        "infill-mod",
        "com.test.infill",
        "Layer::Infill",
        true,
    );

    let report = load_modules_from_roots(&[tmp.path().to_path_buf()]).unwrap();
    let json = build_config_schema_json(&report.modules);

    let schema = json.get("schema").expect("response must have 'schema' key");
    assert!(schema.is_array());
    // Modules with empty config.schema produce no entries
    assert_eq!(schema.as_array().unwrap().len(), 0);
}

#[test]
fn config_schema_json_includes_modules_with_config_fields() {
    let tmp = TempDir::new().unwrap();
    let subdir = tmp.path().join("my-mod");
    fs::create_dir_all(&subdir).unwrap();

    let manifest = r#"
[module]
id = "com.test.configured"
version = "1.0.0"
display-name = "Configured Module"
description = "has config"
author = "test"
license = "MIT"
[stage]
id = "Layer::Infill"

[ir-access]
reads = []
writes = []

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = []
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "2.0.0"

[config.schema.density]
type = "float"
default = 0.15
min = 0.05
max = 0.95
step = 0.05
display = "Infill Density"
description = "Fraction of solid coverage"
group = "Pattern"
unit = "ratio"
advanced = true
tags = ["infill", "advanced"]

[config.schema.pattern]
type = "enum"
values = ["rectilinear", "gyroid"]
default = "rectilinear"
display = "Pattern Type"
group = "Pattern"

[config.overridable-per-region]
keys = []

[config.overridable-per-layer]
keys = []

[hints]
estimated-ms-per-layer = 10
layer-parallel-safe = true
"#;
    fs::write(subdir.join("my-mod.toml"), &manifest).unwrap();
    fs::write(subdir.join("my-mod.wasm"), b"\x00asm\x01\x00\x00\x00").unwrap();

    let report = load_modules_from_roots(&[tmp.path().to_path_buf()]).unwrap();
    assert_eq!(report.modules.len(), 1);

    let json = build_config_schema_json(&report.modules);
    let schema = json.get("schema").unwrap().as_array().unwrap();
    assert_eq!(
        schema.len(),
        1,
        "module with config should appear in schema"
    );
    assert_eq!(schema[0]["module"], "com.test.configured");
    let fields = schema[0]["fields"].as_array().unwrap();
    assert_eq!(fields.len(), 2, "should have 2 config fields");

    // Verify field keys are present
    let keys: Vec<&str> = fields.iter().map(|f| f["key"].as_str().unwrap()).collect();
    assert!(keys.contains(&"density"));
    assert!(keys.contains(&"pattern"));

    // Round-trip per-field keys added in the wire-shape backfill: every field
    // emits the full key set, with TOML values surfacing on the wire.
    let density = fields
        .iter()
        .find(|f| f["key"] == "density")
        .expect("density field must exist");
    assert_eq!(density["step"], 0.05);
    assert_eq!(density["description"], "Fraction of solid coverage");
    assert_eq!(density["unit"], "ratio");
    assert_eq!(density["advanced"], true);
    assert_eq!(density["tags"], serde_json::json!(["infill", "advanced"]));

    let pattern = fields
        .iter()
        .find(|f| f["key"] == "pattern")
        .expect("pattern field must exist");
    // Untagged fields emit [] (never null, never absent).
    assert!(pattern["tags"].is_array());
    assert_eq!(pattern["tags"].as_array().unwrap().len(), 0);
    assert_eq!(
        pattern["values"],
        serde_json::json!(["rectilinear", "gyroid"]),
        "enum values must round-trip from TOML into the JSON wire"
    );
    // Optional keys absent in TOML emit as JSON null.
    assert!(pattern["unit"].is_null());
    assert!(pattern["description"].is_null());
    assert_eq!(pattern["advanced"], false);
}

#[test]
fn config_schema_json_matches_documented_shape() {
    // Per docs/05_module_sdk.md (`pnp_cli module config-schema`), the response shape is:
    // {"schema_version": "1.1.0",
    //  "schema": [{"module": "...", "fields": [{"key": "...", "type": "..."}]}],
    //  "host": [...]}
    // The wire version is owned by `CONFIG_SCHEMA_WIRE_VERSION`
    // (`crates/slicer-scheduler/src/manifest.rs`); 1.1.0 added the top-level
    // `host` key array and the per-field `scope`. Bumping rules live in
    // docs/11_operational_governance_and_acceptance_gate.md. Compare against the
    // constant itself so this test can never lag a bump again (it did once:
    // a50bfc28 bumped 1.0.0 -> 1.1.0 and updated the emitter but not this test).
    let json = build_config_schema_json(&[]);
    assert_eq!(
        json["schema_version"].as_str(),
        Some(CONFIG_SCHEMA_WIRE_VERSION),
        "top-level schema_version must equal CONFIG_SCHEMA_WIRE_VERSION"
    );
    assert!(
        json.get("schema").is_none() || json["schema"].is_array(),
        "'schema' must be an array when present"
    );
    assert!(
        json.get("host").is_some(),
        "wire 1.1.0 replies must carry the top-level 'host' array"
    );
    assert_eq!(
        json["schema"].as_array().unwrap().len(),
        0,
        "empty modules = empty schema array"
    );
}

#[test]
fn core_modules_build_a_multi_tier_execution_plan() {
    let core_modules_root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../modules/core-modules");
    assert!(
        core_modules_root.is_dir(),
        "core-modules directory is required at {}",
        core_modules_root.display()
    );

    // ---- Expected shape, read straight from the manifests (TOML parse) ----
    // Independent of `load_modules_from_roots`: every
    // `modules/core-modules/<name>/<name>.toml` declares its `stage.id`, and
    // the tier bucket follows the same stage-prefix dispatch
    // `build_execution_plan` performs (`crates/slicer-scheduler/src/execution_plan.rs`).
    fn tier_of(stage_id: &str) -> Option<&'static str> {
        if stage_id.starts_with("PrePass::") {
            Some("prepass")
        } else if stage_id.starts_with("Layer::") {
            Some("per_layer")
        } else if stage_id == "PostPass::LayerFinalization" {
            Some("finalization")
        } else if stage_id.starts_with("PostPass::") {
            Some("postpass")
        } else {
            None
        }
    }

    let mut expected: BTreeMap<&'static str, Vec<String>> = BTreeMap::new();
    let mut expected_all: Vec<String> = Vec::new();
    for entry in fs::read_dir(&core_modules_root).expect("read core-modules dir") {
        let entry = entry.expect("read core-modules directory entry");
        let module_dir = entry.path();
        if !module_dir.is_dir() {
            continue;
        }
        let dir_name = entry.file_name().to_string_lossy().into_owned();
        let manifest_path = module_dir.join(format!("{dir_name}.toml"));
        assert!(
            manifest_path.is_file(),
            "core module manifest missing at {}",
            manifest_path.display()
        );
        let text = fs::read_to_string(&manifest_path).expect("read core module manifest");
        let manifest: toml::Value = text.parse().expect("parse core module manifest TOML");
        let module_id = manifest["module"]["id"]
            .as_str()
            .expect("module.id in core module manifest")
            .to_string();
        let stage_id = manifest["stage"]["id"]
            .as_str()
            .expect("stage.id in core module manifest")
            .to_string();
        let tier = tier_of(&stage_id).unwrap_or_else(|| {
            panic!(
                "core module {module_id} declares stage '{stage_id}', which belongs to no \
                 execution-plan tier"
            )
        });
        expected.entry(tier).or_default().push(module_id.clone());
        expected_all.push(module_id);
    }
    assert!(
        !expected_all.is_empty(),
        "no core module manifests found under {}",
        core_modules_root.display()
    );
    expected_all.sort();
    for module_ids in expected.values_mut() {
        module_ids.sort();
    }

    // ---- Plan assembled through the production builder ----
    // Measured at `e864a1c8` (24 manifests): 4 prepass, 15 per-layer (excluding
    // the host-injected `Layer::PaintRegionAnnotation`), 4 finalization,
    // 1 postpass. The expected sets below are derived from the manifests on
    // every run rather than pinned to those totals, so a manifest change is
    // judged by what it declares.
    let report =
        load_modules_from_roots(&[core_modules_root.clone()]).expect("core modules should load");
    assert_eq!(
        report.modules.len(),
        expected_all.len(),
        "the loader must surface every manifest this test counted"
    );

    let mut stages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for module in &report.modules {
        stages
            .entry(module.stage().to_string())
            .or_default()
            .push(module.id().to_string());
    }
    let sorted_stages: Vec<SortedStageModules> = stages
        .into_iter()
        .map(|(stage_id, module_ids)| SortedStageModules {
            stage_id,
            module_ids,
        })
        .collect();
    let module_bindings: Vec<ExecutionModuleBinding> = report
        .modules
        .iter()
        .map(|module| ExecutionModuleBinding {
            module: module.clone(),
            config_view: Arc::new(ConfigView::from_map(HashMap::new())),
        })
        .collect();

    // exhaustive: ExecutionPlanRequest carries no fixture default; every field is the real planning input
    let request = ExecutionPlanRequest {
        sorted_stages,
        module_bindings,
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(HashMap::new()),
    };
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_execution_plan(&request, &mut diagnostics)
        .expect("the full core-module set must assemble into an execution plan");

    // ---- Tier membership matches the manifests ----
    let mut prepass_ids: Vec<String> = plan
        .prepass_stages
        .iter()
        .flat_map(|stage| stage.modules.iter().map(|m| m.module_id().to_string()))
        .collect();
    // `build_execution_plan` injects the host built-in
    // `Layer::PaintRegionAnnotation` stage. It is not a manifest module and
    // carries no modules, so it is excluded from the manifest-derived
    // comparison; its presence is asserted separately so the exclusion can
    // never quietly become "no annotation stage at all".
    let paint_annotation_stages = plan
        .per_layer_stages
        .iter()
        .filter(|stage| stage.stage_id == "Layer::PaintRegionAnnotation")
        .count();
    assert_eq!(
        paint_annotation_stages, 1,
        "the plan builder must inject exactly one Layer::PaintRegionAnnotation stage"
    );
    let mut per_layer_ids: Vec<String> = plan
        .per_layer_stages
        .iter()
        .filter(|stage| stage.stage_id != "Layer::PaintRegionAnnotation")
        .flat_map(|stage| stage.modules.iter().map(|m| m.module_id().to_string()))
        .collect();
    let mut finalization_ids: Vec<String> = plan
        .layer_finalization_stage
        .as_ref()
        .expect("the core set declares PostPass::LayerFinalization modules")
        .modules
        .iter()
        .map(|m| m.module_id().to_string())
        .collect();
    let mut postpass_ids: Vec<String> = plan
        .postpass_stages
        .iter()
        .flat_map(|stage| stage.modules.iter().map(|m| m.module_id().to_string()))
        .collect();
    for ids in [
        &mut prepass_ids,
        &mut per_layer_ids,
        &mut finalization_ids,
        &mut postpass_ids,
    ] {
        ids.sort();
    }

    // Equal sorted id vectors mean equal module counts, with each module id
    // appearing exactly once in its tier.
    let tier = |name: &str| expected.get(name).cloned().unwrap_or_default();
    assert_eq!(
        prepass_ids,
        tier("prepass"),
        "prepass_stages must hold exactly the manifest-declared PrePass:: modules"
    );
    assert_eq!(
        per_layer_ids,
        tier("per_layer"),
        "per_layer_stages (minus Layer::PaintRegionAnnotation) must hold exactly the \
         manifest-declared Layer:: modules"
    );
    assert_eq!(
        finalization_ids,
        tier("finalization"),
        "layer_finalization_stage must hold exactly the manifest-declared \
         PostPass::LayerFinalization modules"
    );
    assert_eq!(
        postpass_ids,
        tier("postpass"),
        "postpass_stages must hold exactly the manifest-declared non-finalization \
         PostPass:: modules"
    );

    // Every manifest module is planned into exactly one tier. This also fails
    // if a stage prefix matches no bucket, which the builder drops silently.
    let mut all_planned: Vec<String> = prepass_ids
        .iter()
        .chain(per_layer_ids.iter())
        .chain(finalization_ids.iter())
        .chain(postpass_ids.iter())
        .cloned()
        .collect();
    all_planned.sort();
    assert_eq!(
        all_planned, expected_all,
        "every core module must be planned into exactly one tier"
    );
}
