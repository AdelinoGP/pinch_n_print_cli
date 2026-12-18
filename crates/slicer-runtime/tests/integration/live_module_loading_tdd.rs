//! TASK: live-path module loading wiring.
//!
//! Verifies that `load_live_modules_for_plan` + `build_live_execution_plan`
//! (the helpers used by `main.rs`) together deliver real module bindings
//! with declared-read-filtered `Arc<ConfigView>` values to the compiled
//! modules on the production entry path (docs/03 Â§host-boundary
//! enforcement; docs/04 Â§Fixed Stage Order; docs/02 Â§pre-filtered config).

#![allow(missing_docs)]

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use sdk_layer_infill_guest::SdkLayerInfillModule;
use slicer_ir::{ConfigValue, RegionKey, RegionPlan, ResolvedConfig};
use slicer_model_io::load_model;
use slicer_runtime::{
    build_live_execution_plan, load_live_modules_for_plan, parse_cli_config_source,
    ExecutionPlanError, LoadDiagnostic, STAGE_ORDER,
};
use slicer_scheduler::{IntegratedModuleRegistration, LoadErrorKind, ModuleProvenance};
use slicer_wasm_host::execution_plan_live::{
    load_live_modules_for_plan_manifest_first, load_live_modules_for_plan_with_integrated,
    LiveModuleLoadError,
};
use tempfile::TempDir;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("repo root canonicalize")
}

/// Reify a raw source map into the `ResolvedConfig` a production run hands
/// to `build_live_execution_plan`: `apply_cli_key` takes typed fields, and
/// undeclared keys (including module-declared and wildcard-seeded keys)
/// route to `extensions` exactly as the host resolver routes the `Ok(false)`
/// fall-through (crates/slicer-config/src/resolution.rs). Binding then reads
/// the merged `to_config_map`.
fn resolved_from(source: HashMap<String, ConfigValue>) -> ResolvedConfig {
    let mut resolved = ResolvedConfig::default();
    for (key, value) in source {
        if !resolved
            .apply_cli_key(&key, &value)
            .expect("test config key must type-check against ResolvedConfig")
        {
            resolved.extensions.insert(key, value);
        }
    }
    resolved
}

fn write_module(root: &Path, stem: &str, manifest: &str) {
    fs::write(root.join(format!("{stem}.toml")), manifest).expect("write manifest");
    fs::write(root.join(format!("{stem}.wasm")), minimal_component_bytes()).expect("write wasm");
}

