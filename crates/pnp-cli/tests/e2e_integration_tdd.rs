//! End-to-end integration tests for TASK-077.
//!
//! Validates the full pipeline: load model → build plan → execute stages → emit gcode.
//! The layer-count, output-file and model-error rows spawn the production
//! `pnp_cli slice` entry point (`slice_cli`); the rest drive the runtime
//! pipeline in-process with the real `resources/test_stl/ASCII/20mmbox-LF.stl`.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use assert_cmd::Command;
use slicer_ir::{
    GCodeCommand, GCodeIR, GlobalLayer, LayerCollectionIR, LayerStageError, MeshIR, PrintMetadata,
    SemVer, StageId,
};
use slicer_model_io::{load_model, ModelLoadError};
use slicer_runtime::pipeline::{run_pipeline, PipelineConfig, PipelineStageRunners};
use slicer_runtime::{
    CompiledModuleLive, ConfigBoundsIndex, DefaultGCodeEmitter, DefaultGCodeSerializer,
    ExecutionPlan, FinalizationError, FinalizationOutput, FinalizationStageInput,
    FinalizationStageRunner, GCodeEmitError, GCodeEmitter, GCodeSerializer, LayerStageInput,
    LayerStageRunner, PostpassError, PostpassOutput, PostpassStageInput, PostpassStageRunner,
    PrepassRunnerError, PrepassStageInput, PrepassStageOutput, PrepassStageRunner,
};

// ---------------------------------------------------------------------------
// Helpers
// ---------------------------------------------------------------------------

fn stl_fixture_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/test_stl/ASCII/20mmbox-LF.stl")
}

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

fn module_dir() -> PathBuf {
    workspace_root().join("modules").join("core-modules")
}

/// Write the 1.0 mm layer config the CLI e2e tests share. `layer_height` is the
/// schema max, which bounds the 20 mm fixture to 20 layers; the 0.2 mm default
/// would plan 100 and multiply the suite's runtime for no extra coverage.
fn layer_height_config(dir: &Path) -> PathBuf {
    let path = dir.join("config.json");
    std::fs::write(
        &path,
        br#"{"layer_height":1.0,"initial_layer_print_height":1.0}"#,
    )
    .expect("write layer-height config");
    path
}

/// Spawn the production `pnp_cli slice` entry point against the core modules.
/// `SLICER_MODULE_PATH` is removed so a developer's ambient environment cannot
/// change which modules load (same isolation as `integrated_provenance_tdd`).
fn slice_cli(model: &Path, config: &Path, output: &Path) -> std::process::Output {
    Command::cargo_bin("pnp_cli")
        .expect("pnp_cli binary")
        .env_remove("SLICER_MODULE_PATH")
        .arg("slice")
        .arg("--model")
        .arg(model)
        .arg("--config")
        .arg(config)
        .arg("--output")
        .arg(output)
        .arg("--module-dir")
        .arg(module_dir())
        .arg("--no-default-module-paths")
        .arg("--no-progress-events")
        .output()
        .expect("spawn pnp_cli slice")
}

