//! TASK: ConfigView read-only + declared-read pre-filtering wiring.
//!
//! Verifies the live-path ConfigView contract (docs/02 Â§Pre-filtered config;
//! docs/03 Â§host-boundary enforcement; docs/05 Â§module SDK):
//!
//! 1. Modules see only the keys they declared in `[config.schema]`.
//! 2. Undeclared keys are filtered out by `bind_module_config_view`.
//! 3. Typed accessors preserve subnormal normalization and basic semantics.
//! 4. Views wrapped in `Arc` cannot be mutated by consumers.
//! 5. Repeated binding with identical inputs produces identical views.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{ConfigValue, ConfigView, ResolvedConfig, SemVer};
use slicer_runtime::{
    bind_module_config_view, ConfigFieldEntry, ConfigSchema, LoadedModule, LoadedModuleBuilder,
};

fn sem() -> SemVer {
    SemVer {
        major: 1,
        minor: 0,
        patch: 0,
    }
}

fn module_with_config_keys(id: &str, keys: &[&str]) -> LoadedModule {
    let mut entries = BTreeMap::new();
    for k in keys {
        entries.insert(
            (*k).to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
    }
    LoadedModuleBuilder::new(
        id,
        sem(),
        "PrePass::MeshAnalysis",
        PathBuf::from("fixtures/mod.wasm"),
    )
    .min_host_version(SemVer {
        major: 0,
        minor: 1,
        patch: 0,
    })
    .min_ir_schema(sem())
    .max_ir_schema(SemVer {
        major: 2,
        minor: 0,
        patch: 0,
    })
    .config_schema(ConfigSchema { entries })
    .build()
}

fn module_with_config_keys_stage_world(id: &str, keys: &[&str], stage: &str) -> LoadedModule {
    let mut entries = BTreeMap::new();
    for k in keys {
        entries.insert(
            (*k).to_string(),
            ConfigFieldEntry {
                field_type: "float".to_string(),
                ..Default::default()
            },
        );
    }
    LoadedModuleBuilder::new(id, sem(), stage, PathBuf::from("fixtures/mod.wasm"))
        .min_host_version(SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        })
        .min_ir_schema(sem())
        .max_ir_schema(SemVer {
            major: 2,
            minor: 0,
            patch: 0,
        })
        .config_schema(ConfigSchema { entries })
        .build()
}

fn source() -> HashMap<String, ConfigValue> {
    let mut m = HashMap::new();
    m.insert("density".to_string(), ConfigValue::Float(0.25));
    m.insert(
        "pattern".to_string(),
        ConfigValue::String("gyroid".to_string()),
    );
    m.insert("fuzzy".to_string(), ConfigValue::Bool(true));
    m.insert(
        "secret".to_string(),
        ConfigValue::String("do-not-leak".to_string()),
    );
    m
}

/// Reify a raw source map into the `ResolvedConfig` a production run hands
/// to binding: `apply_cli_key` takes typed fields, and undeclared keys route
/// to `extensions` exactly as the host resolver routes the `Ok(false)`
/// fall-through (crates/slicer-config/src/resolution.rs).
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

/// The [`source`] map after resolution: typed fields receive their declared
/// values, and the undeclared test keys (`density`, `pattern`, `fuzzy`,
/// `secret`) surface through `extensions` (seeded defaults supply the rest).
fn resolved_source() -> ResolvedConfig {
    resolved_from(source())
}

#[test]
fn undeclared_independent_support_layer_height_fails_plan_build() {
    // Packet 239c AC-N3: a module binding whose ConfigView carries
    // `independent_support_layer_height` but whose manifest `[config.schema]`
    // does not declare it must fail plan construction with
    // `ExecutionPlanError::UndeclaredConfigKey { key ==
    // "independent_support_layer_height" }` — proving the declared-read guard
    // in `build_execution_plan` covers this key rather than
    // `ConfigView::from_declared` dropping it silently.
    //
    // Red-first note (Step 1): the guard is generic by design — it rejects ANY
    // undeclared key (see `build_execution_plan_rejects_configview_with_
    // undeclared_key`, the "secret" neighbour). This test therefore passed on
    // first run naming the packet's key explicitly; the red-first observation
    // was made on the sibling generic-guard test, not this one.
    let module = module_with_config_keys("com.example.support-planner", &["density"]);
    let mut leaky = HashMap::new();
    leaky.insert("density".to_string(), ConfigValue::Float(0.3));
    leaky.insert(
        "independent_support_layer_height".to_string(),
        ConfigValue::Bool(true),
    );
    let view = Arc::new(ConfigView::from_map(leaky));

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    match build_execution_plan(&plan_request_for(&module, view), &mut diagnostics).unwrap_err() {
        ExecutionPlanError::UndeclaredConfigKey { module_id, key } => {
            assert_eq!(module_id, "com.example.support-planner");
            assert_eq!(key, "independent_support_layer_height");
        }
        other => panic!("expected UndeclaredConfigKey, got {other:?}"),
    }
}

