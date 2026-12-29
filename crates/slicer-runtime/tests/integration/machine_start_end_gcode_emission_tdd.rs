//! TDD test file for packet 59: machine-start-end-gcode-emission.
//!
//! The `machine-gcode-emit` module and these tests now exist and cover the five
//! registered injection points: `machine_start_gcode`, `before_layer_change_gcode`,
//! `time_lapse_gcode`, `layer_change_gcode`, and `machine_end_gcode`.
//!
//! Acceptance criteria sourced from `docs/spec_packets/_OLD/59_machine-start-end-gcode-emission.md`.

#![allow(missing_docs)]
#![allow(dead_code)]

use crate::common;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::Arc;

use slicer_config::resolution::{query_z_grid, resolve_scope_stack};
use slicer_config::{ExpansionContext, ResolutionTarget};
use slicer_ir::{
    BoundingBox3, ConfigKey, ConfigValue, FacetPaintData, IndexedTriangleSet, MeshIR, ObjectMesh,
    PaintLayer, PaintSemantic, PaintValue, Point3, RegionKey, RegionPlan, ResolvedConfig,
    Transform3d,
};
use slicer_model_io::load_model;
use slicer_runtime::pipeline::{
    run_pipeline_with_raw_config, PipelineConfig, PipelineError, PipelineStageRunners,
};
use slicer_runtime::{
    build_live_execution_plan, run_slice, ConfigBoundsIndex, DefaultGCodeEmitter,
    DefaultGCodeSerializer, LoadDiagnostic, NoopLayerProgressSink, SliceRunOptions,
};
use slicer_scheduler::config_resolution::ingest_resolution_config;
use slicer_sdk::traits::LayerPlanningObject;
use slicer_wasm_host::WasmRuntimeDispatcher;

use crate::common::wasm_cache;

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Paths
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root canonicalize")
}

fn stl_fixture_path() -> PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../resources/test_stl/ASCII/20mmbox-LF.stl")
}

