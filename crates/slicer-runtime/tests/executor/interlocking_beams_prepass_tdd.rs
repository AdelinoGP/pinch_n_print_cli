//! Packet 52 executor tests for `com.core.interlocking-beams` on
//! `PrePass::SlicePostProcess`.
//!
//! - AC-17: `interlocking_boundary_avoidance = 0` runs the real WASM module
//!   and preserves all four fill buckets across transferred beam teeth.
//! - AC-18: end-to-end `cube_4color.3mf` slicing with `interlocking_beam = true`
//!   changes emitted motion lines.

#![allow(missing_docs)]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use slicer_core::polygon_ops::{difference_ex, intersection_ex, union_ex};
use slicer_ir::polygon_measure::expolygon_area_units2;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, LayerPlanIR, MeshIR, PaintValue, Point2, Polygon,
    RegionMapIR, SliceIR, SlicedRegion, UNITS_PER_MM,
};
use slicer_runtime::instance_pool::{build_wasm_instance_pool, WasmArtifactMetadata};
use slicer_runtime::{
    execute_prepass, Blackboard, CompiledModuleBuilder, CompiledStage, ExecutionPlan,
    WasmInstancePool, WasmRuntimeDispatcher,
};

use crate::common::wasm_cache;
use crate::cube_4color_phase5_tdd::{motion, slice_cube};

const MODULE_ID: &str = "com.core.interlocking-beams";
const STAGE_ID: &str = "PrePass::SlicePostProcess";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .canonicalize()
        .expect("workspace root")
}

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons.iter().map(expolygon_area_units2).sum::<f64>() / (UNITS_PER_MM * UNITS_PER_MM)
}

fn region_with_buckets(
    _layer: u32,
    region_id: u64,
    tool: Option<u32>,
    polygons: Vec<ExPolygon>,
) -> SlicedRegion {
    SlicedRegion {
        object_id: "obj".to_owned(),
        region_id,
        variant_chain: tool
            .map(|tool| vec![("material".to_owned(), PaintValue::ToolIndex(tool))])
            .unwrap_or_default(),
        polygons: polygons.clone(),
        infill_areas: polygons.clone(),
        top_solid_fill: polygons.clone(),
        bottom_solid_fill: polygons.clone(),
        bridge_areas: polygons.clone(),
        internal_solid_fill: polygons,
        effective_layer_height: 0.2,
        ..SlicedRegion::default()
    }
}

fn module_config() -> Arc<ConfigView> {
    Arc::new(ConfigView::from_map(HashMap::from([
        ("interlocking_beam".to_owned(), ConfigValue::Bool(true)),
        (
            "interlocking_beam_width".to_owned(),
            ConfigValue::Float(0.8),
        ),
        (
            "interlocking_beam_layer_count".to_owned(),
            ConfigValue::Int(2),
        ),
        ("interlocking_depth".to_owned(), ConfigValue::Int(2)),
        (
            "interlocking_orientation".to_owned(),
            ConfigValue::Float(0.0),
        ),
        (
            "interlocking_boundary_avoidance".to_owned(),
            ConfigValue::Int(0),
        ),
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
    ])))
}

fn bucket_names() -> [&'static str; 4] {
    [
        "top_solid_fill",
        "bottom_solid_fill",
        "bridge_areas",
        "internal_solid_fill",
    ]
}

fn read_bucket<'a>(region: &'a SlicedRegion, name: &str) -> &'a Vec<ExPolygon> {
    match name {
        "top_solid_fill" => &region.top_solid_fill,
        "bottom_solid_fill" => &region.bottom_solid_fill,
        "bridge_areas" => &region.bridge_areas,
        "internal_solid_fill" => &region.internal_solid_fill,
        other => panic!("unknown bucket {other}"),
    }
}

