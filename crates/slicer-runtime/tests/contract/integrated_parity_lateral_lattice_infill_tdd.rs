#![allow(missing_docs)]
//! AC-12: ADR-0056 Decision 4 parity gate for `lateral-lattice-infill` on an
//! off-origin object `MeshIR`.

use std::collections::HashMap;
use std::sync::Arc;

use lateral_lattice_infill::LateralLatticeInfill;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, GlobalLayer, IndexedTriangleSet, MeshIR, ObjectMesh,
    Point2, Point3, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, SliceIR,
    SlicedRegion, StageId, Transform3d,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};

use crate::common::{
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants::{assert_parity_structural, ParityTolerance},
};

fn square(cx: f32, cy: f32, side: f32) -> ExPolygon {
    let h = side / 2.0;
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(cx - h, cy - h),
                Point2::from_mm(cx + h, cy - h),
                Point2::from_mm(cx + h, cy + h),
                Point2::from_mm(cx - h, cy + h),
            ],
        },
        holes: Vec::new(),
    }
}

fn object_mesh() -> Arc<MeshIR> {
    let vertices = vec![
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 20.0,
            y: 0.0,
            z: 0.0,
        },
        Point3 {
            x: 20.0,
            y: 20.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 20.0,
            z: 0.0,
        },
        Point3 {
            x: 0.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 20.0,
            y: 0.0,
            z: 5.0,
        },
        Point3 {
            x: 20.0,
            y: 20.0,
            z: 5.0,
        },
        Point3 {
            x: 0.0,
            y: 20.0,
            z: 5.0,
        },
    ];
    let indices = vec![
        0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 1, 2, 6, 1, 6, 5, 2, 3, 7, 2, 7, 6,
        3, 0, 4, 3, 4, 7,
    ];
    let mut matrix = Transform3d::IDENTITY.matrix;
    matrix[12] = 40.0;
    matrix[13] = 60.0;
    Arc::new(MeshIR {
        objects: vec![ObjectMesh {
            id: "parity-object".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: Transform3d { matrix },
            ..Default::default()
        }],
        ..Default::default()
    })
}

fn module_config() -> Arc<ConfigView> {
    Arc::new(ConfigView::from_map(HashMap::from([
        (
            "sparse_infill_density".to_string(),
            ConfigValue::Float(20.0),
        ),
        ("infill_direction".to_string(), ConfigValue::Float(0.0)),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "sparse_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "lateral_lattice_angle_1".to_string(),
            ConfigValue::Float(-45.0),
        ),
        (
            "lateral_lattice_angle_2".to_string(),
            ConfigValue::Float(45.0),
        ),
    ])))
}

#[test]
fn integrated_parity_lateral_lattice_infill() {
    let claims = vec!["claim:sparse-fill".to_string()];
    let config = module_config();
    let region_square = square(50.0, 70.0, 8.0);
    let slice = SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.6,
        regions: vec![SlicedRegion {
            object_id: "parity-object".into(),
            region_id: 0,
            polygons: vec![region_square.clone()],
            infill_areas: vec![region_square.clone()],
            sparse_infill_area: vec![region_square],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
    };
    let mut bb = Blackboard::new(object_mesh(), 1);
    let mut region_map = RegionMapIR::default();
    let mut resolved = ResolvedConfig {
        sparse_fill_holder: "com.core.lateral-lattice-infill".into(),
        ..Default::default()
    };
    for (key, value) in config.iter_entries() {
        resolved.extensions.insert(key.to_owned(), value.clone());
    }
    let config_id = region_map.intern_config(resolved);
    region_map.entries.insert(
        RegionKey {
            global_layer_index: 0,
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
    wasm_arena.set_slice(slice.clone()).expect("set wasm slice");
    native_arena.set_slice(slice).expect("set native slice");
    let layer = GlobalLayer {
        index: 0,
        z: 0.6,
        ..Default::default()
    };
    let stage: StageId = "Layer::Infill".into();
    let selection_module =
        slicer_runtime::CompiledModuleBuilder::new("com.core.lateral-lattice-infill")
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
    let wasm_input = crate::common::layer_input(&bb, &wasm_arena, selection);
    let native_input = crate::common::layer_input(&bb, &native_arena, selection);

    let (native, wasm) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: "com.core.lateral-lattice-infill".into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(
                "../../modules/core-modules/lateral-lattice-infill/lateral-lattice-infill.wasm",
            ),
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
            native_entry: LateralLatticeInfill::__slicer_native_entry(),
        },
        |dispatcher, native_live, wasm_live, _native_module, _wasm_module| {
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
    assert_parity_structural(&native, &wasm, ParityTolerance::default(), 0.45)
        .expect("lateral-lattice native/wasm parity");
    if let (slicer_ir::LayerStageCommit::Infill(n), slicer_ir::LayerStageCommit::Infill(w)) =
        (&native, &wasm)
    {
        let ns: usize = n.regions.iter().map(|r| r.sparse_infill.len()).sum();
        let ws: usize = w.regions.iter().map(|r| r.sparse_infill.len()).sum();
        assert!(
            ns > 0,
            "population guard: lateral-lattice native emits sparse paths"
        );
        assert_eq!(ns, ws);
    }
}