/// The `modules/core-modules/` parent directory.
/// `load_live_modules_for_plan` scans one level of subdirectories, excluding
/// `Cargo.toml`, so it picks up `machine-gcode-emit/machine-gcode-emit.toml`
/// (and any other modules present â€” that's fine, only the postpass stage
/// actually fires in these tests since prepass/layer are Noop).
fn core_modules_dir() -> PathBuf {
    repo_root().join("modules/core-modules")
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Real harness: loads machine-gcode-emit.wasm and runs the full postpass
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// Run the pipeline with the real `machine-gcode-emit` WASM postpass module.
/// `raw` overrides are merged into the config source before module binding.
fn slice_with_raw(raw: HashMap<ConfigKey, ConfigValue>) -> String {
    try_slice_with_raw(raw).expect("pipeline must succeed")
}

/// Fallible sibling of [`slice_with_raw`]: returns the pipeline's `Result` so
/// negative tests can assert on `PipelineError` instead of panicking.
fn try_slice_with_raw(raw: HashMap<ConfigKey, ConfigValue>) -> Result<String, PipelineError> {
    let module_dir = core_modules_dir();
    assert!(
        module_dir.exists(),
        "core-modules dir missing at {}; run `cargo xtask build-guests`",
        module_dir.display()
    );

    // 1. Load all core module manifests + compile .wasm components.
    //    Cached at the test-binary level so the 20 core modules are
    //    compiled once, not per test.
    let loaded = wasm_cache::cached_live_modules(&[module_dir], 1);

    // Confirm the module actually loaded as a real component (not a placeholder).
    let machine_binding = loaded
        .bindings
        .iter()
        .find(|b| b.module.id() == "com.core.machine-gcode-emit")
        .expect("com.core.machine-gcode-emit binding must be present");
    assert!(
        machine_binding.wasm_component.is_some(),
        "machine-gcode-emit.wasm must compile as a component (not a placeholder); \
         run `cargo xtask build-guests`"
    );

    // 2. Build the config bounds index from all loaded modules.
    let config_bounds =
        ConfigBoundsIndex::try_from_modules(loaded.bindings.iter().map(|b| &b.module))
            .expect("fixture schemas reconcile");

    // 3. Load the mesh.
    let mesh_ir = Arc::new(load_model(&stl_fixture_path()).expect("fixture STL load must succeed"));

    // 4. Build two separate config sources:
    //
    //    a) `binding_source`: used for `build_live_execution_plan`. Must include ALL
    //       machine-gcode-emit defaults (including multiline machine_start_gcode and
    //       machine_end_gcode strings) so the module's ConfigView receives the real
    //       template values and emits M190/PRINT_END correctly.
    //
    //    b) `pipeline_source`: passed to `run_pipeline_with_raw_config` and
    //       typed scope resolution. Uses empty-string sentinels for multiline string
    //       keys that were not explicitly supplied by the caller. This prevents the
    //       raw template (M190...) and default "PRINT_END" from being embedded verbatim
    //       in the CONFIG_BLOCK, which would break AC-2 (PRINT_END count) and
    //       AC-Neg-3 (M190 inside CONFIG_BLOCK). Non-string defaults (int/float) are
    //       shared between both sources so CONFIG_BLOCK contains numeric defaults.
    //
    //    User-supplied overrides (from `raw`) flow through BOTH sources unchanged.

    // Start both sources from the user's raw overrides.
    let mut binding_source = raw.clone();
    let mut pipeline_source = raw.clone();

    // Seed object heights into both sources.
    for object in &mesh_ir.objects {
        let key = format!("object_height:{}", object.id);
        if !binding_source.contains_key(&key) {
            if let Some((z_min, z_max)) = object.world_z_extent {
                let height_val = slicer_ir::ConfigValue::Float((z_max - z_min) as f64);
                binding_source.insert(key.clone(), height_val.clone());
                pipeline_source.insert(key, height_val);
            }
        }
    }

    // Seed machine-gcode-emit schema defaults â€” separated by type:
    //   - string defaults  â†’ binding_source only (real value for module)
    //                        pipeline_source gets empty-string sentinel (safe for CONFIG_BLOCK)
    //   - int/float/bool   â†’ both sources (numeric values are safe for CONFIG_BLOCK)
    let machine_schema = machine_binding.module.config_schema().entries.clone();
    for (key, entry) in &machine_schema {
        if binding_source.contains_key(key) {
            // User explicitly set this key â€” let it flow through both sources unchanged.
            continue;
        }
        let Some(default_str) = &entry.default else {
            continue;
        };
        match entry.field_type.as_str() {
            "int" => {
                if let Ok(v) = default_str.parse::<i64>() {
                    let cv = slicer_ir::ConfigValue::Int(v);
                    binding_source.insert(key.clone(), cv.clone());
                    pipeline_source.insert(key.clone(), cv);
                }
            }
            "float" => {
                if let Ok(v) = default_str.parse::<f64>() {
                    let cv = slicer_ir::ConfigValue::Float(v);
                    binding_source.insert(key.clone(), cv.clone());
                    pipeline_source.insert(key.clone(), cv);
                }
            }
            "bool" => {
                if let Ok(v) = default_str.parse::<bool>() {
                    let cv = slicer_ir::ConfigValue::Bool(v);
                    binding_source.insert(key.clone(), cv.clone());
                    pipeline_source.insert(key.clone(), cv);
                }
            }
            "float-list" => {
                // Comma-joined registry defaults for `coPoint` / `coFloats`
                // keys (e.g. bed_mesh_min) must reach the guest as a numeric
                // list; the string-sentinel fallback below would deliver a
                // debug string instead of the list the module's float-list
                // schema declares (packet 26).
                let values = default_str
                    .split(',')
                    .filter_map(|item| item.trim().parse::<f64>().ok())
                    .map(slicer_ir::ConfigValue::Float)
                    .collect::<Vec<_>>();
                if !values.is_empty() {
                    let cv = slicer_ir::ConfigValue::List(values);
                    binding_source.insert(key.clone(), cv.clone());
                    pipeline_source.insert(key.clone(), cv);
                }
            }
            "enum" => {
                // Enum defaults are single-token and bounds-checked by
                // `ConfigBoundsIndex` against the manifest's `values` list, so the
                // empty-string sentinel below is not a legal value for them. Route
                // the real default into both sources, like int/float/bool.
                let cv = slicer_ir::ConfigValue::String(default_str.clone());
                binding_source.insert(key.clone(), cv.clone());
                pipeline_source.insert(key.clone(), cv);
            }
            _ => {
                // String: real value into binding_source; empty sentinel into
                // pipeline_source so CONFIG_BLOCK writes `; key = ` (not the template).
                binding_source.insert(
                    key.clone(),
                    slicer_ir::ConfigValue::String(default_str.clone()),
                );
                pipeline_source.insert(key.clone(), slicer_ir::ConfigValue::String(String::new()));
            }
        }
    }

    // 5. Resolve the global fallback config from the pipeline source.
    //    pipeline_source has int/float defaults and empty-string sentinels â€” no multiline
    //    template values â€” so the CONFIG_BLOCK won't contain M190 or PRINT_END.
    let scoped = ingest_resolution_config(&pipeline_source, &config_bounds)
        .expect("typed config ingestion must succeed");
    let expansion = ExpansionContext {
        nozzle_diameter_mm: 0.4,
        ..ExpansionContext::default()
    };
    let default_resolved = resolve_scope_stack(
        config_bounds.registry(),
        &scoped,
        &ResolutionTarget::default(),
        &expansion,
    )
    .expect("global scope resolution must succeed");
    let resolved_configs_map = mesh_ir
        .objects
        .iter()
        .map(|object| {
            let target = ResolutionTarget {
                object_id: object.id.clone(),
                ..ResolutionTarget::default()
            };
            resolve_scope_stack(config_bounds.registry(), &scoped, &target, &expansion)
                .map(|config| (object.id.clone(), config))
        })
        .collect::<Result<_, _>>()
        .expect("per-object scope resolution must succeed");

    // 5b. Mirror production's `overlay_expanded_global` and
    //     `overlay_object_layer_planning` onto the plan source: layer-tier
    //     modules consume the expanded resolved defaults (notably `line_width`)
    //     and the v2 `PrePass::LayerPlanning` dispatch reads
    //     `layer_height:<id>`, `first_layer_height`, and `support_raft_layers`
    //     from the module ConfigView. Production supplies all of these from the
    //     unified resolver and `query_z_grid` rather than from the authored wire
    //     config. `or_insert` preserves the real machine-gcode-emit templates
    //     seeded above and any user override already in `binding_source`.
    let unexpanded_defaults = slicer_ir::ResolvedConfig::default().to_config_map();
    for (key, value) in default_resolved.to_config_map() {
        if unexpanded_defaults.get(&key) != Some(&value) {
            binding_source.entry(key).or_insert(value);
        }
    }
    let object_heights: BTreeMap<String, f64> = mesh_ir
        .objects
        .iter()
        .filter_map(|object| {
            object
                .world_z_extent
                .map(|(z_min, z_max)| (object.id.clone(), (z_max - z_min) as f64))
        })
        .collect();
    let object_layer_configs = query_z_grid(
        config_bounds.registry(),
        &scoped,
        &object_heights,
        &expansion,
    )
    .expect("typed Z-grid query must succeed");
    for object in &object_layer_configs {
        binding_source.insert(
            format!("object_height:{}", object.object_id),
            ConfigValue::Float(object.object_height),
        );
        binding_source.insert(
            format!("layer_height:{}", object.object_id),
            ConfigValue::Float(object.layer_height),
        );
    }
    if let Some(first) = object_layer_configs.first() {
        if object_layer_configs
            .iter()
            .all(|object| object.first_layer_height == first.first_layer_height)
        {
            binding_source.insert(
                "initial_layer_print_height".to_owned(),
                ConfigValue::Float(first.first_layer_height),
            );
        }
        if object_layer_configs
            .iter()
            .all(|object| object.support_raft_layers == first.support_raft_layers)
        {
            binding_source.insert(
                "support_raft_layers".to_owned(),
                ConfigValue::Int(i64::from(first.support_raft_layers)),
            );
        }
    }

    // Keep the CONFIG_BLOCK-driving pipeline source aligned with the same typed
    // planning values; string templates stay as the empty sentinels seeded above.
    for object in &object_layer_configs {
        pipeline_source.insert(
            format!("layer_height:{}", object.object_id),
            ConfigValue::Float(object.layer_height),
        );
    }
    if let Some(first) = object_layer_configs.first() {
        if object_layer_configs
            .iter()
            .all(|object| object.first_layer_height == first.first_layer_height)
        {
            pipeline_source.insert(
                "initial_layer_print_height".to_owned(),
                ConfigValue::Float(first.first_layer_height),
            );
        }
    }

    // 5c. Positional layer-planning records for the prepass dispatcher, mirroring
    //     production `layer_planning_objects` (crates/slicer-runtime/src/run.rs):
    //     `PrePass::LayerPlanning` dispatch validates one positional config per
    //     mesh object (`validate_layer_planning_object_configs`); a dispatcher
    //     built without them fails dispatch with a count mismatch.
    let layer_planning_objects = object_layer_configs
        .iter()
        // exhaustive: the harness must forward every typed layer-planning field.
        .map(|object| LayerPlanningObject {
            object_id: object.object_id.clone(),
            object_height: object.object_height,
            layer_height: object.layer_height,
            first_layer_height: object.first_layer_height,
            support_raft_layers: object.support_raft_layers,
            layer_zs: Vec::new(),
        })
        .collect();

    // 6. Build the execution plan using the binding_source (real defaults for module ConfigViews).
    //    `binding_source` is reified to a `ResolvedConfig` first: the binding entry point now
    //    takes the fully resolved config (Step 4a) and reads the merged `to_config_map`
    //    (`resolved_from` routes the machine-gcode keys and per-object keys through
    //    `extensions`, so the real template strings survive reification).
    //    Bindings/sorted_stages are cloned from the cached Arc<LiveModuleLoadOutput>
    //    (LiveModuleBinding is Clone; the inner instance_pool/wasm_component are Arc-backed).
    let mut diagnostics: Vec<LoadDiagnostic> = Vec::new();
    let plan = build_live_execution_plan(
        loaded.sorted_stages.clone(),
        loaded.bindings.clone(),
        &resolved_from(binding_source),
        None,
        Arc::new(Vec::<slicer_ir::GlobalLayer>::new()),
        Arc::new(HashMap::<RegionKey, RegionPlan>::new()),
        &mut diagnostics,
    )
    .expect("build_live_execution_plan must succeed");

    // 7. Construct the pipeline config with the real WASM dispatcher for all stages.
    let engine = Arc::clone(&loaded.engine);

    let wasm_handles: std::collections::HashMap<
        String,
        (
            Arc<slicer_wasm_host::WasmInstancePool>,
            Option<Arc<slicer_wasm_host::WasmComponent>>,
            Option<slicer_sdk::native::NativeStageEntry>,
        ),
    > = loaded
        .bindings
        .iter()
        .map(|b| {
            (
                b.module.id().to_string(),
                (Arc::clone(&b.instance_pool), b.wasm_component.clone(), None),
            )
        })
        .collect();

    let mut config = PipelineConfig {
        ..common::pipeline_config_base(
            mesh_ir,
            plan,
            // exhaustive: PipelineStageRunners explicit boundary fixture for this integration test
            PipelineStageRunners {
                prepass: Box::new(
                    WasmRuntimeDispatcher::new(Arc::clone(&engine))
                        .with_layer_planning_objects(layer_planning_objects),
                ),
                layer: Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
                finalization: Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
                postpass: Box::new(WasmRuntimeDispatcher::new(Arc::clone(&engine))),
                emitter: Box::new(
                    DefaultGCodeEmitter::new("pnp_cli-test 0.1.0".into())
                        .with_resolved_config(default_resolved.clone()),
                ),
                serializer: Box::new(DefaultGCodeSerializer::new()),
            },
        )
    };
    config.resolved_configs = Arc::new(resolved_configs_map);
    config.default_resolved_config = Arc::new(default_resolved);
    config.bounds = Arc::new(config_bounds);
    config.wasm_handles = wasm_handles;

    // 8. Run the pipeline. pipeline_source drives CONFIG_BLOCK generation.
    run_pipeline_with_raw_config(config, &pipeline_source, &NoopLayerProgressSink)
        .map(|output| output.gcode_text)
}

fn slice_default() -> String {
    slice_with_raw(HashMap::new())
}

/// Reify a raw source map into the `ResolvedConfig` a production run hands
/// to `build_live_execution_plan` (packet config-scope-resolution Step 4a):
/// `apply_cli_key` takes typed fields, and undeclared keys — here the
/// machine-gcode-emit schema keys, `object_height:<id>` / `layer_height:<id>`
/// per-object keys, and any module-contributed keys — route to `extensions`
/// exactly as the host resolver routes the `Ok(false)` fall-through
/// (crates/slicer-config/src/resolution.rs). Binding then reads the merged
/// `to_config_map`, so the real template strings in `binding_source` still
/// reach the module ConfigViews.
fn resolved_from(source: HashMap<ConfigKey, ConfigValue>) -> ResolvedConfig {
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

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// Helper: count exact occurrences of a substring
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
fn count_occurrences(haystack: &str, needle: &str) -> usize {
    let mut count = 0;
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(needle) {
        count += 1;
        start += pos + needle.len();
    }
    count
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// POSITIVE TESTS (10)
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// AC-1: default config; out.gcode contains canonical Cool Plate M190 S35,
/// M109 S200, and PRINT_START EXTRUDER=200 BED=35 each exactly once.
#[test]
fn start_gcode_default_substitutes() {
    let gcode = slice_default();

    assert_eq!(
        count_occurrences(&gcode, "M190 S35"),
        1,
        "M190 S35 must appear exactly once; gcode head:\n{}",
        &gcode[..gcode.len().min(600)]
    );
    assert_eq!(
        count_occurrences(&gcode, "M109 S200"),
        1,
        "M109 S200 must appear exactly once"
    );
    assert_eq!(
        count_occurrences(&gcode, "PRINT_START EXTRUDER=200 BED=35"),
        1,
        "PRINT_START EXTRUDER=200 BED=35 must appear exactly once"
    );
}

/// AC-2: default config; out.gcode contains exactly one PRINT_END;
/// no other line beginning with PRINT_ appears outside the start block.
#[test]
fn end_gcode_default_emits_print_end() {
    let gcode = slice_default();

    assert_eq!(
        count_occurrences(&gcode, "PRINT_END"),
        1,
        "PRINT_END must appear exactly once"
    );

    // No PRINT_START should appear in gcode except within the start block.
    // The start block is between HEADER_BLOCK_END and first M82/M83.
    let header_end = gcode.find("; HEADER_BLOCK_END").unwrap_or(0);
    let first_extrusion_mode = gcode[header_end..]
        .find("\nM82")
        .or_else(|| gcode[header_end..].find("\nM83"))
        .map(|p| header_end + p)
        .unwrap_or(gcode.len());

    let after_start_block = &gcode[first_extrusion_mode..];
    for line in after_start_block.lines() {
        assert!(
            !line.starts_with("PRINT_") || line.starts_with("PRINT_END"),
            "No PRINT_ command (other than PRINT_END) should appear after the start block; got: {line:?}"
        );
    }
}

/// AC-3: default config; byte-offset of M190 S35 is after HEADER_BLOCK_END,
/// before the first M82/M83 line, and before the first G1 with non-zero E token.
#[test]
fn start_block_position_before_extrusion_mode_and_first_g1() {
    let gcode = slice_default();

    let header_end_offset = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present â€” not yet emitted (red)");

    let m190_offset = gcode
        .find("M190 S35")
        .expect("M190 S35 must be present in gcode â€” not yet emitted (red)");

    // Find first M82 or M83
    let m82_offset = gcode.find("\nM82").map(|p| p + 1);
    let m83_offset = gcode.find("\nM83").map(|p| p + 1);
    let extrusion_mode_offset = match (m82_offset, m83_offset) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };
    let extrusion_mode_offset =
        extrusion_mode_offset.expect("M82 or M83 must be present â€” not yet emitted (red)");

    // Find first G1 with non-zero E
    let first_g1_e_offset = gcode
        .lines()
        .scan(0usize, |pos, line| {
            let line_start = *pos;
            *pos += line.len() + 1; // +1 for '\n'
            Some((line_start, line))
        })
        .find(|(_, line)| {
            if !line.starts_with("G1") {
                return false;
            }
            line.split_whitespace().any(|tok| {
                tok.starts_with('E') && tok[1..].parse::<f64>().map(|v| v != 0.0).unwrap_or(false)
            })
        })
        .map(|(offset, _)| offset)
        .expect("at least one G1 with non-zero E must exist â€” not yet emitted (red)");

    assert!(
        m190_offset > header_end_offset,
        "M190 offset ({m190_offset}) must be after HEADER_BLOCK_END ({header_end_offset})"
    );
    assert!(
        m190_offset < extrusion_mode_offset,
        "M190 offset ({m190_offset}) must be before first M82/M83 ({extrusion_mode_offset})"
    );
    assert!(
        m190_offset < first_g1_e_offset,
        "M190 offset ({m190_offset}) must be before first G1 with E ({first_g1_e_offset})"
    );
}

/// AC-4: default config; byte-offset of PRINT_END is after last G1 line,
/// and before CONFIG_BLOCK_START.
#[test]
fn end_block_position_after_last_g1_before_config_block() {
    let gcode = slice_default();

    let print_end_offset = gcode
        .find("PRINT_END")
        .expect("PRINT_END must be present â€” not yet emitted (red)");

    let config_start_offset = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present â€” not yet emitted (red)");

    // Find last G1 line offset
    let last_g1_offset = gcode
        .lines()
        .scan(0usize, |pos, line| {
            let line_start = *pos;
            *pos += line.len() + 1;
            Some((line_start, line))
        })
        .filter(|(_, line)| line.starts_with("G1"))
        .map(|(offset, _)| offset)
        .collect::<Vec<_>>()
        .into_iter()
        .last()
        .expect("at least one G1 must exist â€” not yet emitted (red)");

    assert!(
        print_end_offset > last_g1_offset,
        "PRINT_END offset ({print_end_offset}) must be after last G1 ({last_g1_offset})"
    );
    assert!(
        print_end_offset < config_start_offset,
        "PRINT_END offset ({print_end_offset}) must be before CONFIG_BLOCK_START ({config_start_offset})"
    );
}

/// AC-7: layer-change custom G-code is substituted and emitted once per layer.
#[test]
fn layer_change_gcode_fires_once_per_emitted_layer() {
    let mut raw = HashMap::new();
    raw.insert(
        ConfigKey::from("layer_change_gcode"),
        ConfigValue::String("; PNP_LAYER [layer_num] AT [layer_z]".to_string()),
    );

    let gcode = try_slice_with_raw(raw).expect("pipeline must succeed");
    let lines: Vec<&str> = gcode.lines().collect();

    let total_layers_line = lines
        .iter()
        .find(|line| line.starts_with("; total layer number:"))
        .expect("header must contain total layer number");
    let total_layers: usize = total_layers_line
        .strip_prefix("; total layer number:")
        .and_then(|value| value.trim().parse().ok())
        .expect("total layer number must be an integer");

    let marker_positions: Vec<usize> = lines
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (*line == ";LAYER_CHANGE").then_some(index))
        .collect();
    assert_eq!(
        marker_positions.len(),
        total_layers,
        "LAYER_CHANGE marker count must match the header total"
    );

    let injected_lines: Vec<&str> = lines
        .iter()
        .copied()
        .filter(|line| line.starts_with("; PNP_LAYER "))
        .collect();
    assert_eq!(
        injected_lines.len(),
        marker_positions.len(),
        "layer-change G-code must be emitted exactly once per LAYER_CHANGE marker"
    );

    for (layer_index, marker_position) in marker_positions.iter().enumerate() {
        let segment_end = marker_positions
            .get(layer_index + 1)
            .copied()
            .unwrap_or(lines.len());
        let segment_injections: Vec<&str> = lines[*marker_position..segment_end]
            .iter()
            .copied()
            .filter(|line| line.starts_with("; PNP_LAYER "))
            .collect();

        assert_eq!(
            segment_injections.len(),
            1,
            "layer {} must have exactly one custom G-code line",
            layer_index + 1
        );
        let expected_prefix = format!("; PNP_LAYER {} AT ", layer_index + 1);
        assert!(
            segment_injections[0].starts_with(&expected_prefix),
            "layer {} custom G-code must resolve [layer_num]: {:?}",
            layer_index + 1,
            segment_injections[0]
        );
        assert!(
            !segment_injections[0][expected_prefix.len()..]
                .trim()
                .is_empty(),
            "layer {} custom G-code must resolve [layer_z]",
            layer_index + 1
        );
    }

    let first_layer_z = injected_lines[0]
        .strip_prefix("; PNP_LAYER 1 AT ")
        .expect("first injected line must start with layer 1")
        .trim();
    assert!(
        !first_layer_z.is_empty(),
        "first line must read `; PNP_LAYER 1 AT <first-layer-z>`"
    );
}

#[test]
fn role_change_gcode_precedes_every_type_marker() {
    let raw = HashMap::from([(
        ConfigKey::from("change_extrusion_role_gcode"),
        ConfigValue::String("; PNP_ROLE [extrusion_role]".to_string()),
    )]);

    let gcode = slice_with_raw(raw);
    let lines: Vec<&str> = gcode.lines().collect();
    let type_markers: Vec<&str> = lines
        .iter()
        .filter_map(|line| line.strip_prefix(";TYPE:"))
        .collect();
    let role_line_count = lines
        .iter()
        .filter(|line| line.starts_with("; PNP_ROLE "))
        .count();

    assert_eq!(
        role_line_count,
        type_markers.len(),
        "role-change G-code count must match ;TYPE: marker count"
    );

    for (index, marker) in lines.iter().enumerate() {
        let Some(label) = marker.strip_prefix(";TYPE:") else {
            continue;
        };
        let previous = lines[..index]
            .iter()
            .rev()
            .find(|line| {
                let line = line.trim();
                !line.is_empty() && line != "\"\""
            })
            .expect("each ;TYPE: marker must have a preceding non-blank line");
        let expected = format!("; PNP_ROLE {label}");
        assert_eq!(
            *previous,
            expected,
            "role-change G-code must immediately precede ;TYPE:{label}; nearby lines: {:?}",
            &lines[index.saturating_sub(4)..=index]
        );
    }
}

/// AC-5: default config; exactly one of M82 or M83 appears between
/// HEADER_BLOCK_END and the first G1 extrusion move.
/// Regression sentry for M82/M83 promotion.
#[test]
fn extrusion_mode_still_emitted_after_promotion() {
    let gcode = slice_default();

    let header_end = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present â€” not yet emitted (red)");

    let first_g1_e_offset = gcode[header_end..]
        .lines()
        .scan(header_end, |pos, line| {
            let line_start = *pos;
            *pos += line.len() + 1;
            Some((line_start, line))
        })
        .find(|(_, line)| {
            if !line.starts_with("G1") {
                return false;
            }
            line.split_whitespace().any(|tok| {
                tok.starts_with('E') && tok[1..].parse::<f64>().map(|v| v != 0.0).unwrap_or(false)
            })
        })
        .map(|(offset, _)| offset)
        .unwrap_or(gcode.len());

    let region = &gcode[header_end..first_g1_e_offset];

    let m82_count = count_occurrences(region, "\nM82");
    let m83_count = count_occurrences(region, "\nM83");
    let total = m82_count + m83_count;

    assert_eq!(
        total, 1,
        "exactly one M82 or M83 must appear between HEADER_BLOCK_END and first G1+E; \
         found M82={m82_count}, M83={m83_count} in region:\n{region}"
    );
}

/// AC-6: user.json with machine_start_gcode override; the default template's
/// own commands disappear, while canonical `GCode::_do_export` still calls
/// `_print_first_layer_bed_temperature(wait = true)` ahead of the resolved
/// start template when it sets no bed temperature (`custom_gcode_sets_temperature`
/// is false), so the synthesized Cool Plate `M190 S35` is expected.
#[test]
fn user_override_replaces_default() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    raw.insert(
        "machine_start_gcode".to_string(),
        ConfigValue::String("G28 ; home all\nG1 Z5 F600".to_string()),
    );
    let gcode = slice_with_raw(raw);

    let header_end = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present â€” not yet emitted (red)");
    let m82_offset = gcode[header_end..]
        .find("\nM82")
        .map(|p| header_end + p + 1);
    let m83_offset = gcode[header_end..]
        .find("\nM83")
        .map(|p| header_end + p + 1);
    let extrusion_mode_end = match (m82_offset, m83_offset) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => gcode.len(),
    };

    let start_block = &gcode[header_end..extrusion_mode_end];

    assert_eq!(
        count_occurrences(start_block, "G28 ; home all"),
        1,
        "custom start gcode 'G28 ; home all' must appear exactly once in start block"
    );
    assert_eq!(
        count_occurrences(start_block, "G1 Z5 F600"),
        1,
        "custom start gcode 'G1 Z5 F600' must appear exactly once in start block"
    );

    assert_eq!(
        count_occurrences(
            start_block,
            "M190 S35 ; set bed temperature and wait for it to be reached"
        ),
        1,
        "canonical non-Klipper PrintStart synthesizes M190 from the plate default when the template sets no bed temperature; start block:\n{start_block}"
    );
    let m190_offset = start_block
        .find("M190 S35 ; set bed temperature and wait for it to be reached")
        .expect("synthesized M190 must be in the start block");
    let g28_offset = start_block
        .find("G28 ; home all")
        .expect("custom G28 must be in the start block");
    assert!(
        m190_offset < g28_offset,
        "synthesized M190 must precede the resolved machine_start_gcode"
    );
    assert!(
        !gcode.contains("M109"),
        "M109 must NOT appear when start gcode is overridden"
    );
    assert!(
        !gcode.contains("PRINT_START"),
        "PRINT_START must NOT appear when start gcode is overridden"
    );
}

