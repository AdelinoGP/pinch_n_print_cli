#![allow(missing_docs)]

use std::sync::Arc;

use gyroid_infill::GyroidInfill;
use slicer_ir::{
    ConfigView, ExPolygon, GlobalLayer, Point2, Polygon, RegionKey, RegionMapIR, RegionPlan,
    ResolvedConfig, SemVer, SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};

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
            ],
        },
        holes: Vec::new(),
    };
    SliceIR {
        schema_version: SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 5,
        z: 1.0,
        regions: vec![SlicedRegion {
            object_id: "parity-object".to_string(),
            region_id: 0,
            polygons: vec![polygon.clone()],
            infill_areas: vec![polygon.clone()],
            sparse_infill_area: vec![polygon],
            ..Default::default()
        }],
    }
}

#[test]
fn integrated_parity_gyroid_infill() {
    for extra in [
        Vec::new(),
        vec![
            ("fill_multiline".to_string(), slicer_ir::ConfigValue::Int(2)),
            (
                "align_infill_direction_to_model".to_string(),
                slicer_ir::ConfigValue::Bool(true),
            ),
            (
                "model_rotation_deg".to_string(),
                slicer_ir::ConfigValue::Float(30.0),
            ),
        ],
    ] {
        let mut config_entries = std::collections::HashMap::from([
            ("fill_multiline".to_string(), slicer_ir::ConfigValue::Int(1)),
            // Packet 64 manifest defaults (required reads).
            (
                "detect_narrow_internal_solid_infill".to_string(),
                slicer_ir::ConfigValue::Bool(true),
            ),
            ("seam_gap".to_string(), slicer_ir::ConfigValue::Float(0.04)),
        ]);
        for (key, value) in extra {
            config_entries.insert(key, value);
        }
        let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
        let mut region_map = RegionMapIR::default();
        let mut resolved = ResolvedConfig {
            // The region pool is the effective config consumed by both transports;
            // keep its declared width aligned with the module-level test config
            // (host-expanded 1.125 x 0.4 nozzle), mirroring the rectilinear parity
            // fixture. Left at the `ResolvedConfig::default()` 0.0 the native leg
            // resolves a per-region width of zero and emits no paths at all.
            line_width: 0.45,
            sparse_fill_holder: "com.core.gyroid-infill".to_string(),
            ..Default::default()
        };
        for (key, value) in &config_entries {
            resolved.extensions.insert(key.clone(), value.clone());
        }
        let config = region_map.intern_config(resolved);
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 5,
                object_id: "parity-object".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config,
                ..Default::default()
            },
        );
        bb.commit_region_map(Arc::new(region_map))
            .expect("commit region map");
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
        let (native, wasm) = run_integrated_parity(
            IntegratedParitySpec {
                module_id: "com.core.gyroid-infill".into(),
                wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../modules/core-modules/gyroid-infill/gyroid-infill.wasm"),
                stage: stage.clone(),
                version: SemVer {
                    major: 1,
                    minor: 0,
                    patch: 0,
                },
                min_ir_schema: SemVer {
                    major: 1,
                    minor: 0,
                    patch: 0,
                },
                max_ir_schema: SemVer {
                    major: 2,
                    minor: 0,
                    patch: 0,
                },
                tier: String::new(),
                claims: vec![
                    "claim:sparse-fill".into(),
                    "claim:top-fill".into(),
                    "claim:bottom-fill".into(),
                    "claim:bridge-fill".into(),
                ],
                // Bound-view shape (packet 06 5c-prime): `bridge_line_width` /
                // `initial_layer_line_width` are contract-required reads
                // (`require_abs_value` over the declared nozzle base); a bound
                // view holds them at their manifest defaults (0.0) and carries
                // the host-expanded `line_width` (gyroid_infill_tdd.rs fixtures).
                // `sparse_infill_density` / `infill_direction` are declared
                // required reads since the guest's config-literal fallbacks
                // migrated to `require_*`; seed the manifest defaults
                // (gyroid-infill.toml). Canonical percent key: 20 = 20%.
                config: Arc::new(ConfigView::from_map({
                    let mut entries = config_entries.clone();
                    entries.extend(std::collections::HashMap::from([
                        (
                            "sparse_infill_density".to_string(),
                            slicer_ir::ConfigValue::Float(20.0),
                        ),
                        (
                            "infill_direction".to_string(),
                            slicer_ir::ConfigValue::Float(45.0),
                        ),
                        (
                            "bridge_line_width".to_string(),
                            slicer_ir::ConfigValue::Float(0.0),
                        ),
                        (
                            "initial_layer_line_width".to_string(),
                            slicer_ir::ConfigValue::Float(0.0),
                        ),
                        (
                            "line_width".to_string(),
                            slicer_ir::ConfigValue::Float(0.45),
                        ),
                        (
                            "nozzle_diameter".to_string(),
                            slicer_ir::ConfigValue::Float(0.4),
                        ),
                        // Wayfinder ticket 127: the bridge density/flow family at
                        // manifest defaults (100% / 1.0 / false / true).
                        (
                            "bridge_density".to_string(),
                            slicer_ir::ConfigValue::Percent(100.0),
                        ),
                        (
                            "bridge_flow".to_string(),
                            slicer_ir::ConfigValue::Float(1.0),
                        ),
                        (
                            "thick_bridges".to_string(),
                            slicer_ir::ConfigValue::Bool(false),
                        ),
                        (
                            "internal_bridge_density".to_string(),
                            slicer_ir::ConfigValue::Percent(100.0),
                        ),
                        (
                            "internal_bridge_flow".to_string(),
                            slicer_ir::ConfigValue::Float(1.0),
                        ),
                        (
                            "thick_internal_bridges".to_string(),
                            slicer_ir::ConfigValue::Bool(true),
                        ),
                    ]));
                    entries
                })),
                native_entry: GyroidInfill::__slicer_native_entry(),
            },
            |dispatcher, native_live, wasm_live, native_module, wasm_module| {
                let wasm_index = crate::common::selection_for_module(
                    &stage,
                    &layer,
                    wasm_module,
                    &bb,
                    wasm_arena.slice(),
                    None,
                )
                .expect("build wasm selection index");
                let native_index = crate::common::selection_for_module(
                    &stage,
                    &layer,
                    native_module,
                    &bb,
                    native_arena.slice(),
                    None,
                )
                .expect("build native selection index");
                let mut wasm_input = crate::common::layer_input(
                    &bb,
                    &wasm_arena,
                    wasm_index
                        .selection_for(layer.index, wasm_module.module_id())
                        .expect("bound wasm selection"),
                );
                let mut native_input = crate::common::layer_input(
                    &bb,
                    &native_arena,
                    native_index
                        .selection_for(layer.index, native_module.module_id())
                        .expect("bound native selection"),
                );
                wasm_input.paint_regions = Some(());
                native_input.paint_regions = Some(());
                let wasm =
                    LayerStageRunner::run_stage(dispatcher, &stage, &layer, wasm_live, wasm_input)
                        .expect("wasm dispatch")
                        .expect("wasm commit");
                let native = LayerStageRunner::run_stage(
                    dispatcher,
                    &stage,
                    &layer,
                    native_live,
                    native_input,
                )
                .expect("native dispatch")
                .expect("native commit");
                (native, wasm)
            },
        );
        assert_parity_structural(&native, &wasm, ParityTolerance::default(), 0.4)
            .expect("gyroid native/wasm parity");
    }
}