#[test]
fn interlocking_boundary_avoidance_zero_preserves_fill_buckets() {
    let a_orig = rect_mm(0.0, 0.0, 10.0, 20.0);
    let b_orig = rect_mm(10.0, 0.0, 20.0, 20.0);
    let layers: Vec<SliceIR> = (0..8_u32)
        .map(|layer| SliceIR {
            global_layer_index: layer,
            z: 0.2 * (layer + 1) as f32,
            regions: vec![
                region_with_buckets(layer, 0, None, vec![a_orig.clone()]),
                region_with_buckets(layer, 1, Some(1), vec![b_orig.clone()]),
            ],
            ..Default::default()
        })
        .collect();
    let pre_layer = layers[0].regions.clone();
    assert_eq!(pre_layer.len(), 2);
    let pre_a = &pre_layer[0];
    let pre_b = &pre_layer[1];
    let mut pre_totals: Vec<(&str, f64)> = Vec::new();
    for name in bucket_names() {
        let combined: Vec<ExPolygon> = read_bucket(pre_a, name)
            .iter()
            .chain(read_bucket(pre_b, name).iter())
            .cloned()
            .collect();
        let total = area_mm2(&union_ex(&combined));
        assert!(
            total > 0.0,
            "pre-commit {name} population must be non-empty"
        );
        pre_totals.push((name, total));
    }

    let mut blackboard = Blackboard::new(Arc::new(MeshIR::default()), 8);
    blackboard
        .commit_layer_plan(Arc::new(LayerPlanIR::default()))
        .expect("commit layer plan");
    blackboard
        .commit_region_map(Arc::new(RegionMapIR::default()))
        .expect("commit region map");
    blackboard
        .commit_slice_ir(Arc::new(layers))
        .expect("commit slice IR");

    let config = module_config();
    let module = CompiledModuleBuilder::new(MODULE_ID)
        .config_view(Arc::clone(&config))
        .build();
    let pool = Arc::new(
        build_wasm_instance_pool(
            MODULE_ID,
            STAGE_ID,
            false,
            1,
            WasmArtifactMetadata {
                uses_shared_memory: false,
            },
        )
        .expect("build wasm instance pool"),
    );
    let wasm_path =
        workspace_root().join("modules/core-modules/interlocking-beams/interlocking-beams.wasm");
    assert!(
        wasm_path.is_file(),
        "real guest missing: {}",
        wasm_path.display()
    );
    let component = wasm_cache::compiled_component_at(&wasm_path);
    let plan = ExecutionPlan {
        prepass_stages: vec![CompiledStage {
            stage_id: STAGE_ID.to_owned(),
            modules: vec![module],
        }],
        ..ExecutionPlan::default()
    };
    let handles = HashMap::from([(
        MODULE_ID.to_owned(),
        (
            Arc::clone(&pool) as Arc<WasmInstancePool>,
            Some(component),
            None,
        ),
    )]);
    let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&wasm_cache::shared_engine()));
    let audits = execute_prepass(&plan, &mut blackboard, &dispatcher, &handles)
        .expect("real interlocking-beams guest must execute on PrePass::SlicePostProcess");
    assert_eq!(audits.len(), 1, "module must dispatch once");
    assert!(
        audits[0]
            .runtime_writes
            .iter()
            .any(|path| path == "SliceIR" || path == "SliceIR.regions.polygons"),
        "module must declare SliceIR writes: {:?}",
        audits[0].runtime_writes
    );

    let slice_ir = blackboard.slice_ir().expect("committed SliceIR");
    let layer0 = slice_ir
        .iter()
        .find(|layer| layer.global_layer_index == 0)
        .expect("layer 0 present");
    let a = layer0
        .regions
        .iter()
        .find(|region| region.region_id == 0 && region.variant_chain.is_empty())
        .expect("region A");
    let b = layer0
        .regions
        .iter()
        .find(|region| {
            region.region_id == 1
                && region.variant_chain == vec![("material".to_owned(), PaintValue::ToolIndex(1))]
        })
        .expect("region B");
    assert_ne!(a.polygons, vec![a_orig.clone()], "A must be rewritten");
    assert_ne!(b.polygons, vec![b_orig.clone()], "B must be rewritten");

    let a_into_b = area_mm2(&intersection_ex(&a.polygons, &[b_orig.clone()]));
    let b_into_a = area_mm2(&intersection_ex(&b.polygons, &[a_orig.clone()]));
    assert!(
        a_into_b > 0.0 && b_into_a > 0.0,
        "transferred tooth area must be non-empty: A->B {a_into_b}, B->A {b_into_a}"
    );

    for (name, pre_total) in pre_totals {
        let bucket_a = read_bucket(a, name);
        let bucket_b = read_bucket(b, name);
        let moved_a = area_mm2(&intersection_ex(bucket_a, &[b_orig.clone()]));
        let moved_b = area_mm2(&intersection_ex(bucket_b, &[a_orig.clone()]));
        assert!(
            moved_a > 0.0 || moved_b > 0.0,
            "{name}: bucket must move with transferred teeth (A->B {moved_a}, B->A {moved_b})"
        );
        let post_union: Vec<ExPolygon> = bucket_a.iter().chain(bucket_b.iter()).cloned().collect();
        let post_total = area_mm2(&union_ex(&post_union));
        assert!(
            (post_total - pre_total).abs() <= 1.0e-3,
            "{name}: total area must be conserved: pre {pre_total}, post {post_total}"
        );
        let leak_a = area_mm2(&difference_ex(bucket_a, &a.polygons));
        let leak_b = area_mm2(&difference_ex(bucket_b, &b.polygons));
        assert!(
            leak_a <= 1.0e-4 && leak_b <= 1.0e-4,
            "{name}: bucket polygons must be contained in their region: leaks A {leak_a}, B {leak_b}"
        );
    }
    assert_eq!(a.infill_areas, a.polygons, "A infill_areas == polygons");
    assert_eq!(b.infill_areas, b.polygons, "B infill_areas == polygons");
}

#[test]
fn cube_4color_interlocking_beams_change_the_toolpath() {
    let default_gcode = slice_cube("pkt52_default", None);
    let beam_gcode = slice_cube(
        "pkt52_beam",
        Some(
            r#"{"interlocking_beam": true, "interlocking_beam_width": 1.2, "interlocking_beam_layer_count": 2, "interlocking_depth": 2, "interlocking_orientation": 0.0, "interlocking_boundary_avoidance": 0}"#,
        ),
    );
    let default_motion = motion(&default_gcode);
    let beam_motion = motion(&beam_gcode);
    assert!(!default_motion.is_empty(), "default slice must emit moves");
    assert!(!beam_motion.is_empty(), "beam slice must emit moves");
    assert_ne!(
        default_motion, beam_motion,
        "interlocking_beam=true with non-default parameters must change emitted G0/G1 toolpaths"
    );
}