#[test]
fn bind_module_config_view_exposes_only_declared_keys() {
    let module = module_with_config_keys("com.example.infill", &["density", "pattern"]);
    let view = bind_module_config_view(&module, &resolved_source());

    let mut keys = view.keys();
    keys.sort();
    assert_eq!(keys, vec!["density".to_string(), "pattern".to_string()]);
    assert!(view.contains_key("density"));
    assert!(view.contains_key("pattern"));

    // A single-key module declares only `density`; every undeclared key is
    // filtered out of its view entirely, not merely untyped.
    let module = module_with_config_keys("com.example.infill", &["density"]);
    let view = bind_module_config_view(&module, &resolved_source());

    assert!(!view.contains_key("fuzzy"));
    assert!(!view.contains_key("secret"));
    assert!(view.get("fuzzy").is_none());
    assert!(view.get_bool("fuzzy").is_none());
    assert!(view.get_string("secret").is_none());
    assert_eq!(view.len(), 1);
}

#[test]
fn bind_module_config_view_declared_but_missing_key_returns_none() {
    let module = module_with_config_keys("com.example.infill", &["density", "nonesuch"]);
    let view = bind_module_config_view(&module, &resolved_source());

    assert_eq!(view.get_float("density"), Some(0.25));
    assert!(view.get("nonesuch").is_none());
}

#[test]
fn typed_getters_preserve_semantics_and_subnormal_normalization() {
    let mut fields = HashMap::new();
    fields.insert("f".to_string(), ConfigValue::Float(1.5));
    fields.insert("i".to_string(), ConfigValue::Int(7));
    fields.insert("b".to_string(), ConfigValue::Bool(true));
    fields.insert("s".to_string(), ConfigValue::String("hello".to_string()));
    fields.insert(
        "subnormal".to_string(),
        ConfigValue::Float(f64::from_bits(1)),
    );
    let view = ConfigView::from_map(fields);

    assert_eq!(view.get_float("f"), Some(1.5));
    assert_eq!(view.get_int("i"), Some(7));
    assert_eq!(view.get_bool("b"), Some(true));
    assert_eq!(view.get_string("s"), Some("hello"));
    assert_eq!(view.get_float("subnormal"), Some(0.0));
    assert!(
        view.get_int("f").is_none(),
        "wrong-type read must yield None"
    );
    assert!(view.get_bool("i").is_none());
}

#[test]
fn invalid_numeric_values_do_not_panic_and_remain_stable() {
    let mut fields = HashMap::new();
    fields.insert("nan".to_string(), ConfigValue::Float(f64::NAN));
    fields.insert("inf".to_string(), ConfigValue::Float(f64::INFINITY));
    fields.insert("neg_inf".to_string(), ConfigValue::Float(f64::NEG_INFINITY));
    let view = ConfigView::from_map(fields);

    assert!(view.get_float("nan").unwrap().is_nan());
    assert_eq!(view.get_float("inf"), Some(f64::INFINITY));
    assert_eq!(view.get_float("neg_inf"), Some(f64::NEG_INFINITY));
}

#[test]
fn arc_wrapped_view_cannot_be_mutated_by_consumers() {
    let module = module_with_config_keys("com.example.infill", &["density"]);
    let view: Arc<ConfigView> = bind_module_config_view(&module, &resolved_source());

    // A consumer holding an `Arc<ConfigView>` cannot obtain a &mut to the
    // inner view â€” this is the documented read-only guarantee on the live
    // path. Clone a shared handle to simulate "another consumer" holding
    // the same view; Arc::get_mut must then refuse.
    let shared = Arc::clone(&view);
    let mut owned = view;
    assert!(
        Arc::get_mut(&mut owned).is_none(),
        "shared Arc<ConfigView> must refuse mutable access while any consumer holds a handle"
    );
    drop(shared);
    // With the shared handle dropped the unique owner can reclaim &mut,
    // but by this point no consumer thread is still reading â€” this is the
    // construction-site property, not the live-path contract.
    assert!(Arc::get_mut(&mut owned).is_some());
}

