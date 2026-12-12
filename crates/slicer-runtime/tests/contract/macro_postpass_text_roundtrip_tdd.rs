//! TASK-109 round-trip witness: a guest authored purely via
//! `#[slicer_module]` (no hand-rolled `wit_bindgen::generate!` +
//! `export!(Component)`) must round-trip through
//! `WasmRuntimeDispatcher::run_text_postprocess` for the documented
//! `PostPass::TextPostProcess` world (docs/03 wit/world-postpass.wit;
//! docs/05 Â§Module Entry Point).
//!
//! Proves the macro-generated typed export path is real: input text is
//! seen by the user's trait method, the `ConfigView` is pre-filtered
//! and typed (key/value accessors return real values), and the typed
//! `Result<String, ModuleError>` surface round-trips back through the
//! component-model boundary into the host.
//!
//! Test guest source: `test-guests/sdk-postpass-text-guest/`. Its
//! `lib.rs` contains only `#[slicer_module] impl PostpassModule for
//! SdkPostpassTextModule { ... }` â€” no `wit_bindgen::generate!` /
//! `export!` is written by hand, so any failure here means the macro's
//! emitted glue is not actually wiring the typed export.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::Arc;

use slicer_ir::{ConfigValue, ConfigView, StageId};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::{
    Blackboard, CompiledModuleBuilder, LoadedModule, LoadedModuleBuilder, PostpassOutput,
    PostpassStageRunner, WasmRuntimeDispatcher,
};

use crate::common::{postpass_input, wasm_cache, TestModuleBundle};

fn semver(major: u32, minor: u32, patch: u32) -> slicer_ir::SemVer {
    slicer_ir::SemVer {
        major,
        minor,
        patch,
    }
}

fn make_loaded_module(id: &str, stage: &str) -> LoadedModule {
    LoadedModuleBuilder::new(
        id,
        semver(1, 0, 0),
        stage,
        slicer_schema::TIER_POSTPASS,
        std::path::PathBuf::from("/dev/null"),
    )
    .min_host_version(semver(0, 1, 0))
    .min_ir_schema(semver(1, 0, 0))
    .max_ir_schema(semver(2, 0, 0))
    .build()
}

fn empty_mesh_ir() -> Arc<slicer_ir::MeshIR> {
    Arc::new(slicer_ir::MeshIR {
        schema_version: slicer_ir::SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        objects: Vec::new(),
        build_volume: slicer_ir::BoundingBox3 {
            min: slicer_ir::Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: slicer_ir::Point3 {
                x: 1.0,
                y: 1.0,
                z: 1.0,
            },
        },
    })
}

fn make_module_with_config(
    module_id: &str,
    component: Arc<slicer_runtime::WasmComponent>,
    config: ConfigView,
) -> TestModuleBundle {
    let loaded = make_loaded_module(module_id, "PostPass::TextPostProcess");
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
        .expect("build instance pool"),
    );
    let module = CompiledModuleBuilder::new(module_id)
        .config_view(Arc::new(config))
        .build();
    TestModuleBundle {
        module,
        pool,
        component: Some(component),
    }
}

fn text_of(out: PostpassOutput) -> String {
    match out {
        PostpassOutput::TextSuccess { text } => text,
        other => panic!("expected TextSuccess, got {other:?}"),
    }
}

#[test]
fn macro_authored_guest_round_trips_text_with_default_prefix() {
    // No `postpass_text_prefix` in config â€” the trait body falls back
    // to its default prefix, proving the macro-emitted export actually
    // reached the trait method (placeholder shims would return nothing
    // useful here).
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let component = wasm_cache::compiled_guest("sdk-postpass-text-guest");

    let module = make_module_with_config(
        "com.test.sdk-postpass-text-default",
        component,
        ConfigView::new(),
    );
    let bb = Blackboard::new(empty_mesh_ir(), 0);

    let stage: StageId = "PostPass::TextPostProcess".to_string();
    let out = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "G1 X0 Y0\n".to_string(),
            )
            .expect("macro-emitted glue must round-trip text successfully"),
    );

    assert_eq!(out, ";; task-109 guest: G1 X0 Y0\n");
}