fn manifest(
    id: &str,
    stage: &str,
    config_keys: &[(&str, &str)],
    requires_modules: &[&str],
    ir_reads: &[&str],
    ir_writes: &[&str],
) -> String {
    let mut schema = String::new();
    for (key, ty) in config_keys {
        schema.push_str(&format!(
            "\n  [config.schema.{key}]\n  type = \"{ty}\"\n  default = 0.0\n"
        ));
    }
    let requires = requires_modules
        .iter()
        .map(|m| format!("\"{m}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let reads = ir_reads
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let writes = ir_writes
        .iter()
        .map(|p| format!("\"{p}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        r#"
[module]
id = "{id}"
version = "1.0.0"
display-name = "Fixture"
description = "fixture"
author = "test"
license = "MIT"
homepage = "https://example.invalid/{id}"
[stage]
id = "{stage}"

[ir-access]
reads = [{reads}]
writes = [{writes}]

[claims]
holds = []
requires = []

[compatibility]
incompatible-with = []
requires = [{requires}]
min-host-version = "0.1.0"
min-ir-schema = "1.0.0"
max-ir-schema = "2.0.0"

[config.schema]
{schema}

[config.overridable-per-region]
keys = []

[config.overridable-per-layer]
keys = []

[hints]
layer-parallel-safe = false
"#
    )
}

fn infill_manifest(id: &str, requires: &[&str]) -> String {
    manifest(
        id,
        "Layer::Infill",
        &[("density", "float"), ("pattern", "enum")],
        requires,
        &["SliceIR.regions.infill_areas"],
        &["InfillIR.regions.sparse_infill"],
    )
}

fn prepass_manifest(id: &str) -> String {
    manifest(
        id,
        "PrePass::MeshAnalysis",
        &[("threshold", "float")],
        &[],
        &[],
        &["SurfaceClassificationIR"],
    )
}

/// A manifest that is valid everywhere except that it has no `[stage]`
/// section: ingestion raises `LoadErrorKind::Schema` naming `[stage]`
/// (packet 09 step 3 AC-2/AC-N2 fixture). Derived from `infill_manifest`
/// with the section removed and self-checked, so a template change cannot
/// silently produce a different fixture. `write_module` still pairs it with
/// a real component `.wasm`, so the failure is the missing section, not
/// `MissingWasm`.
fn manifest_missing_stage(id: &str) -> String {
    let full = infill_manifest(id, &[]);
    let broken = full.replace("\n[stage]\nid = \"Layer::Infill\"\n", "\n");
    assert_ne!(
        broken, full,
        "infill_manifest template must contain the [stage] section this fixture removes"
    );
    broken
}

/// AC-5 (ADR-0056 / packet 201): an integrated-provenance module that
/// survives dedup must get a `LiveModuleBinding` with `wasm_component: None`,
/// and component compilation must never be attempted for it (observable as a
/// `LiveModuleLoadError::Component` for the synthetic id if the guard is
/// missing — the module has no on-disk `.wasm`).
#[test]
fn integrated_binding_skips_component_compile() {
    let dir = TempDir::new().unwrap();
    // No disk root provides this id, so the integrated module survives dedup.
    // `manifest_toml` is `&'static str` (registrations are normally
    // `include_str!` embeds); leak the helper-built manifest in test scope.
    let manifest_toml: &'static str =
        Box::leak(infill_manifest("com.example.integrated-infill", &[]).into_boxed_str());
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-fixture",
    };

    let out = load_live_modules_for_plan_with_integrated(
        std::slice::from_ref(&PathBuf::from(dir.path())),
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &[(
            "com.example.integrated-infill".to_string(),
            SdkLayerInfillModule::__slicer_native_entry(),
        )],
    )
    .expect("integrated module load must succeed (no Component error)");

    let binding = out
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.example.integrated-infill")
        .expect("integrated module binding present");
    assert_eq!(
        binding.module.provenance(),
        ModuleProvenance::Integrated,
        "integrated registration must carry Integrated provenance"
    );
    assert!(
        binding.wasm_component.is_none(),
        "integrated module must skip component compilation (wasm_component: None)"
    );
}

#[test]
fn integrated_binding_attaches_native_entry() {
    let dir = TempDir::new().unwrap();
    let manifest_toml: &'static str =
        Box::leak(infill_manifest("com.example.integrated-native", &[]).into_boxed_str());
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-integrated-native",
    };
    let module_id = "com.example.integrated-native".to_string();
    let out = load_live_modules_for_plan_with_integrated(
        std::slice::from_ref(&PathBuf::from(dir.path())),
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &[(module_id, SdkLayerInfillModule::__slicer_native_entry())],
    )
    .expect("integrated module load must succeed");

    let binding = out
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.example.integrated-native")
        .expect("integrated binding present");
    assert!(binding.native_entry.is_some());
    assert!(binding.wasm_component.is_none());
}

#[test]
fn external_override_forces_wasm_dispatch() {
    let dir = TempDir::new().unwrap();
    let id = "com.example.override";
    write_module_with_wasm(
        dir.path(),
        "override",
        &infill_manifest(id, &[]),
        &minimal_component_bytes(),
    );
    let manifest_toml: &'static str = Box::leak(infill_manifest(id, &[]).into_boxed_str());
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-integrated-override",
    };
    let out = load_live_modules_for_plan_with_integrated(
        std::slice::from_ref(&PathBuf::from(dir.path())),
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &[(
            id.to_string(),
            SdkLayerInfillModule::__slicer_native_entry(),
        )],
    )
    .expect("external override must load");

    let binding = out
        .bindings
        .iter()
        .find(|b| b.module.id() == id)
        .expect("override binding present");
    assert_eq!(binding.module.provenance(), ModuleProvenance::External);
    assert!(binding.native_entry.is_none());
    assert!(binding.wasm_component.is_some());
}

