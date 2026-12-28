#![allow(missing_docs)]

use std::sync::Arc;

use slicer_ir::{
    ConfigView, ExPolygon, GlobalLayer, Point2, Polygon, SemVer, SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};
use top_surface_ironing::TopSurfaceIroning;

use crate::common::{
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants::{assert_parity_structural, ParityTolerance},
};

fn non_empty_slice() -> SliceIR {
    let polygon = ExPolygon {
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
    };
    SliceIR {
        schema_version: SemVer {
            major: 3,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 5,
        z: 1.0,
        regions: vec![SlicedRegion {
            object_id: "parity-object".to_string(),
            region_id: 0,
            polygons: vec![polygon.clone()],
            top_solid_fill: vec![polygon.clone()],
            top_surface_polygons: vec![polygon],
            top_shell_index: Some(0),
            ..Default::default()
        }],
    }
}

#[test]
fn integrated_parity_top_surface_ironing() {
    let config = Arc::new(ConfigView::from_map(std::collections::HashMap::from([
        (
            "ironing_type".to_string(),
            slicer_ir::ConfigValue::String("topmost".into()),
        ),
        (
            "ironing_angle".to_string(),
            slicer_ir::ConfigValue::Float(0.0),
        ),
        (
            "ironing_angle_fixed".to_string(),
            slicer_ir::ConfigValue::Bool(false),
        ),
        (
            "ironing_inset".to_string(),
            slicer_ir::ConfigValue::Float(0.0),
        ),
        (
            "infill_direction".to_string(),
            slicer_ir::ConfigValue::Float(45.0),
        ),
        (
            "ironing_spacing".to_string(),
            slicer_ir::ConfigValue::Float(0.2),
        ),
        (
            "ironing_speed".to_string(),
            slicer_ir::ConfigValue::Float(20.0),
        ),
        (
            // coPercent magnitude (10 = 10%) — canonical `ironing_flow`
            // domain, `PrintConfigDef::init_fff_params`
            // (`OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`).
            "ironing_flow".to_string(),
            slicer_ir::ConfigValue::Float(10.0),
        ),
        // Declared string key (top-surface-ironing.toml, enum
        // default "rectilinear") — a fail-closed required read since the
        // guest's config-literal fallbacks were migrated to require_*.
        (
            "ironing_pattern".to_string(),
            slicer_ir::ConfigValue::String("rectilinear".into()),
        ),
    ])));
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    let mut wasm_arena = LayerArena::new();
    let mut native_arena = LayerArena::new();
    wasm_arena
        .set_slice(non_empty_slice())
        .expect("set wasm slice");
    native_arena
        .set_slice(non_empty_slice())
        .expect("set native slice");
    let layer = GlobalLayer {
        index: 5,
        z: 1.0,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".to_string();
    let mut region_map = slicer_ir::RegionMapIR::default();
    let mut resolved = slicer_ir::ResolvedConfig {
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
        slicer_runtime::CompiledModuleBuilder::new("com.core.top-surface-ironing")
            .claims(vec!["claim:ironing".into()])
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
            module_id: "com.core.top-surface-ironing".into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/top-surface-ironing/top-surface-ironing.wasm"),
            stage: "Layer::Infill".into(),
            version: SemVer {
                major: 1,
                minor: 0,
                patch: 0,
            },
            min_ir_schema: SemVer {
                major: 3,
                minor: 0,
                patch: 0,
            },
            max_ir_schema: SemVer {
                major: 5,
                minor: 0,
                patch: 0,
            },
            tier: String::new(),
            claims: vec!["claim:ironing".into()],
            config,
            native_entry: TopSurfaceIroning::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
            let mut wasm_input = crate::common::layer_input(&bb, &wasm_arena, selection);
            let mut native_input = crate::common::layer_input(&bb, &native_arena, selection);
            wasm_input.paint_regions = Some(());
            native_input.paint_regions = Some(());
            let wasm =
                LayerStageRunner::run_stage(dispatcher, &stage, &layer, wasm_live, wasm_input)
                    .expect("wasm dispatch")
                    .expect("wasm commit");
            let native =
                LayerStageRunner::run_stage(dispatcher, &stage, &layer, native_live, native_input)
                    .expect("native dispatch")
                    .expect("native commit");
            (native, wasm)
        },
    );
    assert_parity_structural(&native, &wasm, ParityTolerance::default(), 0.4)
        .expect("top surface ironing native/wasm parity");
}