/// ADR-0075 (AC-9), WASM leg: the per-tool child views must reach a real
/// guest, not only the host-side `ConfigView` helpers.
///
/// The guest reads `config.for_tool(1)` from the `ConfigView` the macro's
/// `__slicer_adapt_config` hydrates. That hydration loops
/// `host::tool_count()` and calls the WIT `config-view.for-tool(i)`, so this
/// test only passes if all four links hold in a compiled component: the
/// `host-services.tool-count` answer, the WIT `for-tool` resource call, the
/// flat child adaptation, and the guest-side `slicer_ir::ConfigView` accessor.
#[test]
fn macro_authored_guest_reads_a_per_tool_child_view() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let component = wasm_cache::compiled_guest("sdk-postpass-text-guest");

    let mut root_fields: HashMap<String, ConfigValue> = HashMap::new();
    root_fields.insert(
        "postpass_text_prefix".to_string(),
        ConfigValue::String("[root] ".to_string()),
    );
    let mut tool_fields: HashMap<String, ConfigValue> = HashMap::new();
    tool_fields.insert(
        "postpass_text_prefix".to_string(),
        ConfigValue::String("[tool1] ".to_string()),
    );
    let view = ConfigView::from_map(root_fields)
        .with_scoped_views(
            std::collections::BTreeMap::from([(1u32, ConfigView::from_map(tool_fields))]),
            std::collections::BTreeMap::new(),
        )
        .with_topology(slicer_ir::ConfigTopology {
            tool_count: 2,
            extruder_count: 1,
            filament_map: vec![0, 0],
        });

    let module = make_module_with_config("com.test.sdk-postpass-text-per-tool", component, view);
    let bb = Blackboard::new(empty_mesh_ir(), 0);

    let stage: StageId = "PostPass::TextPostProcess".to_string();
    let out = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "G1 X0 Y0
"
                .to_string(),
            )
            .expect("macro-emitted glue must round-trip text successfully"),
    );

    assert_eq!(
        out, "[tool1] G1 X0 Y0
",
        "the guest saw no tool-1 child view, so the per-tool tier did not cross          the WASM boundary (host-services.tool-count, config-view.for-tool, or          the macro's hydration loop)"
    );
}

/// Control for the test above (and for AC-N5 on the WASM leg): a print with a
/// single tool has no child views, so the guest must fall back to the root
/// view instead of inventing a per-tool one.
#[test]
fn macro_authored_guest_sees_no_child_view_on_a_single_tool_print() {
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let component = wasm_cache::compiled_guest("sdk-postpass-text-guest");

    let mut root_fields: HashMap<String, ConfigValue> = HashMap::new();
    root_fields.insert(
        "postpass_text_prefix".to_string(),
        ConfigValue::String("[root] ".to_string()),
    );
    let view = ConfigView::from_map(root_fields).with_topology(slicer_ir::ConfigTopology {
        tool_count: 1,
        extruder_count: 1,
        filament_map: vec![0],
    });

    let module = make_module_with_config("com.test.sdk-postpass-text-single-tool", component, view);
    let bb = Blackboard::new(empty_mesh_ir(), 0);

    let stage: StageId = "PostPass::TextPostProcess".to_string();
    let out = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "G1 X0 Y0
"
                .to_string(),
            )
            .expect("macro-emitted glue must round-trip text successfully"),
    );

    assert_eq!(
        out,
        "[root] G1 X0 Y0
"
    );
}

#[test]
fn macro_authored_guest_round_trips_typed_config_string_value() {
    // Supplying a declared-key config entry must reach the trait
    // method through the wit-bindgen ConfigView resource, be adapted
    // back into `slicer_ir::ConfigView`, and be readable via the
    // typed `get_string` accessor in the guest's trait body.
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let component = wasm_cache::compiled_guest("sdk-postpass-text-guest");

    let mut fields: HashMap<String, ConfigValue> = HashMap::new();
    fields.insert(
        "postpass_text_prefix".to_string(),
        ConfigValue::String("[stamped] ".to_string()),
    );
    let module = make_module_with_config(
        "com.test.sdk-postpass-text-stamped",
        component,
        ConfigView::from_map(fields),
    );
    let bb = Blackboard::new(empty_mesh_ir(), 0);

    let stage: StageId = "PostPass::TextPostProcess".to_string();
    let out = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "M104 S200\n".to_string(),
            )
            .expect("macro-emitted glue + typed string config must round-trip"),
    );

    assert_eq!(out, "[stamped] M104 S200\n");
}

#[test]
fn macro_authored_guest_is_deterministic_across_repeated_dispatch_calls() {
    // Same module / same input text / same config must produce
    // byte-identical output on every dispatch invocation.
    let engine = wasm_cache::shared_engine();
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
    let component = wasm_cache::compiled_guest("sdk-postpass-text-guest");

    let module = make_module_with_config(
        "com.test.sdk-postpass-text-det",
        component,
        ConfigView::new(),
    );
    let bb = Blackboard::new(empty_mesh_ir(), 0);
    let stage: StageId = "PostPass::TextPostProcess".to_string();

    let a = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "; A\n".to_string(),
            )
            .unwrap(),
    );
    let b = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "; A\n".to_string(),
            )
            .unwrap(),
    );
    let c = text_of(
        dispatcher
            .run_text_postprocess(
                &stage,
                &module.as_live(),
                postpass_input(&bb),
                "; A\n".to_string(),
            )
            .unwrap(),
    );
    assert_eq!(a, b);
    assert_eq!(b, c);
    assert!(
        a.ends_with("; A\n"),
        "macro-glue must preserve input text suffix: {a:?}"
    );
}