/// AC-7: temperature values in substitution use overridden config values.
/// Bed temperature is now derived from the active plate's initial-layer vector
/// (`curr_bed_type` + `cool_plate_temp_initial_layer`), not the legacy scalar.
#[test]
fn substitution_uses_overridden_temp_values() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    // Both keys are declared by the registry; production ingestion coerces any
    // authored spelling (including the GUI's string numbering) to the declared
    // type before the module view is bound. This harness reifies the raw source
    // directly, so seed the post-ingestion types.
    raw.insert(
        "curr_bed_type".to_string(),
        ConfigValue::String("Cool Plate".to_string()),
    );
    raw.insert(
        "cool_plate_temp_initial_layer".to_string(),
        ConfigValue::Int(65),
    );
    raw.insert(
        "nozzle_temperature_initial_layer".to_string(),
        ConfigValue::Int(220),
    );
    let gcode = slice_with_raw(raw);

    assert_eq!(
        count_occurrences(&gcode, "M190 S65"),
        1,
        "M190 S65 must appear exactly once with overridden plate temp"
    );
    assert_eq!(
        count_occurrences(&gcode, "M109 S220"),
        1,
        "M109 S220 must appear exactly once with overridden nozzle temp"
    );
    assert_eq!(
        count_occurrences(&gcode, "PRINT_START EXTRUDER=220 BED=65"),
        1,
        "PRINT_START with overridden temps must appear exactly once"
    );

    // Negative intent: DEFAULT temperature values must not leak into
    // temperature-bearing commands. Scoped to M190/M109 and the PRINT_START
    // macro args — a bare substring check is brittle because other gcode
    // parameters legitimately collide with those digits (measured 2026-08-24:
    // an `M73 Q24 S60` progress line tripped the old `contains("S60")`).
    assert_eq!(
        count_occurrences(&gcode, "M190 S35"),
        0,
        "default Cool Plate bed temp must not appear in M190 when overridden to 65"
    );
    assert_eq!(
        count_occurrences(&gcode, "M109 S200"),
        0,
        "default nozzle temp must not appear in M109 when overridden to 220"
    );
    assert!(
        !gcode.contains("EXTRUDER=200"),
        "default EXTRUDER=200 must NOT appear when overridden"
    );
    assert!(
        !gcode.contains("BED=35"),
        "default BED=35 must NOT appear when overridden"
    );
}