#[test]
fn repeated_binding_with_identical_inputs_produces_identical_views() {
    let module = module_with_config_keys("com.example.infill", &["density", "pattern"]);
    let src = resolved_source();
    let a = bind_module_config_view(&module, &src);
    let b = bind_module_config_view(&module, &src);
    let c = bind_module_config_view(&module, &src);
    assert_eq!(*a, *b);
    assert_eq!(*b, *c);
    assert_eq!(a.keys(), b.keys());
    assert_eq!(a.get_float("density"), b.get_float("density"));
}

#[test]
fn module_with_empty_config_schema_sees_empty_view() {
    let module = module_with_config_keys("com.example.bare", &[]);
    let view = bind_module_config_view(&module, &resolved_source());
    assert!(view.is_empty());
    assert_eq!(view.keys(), Vec::<String>::new());
}

#[test]
fn from_declared_is_order_independent_and_deduplicates() {
    let src = source();
    let a = ConfigView::from_declared(&src, ["density", "pattern"].iter().copied());
    let b = ConfigView::from_declared(&src, ["pattern", "density", "pattern"].iter().copied());
    assert_eq!(a, b);
}

// â”€â”€ Live plan-build wiring + guardrail â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

use slicer_ir::{RegionKey, RegionPlan};
use slicer_runtime::{
    build_execution_plan, build_wasm_instance_pool, ExecutionModuleBinding, ExecutionPlanError,
    ExecutionPlanRequest, LoadDiagnostic, SortedStageModules, WasmArtifactMetadata,
};

