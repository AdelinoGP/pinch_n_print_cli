//! In-process capture-off observable for ordinary slicing.
//!
//! `visual_debug_typed_tap_capture_tdd::ordinary_slice_has_no_tap_capture`
//! proves from the filesystem that an ordinary `pnp_cli slice` writes no
//! bundle, manifest or PNG. That is necessary but not sufficient: a capture
//! whose result is discarded leaves no file behind. This target closes the
//! remaining gap with the process-wide counter
//! [`slicer_runtime::capture_invocations`], which the capture executors
//! increment on entry (including rejected requests).
//!
//! One test drives both halves sequentially so no other test in this binary can
//! race the process-wide counter: an ordinary `run_slice` must leave the count
//! unchanged, and a real capture-executor entry must move it.
//!
//! Keep this target single-test. Adding a second `#[test]` that captures would
//! make the before/after deltas racy under the default parallel harness; put a
//! new observation in this function instead.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{GlobalLayer, LayerStageCommit, LayerStageError, MeshIR, StageId};
use slicer_runtime::layer_executor::{
    execute_blackboard_taps, execute_captured_stages_with_support_tools, SupportToolSelection,
};
use slicer_runtime::{
    capture_invocations, run_slice, Blackboard, CaptureRequest, CompiledModuleLive, ExecutionPlan,
    LayerStageInput, LayerStageRunner, SliceRunOptions,
};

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

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("crates/pnp-cli has a parent")
        .parent()
        .expect("workspace root above crates/")
        .to_path_buf()
}

#[test]
fn ordinary_slice_never_enters_the_capture_executors() {
    let root = workspace_root();
    let fixture = root
        .join("resources")
        .join("test_stl")
        .join("ASCII")
        .join("20mmbox-LF.stl");
    let mesh = Arc::new(slicer_model_io::load_model(&fixture).expect("load the slice fixture"));
    let tmp = tempfile::TempDir::new().expect("tempdir");
    let config = tmp.path().join("config.json");
    std::fs::write(
        &config,
        br#"{"layer_height":1.0,"initial_layer_print_height":1.0}"#,
    )
    .expect("write the layer-height config");

    let before_slice = capture_invocations();
    let outcome = run_slice(SliceRunOptions {
        mesh,
        model_label: fixture.display().to_string(),
        config_path: Some(config),
        module_dirs: vec![root.join("modules").join("core-modules")],
        no_default_module_paths: true,
        progress_events: false,
        ..Default::default()
    })
    .expect("an ordinary slice must succeed");
    let after_slice = capture_invocations();

    assert!(
        outcome.gcode_text.contains(";LAYER_CHANGE"),
        "the ordinary slice must still emit real G-code"
    );
    assert_eq!(
        after_slice, before_slice,
        "an ordinary run_slice must never enter the typed-tap capture executors"
    );

    // Positive control: the same executable must observe a real capture entry,
    // otherwise the unchanged count above would be indistinguishable from a
    // dead counter. An empty blackboard rejects the request after the entry
    // point, which is exactly the invocation the counter records.
    let blackboard = Blackboard::new(Arc::new(MeshIR::default()), 1);
    let before_capture = capture_invocations();
    let error = execute_blackboard_taps(
        &blackboard,
        &CaptureRequest {
            stage_ids: vec!["Layer::Slice".to_string()],
            layer_indices: vec![0],
        },
    )
    .expect_err("an empty blackboard has no committed slice to capture");
    let after_capture = capture_invocations();

    assert!(
        matches!(
            error,
            slicer_runtime::CaptureExecutionError::TapSourceUnavailable { .. }
        ),
        "the positive control must reach the capture executor, got: {error:?}"
    );
    assert_eq!(
        after_capture,
        before_capture + 1,
        "one capture-executor entry must increment the process counter by exactly one"
    );

    // The per-layer executor is a second entry point. An empty request passes
    // its validation and returns an empty capture, so it can be driven without
    // a plan, wasm handles or a real module.
    let before_per_layer = capture_invocations();
    let output = execute_captured_stages_with_support_tools(
        &ExecutionPlan::default(),
        &blackboard,
        &NoopLayerRunner,
        &HashMap::new(),
        SupportToolSelection::default(),
        &CaptureRequest {
            stage_ids: Vec::new(),
            layer_indices: Vec::new(),
        },
    )
    .expect("an empty capture request is a no-op, not an error");
    let after_per_layer = capture_invocations();

    assert!(
        output.captures.is_empty(),
        "an empty request captures nothing"
    );
    assert_eq!(
        after_per_layer,
        before_per_layer + 1,
        "the per-layer capture executor must also increment the process counter"
    );
}