/// AC-8 integration: an empty end template omits PRINT_END without deleting
/// the independent part-cooling shutdown. Raw-block omission is isolated in
/// `explicit_empty_end_template_emits_no_raw_end_block_and_preserves_shutdown`
/// (modules/core-modules/machine-gcode-emit/tests/machine_gcode_emit_tdd.rs).
#[test]
fn empty_end_gcode_preserves_cooling_shutdown() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    raw.insert(
        "machine_end_gcode".to_string(),
        ConfigValue::String(String::new()),
    );
    let gcode = slice_with_raw(raw);

    assert!(
        !gcode.contains("PRINT_END"),
        "PRINT_END must NOT appear when machine_end_gcode is empty"
    );

    // The tail belongs to several producers, not just machine-gcode-emit.
    // In particular, part-cooling must still turn the fan off after the moves.
    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present â€” not yet emitted (red)");

    let commands: Vec<&str> = gcode[..config_start].lines().collect();
    let last_move = commands
        .iter()
        .rposition(|line| line.starts_with("G1 "))
        .expect("fixture must contain a move");
    let shutdown = commands
        .iter()
        .rposition(|line| *line == "M107")
        .expect("empty machine_end_gcode must preserve cooling's M107");
    assert!(
        shutdown > last_move,
        "fan shutdown must follow the last move"
    );
}

