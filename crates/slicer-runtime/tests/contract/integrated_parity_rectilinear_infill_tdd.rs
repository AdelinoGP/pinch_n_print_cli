#![allow(missing_docs)]

use std::sync::Arc;

use rectilinear_infill::RectilinearInfill;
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
                Point2 { x: 200_000, y: 0 },
                Point2 {
                    x: 200_000,
                    y: 200_000,
                },
                Point2 { x: 0, y: 200_000 },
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
fn integrated_parity_rectilinear_infill() {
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
        let claims = vec![
            "claim:sparse-fill".to_string(),
            "claim:top-fill".to_string(),
            "claim:bottom-fill".to_string(),
            "claim:bridge-fill".to_string(),
        ];
        // Bound-view shape (packet 06 5c-prime): mirrors
        // `baseline_config` (`modules/core-modules/rectilinear-infill/tests/rectilinear_infill_tdd.rs`)
        // — every contract-required
        // read at manifest defaults, with this fixture's density/line_width winning.
        let mut config_entries = std::collections::HashMap::from([
            (
                "sparse_infill_density".to_string(),
                slicer_ir::ConfigValue::Float(20.0),
            ),
            // Declared required reads since the guest's config-literal fallbacks
            // migrated to `require_*` (rectilinear-infill.toml manifest defaults).
            (
                "infill_direction".to_string(),
                slicer_ir::ConfigValue::Float(45.0),
            ),
            ("line_width".to_string(), slicer_ir::ConfigValue::Float(0.4)),
            (
                "nozzle_diameter".to_string(),
                slicer_ir::ConfigValue::Float(0.4),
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
                "top_surface_line_width".to_string(),
                slicer_ir::ConfigValue::Float(0.0),
            ),
            (
                "internal_solid_infill_line_width".to_string(),
                slicer_ir::ConfigValue::Float(0.0),
            ),
            (
                "sparse_infill_line_width".to_string(),
                slicer_ir::ConfigValue::Float(0.0),
            ),
            (
                "bridge_density".to_string(),
                slicer_ir::ConfigValue::Float(1.0),
            ),
            (
                "bridge_speed".to_string(),
                slicer_ir::ConfigValue::Float(25.0),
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
                slicer_ir::ConfigValue::Float(1.0),
            ),
            (
                "internal_bridge_speed".to_string(),
                slicer_ir::ConfigValue::Float(37.5),
            ),
            (
                "internal_bridge_flow".to_string(),
                slicer_ir::ConfigValue::Float(1.0),
            ),
            (
                "thick_internal_bridges".to_string(),
                slicer_ir::ConfigValue::Bool(true),
            ),
            (
                "top_surface_speed".to_string(),
                slicer_ir::ConfigValue::Float(60.0),
            ),
            (
                "internal_solid_infill_speed".to_string(),
                slicer_ir::ConfigValue::Float(60.0),
            ),
            (
                "sparse_infill_speed".to_string(),
                slicer_ir::ConfigValue::Float(60.0),
            ),
            (
                "dont_filter_internal_bridges".to_string(),
                slicer_ir::ConfigValue::Bool(false),
            ),
            (
                "enable_extra_bridge_layer".to_string(),
                slicer_ir::ConfigValue::Bool(false),
            ),
            (
                "internal_bridge_angle".to_string(),
                slicer_ir::ConfigValue::Float(0.0),
            ),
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
        let config = Arc::new(ConfigView::from_map(config_entries));
        let mesh = Arc::new(slicer_ir::MeshIR {
            objects: vec![slicer_ir::ObjectMesh {
                id: "parity-object".to_string(),
                mesh: slicer_ir::IndexedTriangleSet {
                    vertices: vec![
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 20.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 20.0,
                            y: 20.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 20.0,
                            z: 0.0,
                        },
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 1.0,
                        },
                        slicer_ir::Point3 {
                            x: 20.0,
                            y: 0.0,
                            z: 1.0,
                        },
                        slicer_ir::Point3 {
                            x: 20.0,
                            y: 20.0,
                            z: 1.0,
                        },
                        slicer_ir::Point3 {
                            x: 0.0,
                            y: 20.0,
                            z: 1.0,
                        },
                    ],
                    indices: vec![
                        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2,
                        3, 7, 2, 7, 6, 3, 0, 4, 3, 4, 7,
                    ],
                },
                ..Default::default()
            }],
            ..Default::default()
        });
        let mut bb = Blackboard::new(mesh, 1);
        let mut region_map = RegionMapIR::default();
        let config_id = region_map.intern_config(ResolvedConfig {
            // The region pool is the effective config consumed by both transports;
            // keep its declared width aligned with the module-level test config.
            line_width: 0.4,
            sparse_fill_holder: "com.core.rectilinear-infill".to_string(),
            ..Default::default()
        });
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 5,
                object_id: "parity-object".into(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            RegionPlan {
                config: config_id,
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
        let stage: StageId = "Layer::Infill".into();
        let selection_module =
            slicer_runtime::CompiledModuleBuilder::new("com.core.rectilinear-infill")
                .claims(claims.clone())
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
        let mut wasm_input = crate::common::layer_input(&bb, &wasm_arena, selection);
        let mut native_input = crate::common::layer_input(&bb, &native_arena, selection);
        wasm_input.paint_regions = Some(());
        native_input.paint_regions = Some(());
        let (native, wasm) = run_integrated_parity(
            IntegratedParitySpec {
                module_id: "com.core.rectilinear-infill".into(),
                wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../modules/core-modules/rectilinear-infill/rectilinear-infill.wasm"),
                stage: "Layer::Infill".into(),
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
                    major: 5,
                    minor: 0,
                    patch: 0,
                },
                tier: String::new(),
                claims,
                config,
                native_entry: RectilinearInfill::__slicer_native_entry(),
            },
            |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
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
            .expect("rectilinear native/wasm parity");
    }
}