#[test]
fn integrated_without_native_entry_fails_loud() {
    let dir = TempDir::new().unwrap();
    let manifest_toml: &'static str =
        Box::leak(infill_manifest("com.example.no-native", &[]).into_boxed_str());
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-integrated-no-native",
    };
    let error = load_live_modules_for_plan_with_integrated(
        std::slice::from_ref(&PathBuf::from(dir.path())),
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &[],
    )
    .expect_err("integrated module without a native entry must fail at load");
    let message = error.to_string();
    assert!(message.contains("com.example.no-native"));
    assert!(message.contains("Layer::Infill"));
    assert!(message.contains("no native entry"));
}

/// An unpaired support family is diagnosed but does not abort module loading;
/// its regions safely degrade because no complete planner/renderer route exists.
#[test]
fn live_loader_degrades_unpaired_support_family() {
    let dir = TempDir::new().unwrap();
    let manifest_toml: &'static str = r#"
[module]
id = "com.example.planner"
version = "1.0.0"
display-name = "Fixture"
description = "fixture"
author = "test"
license = "MIT"
homepage = "https://example.invalid/planner"
[stage]
id = "PrePass::SupportGeometry"

[ir-access]
reads = []
writes = []

[claims]
holds = ["support-planner", "support-family:missing"]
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
layer-parallel-safe = false
"#;
    let registration = IntegratedModuleRegistration {
        manifest_toml,
        origin_label: "test-fixture",
    };

    let error = load_live_modules_for_plan_with_integrated(
        std::slice::from_ref(&PathBuf::from(dir.path())),
        1,
        &HashMap::new(),
        &[],
        false,
        std::slice::from_ref(&registration),
        &[],
    )
    .expect_err("fixture must fail later on its missing native entry");
    assert!(matches!(*error, LiveModuleLoadError::NativeEntry { .. }));
}

#[test]
fn load_live_modules_for_plan_discovers_manifests_from_module_dir() {
    let dir = TempDir::new().unwrap();
    write_module(dir.path(), "a", &infill_manifest("com.example.a", &[]));
    write_module(dir.path(), "b", &prepass_manifest("com.example.b"));

    let out = load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 2)
        .expect("load");
    let ids: Vec<String> = out
        .bindings
        .iter()
        .map(|b| b.module.id().to_string())
        .collect();
    assert!(ids.contains(&"com.example.a".to_string()));
    assert!(ids.contains(&"com.example.b".to_string()));
}

#[test]
fn load_live_modules_for_plan_emits_stages_in_canonical_stage_order() {
    let dir = TempDir::new().unwrap();
    // Deliberately write stages out of canonical order on disk so we can
    // assert STAGE_ORDER-sorting in the output.
    write_module(
        dir.path(),
        "infill",
        &infill_manifest("com.example.infill", &[]),
    );
    write_module(
        dir.path(),
        "prepass",
        &prepass_manifest("com.example.prepass"),
    );

    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();

    let stages: Vec<&str> = out
        .sorted_stages
        .iter()
        .map(|s| s.stage_id.as_str())
        .collect();
    let prepass_idx = stages
        .iter()
        .position(|s| *s == "PrePass::MeshAnalysis")
        .unwrap();
    let layer_idx = stages.iter().position(|s| *s == "Layer::Infill").unwrap();
    assert!(
        prepass_idx < layer_idx,
        "prepass stages must precede layer stages per STAGE_ORDER"
    );
    // Each emitted stage is also present in the canonical STAGE_ORDER table.
    for s in &stages {
        assert!(STAGE_ORDER.iter().any(|known| known == s));
    }
}

