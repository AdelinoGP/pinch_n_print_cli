#![allow(missing_docs)]
//! AC-11: ADR-0056 Decision 4 parity gate for `monotonic-infill`.
//!
//! The fixture `MeshIR` carries the region's object off the origin so the
//! object-bbox anchor flows through `NativeMeshSource` natively and the
//! `object-bounds` host service in WASM.

use std::collections::HashMap;
use std::sync::Arc;

use monotonic_infill::MonotonicInfill;
use slicer_ir::LayerStageCommit;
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

fn two_region_slice() -> SliceIR {
    // Object bbox is (40..60, 60..80), centre (50, 70).
    let top_exposed = square(47.0, 67.0, 4.0);
    let top_deep = square(47.0, 73.0, 4.0);
    let internal = square(53.0, 73.0, 4.0);
    let bottom = square(53.0, 67.0, 4.0);
    SliceIR {
        schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 1.0,
        regions: vec![
            SlicedRegion {
                object_id: "parity-object".into(),
                region_id: 0,
                polygons: vec![top_exposed.clone()],
                infill_areas: vec![top_exposed.clone()],
                top_shell_index: Some(0),
                top_solid_fill: vec![top_exposed],
                effective_layer_height: 0.2,
                ..Default::default()
            },
            SlicedRegion {
                object_id: "parity-object".into(),
                region_id: 1,
                polygons: vec![top_deep.clone(), internal.clone(), bottom.clone()],
                infill_areas: vec![top_deep.clone(), internal.clone(), bottom.clone()],
                top_shell_index: Some(1),
                top_solid_fill: vec![top_deep],
                bottom_shell_index: Some(0),
                bottom_solid_fill: vec![bottom],
                internal_solid_fill: vec![internal],
                effective_layer_height: 0.2,
                ..Default::default()
            },
        ],
    }
}

fn module_config(aligned: bool) -> Arc<ConfigView> {
    let mut entries = HashMap::from([
        (
            "solid_infill_direction".to_string(),
            ConfigValue::Float(45.0),
        ),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
        ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "sparse_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        // Packet 64 manifest defaults (required reads).
        (
            "detect_narrow_internal_solid_infill".to_string(),
            ConfigValue::Bool(true),
        ),
        ("seam_gap".to_string(), ConfigValue::Float(0.04)),
    ]);
    if aligned {
        entries.insert(
            "align_infill_direction_to_model".to_string(),
            ConfigValue::Bool(true),
        );
        entries.insert("model_rotation_deg".to_string(), ConfigValue::Float(30.0));
    }
    Arc::new(ConfigView::from_map(entries))
}

fn path_groups(
    commit: &LayerStageCommit,
) -> (
    Vec<u64>,
    Vec<Vec<(slicer_ir::ExtrusionRole, f32, Vec<(f32, f32, f32)>)>>,
) {
    let LayerStageCommit::Infill(ir) = commit else {
        panic!("expected LayerStageCommit::Infill");
    };
    let mut first_seen: HashMap<u64, u64> = HashMap::new();
    let mut normalized_tags = Vec::new();
    let mut groups: HashMap<u64, Vec<(slicer_ir::ExtrusionRole, f32, Vec<(f32, f32, f32)>)>> =
        HashMap::new();
    for region in &ir.regions {
        for path in &region.solid_infill {
            let tag = path
                .order_lock
                .expect("every monotonic solid path must be order-locked");
            let next = first_seen.len() as u64;
            let normalized = *first_seen.entry(tag).or_insert(next);
            normalized_tags.push(normalized);
            let points = path
                .points
                .iter()
                .map(|p| (p.x, p.y, p.z))
                .collect::<Vec<_>>();
            groups.entry(normalized).or_default().push((
                path.role.clone(),
                path.points.first().map_or(0.0, |p| p.width),
                points,
            ));
        }
    }
    let mut keys: Vec<u64> = groups.keys().copied().collect();
    keys.sort_unstable();
    let ordered_groups = keys
        .into_iter()
        .map(|k| groups.remove(&k).unwrap())
        .collect();
    (normalized_tags, ordered_groups)
}

#[test]
fn integrated_parity_monotonic_infill() {
    for aligned in [false, true] {
        let claims = vec![
            "claim:top-fill".to_string(),
            "claim:bottom-fill".to_string(),
            "claim:internal-solid-fill".to_string(),
        ];
        let config = module_config(aligned);
        let mut bb = Blackboard::new(object_mesh(), 1);
        let mut region_map = RegionMapIR::default();
        let mut resolved = ResolvedConfig {
            top_fill_holder: "com.core.monotonic-infill".into(),
            bottom_fill_holder: "com.core.monotonic-infill".into(),
            ..Default::default()
        };
        for (key, value) in config.iter_entries() {
            resolved.extensions.insert(key.to_owned(), value.clone());
        }
        resolved.extensions.insert(
            "internal_solid_fill_holder".to_string(),
            ConfigValue::String("com.core.monotonic-infill".to_string()),
        );
        let config_id = region_map.intern_config(resolved);
        for region_id in [0u64, 1] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: 0,
                    object_id: "parity-object".into(),
                    region_id,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: config_id,
                    ..Default::default()
                },
            );
        }
        bb.commit_region_map(Arc::new(region_map))
            .expect("commit region map");
        let mut wasm_arena = LayerArena::new();
        let mut native_arena = LayerArena::new();
        wasm_arena
            .set_slice(two_region_slice())
            .expect("set wasm slice");
        native_arena
            .set_slice(two_region_slice())
            .expect("set native slice");
        let layer = GlobalLayer {
            index: 0,
            z: 1.0,
            ..Default::default()
        };
        let stage: StageId = "Layer::Infill".into();
        let selection_module =
            slicer_runtime::CompiledModuleBuilder::new("com.core.monotonic-infill")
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
                module_id: "com.core.monotonic-infill".into(),
                wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("../../modules/core-modules/monotonic-infill/monotonic-infill.wasm"),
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
                native_entry: MonotonicInfill::__slicer_native_entry(),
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
        assert_parity_structural(&native, &wasm, ParityTolerance::default(), 0.45)
            .expect("monotonic native/wasm parity");

        let (native_tags, native_groups) = path_groups(&native);
        let (wasm_tags, wasm_groups) = path_groups(&wasm);
        assert!(
            !native_tags.is_empty(),
            "population guard: monotonic solid paths"
        );
        assert_eq!(
        native_tags, wasm_tags,
        "lock-value partition must be identical across native and wasm (tags compared as equivalence classes)"
    );
        assert_eq!(native_groups.len(), wasm_groups.len());
        for (native_group, wasm_group) in native_groups.iter().zip(wasm_groups.iter()) {
            assert_eq!(native_group.len(), wasm_group.len());
            for (n, w) in native_group.iter().zip(wasm_group.iter()) {
                assert_eq!(n.0, w.0, "role order within a lock group must match");
                assert!((n.1 - w.1).abs() <= 1e-3);
                assert_eq!(n.2.len(), w.2.len());
                for (np, wp) in n.2.iter().zip(w.2.iter()) {
                    assert!(
                        (np.0 - wp.0).abs() <= 1e-3
                            && (np.1 - wp.1).abs() <= 1e-3
                            && (np.2 - wp.2).abs() <= 1e-3
                    );
                }
            }
        }
    }
}
