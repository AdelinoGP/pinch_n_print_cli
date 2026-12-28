#![allow(missing_docs)]
//! AC-12: ADR-0056 Decision 4 parity gate for the six packet-14 surface fillers.
//!
//! The fixture `MeshIR` carries the object off the origin so object-bounds
//! origin handling flows through `NativeMeshSource` natively and the
//! `object-bounds` host service in WASM. For locked producers the native and
//! WASM legs must show the same partition of path indices by lock value, with
//! identical order inside each group.

use std::collections::HashMap;
use std::sync::Arc;

use alignedrectilinear_infill::AlignedRectilinearInfill;
use archimedean_chords_infill::ArchimedeanChordsInfill;
use concentric_infill::ConcentricInfill;
use hilbert_curve_infill::HilbertCurveInfill;
use monotonicline_infill::MonotoniclineInfill;
use octagram_spiral_infill::OctagramSpiralInfill;
use slicer_ir::LayerStageCommit;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, GlobalLayer, IndexedTriangleSet, MeshIR, ObjectMesh,
    Point2, Point3, Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, SliceIR,
    SlicedRegion, StageId, Transform3d,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};
use slicer_sdk::native::NativeStageEntry;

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

fn module_config(overrides: &[(&str, ConfigValue)]) -> Arc<ConfigView> {
    let mut fields = HashMap::from([
        (
            "solid_infill_direction".to_string(),
            ConfigValue::Float(30.0),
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
            "center_of_surface_pattern".to_string(),
            ConfigValue::String("each_surface".to_string()),
        ),
        ("resolution".to_string(), ConfigValue::Float(0.01)),
        ("seam_gap".to_string(), ConfigValue::Float(0.04)),
        (
            "align_infill_direction_to_model".to_string(),
            ConfigValue::Bool(false),
        ),
        ("model_rotation_deg".to_string(), ConfigValue::Float(0.0)),
        (
            "top_surface_fill_order".to_string(),
            ConfigValue::String("default".to_string()),
        ),
        (
            "bottom_surface_fill_order".to_string(),
            ConfigValue::String("default".to_string()),
        ),
        (
            "calib_flowrate_topinfill_special_order".to_string(),
            ConfigValue::Bool(false),
        ),
    ]);
    for (key, value) in overrides {
        fields.insert((*key).to_string(), value.clone());
    }
    Arc::new(ConfigView::from_map(fields))
}

fn native_entry_for(module_id: &str) -> NativeStageEntry {
    match module_id {
        "com.core.monotonicline-infill" => MonotoniclineInfill::__slicer_native_entry(),
        "com.core.alignedrectilinear-infill" => AlignedRectilinearInfill::__slicer_native_entry(),
        "com.core.concentric-infill" => ConcentricInfill::__slicer_native_entry(),
        "com.core.hilbert-curve-infill" => HilbertCurveInfill::__slicer_native_entry(),
        "com.core.archimedean-chords-infill" => ArchimedeanChordsInfill::__slicer_native_entry(),
        "com.core.octagram-spiral-infill" => OctagramSpiralInfill::__slicer_native_entry(),
        other => panic!("unexpected module {other}"),
    }
}

fn normalized_lock_partition(commit: &LayerStageCommit) -> Vec<(usize, u64, Vec<(i64, i64)>)> {
    let LayerStageCommit::Infill(ir) = commit else {
        panic!("expected Infill commit");
    };
    let mut first_seen: HashMap<u64, u64> = HashMap::new();
    let mut out = Vec::new();
    for region in &ir.regions {
        for (index, path) in region.solid_infill.iter().enumerate() {
            let raw = path.order_lock.unwrap_or(0);
            let normalized = if raw == 0 {
                0
            } else {
                let next = first_seen.len() as u64 + 1;
                *first_seen.entry(raw).or_insert(next)
            };
            let pts = path
                .points
                .iter()
                .map(|p| (slicer_ir::mm_to_units(p.x), slicer_ir::mm_to_units(p.y)))
                .collect();
            out.push((index, normalized, pts));
        }
    }
    out
}