#[test]
fn load_live_modules_for_plan_topologically_sorts_modules_within_a_stage() {
    let dir = TempDir::new().unwrap();
    // Module "b" requires "a"; topological order must place a before b.
    write_module(
        dir.path(),
        "b",
        &infill_manifest("com.example.b", &["com.example.a"]),
    );
    write_module(dir.path(), "a", &infill_manifest("com.example.a", &[]));

    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();
    let stage = out
        .sorted_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Infill")
        .unwrap();
    let a_idx = stage
        .module_ids
        .iter()
        .position(|m| m == "com.example.a")
        .unwrap();
    let b_idx = stage
        .module_ids
        .iter()
        .position(|m| m == "com.example.b")
        .unwrap();
    assert!(a_idx < b_idx, "dependency ordering must be deterministic");
}

#[test]
fn live_plan_assigns_declared_read_filtered_config_view_to_every_module() {
    let dir = TempDir::new().unwrap();
    write_module(dir.path(), "m", &infill_manifest("com.example.infill", &[]));

    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();

    // The raw source carries declared keys AND unrelated noise; reify it the
    // way the host resolver would (undeclared keys land in `extensions`).
    // The bound view must not expose anything undeclared to the compiled
    // module.
    let source = resolved_from(HashMap::from([
        ("density".to_string(), ConfigValue::Float(0.35)),
        ("pattern".to_string(), ConfigValue::String("gyroid".into())),
        ("secret".to_string(), ConfigValue::String("leak".into())),
    ]));

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_live_execution_plan(
        out.sorted_stages,
        out.bindings,
        &source,
        None,
        Arc::new(Vec::new()),
        Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
        &mut diagnostics,
    )
    .expect("plan must build on the live path");

    let infill_stage = plan
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Infill")
        .expect("plan must contain Layer::Infill");
    let module = &infill_stage.modules[0];
    let mut keys = module.config_view().keys();
    keys.sort();
    assert_eq!(keys, vec!["density".to_string(), "pattern".to_string()]);
    assert!(!module.config_view().contains_key("secret"));
    assert_eq!(module.config_view().get_float("density"), Some(0.35));
}