fn semver(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn empty_plan() -> ExecutionPlan {
    ExecutionPlan::default()
}

fn pipeline_config_base(
    mesh_ir: Arc<MeshIR>,
    plan: ExecutionPlan,
    runners: PipelineStageRunners,
) -> PipelineConfig {
    // exhaustive: single per-crate construction point for trait-object holder PipelineConfig
    PipelineConfig {
        cancel_flag: None,
        mesh_ir,
        plan,
        runners,
        support_tools: Default::default(),
        resolved_configs: Arc::new(BTreeMap::new()),
        default_resolved_config: Arc::new(slicer_ir::ResolvedConfig::default()),
        bounds: Arc::new(ConfigBoundsIndex::empty()),
        wasm_handles: HashMap::new(),
        anchored_entities: Vec::new(),
    }
}

#[allow(dead_code)]
fn make_global_layer(index: u32, z: f32) -> GlobalLayer {
    GlobalLayer {
        index,
        z,
        ..Default::default()
    }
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

// No-op runners for e2e tests
struct NoopPrepassRunner;
impl PrepassStageRunner for NoopPrepassRunner {
    fn run_stage(
        &self,
        _stage_id: &StageId,
        _module: &CompiledModuleLive<'_>,
        _input: PrepassStageInput<'_>,
    ) -> Result<PrepassStageOutput, PrepassRunnerError> {
        Ok(PrepassStageOutput::None)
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
    ) -> Result<Option<slicer_ir::LayerStageCommit>, LayerStageError> {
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
        _commands: &mut Vec<GCodeCommand>,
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

fn noop_runners() -> PipelineStageRunners {
    // exhaustive: test-only no-op runner bundle for pipeline execution
    PipelineStageRunners {
        prepass: Box::new(NoopPrepassRunner),
        layer: Box::new(NoopLayerRunner),
        finalization: Box::new(NoopFinalizationRunner),
        postpass: Box::new(NoopPostpassRunner),
        emitter: Box::new(MinimalEmitter),
        serializer: Box::new(MinimalSerializer),
    }
}

fn default_runners() -> PipelineStageRunners {
    // exhaustive: test-only runner bundle using the real emitter and serializer
    PipelineStageRunners {
        prepass: Box::new(NoopPrepassRunner),
        layer: Box::new(NoopLayerRunner),
        finalization: Box::new(NoopFinalizationRunner),
        postpass: Box::new(NoopPostpassRunner),
        emitter: Box::new(DefaultGCodeEmitter::new("pnp_cli-test 0.1.0".into())),
        serializer: Box::new(DefaultGCodeSerializer::new()),
    }
}

// ---------------------------------------------------------------------------
// Test 1: Load STL → empty plan → pipeline succeeds → gcode output
// ---------------------------------------------------------------------------
#[test]
fn e2e_load_stl_empty_plan() {
    let mesh_ir = load_model(&stl_fixture_path()).expect("fixture STL should load");
    assert!(
        !mesh_ir.objects.is_empty(),
        "loaded mesh should have objects"
    );

    let config = pipeline_config_base(Arc::new(mesh_ir), empty_plan(), default_runners());

    let result = run_pipeline(config);
    assert!(
        result.is_ok(),
        "empty-plan pipeline should succeed: {result:?}"
    );
}

// ---------------------------------------------------------------------------
// Test 2: Deterministic output — same STL twice → identical gcode
// ---------------------------------------------------------------------------
#[test]
fn e2e_deterministic_output() {
    let mesh1 = Arc::new(load_model(&stl_fixture_path()).unwrap());
    let mesh2 = mesh1.clone();

    let out1 = run_pipeline(pipeline_config_base(mesh1, empty_plan(), default_runners())).unwrap();

    let out2 = run_pipeline(pipeline_config_base(mesh2, empty_plan(), default_runners())).unwrap();

    assert_eq!(
        out1.gcode_text, out2.gcode_text,
        "two runs with the same mesh must produce identical gcode"
    );
}

// ---------------------------------------------------------------------------
// Test 3: Nonexistent file → CLI model error, no output file
// ---------------------------------------------------------------------------
#[test]
fn e2e_model_load_error() {
    let tmp = tempfile::tempdir().unwrap();
    let model = tmp.path().join("missing.stl");
    let config = layer_height_config(tmp.path());
    let output_path = tmp.path().join("out.gcode");
    assert!(!model.exists(), "precondition: the model must be missing");
    assert!(
        !output_path.exists(),
        "precondition: no output file before the run"
    );

    let output = slice_cli(&model, &config, &output_path);

    assert_eq!(
        output.status.code(),
        Some(1),
        "a missing model must exit 1; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    // The `Cmd::Slice` arm of `pnp_cli`'s `main` rejects a nonexistent
    // `--model` before `load_model` runs, so this is its preflight
    // diagnostic rather than the loader's `Io` error.
    assert!(
        stderr.contains("error: model file not found"),
        "stderr must name the failure, got: {stderr}"
    );
    assert!(
        stderr.contains("missing.stl"),
        "stderr must name the missing model, got: {stderr}"
    );
    assert!(
        !output_path.exists(),
        "a failed slice must not create the output file"
    );
}

// ---------------------------------------------------------------------------
// Test 3b: Existing but unparseable model → loader error through the CLI
// ---------------------------------------------------------------------------
#[test]
fn e2e_model_parse_error() {
    let tmp = tempfile::tempdir().unwrap();
    let model = tmp.path().join("corrupt.stl");
    let config = layer_height_config(tmp.path());
    let output_path = tmp.path().join("out.gcode");
    // The file exists, so `Cmd::Slice`'s existence preflight passes; the bytes
    // are not a valid STL, so `load_model` fails and `main` maps that to exit 1.
    // This is the CLI-level twin of `nonexistent_file_error`, which only covers
    // `ModelLoadError::Io`.
    std::fs::write(&model, b"this is not an STL file").unwrap();

    let output = slice_cli(&model, &config, &output_path);

    assert_eq!(
        output.status.code(),
        Some(1),
        "an unparseable model must exit 1; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("error: failed to load model"),
        "stderr must carry main's loader-error mapping, got: {stderr}"
    );
    assert!(
        stderr.contains("corrupt.stl"),
        "stderr must name the unparseable model, got: {stderr}"
    );
    assert!(
        !output_path.exists(),
        "a failed slice must not create the output file"
    );
}

// ---------------------------------------------------------------------------
// Test 4: Unsupported format → model load error
// ---------------------------------------------------------------------------
#[test]
fn e2e_unsupported_format() {
    // Create a temporary file with unsupported extension
    let tmp = tempfile::NamedTempFile::with_suffix(".xyz").unwrap();
    let result = load_model(tmp.path());
    assert!(result.is_err());
    match result.unwrap_err() {
        ModelLoadError::UnsupportedFormat(_) => {} // expected
        other => panic!("expected ModelLoadError::UnsupportedFormat, got: {other:?}"),
    }
}

// ---------------------------------------------------------------------------
// Test 5: With layers → one ;LAYER_CHANGE per planned layer via the CLI
// ---------------------------------------------------------------------------
#[test]
fn e2e_with_layers() {
    const LAYER_HEIGHT_MM: f32 = 1.0;
    let fixture = stl_fixture_path();
    // Oracle from the fixture geometry, never from the pipeline's own output.
    let mesh = load_model(&fixture).expect("fixture STL should load");
    let (z_min, z_max) = mesh.objects[0]
        .world_z_extent
        .expect("fixture must report its world-space Z extent");
    let expected_layers = ((z_max - z_min) / LAYER_HEIGHT_MM).round() as usize;
    assert_eq!(
        expected_layers, 20,
        "20mmbox-LF.stl should span 20 mm of Z, got {z_min}..{z_max} mm"
    );

    let tmp = tempfile::tempdir().unwrap();
    let config = layer_height_config(tmp.path());
    let gcode_path = tmp.path().join("layers.gcode");

    let output = slice_cli(&fixture, &config, &gcode_path);
    assert!(
        output.status.success(),
        "slice should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    let gcode = std::fs::read_to_string(&gcode_path).expect("slice must write the output file");
    let layer_changes = gcode
        .lines()
        .filter(|line| line.trim().starts_with(";LAYER_CHANGE"))
        .count();
    assert_eq!(
        layer_changes, expected_layers,
        "the G-code must carry one ;LAYER_CHANGE per {LAYER_HEIGHT_MM} mm layer across the \
         fixture's {z_min}..{z_max} mm Z extent"
    );
}

// ---------------------------------------------------------------------------
// Test 6: Pipeline uses real mesh — blackboard has non-empty objects
// ---------------------------------------------------------------------------
#[test]
fn e2e_pipeline_uses_real_mesh() {
    let mesh_ir = Arc::new(load_model(&stl_fixture_path()).unwrap());
    let mesh_clone = mesh_ir.clone();

    // Verify the loaded mesh has geometry
    assert!(!mesh_ir.objects.is_empty());
    assert!(
        !mesh_ir.objects[0].mesh.vertices.is_empty(),
        "loaded mesh should have vertices"
    );
    assert!(
        !mesh_ir.objects[0].mesh.indices.is_empty(),
        "loaded mesh should have indices"
    );
    // 20mm box: 12 triangles (2 per face × 6 faces)
    assert_eq!(
        mesh_ir.objects[0].mesh.indices.len(),
        36,
        "20mm box should have 36 indices (12 triangles × 3)"
    );

    let config = pipeline_config_base(mesh_clone, empty_plan(), noop_runners());

    let result = run_pipeline(config);
    assert!(result.is_ok(), "pipeline with real mesh should succeed");
}

// ---------------------------------------------------------------------------
// Test 7: Output to file — the binary creates missing parent directories
// ---------------------------------------------------------------------------
#[test]
fn e2e_output_to_file() {
    let fixture = stl_fixture_path();
    let tmp = tempfile::tempdir().unwrap();
    let config = layer_height_config(tmp.path());
    let output_path = tmp
        .path()
        .join("nested")
        .join("deeper")
        .join("test_output.gcode");
    let parent = output_path.parent().expect("output path has a parent");
    assert!(
        !parent.exists(),
        "precondition: the binary, not the test, must create the output parents"
    );

    let output = slice_cli(&fixture, &config, &output_path);
    assert!(
        output.status.success(),
        "slice should succeed; stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(
        output_path.exists(),
        "the binary must create the output file"
    );
    let gcode = std::fs::read_to_string(&output_path).expect("output must be readable G-code");
    assert!(!gcode.is_empty(), "output G-code must be nonempty");
    assert!(
        gcode.contains(";LAYER_CHANGE"),
        "output G-code must carry layer markers"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        !stdout.contains(";LAYER_CHANGE"),
        "with --output the G-code must not also be written to stdout"
    );
}

// ---------------------------------------------------------------------------
// Test 8: Binary runs with --help
// ---------------------------------------------------------------------------
#[test]
fn e2e_main_binary_runs() {
    let binary = env!("CARGO_BIN_EXE_pnp_cli");
    let output = std::process::Command::new(binary)
        .arg("--help")
        .output()
        .expect("binary should exist and execute");

    assert!(output.status.success(), "pnp_cli --help should succeed");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout.contains("pnp_cli") || stdout.contains("Usage"),
        "help output should mention the binary name or usage"
    );
}