fn run_module(
    module_id: &str,
    slug: &str,
    native_entry: NativeStageEntry,
    overrides: &[(&str, ConfigValue)],
) {
    let claims = vec![
        "claim:top-fill".to_string(),
        "claim:bottom-fill".to_string(),
        "claim:internal-solid-fill".to_string(),
    ];
    let config = module_config(overrides);
    let mut bb = Blackboard::new(object_mesh(), 1);
    let mut region_map = RegionMapIR::default();
    let mut resolved = ResolvedConfig {
        top_fill_holder: module_id.into(),
        bottom_fill_holder: module_id.into(),
        ..Default::default()
    };
    for (key, value) in config.iter_entries() {
        resolved.extensions.insert(key.to_owned(), value.clone());
    }
    resolved.extensions.insert(
        "internal_solid_fill_holder".to_string(),
        ConfigValue::String(module_id.to_string()),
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
    let selection_module = slicer_runtime::CompiledModuleBuilder::new(module_id)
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
            module_id: module_id.into(),
            wasm_path: std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../../modules/core-modules/{slug}/{slug}.wasm")),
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
            native_entry,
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
        .unwrap_or_else(|error| panic!("{module_id}: native/wasm parity: {error}"));

    let native_partition = normalized_lock_partition(&native);
    let wasm_partition = normalized_lock_partition(&wasm);
    assert!(
        !native_partition.is_empty(),
        "{module_id}: population guard — solid paths emitted"
    );
    assert_eq!(
        native_partition.len(),
        wasm_partition.len(),
        "{module_id}: path count must match"
    );
    for (n, w) in native_partition.iter().zip(wasm_partition.iter()) {
        assert_eq!(
            n.1, w.1,
            "{module_id}: lock partition group differs at path {}",
            n.0
        );
        assert_eq!(n.2.len(), w.2.len(), "{module_id}: point count differs");
        for (np, wp) in n.2.iter().zip(w.2.iter()) {
            assert!(
                (np.0 - wp.0).abs() <= 1 && (np.1 - wp.1).abs() <= 1,
                "{module_id}: point mismatch {np:?} vs {wp:?}"
            );
        }
    }
}

#[test]
fn integrated_parity_surface_fillers() {
    for (module_id, slug) in [
        ("com.core.monotonicline-infill", "monotonicline-infill"),
        (
            "com.core.alignedrectilinear-infill",
            "alignedrectilinear-infill",
        ),
        ("com.core.concentric-infill", "concentric-infill"),
        ("com.core.hilbert-curve-infill", "hilbert-curve-infill"),
        (
            "com.core.archimedean-chords-infill",
            "archimedean-chords-infill",
        ),
        ("com.core.octagram-spiral-infill", "octagram-spiral-infill"),
    ] {
        run_module(module_id, slug, native_entry_for(module_id), &[]);
    }
}

#[test]
fn integrated_parity_surface_fillers_order_cases() {
    // AC-10: inward and calibration cases for the modules that own the keys.
    // Both native and WASM legs must agree on the lock partition (one block
    // per island when locked) and on the order within each group.
    let str_value = |value: &str| ConfigValue::String(value.to_string());
    run_module(
        "com.core.concentric-infill",
        "concentric-infill",
        native_entry_for("com.core.concentric-infill"),
        &[
            ("top_surface_fill_order", str_value("inward")),
            ("bottom_surface_fill_order", str_value("inward")),
        ],
    );
    run_module(
        "com.core.archimedean-chords-infill",
        "archimedean-chords-infill",
        native_entry_for("com.core.archimedean-chords-infill"),
        &[
            ("top_surface_fill_order", str_value("inward")),
            ("bottom_surface_fill_order", str_value("inward")),
        ],
    );
    run_module(
        "com.core.archimedean-chords-infill",
        "archimedean-chords-infill",
        native_entry_for("com.core.archimedean-chords-infill"),
        &[(
            "calib_flowrate_topinfill_special_order",
            ConfigValue::Bool(true),
        )],
    );
    run_module(
        "com.core.octagram-spiral-infill",
        "octagram-spiral-infill",
        native_entry_for("com.core.octagram-spiral-infill"),
        &[(
            "calib_flowrate_topinfill_special_order",
            ConfigValue::Bool(true),
        )],
    );
}