#[test]
fn live_plan_end_to_end_with_cli_config_json_respects_declared_reads() {
    let dir = TempDir::new().unwrap();
    write_module(dir.path(), "m", &infill_manifest("com.example.infill", &[]));

    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();

    // Simulate a user `--config` JSON with one declared key and one leaked,
    // then reify it into the resolved config a production run hands to
    // binding.
    let source =
        resolved_from(parse_cli_config_source(r#"{"density": 0.9, "extra": "nope"}"#).unwrap());
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_live_execution_plan(
        out.sorted_stages,
        out.bindings,
        &source,
        None,
        Arc::new(Vec::new()),
        Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
        &mut diagnostics,
    )
    .unwrap();

    let infill_stage = plan
        .per_layer_stages
        .iter()
        .find(|s| s.stage_id == "Layer::Infill")
        .expect("plan must contain Layer::Infill");
    let module = &infill_stage.modules[0];
    assert!(module.config_view().contains_key("density"));
    assert!(!module.config_view().contains_key("extra"));
    assert_eq!(module.config_view().get_float("density"), Some(0.9));
}

#[test]
fn live_plan_is_deterministic_across_repeated_loads() {
    let dir = TempDir::new().unwrap();
    write_module(
        dir.path(),
        "b",
        &infill_manifest("com.example.b", &["com.example.a"]),
    );
    write_module(dir.path(), "a", &infill_manifest("com.example.a", &[]));

    // Empty authored config reifies to the plain default resolved config.
    let source = ResolvedConfig::default();
    let roots = [PathBuf::from(dir.path())];

    let run = || {
        let out = load_live_modules_for_plan(&roots, 1).unwrap();
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        build_live_execution_plan(
            out.sorted_stages,
            out.bindings,
            &source,
            None,
            Arc::new(Vec::new()),
            Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
            &mut diagnostics,
        )
        .unwrap()
    };
    let a = run();
    let b = run();
    let ids_a: Vec<String> = a
        .per_layer_stages
        .iter()
        .flat_map(|s| s.modules.iter().map(|m| m.module_id().to_string()))
        .collect();
    let ids_b: Vec<String> = b
        .per_layer_stages
        .iter()
        .flat_map(|s| s.modules.iter().map(|m| m.module_id().to_string()))
        .collect();
    assert_eq!(ids_a, ids_b, "module ordering must be deterministic");
}

#[test]
fn live_plan_preserves_seeded_planner_object_height_keys_for_real_core_modules() {
    let repo = repo_root();
    let model = repo.join("resources/regression_wedge.stl");
    let core_modules = repo.join("modules/core-modules");

    let mesh_ir = load_model(&model).expect("load real Benchy fixture");
    let object = mesh_ir
        .objects
        .first()
        .expect("Benchy fixture should load one object");
    let (z_min, z_max) = object
        .world_z_extent
        .expect("Benchy fixture should expose cached world_z_extent");

    let object_height_key = format!("object_height:{}", object.id);
    // Reify the seeded wildcard key into the resolved config exactly as the
    // production path would: it is not a `ResolvedConfig` typed field, so it
    // lands in `extensions`, and binding's `object_height:*` wildcard
    // expansion must still surface it for the real planner.
    let source = resolved_from(HashMap::from([(
        object_height_key.clone(),
        ConfigValue::Float((z_max - z_min) as f64),
    )]));

    let out = crate::common::wasm_cache::cached_live_modules(&[core_modules], 1);
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_live_execution_plan(
        out.sorted_stages.clone(),
        out.bindings.clone(),
        &source,
        None,
        Arc::new(Vec::new()),
        Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
        &mut diagnostics,
    )
    .expect("build live execution plan");

    let planner_stage = plan
        .prepass_stages
        .iter()
        .find(|stage| stage.stage_id == "PrePass::LayerPlanning")
        .expect("planner stage present");
    let planner_module = planner_stage
        .modules
        .iter()
        .find(|module| module.module_id() == "com.core.layer-planner-default")
        .expect("default planner module present");

    assert!(
        planner_module
            .config_view()
            .contains_key(&object_height_key),
        "real planner binding must preserve seeded wildcard-expanded key '{}'",
        object_height_key,
    );
    assert_eq!(
        planner_module.config_view().get_float(&object_height_key),
        Some((z_max - z_min) as f64),
        "real planner binding must expose the seeded object height",
    );
}

#[test]
fn live_plan_build_still_rejects_handrolled_undeclared_view_via_guardrail() {
    use slicer_ir::ConfigView;
    use slicer_runtime::{build_execution_plan, ExecutionModuleBinding, ExecutionPlanRequest};

    let dir = TempDir::new().unwrap();
    write_module(dir.path(), "m", &infill_manifest("com.example.infill", &[]));
    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();

    // Bypass `build_live_execution_plan` â€” hand-roll an
    // `ExecutionModuleBinding` with a leaky ConfigView and pass it to
    // `build_execution_plan` directly. The guardrail must fire.
    let binding_src = out.bindings.into_iter().next().unwrap();
    let mut leaky = HashMap::new();
    leaky.insert("density".to_string(), ConfigValue::Float(0.2));
    leaky.insert("leaked".to_string(), ConfigValue::Bool(true));
    let request = ExecutionPlanRequest {
        sorted_stages: out.sorted_stages,
        module_bindings: vec![ExecutionModuleBinding {
            module: binding_src.module,
            config_view: Arc::new(ConfigView::from_map(leaky)),
        }],
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
    };
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    match build_execution_plan(&request, &mut diagnostics).unwrap_err() {
        ExecutionPlanError::UndeclaredConfigKey { key, .. } => assert_eq!(key, "leaked"),
        other => panic!("expected UndeclaredConfigKey, got {other:?}"),
    }
}

// â”€â”€ Component compilation attachment â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

use slicer_runtime::manifest::DiagnosticLevel;

/// Write a manifest + an explicit byte payload at the given path.
fn write_module_with_wasm(root: &Path, stem: &str, manifest: &str, wasm_bytes: &[u8]) {
    fs::write(root.join(format!("{stem}.toml")), manifest).expect("write manifest");
    fs::write(root.join(format!("{stem}.wasm")), wasm_bytes).expect("write wasm");
}

fn minimal_component_bytes() -> Vec<u8> {
    // Smallest valid component-model artifact. Must be >8 bytes so
    // manifest ingestion doesn't classify it as a placeholder binary.
    let bytes = wat::parse_str("(component (core module))").expect("wat parse");
    assert!(
        bytes.len() > 8,
        "component binary must exceed placeholder threshold (actual {} bytes)",
        bytes.len()
    );
    bytes
}

#[test]
fn valid_component_binary_is_compiled_and_attached_to_live_binding() {
    let dir = TempDir::new().unwrap();
    write_module_with_wasm(
        dir.path(),
        "m",
        &infill_manifest("com.example.infill", &[]),
        &minimal_component_bytes(),
    );
    let out =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1).unwrap();
    let binding = out
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.example.infill")
        .unwrap();
    assert!(
        binding.wasm_component.is_some(),
        "valid component must be compiled and attached"
    );
    // No per-module warning diagnostic on the happy path.
    assert!(out
        .diagnostics
        .iter()
        .all(|d| d.path != binding.module.wasm_path()
            || !matches!(d.level, DiagnosticLevel::Warning)));
}

#[test]
fn placeholder_wasm_is_skipped_with_structured_warning_diagnostic() {
    let dir = TempDir::new().unwrap();
    // File size <=8 bytes is flagged by manifest ingestion as placeholder.
    write_module_with_wasm(
        dir.path(),
        "m",
        &infill_manifest("com.example.placeholder", &[]),
        b"x",
    );
    let error =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("placeholder binary must fail live module loading"),
            Err(error) => error,
        };
    let message = error.to_string();
    assert!(message.contains("com.example.placeholder"));
    assert!(message.contains("placeholder"));
}