/// A literal custom end block is still observable as executable output, not
/// just as a CONFIG_BLOCK value, while the default PRINT_END is replaced.
#[test]
fn custom_end_gcode_emits_literal_block_before_config_metadata() {
    let gcode = slice_with_raw(HashMap::from([(
        "machine_end_gcode".to_string(),
        ConfigValue::String("M104 S0 ; PNP_CUSTOM_END".to_string()),
    )]));
    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present");
    let commands: Vec<&str> = gcode[..config_start].lines().collect();
    let custom_positions: Vec<usize> = commands
        .iter()
        .enumerate()
        .filter_map(|(index, line)| (*line == "M104 S0 ; PNP_CUSTOM_END").then_some(index))
        .collect();
    assert_eq!(
        custom_positions.len(),
        1,
        "custom end block must execute once"
    );
    let last_move = commands
        .iter()
        .rposition(|line| line.starts_with("G1 "))
        .expect("fixture must contain a move");
    assert!(custom_positions[0] > last_move);
    assert!(
        !gcode.contains("PRINT_END"),
        "custom template replaces default"
    );
}

/// AC-9: fallback â€” each of the five config keys appears as a comment line
/// in the CONFIG_BLOCK of a default-config out.gcode.
#[test]
fn module_manifest_registers_five_keys_with_expected_types_and_defaults() {
    let gcode = slice_default();

    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present â€” not yet emitted (red)");
    let config_end = gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present â€” not yet emitted (red)");

    let config_block = &gcode[config_start..config_end];

    // Fallback check: each key appears in CONFIG_BLOCK as a comment line.
    assert!(
        config_block.contains("; machine_start_gcode ="),
        "CONFIG_BLOCK must contain '; machine_start_gcode =' key"
    );
    assert!(
        config_block.contains("; machine_end_gcode ="),
        "CONFIG_BLOCK must contain '; machine_end_gcode =' key"
    );
    assert!(
        config_block.contains("; bed_temperature_initial_layer_single = 60"),
        "CONFIG_BLOCK must contain '; bed_temperature_initial_layer_single = 60'"
    );
    assert!(
        config_block.contains("; nozzle_temperature_initial_layer = 200"),
        "CONFIG_BLOCK must contain '; nozzle_temperature_initial_layer = 200'"
    );
    assert!(
        config_block.contains("; nozzle_diameter = 0.4"),
        "CONFIG_BLOCK must contain '; nozzle_diameter = 0.4'"
    );
}

