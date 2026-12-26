#![allow(missing_docs)]

use std::path::PathBuf;
use std::sync::Arc;

use slicer_ir::{
    ConfigView, ExPolygon, GlobalLayer, Point2, Polygon, SemVer, SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};
use traditional_support::TraditionalSupport;

use crate::common::{
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants::{assert_parity_structural, ParityTolerance},
    support_wedge,
};

fn support_slice() -> SliceIR {
    SliceIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 0,
        z: 0.2,
        regions: vec![SlicedRegion {
            object_id: "obj-0".to_string(),
            region_id: 0,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: 10_000, y: 0 },
                        Point2 {
                            x: 10_000,
                            y: 10_000,
                        },
                        Point2 { x: 0, y: 10_000 },
                    ],
                },
                holes: Vec::new(),
            }],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    }
}

#[test]
fn integrated_parity_traditional_support() {
    let config = Arc::new(ConfigView::from_map(std::collections::HashMap::from([
        (
            "enable_support".to_string(),
            slicer_ir::ConfigValue::Bool(true),
        ),
        (
            "support_density".to_string(),
            slicer_ir::ConfigValue::Float(20.0),
        ),
        ("line_width".to_string(), slicer_ir::ConfigValue::Float(0.4)),
        // Bound-view shape (packet 06 5c-prime): the contract-required reads
        // (`from_config` / `run_support`) at manifest defaults
        // (traditional-support.toml `[config.schema]`).
        (
            "nozzle_diameter".to_string(),
            slicer_ir::ConfigValue::Float(0.4),
        ),
        (
            "support_base_pattern_spacing".to_string(),
            slicer_ir::ConfigValue::Float(2.5),
        ),
        (
            "layer_height".to_string(),
            slicer_ir::ConfigValue::Float(0.2),
        ),
        // Fail-closed migration keys (traditional-support.toml manifest
        // defaults).
        (
            "support_angle".to_string(),
            slicer_ir::ConfigValue::Float(60.0),
        ),
        (
            "support_speed".to_string(),
            slicer_ir::ConfigValue::Float(50.0),
        ),
        (
            "support_interface_spacing".to_string(),
            slicer_ir::ConfigValue::Float(0.4),
        ),
        (
            "support_bottom_interface_spacing".to_string(),
            slicer_ir::ConfigValue::Float(0.4),
        ),
        (
            "support_interface_flow".to_string(),
            slicer_ir::ConfigValue::Percent(100.0),
        ),
        (
            "support_style".to_string(),
            slicer_ir::ConfigValue::String("default".into()),
        ),
        (
            "support_interface_loop_pattern".to_string(),
            slicer_ir::ConfigValue::Bool(false),
        ),
    ])));
    // Packet 222 removed traditional-support's missing-plan scan-line filler:
    // it `continue`s when `support_plan_entries_for` is empty, so a bare
    // Blackboard now yields no `SupportIR` and the harness's `expect("… commit")`
    // panicked. Commit the plan the renderer is contractually required to consume.
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    bb.commit_support_plan(support_wedge::single_region_support_plan(
        "traditional",
        "obj-0",
        0,
        0,
        0.2,
        support_wedge::square_expolygon(10.0),
    ))
    .expect("commit_support_plan must succeed");
    let mut wasm_arena = LayerArena::new();
    let mut native_arena = LayerArena::new();
    wasm_arena
        .set_slice(support_slice())
        .expect("set wasm slice");
    native_arena
        .set_slice(support_slice())
        .expect("set native slice");
    let layer = GlobalLayer {
        index: 0,
        z: 0.2,
        ..Default::default()
    };
    let stage: StageId = "Layer::Support".to_string();
    let mut region_map = slicer_ir::RegionMapIR::default();
    let mut resolved = slicer_ir::ResolvedConfig {
        line_width: 0.4,
        layer_height: 0.2,
        ..Default::default()
    };
    for (key, value) in config.iter_entries() {
        if !resolved
            .apply_cli_key(key, value)
            .expect("resolve fixture config")
        {
            resolved.extensions.insert(key.into(), value.clone());
        }
    }
    let config_id = region_map.intern_config(resolved);
    for region in &wasm_arena.slice().expect("staged fixture slice").regions {
        region_map.entries.insert(
            slicer_ir::RegionKey {
                global_layer_index: layer.index,
                object_id: region.object_id.clone(),
                region_id: if region.variant_chain.is_empty() {
                    region.region_id
                } else {
                    region.region_id / 1_000_000
                },
                variant_chain: region.variant_chain.clone(),
            },
            slicer_ir::RegionPlan {
                config: config_id,
                ..Default::default()
            },
        );
    }
    bb.commit_region_map(Arc::new(region_map))
        .expect("commit fixture region map");
    let selection_module =
        slicer_runtime::CompiledModuleBuilder::new("com.core.traditional-support")
            .claims(vec!["support-generator".into()])
            .config_view(Arc::clone(&config))
            .build();
    let selection_index = crate::common::selection_for_module(
        &stage,
        &layer,
        &selection_module,
        &bb,
        wasm_arena.slice(),
        None,
    )
    .expect("build fixture selection index");
    let selection = selection_index
        .selection_for(layer.index, selection_module.module_id())
        .expect("fixture layer selection");
    let (native, wasm) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.traditional-support".into(),
            wasm_path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/traditional-support/traditional-support.wasm"),
            stage: stage.clone(),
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
            tier: String::new(),
            claims: vec!["support-generator".into()],
            config: Arc::clone(&config),
            native_entry: TraditionalSupport::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let wasm = LayerStageRunner::run_stage(
                dispatcher,
                &stage,
                &layer,
                wasm_live,
                crate::common::layer_input(&bb, &wasm_arena, selection),
            )
            .expect("wasm dispatch")
            .expect("wasm commit");
            let native = LayerStageRunner::run_stage(
                dispatcher,
                &stage,
                &layer,
                native_live,
                crate::common::layer_input(&bb, &native_arena, selection),
            )
            .expect("native dispatch")
            .expect("native commit");
            (native, wasm)
        },
    );
    assert_parity_structural(&native, &wasm, ParityTolerance::default(), 0.4)
        .expect("traditional support native/wasm parity");
}