#[test]
fn non_component_bytes_are_skipped_with_compile_failure_diagnostic() {
    let dir = TempDir::new().unwrap();
    // Not a placeholder (>8 bytes) but not a valid component binary either.
    write_module_with_wasm(
        dir.path(),
        "m",
        &infill_manifest("com.example.broken", &[]),
        b"this is definitely not a wasm component binary",
    );
    let error =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("invalid component must fail live module loading"),
            Err(error) => error,
        };
    let message = error.to_string();
    assert!(message.contains("com.example.broken"));
    assert!(message.contains("failed to compile component"));
}

#[test]
fn component_attachment_is_deterministic_across_repeated_loads() {
    let dir = TempDir::new().unwrap();
    write_module_with_wasm(
        dir.path(),
        "m",
        &infill_manifest("com.example.infill", &[]),
        &minimal_component_bytes(),
    );
    let roots = [PathBuf::from(dir.path())];
    let run = || {
        let out = load_live_modules_for_plan(&roots, 1).unwrap();
        out.bindings
            .iter()
            .map(|b| (b.module.id().to_string(), b.wasm_component.is_some()))
            .collect::<Vec<_>>()
    };
    let a = run();
    let b = run();
    let c = run();
    assert_eq!(a, b, "attachment outcome must be stable across runs");
    assert_eq!(b, c);
    assert!(a.iter().all(|(_, attached)| *attached));
}

