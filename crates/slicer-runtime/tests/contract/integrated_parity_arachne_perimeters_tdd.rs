#![allow(missing_docs)]

//! AC-4 + AC-6 runtime half (ADR-0056): one `WasmRuntimeDispatcher`, two
//! `CompiledModuleLive` values for `com.core.arachne-perimeters` (native
//! entry vs real wasm component), driven on a byte-identical
//! `LayerStageInput`, must both return
//! `Ok(Some(LayerStageCommit::Perimeters))` and pass the Step-3 structural
//! parity comparator — including the bead-count sequence and the
//! 2.0 × optimal-width bound (ADR-0042 D4, implemented by the comparator).
//! AC-6 runtime half: the native commit must be a non-empty wall set, which
//! is impossible unless the native arm of
//! `slicer_sdk::host::generate_arachne_walls` reached
//! `slicer_core::arachne::pipeline::run_arachne_pipeline`.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use arachne_perimeters::ArachnePerimeters;
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, GlobalLayer, LayerStageCommit, Point2, Polygon, SemVer,
    SliceIR, SlicedRegion, StageId,
};
use slicer_runtime::{Blackboard, LayerArena, LayerStageRunner};

use crate::common::{
    integrated_parity_harness::{run_integrated_parity, IntegratedParitySpec},
    parity_invariants::{assert_parity_structural, ParityTolerance},
};

/// Coordinates use the seam's scale: 1 unit = 100 nm. A tapering
/// quadrilateral — 20 mm wide (200_000 units) at y=0 narrowing to 7 mm
/// (70_000 units) at y=200_000 — so arachne emits >= 2 beads in the wide
/// part and 1 in the narrow part (>= 1 bead transition along the loop).
fn taper_slice() -> SliceIR {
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
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: 200_000, y: 0 },
                        Point2 {
                            x: 135_000,
                            y: 200_000,
                        },
                        Point2 {
                            x: 65_000,
                            y: 200_000,
                        },
                    ],
                },
                holes: Vec::new(),
            }],
            ..Default::default()
        }],
    }
}

fn module_id() -> slicer_ir::ModuleId {
    "com.core.arachne-perimeters".to_string()
}

#[test]
fn integrated_parity_arachne_perimeters_native_matches_wasm() {
    let config = Arc::new(ConfigView::from_map(HashMap::from([
        // Authored value under test: the wall line width.
        ("line_width".to_owned(), ConfigValue::Float(0.4)),
        // Item-11 migration (packet 06 5c): the classified reads in
        // `run_perimeters`/`arachne_params_from_config` are now `require_*`,
        // so the view holds every key that path reads, at manifest-default
        // values (role widths stay 0.0 so `resolve_role_width` falls through
        // to the authored `line_width` above).
        ("layer_height".to_owned(), ConfigValue::Float(0.2)),
        ("nozzle_diameter".to_owned(), ConfigValue::Float(0.4)),
        ("resolution".to_owned(), ConfigValue::Float(0.01)),
        ("bridge_line_width".to_owned(), ConfigValue::Float(0.0)),
        (
            "initial_layer_line_width".to_owned(),
            ConfigValue::Float(0.0),
        ),
        ("outer_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
        ("inner_wall_line_width".to_owned(), ConfigValue::Float(0.0)),
        ("wall_loops".to_owned(), ConfigValue::Int(3)),
        ("extra_perimeters".to_owned(), ConfigValue::Int(0)),
        ("precise_outer_wall".to_owned(), ConfigValue::Bool(false)),
        (
            "wall_sequence".to_owned(),
            ConfigValue::String("InnerOuter".to_owned()),
        ),
        ("support_raft_layers".to_owned(), ConfigValue::Int(0)),
        ("only_one_wall_top".to_owned(), ConfigValue::Bool(false)),
        (
            "wall_direction".to_owned(),
            ConfigValue::String("counter_clockwise".to_owned()),
        ),
        ("alternate_extra_wall".to_owned(), ConfigValue::Bool(false)),
        ("spiral_mode".to_owned(), ConfigValue::Bool(false)),
        ("sparse_infill_density".to_owned(), ConfigValue::Float(20.0)),
        (
            "only_one_wall_first_layer".to_owned(),
            ConfigValue::Bool(false),
        ),
        ("detect_overhang_wall".to_owned(), ConfigValue::Bool(true)),
        ("overhang_reverse".to_owned(), ConfigValue::Bool(false)),
        (
            "overhang_reverse_internal_only".to_owned(),
            ConfigValue::Bool(false),
        ),
        (
            "overhang_reverse_threshold".to_owned(),
            ConfigValue::FloatOrPercent {
                value: 50.0,
                is_percent: true,
            },
        ),
        ("bridge_flow".to_owned(), ConfigValue::Float(1.0)),
        ("thick_bridges".to_owned(), ConfigValue::Bool(false)),
        (
            "seam_candidate_angle_threshold_deg".to_owned(),
            ConfigValue::Float(30.0),
        ),
    ])));
    let mut bb = Blackboard::new(Arc::new(slicer_ir::MeshIR::default()), 1);
    let slice = taper_slice();
    let mut wasm_arena = LayerArena::new();
    let mut native_arena = LayerArena::new();
    wasm_arena.set_slice(slice.clone()).expect("set wasm slice");
    native_arena.set_slice(slice).expect("set native slice");
    let layer = GlobalLayer {
        index: 5,
        z: 1.0,
        ..Default::default()
    };
    let stage: StageId = "Layer::Perimeters".to_string();
    let mut region_map = slicer_ir::RegionMapIR::default();
    let mut resolved = slicer_ir::ResolvedConfig {
        line_width: 0.4,
        wall_loops: 3,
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
    let (native_commit, wasm_commit): (LayerStageCommit, LayerStageCommit) = run_integrated_parity(
        IntegratedParitySpec {
            module_id: module_id(),
            wasm_path: PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../modules/core-modules/arachne-perimeters/arachne-perimeters.wasm"),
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
                major: 2,
                minor: 0,
                patch: 0,
            },
            tier: String::new(),
            claims: Vec::new(),
            config: Arc::clone(&config),
            native_entry: ArachnePerimeters::__slicer_native_entry(),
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
            let wasm_input = crate::common::layer_input(
                &bb,
                &wasm_arena,
                wasm_index
                    .selection_for(layer.index, wasm_module.module_id())
                    .expect("bound wasm selection"),
            );
            let native_input = crate::common::layer_input(
                &bb,
                &native_arena,
                native_index
                    .selection_for(layer.index, native_module.module_id())
                    .expect("bound native selection"),
            );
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
    // AC-6 runtime half: the native path emits a NON-EMPTY wall set — at
    // least one loop with at least one point — proving the native arm of
    // `generate_arachne_walls` reached
    // `slicer_core::arachne::pipeline::run_arachne_pipeline`.
    match &native_commit {
        LayerStageCommit::Perimeters(ir) => {
            let non_empty_loop = ir
                .regions
                .iter()
                .flat_map(|r| &r.walls)
                .any(|w| !w.path.points.is_empty());
            assert!(
                non_empty_loop,
                "AC-6: native arachne commit must contain >= 1 loop with >= 1 point"
            );
        }
        other => panic!(
            "AC-4: native commit must be LayerStageCommit::Perimeters, got {:?}",
            other.stage_id()
        ),
    }
    assert_parity_structural(
        &native_commit,
        &wasm_commit,
        ParityTolerance::default(),
        0.4,
    )
    .expect("AC-4 structural parity native vs wasm for arachne-perimeters");
}