fn plan_request_for(module: &LoadedModule, config_view: Arc<ConfigView>) -> ExecutionPlanRequest {
    let _pool = Arc::new(
        build_wasm_instance_pool(
            module.id(),
            module.stage(),
            module.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("build pool"),
    );
    ExecutionPlanRequest {
        sorted_stages: vec![SortedStageModules {
            stage_id: module.stage().to_string(),
            module_ids: vec![module.id().to_string()],
        }],
        module_bindings: vec![ExecutionModuleBinding {
            module: module.clone(),
            config_view,
        }],
        global_layers: Arc::new(Vec::new()),
        region_plans: Arc::new(std::collections::HashMap::<RegionKey, RegionPlan>::new()),
    }
}

#[test]
fn build_execution_plan_accepts_bound_configview_from_bind_module_config_view() {
    let module = module_with_config_keys("com.example.infill", &["density", "pattern"]);
    let view = bind_module_config_view(&module, &resolved_source());
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_execution_plan(
        &plan_request_for(&module, Arc::clone(&view)),
        &mut diagnostics,
    )
    .expect("plan with properly bound ConfigView must succeed");

    // The bound ConfigView flows through the compiled module unchanged and
    // exposes only declared keys on the real plan/build path.
    let compiled = &plan.prepass_stages[0].modules[0];
    let keys = compiled.config_view().keys();
    assert_eq!(keys, vec!["density".to_string(), "pattern".to_string()]);
    assert!(!compiled.config_view().contains_key("secret"));
    assert!(!compiled.config_view().contains_key("fuzzy"));
}

#[test]
fn build_execution_plan_rejects_configview_with_undeclared_key() {
    let module = module_with_config_keys("com.example.infill", &["density"]);

    // Bypass `bind_module_config_view` on purpose, simulating a buggy caller
    // that leaks an undeclared key. The plan builder's guardrail must catch
    // it fatally with a structured error.
    let mut leaky = HashMap::new();
    leaky.insert("density".to_string(), ConfigValue::Float(0.3));
    leaky.insert("secret".to_string(), ConfigValue::String("leaked".into()));
    let view = Arc::new(ConfigView::from_map(leaky));

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    match build_execution_plan(&plan_request_for(&module, view), &mut diagnostics).unwrap_err() {
        ExecutionPlanError::UndeclaredConfigKey { module_id, key } => {
            assert_eq!(module_id, "com.example.infill");
            assert_eq!(key, "secret");
        }
        other => panic!("expected UndeclaredConfigKey, got {other:?}"),
    }
}

#[test]
fn build_execution_plan_rejects_empty_schema_with_any_configview_keys() {
    let module = module_with_config_keys("com.example.bare", &[]);
    // Wrong-path caller: synthesises a view with a single key even though
    // the module declared no config schema at all.
    let mut any = HashMap::new();
    any.insert("sneaky".to_string(), ConfigValue::Int(1));
    let view = Arc::new(ConfigView::from_map(any));

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let err = build_execution_plan(&plan_request_for(&module, view), &mut diagnostics).unwrap_err();
    assert!(
        matches!(
            err,
            ExecutionPlanError::UndeclaredConfigKey { ref key, .. } if key == "sneaky"
        ),
        "got {err:?}"
    );
}

#[test]
fn bind_module_config_view_output_passes_plan_build_guardrail() {
    // Property test: any ConfigView produced by `bind_module_config_view`
    // must always satisfy the plan-build guardrail, for any raw source.
    let module = module_with_config_keys("com.example.infill", &["density", "pattern"]);
    for src in [ResolvedConfig::default(), resolved_source()] {
        let view = bind_module_config_view(&module, &src);
        let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
        let plan = build_execution_plan(&plan_request_for(&module, view), &mut diagnostics)
            .expect("bind_module_config_view output must pass guardrail");
        assert_eq!(plan.prepass_stages.len(), 1);
    }
}

// â”€â”€ build_live_execution_plan wiring â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

use slicer_runtime::{build_live_execution_plan, LiveModuleBinding};

fn live_binding(module: &LoadedModule) -> LiveModuleBinding {
    let pool = Arc::new(
        build_wasm_instance_pool(
            module.id(),
            module.stage(),
            module.layer_parallel_safe(),
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("build pool"),
    );
    LiveModuleBinding {
        module: module.clone(),
        instance_pool: pool,
        wasm_component: None,
        native_entry: None,
    }
}

#[test]
fn build_live_execution_plan_never_exposes_undeclared_keys_to_compiled_modules() {
    // Raw source carries many keys; each module in the plan must see only
    // the subset it declared.
    let m1 = module_with_config_keys("com.example.a", &["density"]);
    let m2 =
        module_with_config_keys_stage_world("com.example.b", &["fuzzy"], "PrePass::LayerPlanning");
    let m3 = module_with_config_keys_stage_world(
        "com.example.c",
        &["density", "pattern"],
        "PrePass::LayerPlanning",
    );

    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_live_execution_plan(
        vec![
            SortedStageModules {
                stage_id: m1.stage().to_string(),
                module_ids: vec![m1.id().to_string()],
            },
            SortedStageModules {
                stage_id: m2.stage().to_string(),
                module_ids: vec![m2.id().to_string(), m3.id().to_string()],
            },
        ],
        vec![live_binding(&m1), live_binding(&m2), live_binding(&m3)],
        &resolved_source(),
        None,
        Arc::new(Vec::new()),
        Arc::new(std::collections::HashMap::<RegionKey, RegionPlan>::new()),
        &mut diagnostics,
    )
    .unwrap();

    // module "a" declared only `density`; it must not see `fuzzy` or other keys
    let a = &plan.prepass_stages[0].modules[0];
    assert_eq!(a.config_view().keys(), vec!["density".to_string()]);
    assert!(!a.config_view().contains_key("fuzzy"));
    assert!(!a.config_view().contains_key("secret"));
    // module "b" declared only `fuzzy`; it must not see `density`.
    let b = &plan.prepass_stages[1].modules[0];
    assert_eq!(b.config_view().keys(), vec!["fuzzy".to_string()]);
    assert!(!b.config_view().contains_key("density"));
    // module "c" shares "b"'s stage and declares exactly its two keys.
    let c = &plan.prepass_stages[1].modules[1];
    assert_eq!(
        c.config_view().keys(),
        vec!["density".to_string(), "pattern".to_string()]
    );
    assert!(!c.config_view().contains_key("secret"));
    assert!(!c.config_view().contains_key("fuzzy"));
    assert_eq!(c.config_view().get_float("density"), Some(0.25));
}

// â”€â”€ parse_cli_config_source â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

use slicer_runtime::{parse_cli_config_source, ConfigSourceParseError};

#[test]
fn parse_cli_config_source_maps_json_types_to_config_values() {
    let json = r#"{
        "enabled": true,
        "count": 7,
        "density": 0.25,
        "pattern": "gyroid",
        "angles": [0.0, 45.0, 90.0]
    }"#;
    let parsed = parse_cli_config_source(json).unwrap();
    assert!(matches!(
        parsed.get("enabled"),
        Some(ConfigValue::Bool(true))
    ));
    assert!(matches!(parsed.get("count"), Some(ConfigValue::Int(7))));
    assert!(
        matches!(parsed.get("density"), Some(ConfigValue::Float(f)) if (f - 0.25).abs() < 1e-12)
    );
    assert!(matches!(parsed.get("pattern"), Some(ConfigValue::String(s)) if s == "gyroid"));
    assert!(matches!(parsed.get("angles"), Some(ConfigValue::List(items)) if items.len() == 3));
}

#[test]
fn parse_cli_config_source_normalises_subnormal_floats_to_zero() {
    let subnormal = f64::from_bits(1);
    let json = format!(r#"{{"x": {subnormal}}}"#);
    let parsed = parse_cli_config_source(&json).unwrap();
    assert_eq!(parsed.get("x"), Some(&ConfigValue::Float(0.0)));
}

#[test]
fn parse_cli_config_source_rejects_unsupported_values_and_non_objects() {
    assert!(matches!(
        parse_cli_config_source("not valid json").unwrap_err(),
        ConfigSourceParseError::InvalidJson { .. }
    ));
    assert!(matches!(
        parse_cli_config_source("[1, 2, 3]").unwrap_err(),
        ConfigSourceParseError::NotAnObject
    ));
    assert!(matches!(
        parse_cli_config_source(r#"{"x": null}"#).unwrap_err(),
        ConfigSourceParseError::UnsupportedValue { ref key } if key == "x"
    ));
    assert!(matches!(
        parse_cli_config_source(r#"{"x": {"nested": 1}}"#).unwrap_err(),
        ConfigSourceParseError::UnsupportedValue { ref key } if key == "x"
    ));
}

#[test]
fn parse_cli_config_source_output_feeds_bind_module_config_view_cleanly() {
    // End-to-end: parsed JSON â†’ bound ConfigView â†’ only declared keys visible.
    let json = r#"{"density": 0.42, "undeclared": "leak"}"#;
    let src = parse_cli_config_source(json).unwrap();
    let m = module_with_config_keys("com.example.infill", &["density"]);
    let view = bind_module_config_view(&m, &resolved_from(src));
    assert_eq!(view.keys(), vec!["density".to_string()]);
    assert_eq!(view.get_float("density"), Some(0.42));
    assert!(view.get("undeclared").is_none());
}

/// Packet 20 AC-N1: a module that declares none of the prime-tower body keys
/// sees `None` for every one of them through `bind_module_config_view`, while
/// a module that declares one of them sees its value.
#[test]
fn prime_tower_body_keys_do_not_leak_to_undeclaring_modules() {
    let prime_tower_keys: [(&str, ConfigValue); 14] = [
        ("wipe_tower_bridging", ConfigValue::Float(12.5)),
        ("wipe_tower_no_sparse_layers", ConfigValue::Bool(true)),
        ("prime_tower_skip_points", ConfigValue::Bool(false)),
        ("wipe_tower_filament", ConfigValue::Int(2)),
        ("timelapse_type", ConfigValue::String("smooth".to_string())),
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("prime_tower_infill_gap", ConfigValue::Percent(200.0)),
        ("prime_tower_brim_width", ConfigValue::Float(6.0)),
        ("prime_tower_enable_framework", ConfigValue::Bool(true)),
        ("layer_height", ConfigValue::Float(0.24)),
        (
            "bed_exclude_area",
            ConfigValue::List(vec![
                ConfigValue::String("0x0".into()),
                ConfigValue::String("10x0".into()),
                ConfigValue::String("10x10".into()),
                ConfigValue::String("0x10".into()),
            ]),
        ),
        (
            "filament_prime_volume",
            ConfigValue::List(vec![ConfigValue::Float(30.0), ConfigValue::Float(90.0)]),
        ),
        ("tool_change_on_wipe_tower", ConfigValue::Bool(true)),
        ("wait_for_temp_on_wipe_tower", ConfigValue::Bool(true)),
    ];
    let mut source = HashMap::new();
    for (key, value) in &prime_tower_keys {
        source.insert((*key).to_string(), value.clone());
    }
    let resolved = resolved_from(source);

    let undeclaring = module_with_config_keys("com.example.unrelated", &["density"]);
    let view = bind_module_config_view(&undeclaring, &resolved);
    for (key, _) in &prime_tower_keys {
        assert!(
            !view.contains_key(key),
            "undeclaring module must not receive prime-tower key {key}"
        );
        assert!(
            view.get(key).is_none() && view.get_float(key).is_none(),
            "typed reads for {key} must be None on an undeclaring module"
        );
    }

    // Positive control: a module that declares the key sees the value.
    let declaring = module_with_config_keys("com.example.wipe", &["wipe_tower_bridging"]);
    let declared_view = bind_module_config_view(&declaring, &resolved);
    assert_eq!(declared_view.get_float("wipe_tower_bridging"), Some(12.5));
}

/// Packet 03 AC-N1: a module declaring none of the prime-tower interface /
/// ramming / cooling keys sees `None` for all ten through
/// `bind_module_config_view`, while a declaring module sees its values.
#[test]
fn prime_tower_interface_keys_do_not_leak_to_undeclaring_modules() {
    let interface_keys: [(&str, ConfigValue); 10] = [
        ("enable_tower_interface_features", ConfigValue::Bool(true)),
        ("enable_filament_ramming", ConfigValue::Bool(false)),
        ("prime_tower_flat_ironing", ConfigValue::Bool(true)),
        (
            "filament_tower_interface_pre_extrusion_dist",
            ConfigValue::List(vec![ConfigValue::Float(25.0), ConfigValue::Float(12.0)]),
        ),
        (
            "filament_tower_interface_pre_extrusion_length",
            ConfigValue::List(vec![ConfigValue::Float(5.0), ConfigValue::Float(0.0)]),
        ),
        (
            "filament_tower_interface_purge_volume",
            ConfigValue::List(vec![ConfigValue::Float(40.0), ConfigValue::Float(60.0)]),
        ),
        (
            "filament_tower_ironing_area",
            ConfigValue::List(vec![ConfigValue::Float(9.0), ConfigValue::Float(4.0)]),
        ),
        (
            "filament_tower_interface_print_temp",
            ConfigValue::List(vec![ConfigValue::Int(250), ConfigValue::Int(-1)]),
        ),
        (
            "enable_tower_interface_cooldown_during_tower",
            ConfigValue::Bool(true),
        ),
        (
            "filament_cooling_before_tower",
            ConfigValue::List(vec![ConfigValue::Float(12.0), ConfigValue::Float(0.0)]),
        ),
    ];
    let mut source = HashMap::new();
    for (key, value) in &interface_keys {
        source.insert((*key).to_string(), value.clone());
    }
    let resolved = resolved_from(source);

    let undeclaring = module_with_config_keys("com.example.unrelated", &["density"]);
    let view = bind_module_config_view(&undeclaring, &resolved);
    for (key, _) in &interface_keys {
        assert!(
            !view.contains_key(key),
            "undeclaring module must not receive prime-tower interface key {key}"
        );
        assert!(
            view.get(key).is_none()
                && view.get_float(key).is_none()
                && view.get_bool(key).is_none(),
            "typed reads for {key} must be None on an undeclaring module"
        );
    }

    // Positive control: a module declaring two of the keys sees their values.
    let declaring = module_with_config_keys(
        "com.example.wipe-interface",
        &[
            "enable_tower_interface_features",
            "filament_cooling_before_tower",
        ],
    );
    let declared_view = bind_module_config_view(&declaring, &resolved);
    assert_eq!(
        declared_view.get_bool("enable_tower_interface_features"),
        Some(true)
    );
    assert_eq!(
        declared_view.get("filament_cooling_before_tower"),
        Some(&ConfigValue::List(vec![
            ConfigValue::Float(12.0),
            ConfigValue::Float(0.0)
        ]))
    );
}

/// Packet 04 AC-N1: a module declaring none of the seven wall-shape / rotation
/// / extra-flow keys sees `None` for all seven through
/// `bind_module_config_view`, while a declaring module sees its values.
#[test]
fn wipe_tower_geometry_keys_do_not_leak_to_undeclaring_modules() {
    let geometry_keys: [(&str, ConfigValue); 7] = [
        (
            "wipe_tower_wall_type",
            ConfigValue::String("cone".to_string()),
        ),
        ("wipe_tower_cone_angle", ConfigValue::Float(45.0)),
        ("wipe_tower_rib_width", ConfigValue::Float(12.0)),
        ("wipe_tower_extra_rib_length", ConfigValue::Float(5.0)),
        ("wipe_tower_fillet_wall", ConfigValue::Bool(false)),
        ("wipe_tower_rotation_angle", ConfigValue::Float(45.0)),
        ("wipe_tower_extra_flow", ConfigValue::Percent(200.0)),
    ];
    let mut source = HashMap::new();
    for (key, value) in &geometry_keys {
        source.insert((*key).to_string(), value.clone());
    }
    let resolved = resolved_from(source);

    let undeclaring = module_with_config_keys("com.example.unrelated", &["density"]);
    let view = bind_module_config_view(&undeclaring, &resolved);
    for (key, _) in &geometry_keys {
        assert!(
            !view.contains_key(key),
            "undeclaring module must not receive wipe-tower geometry key {key}"
        );
        assert!(
            view.get(key).is_none()
                && view.get_float(key).is_none()
                && view.get_bool(key).is_none()
                && view.get_string(key).is_none(),
            "typed reads for {key} must be None on an undeclaring module"
        );
    }

    // Positive control: a module declaring two of the keys sees their values.
    let declaring = module_with_config_keys(
        "com.example.wipe-geometry",
        &["wipe_tower_wall_type", "wipe_tower_extra_flow"],
    );
    let declared_view = bind_module_config_view(&declaring, &resolved);
    assert_eq!(
        declared_view.get_string("wipe_tower_wall_type"),
        Some("cone")
    );
    assert_eq!(
        declared_view.get("wipe_tower_extra_flow"),
        Some(&ConfigValue::Percent(200.0))
    );
}

/// Packet 67 AC-N1: a module declaring none of the MMU hardware / SEMM /
/// multi-extruder bound keys sees `None` for all of them through
/// `bind_module_config_view`, while a declaring module sees its values.
#[test]
fn packet67_mmu_hardware_keys_do_not_leak_to_undeclaring_modules() {
    let keys: [(&str, ConfigValue); 24] = [
        ("single_extruder_multi_material", ConfigValue::Bool(false)),
        ("enable_filament_ramming", ConfigValue::Bool(false)),
        ("cooling_tube_retraction", ConfigValue::Float(60.0)),
        ("cooling_tube_length", ConfigValue::Float(8.0)),
        ("parking_pos_retraction", ConfigValue::Float(100.0)),
        ("extra_loading_move", ConfigValue::Float(8.0)),
        ("high_current_on_filament_swap", ConfigValue::Bool(true)),
        ("filament_unloading_speed_start", ConfigValue::Float(80.0)),
        ("filament_unloading_speed", ConfigValue::Float(60.0)),
        ("filament_loading_speed_start", ConfigValue::Float(4.0)),
        ("filament_loading_speed", ConfigValue::Float(30.0)),
        ("filament_cooling_moves", ConfigValue::Int(2)),
        ("filament_cooling_initial_speed", ConfigValue::Float(2.0)),
        ("filament_cooling_final_speed", ConfigValue::Float(5.0)),
        ("filament_stamping_distance", ConfigValue::Float(1.0)),
        ("filament_stamping_loading_speed", ConfigValue::Float(20.0)),
        ("filament_toolchange_delay", ConfigValue::Float(1.5)),
        (
            "filament_ramming_parameters",
            ConfigValue::String("120 100 6.6 10.0| 0.05 6.6".to_string()),
        ),
        ("filament_multitool_ramming", ConfigValue::Bool(true)),
        (
            "filament_multitool_ramming_volume",
            ConfigValue::Float(12.0),
        ),
        ("filament_multitool_ramming_flow", ConfigValue::Float(6.0)),
        (
            "filament_minimal_purge_on_wipe_tower",
            ConfigValue::List(vec![ConfigValue::Float(5.0), ConfigValue::Float(25.0)]),
        ),
        (
            "extruder_printable_area",
            ConfigValue::String("0x0,200x0,200x200,0x200#50x0,250x0,250x200,50x200".to_string()),
        ),
        (
            "extruder_printable_height",
            ConfigValue::List(vec![ConfigValue::Float(100.0), ConfigValue::Float(1.0)]),
        ),
    ];
    let mut source = HashMap::new();
    for (key, value) in &keys {
        source.insert((*key).to_string(), value.clone());
    }
    let resolved = resolved_from(source);

    let undeclaring = module_with_config_keys("com.example.unrelated", &["density"]);
    let view = bind_module_config_view(&undeclaring, &resolved);
    for (key, _) in &keys {
        assert!(
            !view.contains_key(key),
            "undeclaring module must not receive packet 67 key {key}"
        );
        assert!(
            view.get(key).is_none()
                && view.get_float(key).is_none()
                && view.get_bool(key).is_none()
                && view.get_string(key).is_none(),
            "typed reads for {key} must be None on an undeclaring module"
        );
    }

    // Positive control: a module declaring three of the keys sees their values.
    let declaring = module_with_config_keys(
        "com.example.wipe-mmu",
        &[
            "single_extruder_multi_material",
            "extruder_printable_area",
            "extruder_printable_height",
        ],
    );
    let declared_view = bind_module_config_view(&declaring, &resolved);
    assert_eq!(
        declared_view.get_bool("single_extruder_multi_material"),
        Some(false)
    );
    assert_eq!(
        declared_view.get_string("extruder_printable_area"),
        Some("0x0,200x0,200x200,0x200#50x0,250x0,250x200,50x200")
    );
    assert_eq!(
        declared_view.get("extruder_printable_height"),
        Some(&ConfigValue::List(vec![
            ConfigValue::Float(100.0),
            ConfigValue::Float(1.0)
        ]))
    );
}

/// Packet 05 AC-N1: a module declaring none of `bed_exclude_area`,
/// `start_end_points` or the six host-injected `travel_point_*` keys sees
/// `None` for all eight through `bind_module_config_view`, while a declaring
/// module sees its values. Declaring `bed_exclude_area` on print-validator,
/// wipe-tower and machine-gcode-emit leaks it to no fourth module.
#[test]
fn print_validator_and_travel_path_keys_do_not_leak_to_undeclaring_modules() {
    let keys: [(&str, ConfigValue); 8] = [
        (
            "bed_exclude_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(20.0),
            ]),
        ),
        (
            "start_end_points",
            ConfigValue::List(vec![
                ConfigValue::Float(30.0),
                ConfigValue::Float(-3.0),
                ConfigValue::Float(54.0),
                ConfigValue::Float(245.0),
            ]),
        ),
        ("travel_point_1_x", ConfigValue::Float(48.0)),
        ("travel_point_1_y", ConfigValue::Float(0.0)),
        ("travel_point_2_x", ConfigValue::Float(48.0)),
        ("travel_point_2_y", ConfigValue::Float(0.0)),
        ("travel_point_3_x", ConfigValue::Float(48.0)),
        ("travel_point_3_y", ConfigValue::Float(245.0)),
    ];
    let mut source = HashMap::new();
    for (key, value) in &keys {
        source.insert((*key).to_string(), value.clone());
    }
    let resolved = resolved_from(source);

    let undeclaring = module_with_config_keys("com.example.unrelated", &["density"]);
    let view = bind_module_config_view(&undeclaring, &resolved);
    for (key, _) in &keys {
        assert!(
            !view.contains_key(key),
            "undeclaring module must not receive key {key}"
        );
        assert!(
            view.get(key).is_none() && view.get_float(key).is_none(),
            "typed reads for {key} must be None on an undeclaring module"
        );
    }

    // Positive control: declaring the keys exposes their source values.
    let declaring = module_with_config_keys(
        "com.example.validator",
        &[
            "bed_exclude_area",
            "start_end_points",
            "travel_point_1_x",
            "travel_point_3_y",
        ],
    );
    let declared_view = bind_module_config_view(&declaring, &resolved);
    assert_eq!(
        declared_view.get("bed_exclude_area"),
        Some(&ConfigValue::List(vec![
            ConfigValue::Float(0.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(20.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(20.0),
            ConfigValue::Float(20.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(20.0),
        ]))
    );
    assert_eq!(declared_view.get_float("travel_point_1_x"), Some(48.0));
    assert_eq!(declared_view.get_float("travel_point_3_y"), Some(245.0));
}