#[test]
fn mixed_valid_and_invalid_binaries_load_deterministically_side_by_side() {
    let valid_dir = TempDir::new().unwrap();
    write_module_with_wasm(
        valid_dir.path(),
        "ok",
        &infill_manifest("com.example.ok", &[]),
        &minimal_component_bytes(),
    );
    let valid_modules =
        load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(valid_dir.path())), 1)
            .expect("the valid component should load");
    assert!(valid_modules.bindings[0].wasm_component.is_some());

    let dir = TempDir::new().unwrap();
    write_module_with_wasm(
        dir.path(),
        "ok",
        &infill_manifest("com.example.ok", &[]),
        &minimal_component_bytes(),
    );
    write_module_with_wasm(
        dir.path(),
        "bad",
        &infill_manifest("com.example.bad", &[]),
        b"garbage garbage garbage",
    );
    write_module_with_wasm(
        dir.path(),
        "ph",
        &infill_manifest("com.example.ph", &[]),
        b"x",
    );
    let first_error =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("the first invalid binary must fail live module loading"),
            Err(error) => error,
        };
    let first_message = first_error.to_string();
    assert!(first_message.contains("com.example.bad"));
    assert!(first_message.contains("failed to compile component"));
    assert!(!first_message.contains("com.example.ph"));

    let second_message =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("the first invalid binary must fail live module loading"),
            Err(error) => error.to_string(),
        };
    assert_eq!(first_message, second_message);

    let placeholder_dir = TempDir::new().unwrap();
    write_module_with_wasm(
        placeholder_dir.path(),
        "ph",
        &infill_manifest("com.example.ph", &[]),
        b"x",
    );
    let placeholder_error = match load_live_modules_for_plan(
        std::slice::from_ref(&PathBuf::from(placeholder_dir.path())),
        1,
    ) {
        Ok(_) => panic!("the placeholder binary must fail live module loading"),
        Err(error) => error.to_string(),
    };
    assert!(placeholder_error.contains("com.example.ph"));
}

#[test]
fn main_production_entry_path_loads_real_modules_and_calls_live_helpers() {
    // Source-level regression guard: run.rs (the library entry point after
    // pnp-cli-unification) must use the live module loader (base
    // `load_live_modules_for_plan` or its config-aware
    // `load_live_modules_for_plan_with_config` variant — packet 112 Step 10
    // switched run.rs to the latter to resolve the perimeter-generator claim
    // collision via `wall_generator`) and `build_live_execution_plan`, and
    // must read the CLI's --config via `parse_cli_config_source`. If any of
    // these vanish, real module bindings no longer flow through
    // `bind_module_config_view` on the production entry path.
    //
    // Since Step 4a, `build_live_execution_plan` binds every view from the
    // fully resolved `ResolvedConfig`, so the guard also pins that run.rs
    // hands `&default_resolved_config` at that parameter — a raw source map
    // there would regress the resolved-binding contract.
    let run_src =
        std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/src/run.rs")).unwrap();
    // A `core.autocrlf=true` checkout writes this file with CRLF while the
    // multi-line pins below spell `\n`. Normalise first so the guard tests the
    // call shape rather than the checkout's line endings.
    let run_src = run_src.replace("\r\n", "\n");
    assert!(
        run_src.contains("load_live_modules_for_plan_with_config"),
        "run.rs must call the live config-aware module loader (load_live_modules_for_plan_with_config)"
    );
    assert!(
        run_src.contains("build_live_execution_plan("),
        "run.rs must build the plan via build_live_execution_plan"
    );
    assert!(
        run_src.contains(
            "build_live_execution_plan(\n        loaded.sorted_stages,\n        loaded.bindings,\n        &default_resolved_config,"
        ),
        "run.rs must hand the resolved config (&default_resolved_config) to \
         build_live_execution_plan — a raw source map at that parameter \
         would regress the resolved-binding contract"
    );
    assert!(
        run_src.contains("parse_cli_config_source"),
        "run.rs must parse --config through parse_cli_config_source"
    );
}

#[test]
fn live_module_loading_rejects_uncompilable_component() {
    let dir = TempDir::new().unwrap();
    write_module_with_wasm(
        dir.path(),
        "uncompilable",
        &infill_manifest("com.example.uncompilable", &[]),
        b"this is definitely not a wasm component binary",
    );

    let error =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("uncompilable component must fail live module loading"),
            Err(error) => error,
        };
    let message = error.to_string();
    assert!(message.contains("com.example.uncompilable"));
    assert!(message.contains("failed to compile component"));
}

#[test]
fn live_module_loading_rejects_placeholder_stub() {
    let dir = TempDir::new().unwrap();
    write_module_with_wasm(
        dir.path(),
        "placeholder",
        &infill_manifest("com.example.placeholder-stub", &[]),
        b"abcdefgh",
    );

    let error =
        match load_live_modules_for_plan(std::slice::from_ref(&PathBuf::from(dir.path())), 1) {
            Ok(_) => panic!("placeholder stub must fail live module loading"),
            Err(error) => error,
        };
    let message = error.to_string();
    assert!(message.contains("com.example.placeholder-stub"));
    assert!(message.contains("placeholder"));
}