/// AC-10: default slicing run; each of the five key=value lines appears
/// exactly once in CONFIG_BLOCK.
#[test]
fn new_keys_appear_in_config_block() {
    let gcode = slice_default();

    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present â€” not yet emitted (red)");
    let config_end = gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present â€” not yet emitted (red)");

    let config_block = &gcode[config_start..config_end];

    for expected in &[
        "; machine_start_gcode =",
        "; machine_end_gcode =",
        "; bed_temperature_initial_layer_single = 60",
        "; nozzle_temperature_initial_layer = 200",
        "; nozzle_diameter = 0.4",
    ] {
        assert_eq!(
            count_occurrences(config_block, expected),
            1,
            "CONFIG_BLOCK must contain {expected:?} exactly once"
        );
    }
}

// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€
// NEGATIVE TESTS (3)
// â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€â”€

/// An unresolvable `[key]` must NOT fail the slice. A module's `ConfigView` is
/// scoped to its own manifest, so a template may legitimately reference a key
/// owned by a module that is not loaded in this pipeline; aborting would break
/// composition. The key is emitted verbatim (the module warns once).
#[test]
fn unknown_placeholder_passes_through_verbatim() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    raw.insert(
        "machine_start_gcode".to_string(),
        ConfigValue::String("TEMP [no_such_key] DONE".to_string()),
    );
    let gcode = match try_slice_with_raw(raw) {
        Ok(gcode) => gcode,
        Err(err) => panic!("slice must succeed with an unresolved placeholder; got: {err}"),
    };

    let header_end = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present");
    let m82_offset = gcode[header_end..]
        .find("\nM82")
        .map(|p| header_end + p + 1);
    let m83_offset = gcode[header_end..]
        .find("\nM83")
        .map(|p| header_end + p + 1);
    let extrusion_mode_end = match (m82_offset, m83_offset) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => gcode.len(),
    };
    let start_block = &gcode[header_end..extrusion_mode_end];

    assert!(
        start_block.contains("TEMP [no_such_key] DONE"),
        "the unresolved [key] must reach the emitted start block verbatim, \
         brackets included; start block was:\n{start_block}"
    );
}

/// `[nozzle_diameter]` is declared in the machine-gcode-emit manifest, so it
/// resolves end-to-end through the config sweep into the emitted start block.
#[test]
fn nozzle_diameter_macro_resolves_end_to_end() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    raw.insert(
        "machine_start_gcode".to_string(),
        ConfigValue::String("; nozzle is [nozzle_diameter]".to_string()),
    );
    let gcode = slice_with_raw(raw);

    let header_end = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present");
    let m82_offset = gcode[header_end..]
        .find("\nM82")
        .map(|p| header_end + p + 1);
    let m83_offset = gcode[header_end..]
        .find("\nM83")
        .map(|p| header_end + p + 1);
    let extrusion_mode_end = match (m82_offset, m83_offset) {
        (Some(a), Some(b)) => a.min(b),
        (Some(a), None) => a,
        (None, Some(b)) => b,
        (None, None) => gcode.len(),
    };

    let start_block = &gcode[header_end..extrusion_mode_end];

    assert_eq!(
        count_occurrences(start_block, "; nozzle is 0.4"),
        1,
        "[nozzle_diameter] must resolve to the schema default 0.4 in the start \
         block; start_block:\n{start_block}"
    );
}

/// Negative-2: unclosed bracket is treated as literal text; no panic; no infinite loop.
/// The literal must appear as actual gcode (not only in a CONFIG_BLOCK comment).
#[test]
fn unclosed_bracket_treated_as_literal() {
    let mut raw: HashMap<ConfigKey, ConfigValue> = HashMap::new();
    raw.insert(
        "machine_start_gcode".to_string(),
        ConfigValue::String("PREFIX [unclosed SUFFIX".to_string()),
    );
    // If the implementation loops infinitely on unclosed brackets, this test times out.
    let gcode = slice_with_raw(raw);

    // Must appear as a standalone gcode line (no leading "; ") â€” fails in red state
    // because machine_start_gcode is not yet emitted as actual gcode.
    let appears_as_gcode_line = gcode.lines().any(|l| l == "PREFIX [unclosed SUFFIX");

    assert!(
        appears_as_gcode_line,
        "unclosed bracket must appear as a gcode line (not only in a comment); \
         gcode head:\n{}",
        &gcode[..gcode.len().min(600)]
    );
}

