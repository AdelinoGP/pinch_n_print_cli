#![allow(missing_docs)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_ir::MeshIR;
use slicer_runtime::{run_slice, SliceOutcome, SliceRunError, SliceRunErrorKind, SliceRunOptions};

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn slice(
    model: &Path,
    mesh: &Arc<MeshIR>,
    module_dirs: Vec<PathBuf>,
    config: serde_json::Value,
) -> Result<SliceOutcome, SliceRunError> {
    let temp = tempfile::tempdir().expect("config tempdir");
    let config_path = temp.path().join("config.json");
    std::fs::write(
        &config_path,
        serde_json::to_vec(&config).expect("config JSON"),
    )
    .expect("write config");
    run_slice(SliceRunOptions {
        mesh: Arc::clone(mesh),
        model_label: model.to_string_lossy().into_owned(),
        config_path: Some(config_path),
        module_dirs,
        no_default_module_paths: true,
        ..Default::default()
    })
}

fn write_optional_module(root: &Path) {
    std::fs::write(
        root.join("optional-post.toml"),
        r#"
[module]
id = "com.example.optional-post"
version = "1.0.0"
display-name = "Optional post-process"
description = "disabled lifecycle fixture"
author = "community"
license = "MIT"
toggleable = true
enabled-by-default = true

[stage]
id = "PostPass::GCodePostProcess"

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
max-ir-schema = "99.0.0"

[config.schema]

[hints]
layer-parallel-safe = false
"#,
    )
    .expect("write optional manifest");
    std::fs::write(root.join("optional-post.wasm"), b"\0asm\x01\0\0\0")
        .expect("write placeholder guest");
}

#[test]
fn e2e_optional_disable_preserves_default_gcode_bytes() {
    let root = workspace_root();
    let model = root.join("resources/regression_wedge.stl");
    let mesh = Arc::new(slicer_model_io::load_model(&model).expect("load wedge"));
    let core = root.join("modules/core-modules");
    let baseline = slice(&model, &mesh, vec![core.clone()], serde_json::json!({}))
        .expect("baseline slice succeeds");

    let optional = tempfile::tempdir().expect("optional module tempdir");
    write_optional_module(optional.path());
    let disabled = slice(
        &model,
        &mesh,
        vec![core, optional.path().to_path_buf()],
        serde_json::json!({"pnp_disabled_modules": ["com.example.optional-post"]}),
    )
    .expect("disabled optional module is filtered before guest compilation");
    assert_eq!(
        disabled.gcode_text, baseline.gcode_text,
        "lifecycle config is omitted and an unused optional module cannot alter output"
    );
    assert!(!disabled.gcode_text.contains("pnp_disabled_modules"));
    assert!(!disabled.gcode_text.contains("pnp_claim_holders"));
}

#[test]
fn e2e_disabled_active_holder_fails_closed_with_structured_error() {
    let root = workspace_root();
    let model = root.join("resources/regression_wedge.stl");
    let mesh = Arc::new(slicer_model_io::load_model(&model).expect("load wedge"));
    let error = slice(
        &model,
        &mesh,
        vec![root.join("modules/core-modules")],
        serde_json::json!({"pnp_disabled_modules": ["com.core.rectilinear-infill"]}),
    )
    .expect_err("active default fill holder cannot be disabled");

    assert_eq!(error.kind(), SliceRunErrorKind::ModuleLifecycle);
    let details = serde_json::to_string(&error.details()).expect("error details serialize");
    assert!(details.contains("DisabledClaimHolder"), "{details}");
    assert!(details.contains("com.core.rectilinear-infill"), "{details}");
    assert!(details.contains("claim:sparse-fill"), "{details}");
}

#[test]
fn e2e_explicit_claim_holder_precedes_legacy_and_emits_warning() {
    let root = workspace_root();
    let model = root.join("resources/regression_wedge.stl");
    let mesh = Arc::new(slicer_model_io::load_model(&model).expect("load wedge"));
    let core = root.join("modules/core-modules");
    let legacy = slice(
        &model,
        &mesh,
        vec![core.clone()],
        serde_json::json!({"sparse_fill_holder": "gyroid-infill"}),
    )
    .expect("legacy gyroid slice succeeds");
    let explicit = slice(
        &model,
        &mesh,
        vec![core],
        serde_json::json!({
            "sparse_fill_holder": "rectilinear-infill",
            "pnp_claim_holders": ["claim:sparse-fill=gyroid-infill"]
        }),
    )
    .expect("explicit gyroid winner succeeds despite conflicting legacy selector");

    let explicit_geometry = explicit
        .gcode_text
        .split("; CONFIG_BLOCK_START")
        .next()
        .expect("explicit config block marker");
    let legacy_geometry = legacy
        .gcode_text
        .split("; CONFIG_BLOCK_START")
        .next()
        .expect("legacy config block marker");
    assert_eq!(
        explicit_geometry, legacy_geometry,
        "generic holder must produce the same geometry and output as legacy gyroid"
    );
    assert!(explicit
        .gcode_text
        .contains("; sparse_fill_holder = rectilinear-infill"));
    assert!(legacy
        .gcode_text
        .contains("; sparse_fill_holder = gyroid-infill"));
    assert!(explicit.module_diagnostics.iter().any(|diagnostic| {
        diagnostic.level == slicer_runtime::DiagnosticLevel::Warning
            && diagnostic.message.contains("claim:sparse-fill")
            && diagnostic.message.contains("sparse_fill_holder")
            && diagnostic.message.contains("gyroid-infill")
    }));
}