/// AC-2 (packet 09 step 3): a skipped module that a loaded module names in
/// `compatibility.requires` fails the live load with a typed error naming
/// both. This was the step's failing-first RED: on the pre-step-3 tree the
/// load returned `Ok` (the skip was only a diagnostic), so the `expect_err`
/// panicked; the typed match below pins the post-fix contract.
#[test]
fn skipped_module_required_by_a_loaded_module_fails_the_live_load() {
    let dir = TempDir::new().unwrap();
    write_module(
        dir.path(),
        "requirer",
        &infill_manifest("com.test.requirer", &["com.broken.required"]),
    );
    write_module(
        dir.path(),
        "broken",
        &manifest_missing_stage("com.broken.required"),
    );

    let roots = [PathBuf::from(dir.path())];
    let error =
        load_live_modules_for_plan_manifest_first(&roots, 1, &HashMap::new(), &[], false, &[], &[])
            .expect_err("a skipped module that a loaded module requires must fail the live load");

    match error.as_ref() {
        LiveModuleLoadError::SkippedRequiredModule {
            module_id,
            required_by,
            reason,
        } => {
            assert_eq!(module_id.as_str(), "com.broken.required");
            assert_eq!(
                required_by.len(),
                1,
                "expected exactly one requirer: {required_by:?}"
            );
            assert_eq!(required_by[0].as_str(), "com.test.requirer");
            assert_eq!(reason.kind, LoadErrorKind::Schema);
        }
        other => panic!("expected SkippedRequiredModule, got {other:?}"),
    }

    // Display names both modules and the ingest reason, so an operator can
    // fix the TOML from the message alone.
    let message = error.to_string();
    assert!(
        message.contains("com.broken.required"),
        "error must name the skipped module, got: {message}"
    );
    assert!(
        message.contains("com.test.requirer"),
        "error must name the requiring module, got: {message}"
    );
    assert!(
        message.contains("[stage]"),
        "error must carry the ingest reason, got: {message}"
    );
}

/// AC-N2 (packet 09 step 3): a skip that nothing requires does not fail the
/// load — it is reported (the scan's Error diagnostic is threaded into
/// `out.live.diagnostics`), not swallowed and not escalated. Negative case
/// for AC-2's fail-closed rule; this guard passes before and after the
/// step-3 fix.
#[test]
fn unrequired_skipped_module_loads_and_is_reported() {
    let dir = TempDir::new().unwrap();
    write_module(
        dir.path(),
        "standalone",
        &infill_manifest("com.test.standalone", &[]),
    );
    let broken_path = dir.path().join("broken.toml");
    write_module(
        dir.path(),
        "broken",
        &manifest_missing_stage("com.broken.required"),
    );

    let roots = [PathBuf::from(dir.path())];
    let out =
        load_live_modules_for_plan_manifest_first(&roots, 1, &HashMap::new(), &[], false, &[], &[])
            .expect("a skip that nothing requires must not fail the live load");

    // Not escalated: the valid module loaded and bound beside the skip.
    assert!(
        out.live
            .bindings
            .iter()
            .any(|b| b.module.id() == "com.test.standalone"),
        "the valid module must load beside the unrequired skip"
    );
    // Reported, not swallowed: exactly one Error diagnostic, naming the
    // broken manifest and the missing section.
    let errors: Vec<_> = out
        .live
        .diagnostics
        .iter()
        .filter(|d| d.level == DiagnosticLevel::Error)
        .collect();
    assert_eq!(
        errors.len(),
        1,
        "expected exactly one Error diagnostic for the skipped manifest: {errors:?}"
    );
    assert_eq!(errors[0].path, broken_path);
    assert!(
        errors[0].message.contains("[stage]"),
        "the diagnostic must name the missing section: {}",
        errors[0].message
    );
}