/// Negative-3: start block content does not appear inside HEADER_BLOCK or CONFIG_BLOCK.
/// Checks that occurrences of \nM190 all lie outside those two block byte ranges.
#[test]
fn start_block_not_inside_other_blocks() {
    let gcode = slice_default();

    // Locate the two protected ranges
    let header_start = gcode.find("; HEADER_BLOCK_START").unwrap_or(0);
    let header_end = gcode
        .find("; HEADER_BLOCK_END")
        .expect("HEADER_BLOCK_END must be present â€” not yet emitted (red)")
        + "; HEADER_BLOCK_END".len();

    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present â€” not yet emitted (red)");
    let config_end = gcode
        .find("; CONFIG_BLOCK_END")
        .map(|p| p + "; CONFIG_BLOCK_END".len())
        .unwrap_or(gcode.len());

    // Find all occurrences of \nM190 (line-start M190)
    let mut search = 0;
    while let Some(rel) = gcode[search..].find("\nM190") {
        let pos = search + rel + 1; // position of 'M' in the file
        assert!(
            !(pos >= header_start && pos < header_end),
            "M190 at byte {pos} must NOT appear inside HEADER_BLOCK ({header_start}..{header_end})"
        );
        assert!(
            !(pos >= config_start && pos < config_end),
            "M190 at byte {pos} must NOT appear inside CONFIG_BLOCK ({config_start}..{config_end})"
        );
        search += rel + 1;
    }

    // The test requires M190 to exist somewhere outside the blocks.
    // If M190 doesn't exist at all, the feature is missing â€” assert it's present.
    assert!(
        gcode.contains("\nM190"),
        "M190 must appear somewhere in gcode (start block) â€” not yet emitted (red)"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// `printer_structure` time-lapse gate (wayfinder ticket 27 / P20)
//
// Proves the key crosses the live transport: `printer_structure` has no
// `ResolvedConfig` field, so it rides `ResolvedConfig::extensions` into
// `to_config_map()` and reaches the `machine-gcode-emit` guest's `ConfigView`.
// ─────────────────────────────────────────────────────────────────────────────

fn timelapse_line_count(structure: Option<&str>) -> usize {
    let mut raw = HashMap::new();
    raw.insert(
        ConfigKey::from("time_lapse_gcode"),
        ConfigValue::String("; PNP_TIMELAPSE".to_string()),
    );
    if let Some(structure) = structure {
        raw.insert(
            ConfigKey::from("printer_structure"),
            ConfigValue::String(structure.to_string()),
        );
    }
    let gcode = try_slice_with_raw(raw).expect("pipeline must succeed");
    gcode
        .lines()
        .filter(|line| line.trim() == "; PNP_TIMELAPSE")
        .count()
}

#[test]
fn printer_structure_gates_time_lapse_injection_end_to_end() {
    let default_count = timelapse_line_count(None);
    assert!(
        default_count > 0,
        "with no printer_structure set, time_lapse_gcode must still inject \
         (recorded divergence from canonical's undefined-structure suppression)"
    );

    assert_eq!(
        timelapse_line_count(Some("i3")),
        default_count,
        "psI3 is canonical's injecting structure, so an i3 printer must match \
         the ungated injection count"
    );

    assert_eq!(
        timelapse_line_count(Some("corexy")),
        0,
        "printer_structure = corexy is not psI3, so a single-tool print must \
         emit no time-lapse G-code — this is the behaviour change at a \
         non-default value that the key now drives"
    );
}
// ─────────────────────────────────────────────────────────────────────────────
// `is_multi_extruder` from the host-computed topology (ADR-0075 / DEV-168 (c))
//
// Canonical's gate is `(is_i3_printer && !m_spiral_vase) || is_multi_extruder`
// (`GCode::process_layer`, `GCode.cpp`), where `is_multi_extruder` is a printer
// property — `nozzle_diameter.size() > 1`, the physical extruder count — and
// not evidence read off the command stream.
//
// This test drives the production entry point (`run_slice` → `run_slice_shared`),
// so it fails unless the real driver hands the host-computed topology to the
// execution plan: `machine-gcode-emit` is a `PostPass` module with no
// `LayerSelection`, and it can only learn the count from
// `host-services.extruder-count`, answered from its bound `ConfigView`.
// ─────────────────────────────────────────────────────────────────────────────

fn time_lapse_line_count_via_run_slice(structure: &str, nozzles: &[&str]) -> usize {
    let mesh = load_model(&stl_fixture_path()).expect("fixture STL load must succeed");
    let mut overrides: HashMap<String, ConfigValue> = HashMap::new();
    overrides.insert(
        "time_lapse_gcode".to_string(),
        ConfigValue::String("; PNP_TIMELAPSE".to_string()),
    );
    overrides.insert(
        "printer_structure".to_string(),
        ConfigValue::String(structure.to_string()),
    );
    // Canonical writes `nozzle_diameter` as a `coFloats` array of strings; the
    // registry explodes it into one `Extruder(i)` value per entry, which is
    // what makes the print multi-extruder.
    overrides.insert(
        "nozzle_diameter".to_string(),
        ConfigValue::List(
            nozzles
                .iter()
                .map(|diameter| ConfigValue::String((*diameter).to_string()))
                .collect(),
        ),
    );

    let outcome = run_slice(SliceRunOptions {
        mesh: Arc::new(mesh),
        model_label: String::from("multi_extruder_time_lapse"),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: overrides,
        ..Default::default()
    })
    .expect("run_slice must succeed");

    outcome
        .gcode_text
        .lines()
        .filter(|line| line.trim() == "; PNP_TIMELAPSE")
        .count()
}

#[test]
fn multi_extruder_machine_injects_time_lapse_on_a_non_i3_printer() {
    let two_nozzles = time_lapse_line_count_via_run_slice("corexy", &["0.4", "0.6"]);
    assert!(
        two_nozzles > 0,
        "a two-nozzle corexy print is multi-extruder, so canonical injects          time-lapse even though the printer is not i3. Nothing was injected, so          machine-gcode-emit saw extruder_count() == 1: the host-computed topology          did not reach the PostPass leg's config view"
    );

    // Single-extruder control: same structure, same everything else, one nozzle.
    let one_nozzle = time_lapse_line_count_via_run_slice("corexy", &["0.4"]);
    assert_eq!(
        one_nozzle, 0,
        "a one-nozzle corexy print is neither i3 nor multi-extruder, so the          gate must stay closed"
    );
}

// ─────────────────────────────────────────────────────────────────────────────
// Packet 66 (P92) AC-9: full run_slice + CONFIG_BLOCK + rebuilt guest WASM
// ─────────────────────────────────────────────────────────────────────────────

fn p92_identity_transform() -> Transform3d {
    Transform3d {
        matrix: [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ],
    }
}

fn p92_cube(origin_x: f32, origin_y: f32, extent: f32) -> IndexedTriangleSet {
    let x0 = origin_x;
    let x1 = origin_x + extent;
    let y0 = origin_y;
    let y1 = origin_y + extent;
    let z0 = 0.0_f32;
    let z1 = extent;
    let point = |x: f32, y: f32, z: f32| Point3 { x, y, z };
    IndexedTriangleSet {
        vertices: vec![
            point(x0, y0, z0),
            point(x1, y0, z0),
            point(x1, y1, z0),
            point(x0, y1, z0),
            point(x0, y0, z1),
            point(x1, y0, z1),
            point(x1, y1, z1),
            point(x0, y1, z1),
        ],
        indices: vec![
            0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7,
            6, 3, 0, 4, 3, 4, 7,
        ],
    }
}

fn p92_mesh_object(id: &str, origin_x: f32, tool_one: bool) -> ObjectMesh {
    let mesh = p92_cube(origin_x, 0.0, 4.0);
    let paint_data = tool_one.then(|| FacetPaintData {
        layers: vec![PaintLayer {
            semantic: PaintSemantic::Material,
            facet_values: vec![Some(PaintValue::ToolIndex(1)); mesh.indices.len() / 3],
            strokes: vec![],
        }],
    });
    ObjectMesh {
        id: id.to_string(),
        mesh,
        transform: p92_identity_transform(),
        world_z_extent: Some((0.0, 4.0)),
        paint_data,
        ..Default::default()
    }
}

fn p92_two_tool_mesh() -> Arc<MeshIR> {
    Arc::new(MeshIR {
        objects: vec![
            p92_mesh_object("p92-tool-zero", 0.0, false),
            p92_mesh_object("p92-tool-one", 10.0, true),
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

fn p92_list(values: &[&str]) -> ConfigValue {
    ConfigValue::List(
        values
            .iter()
            .map(|value| ConfigValue::String((*value).to_string()))
            .collect(),
    )
}

fn p92_run_slice(mesh: Arc<MeshIR>, overrides: HashMap<String, ConfigValue>) -> String {
    run_slice(SliceRunOptions {
        mesh,
        model_label: String::from("p92-thermal-end-to-end"),
        module_dirs: vec![core_modules_dir()],
        no_default_module_paths: true,
        config_overrides: overrides,
        ..Default::default()
    })
    .expect("run_slice must succeed")
    .gcode_text
}

#[test]
fn two_tool_thermal_chamber_and_exhaust_end_to_end() {
    let overrides: HashMap<String, ConfigValue> = HashMap::from([
        (
            "machine_start_gcode".to_string(),
            ConfigValue::String("START_MARKER_TWO_TOOL".to_string()),
        ),
        (
            "machine_end_gcode".to_string(),
            ConfigValue::String("END_MARKER_TWO_TOOL".to_string()),
        ),
        ("nozzle_temperature".to_string(), p92_list(&["210", "235"])),
        ("chamber_temperature".to_string(), p92_list(&["0", "45"])),
        (
            "activate_chamber_temp_control".to_string(),
            p92_list(&["false", "true"]),
        ),
        (
            "activate_air_filtration".to_string(),
            p92_list(&["true", "false"]),
        ),
        (
            "during_print_exhaust_fan_speed".to_string(),
            p92_list(&["40", "80"]),
        ),
        (
            "activate_air_filtration_on_completion".to_string(),
            p92_list(&["false", "false"]),
        ),
    ]);
    let gcode = p92_run_slice(p92_two_tool_mesh(), overrides);

    // Start: M191 S45 before the start G-code, then M106 P3 S102 after it.
    let m191 = "M191 S45 ;set chamber_temperature and wait for it to be reached";
    let start_p3 = "M106 P3 S102 ; enable exhaust fan ";
    let m191_at = gcode.find(m191).unwrap_or_else(|| {
        panic!(
            "M191 S45 must be emitted; gcode head:\n{}",
            &gcode[..gcode.len().min(1200)]
        )
    });
    let start_at = gcode
        .find("START_MARKER_TWO_TOOL")
        .expect("custom start marker must execute");
    let start_p3_at = gcode.find(start_p3).unwrap_or_else(|| {
        panic!(
            "start M106 P3 S102 must be emitted; gcode head:\n{}",
            &gcode[..gcode.len().min(1200)]
        )
    });
    assert!(
        m191_at < start_at && start_at < start_p3_at,
        "expected M191 < START < M106 P3 S102, got indices {m191_at}, {start_at}, {start_p3_at}"
    );
    assert_eq!(
        count_occurrences(&gcode, m191),
        1,
        "M191 S45 must appear exactly once"
    );
    assert_eq!(
        count_occurrences(&gcode, start_p3),
        1,
        "start M106 P3 S102 must appear exactly once"
    );

    // Layer-2 M104 for each used tool differing from the 200 default.
    assert_eq!(
        count_occurrences(&gcode, "M104 T0 S210"),
        1,
        "tool 0 must emit M104 T0 S210 once on layer 2"
    );
    assert_eq!(
        count_occurrences(&gcode, "M104 T1 S235"),
        1,
        "tool 1 must emit M104 T1 S235 once on layer 2"
    );

    // End: M141 S0 after end G-code, with no trailing P3 (on_completion false).
    let end_marker = gcode
        .find("END_MARKER_TWO_TOOL")
        .expect("custom end marker must execute");
    let m141 = "M141 S0;set chamber_temperature";
    let m141_at = gcode.find(m141).unwrap_or_else(|| {
        panic!(
            "M141 S0 must be emitted; gcode tail:\n{}",
            &gcode[gcode.len().saturating_sub(1200)..]
        )
    });
    assert!(
        end_marker < m141_at,
        "M141 S0 ({m141_at}) must follow end G-code ({end_marker})"
    );
    assert_eq!(
        count_occurrences(&gcode, m141),
        1,
        "M141 S0 must appear exactly once"
    );
    let tail_after_m141 = &gcode[m141_at..];
    assert!(
        !tail_after_m141.contains("M106 P3"),
        "on_completion = false must leave no trailing M106 P3 after M141 S0"
    );

    // CONFIG_BLOCK carries comma-separated per-tool vectors.
    let config_start = gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present");
    let config_end = gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present");
    let block = &gcode[config_start..config_end];
    assert!(
        block.contains("; nozzle_temperature = 210,235"),
        "CONFIG_BLOCK must contain comma-separated nozzle_temperature 210,235"
    );
    assert!(
        block.contains("; chamber_temperature = 0,45"),
        "CONFIG_BLOCK must contain comma-separated chamber_temperature 0,45"
    );
}

#[test]
fn single_tool_default_slice_stays_silent_on_p92_commands() {
    let mesh = Arc::new(load_model(&stl_fixture_path()).expect("fixture STL load must succeed"));
    let gcode = p92_run_slice(mesh, HashMap::new());
    for forbidden in ["M104 ", "M104 T", "M191", "M141", "M106 P2", "M106 P3"] {
        assert!(
            !gcode.contains(forbidden),
            "single-tool default slice must stay silent on {forbidden:?}; gcode head:\n{}",
            &gcode[..gcode.len().min(1200)]
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Packet 72 AC-6: fast-purge keys omitted from CONFIG_BLOCK; Default output is
// byte-identical to an explicit-default slice.
// ─────────────────────────────────────────────────────────────────────────────

#[test]
fn fast_purge_keys_omitted_from_config_block() {
    let default_gcode = p92_run_slice(p92_two_tool_mesh(), HashMap::new());
    let config_start = default_gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present");
    let config_end = default_gcode
        .find("; CONFIG_BLOCK_END")
        .expect("CONFIG_BLOCK_END must be present");
    let block = &default_gcode[config_start..config_end];
    for key in [
        "prime_volume_mode",
        "flush_multiplier_fast",
        "filament_flush_temp_fast",
    ] {
        assert!(
            !block.contains(&format!("; {key} =")),
            "{key} must be absent from CONFIG_BLOCK (GCode::append_full_config banned_keys); block head:\n{}",
            &block[..block.len().min(800)]
        );
    }

    let explicit_default = p92_run_slice(
        p92_two_tool_mesh(),
        HashMap::from([
            (
                "prime_volume_mode".to_string(),
                ConfigValue::String("Default".to_string()),
            ),
            ("flush_multiplier_fast".to_string(), ConfigValue::Float(1.2)),
            (
                "filament_flush_temp_fast".to_string(),
                ConfigValue::List(vec![ConfigValue::Int(0), ConfigValue::Int(0)]),
            ),
        ]),
    );
    assert_eq!(
        default_gcode, explicit_default,
        "prime_volume_mode = Default must be byte-identical to the default slice"
    );

    // Non-default fast-purge values still stay out of CONFIG_BLOCK.
    let fast_gcode = p92_run_slice(
        p92_two_tool_mesh(),
        HashMap::from([
            (
                "prime_volume_mode".to_string(),
                ConfigValue::String("Fast".to_string()),
            ),
            ("flush_multiplier_fast".to_string(), ConfigValue::Float(1.5)),
            (
                "filament_flush_temp_fast".to_string(),
                ConfigValue::List(vec![ConfigValue::Int(265), ConfigValue::Int(0)]),
            ),
        ]),
    );
    let fast_block = &fast_gcode[fast_gcode
        .find("; CONFIG_BLOCK_START")
        .expect("CONFIG_BLOCK_START must be present")
        ..fast_gcode
            .find("; CONFIG_BLOCK_END")
            .expect("CONFIG_BLOCK_END must be present")];
    for key in [
        "prime_volume_mode",
        "flush_multiplier_fast",
        "filament_flush_temp_fast",
    ] {
        assert!(
            !fast_block.contains(&format!("; {key} =")),
            "{key} must be absent from CONFIG_BLOCK even in Fast mode"
        );
    }
}
