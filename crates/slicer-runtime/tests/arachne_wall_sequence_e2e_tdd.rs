//! End-to-end coverage for the live Arachne sandwich order at path optimization.

#[path = "common/mod.rs"]
mod common;

#[path = "unit/path_ordering_tdd.rs"]
mod path_ordering;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use slicer_ir::{
    ActiveRegion, ConfigValue, ConfigView, ExPolygon, LayerStageCommit, LayerStageError, Point2,
    Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SemVer, SliceIR, SlicedRegion,
    StageId,
};
use slicer_runtime::{
    execute_per_layer, Blackboard, CompiledModule, CompiledModuleBuilder, CompiledModuleLive,
    CompiledStage, ExecutionPlan, LayerStageInput, WasmEngine,
};
use slicer_wasm_host::{
    build_wasm_instance_pool, LayerStageRunner, WasmArtifactMetadata, WasmComponent,
    WasmInstancePool, WasmRuntimeDispatcher,
};

use crate::common::{semver, wasm_cache};

const ARACHNE_ID: &str = "com.core.arachne-perimeters";
const PATH_OPT_ID: &str = "com.core.path-optimization-default";

/// The optimizer must consume the wall order committed by the live Arachne
/// module, rather than applying its own role-priority order.
#[test]
fn live_arachne_layer_one_sandwich_reaches_path_optimizer_unchanged() {
    let _ordered_entities_guard = crate::common::ordered_entities_counter_lock();
    for (wall_sequence, expected_identities, expected_roles) in [
        (
            "InnerOuter",
            vec![0, 1, 2],
            vec![
                slicer_ir::ExtrusionRole::OuterWall,
                slicer_ir::ExtrusionRole::InnerWall,
                slicer_ir::ExtrusionRole::InnerWall,
            ],
        ),
        (
            "OuterInner",
            vec![2, 1, 0],
            vec![
                slicer_ir::ExtrusionRole::InnerWall,
                slicer_ir::ExtrusionRole::InnerWall,
                slicer_ir::ExtrusionRole::OuterWall,
            ],
        ),
        (
            "InnerOuterInner",
            vec![1, 0, 2],
            vec![
                slicer_ir::ExtrusionRole::InnerWall,
                slicer_ir::ExtrusionRole::OuterWall,
                slicer_ir::ExtrusionRole::InnerWall,
            ],
        ),
    ] {
        let engine = wasm_cache::shared_engine();
        let dispatcher = WasmRuntimeDispatcher::new(Arc::clone(&engine));
        let arachne = live_module(
            &engine,
            ARACHNE_ID,
            "Layer::Perimeters",
            "arachne-perimeters/arachne-perimeters.wasm",
            [
                ("wall_loops", ConfigValue::Int(3)),
                (
                    "wall_sequence",
                    ConfigValue::String(wall_sequence.to_string()),
                ),
                // Required-read baseline (packet 06 5c): classified reads in
                // run_perimeters/arachne_params_from_config are now
                // require_*; the view holds every key the path reads at
                // manifest-default values. line_width holds its
                // post-expansion default (1.125 x nozzle_diameter = 0.45):
                // the raw 0 is the auto sentinel expanded at Phase B and
                // cannot survive the D-162 spacing gate.
                ("layer_height", ConfigValue::Float(0.2)),
                ("nozzle_diameter", ConfigValue::Float(0.4)),
                ("line_width", ConfigValue::Float(0.45)),
                ("resolution", ConfigValue::Float(0.01)),
                ("bridge_line_width", ConfigValue::Float(0.0)),
                ("initial_layer_line_width", ConfigValue::Float(0.0)),
                ("inner_wall_line_width", ConfigValue::Float(0.0)),
                ("outer_wall_line_width", ConfigValue::Float(0.0)),
                ("extra_perimeters", ConfigValue::Int(0)),
                ("precise_outer_wall", ConfigValue::Bool(false)),
                ("support_raft_layers", ConfigValue::Int(0)),
                ("only_one_wall_top", ConfigValue::Bool(false)),
                (
                    "wall_direction",
                    ConfigValue::String("counter_clockwise".to_string()),
                ),
                ("alternate_extra_wall", ConfigValue::Bool(false)),
                ("spiral_mode", ConfigValue::Bool(false)),
                ("sparse_infill_density", ConfigValue::Float(20.0)),
                ("only_one_wall_first_layer", ConfigValue::Bool(false)),
                ("detect_overhang_wall", ConfigValue::Bool(true)),
                ("overhang_reverse", ConfigValue::Bool(false)),
                ("overhang_reverse_internal_only", ConfigValue::Bool(false)),
                (
                    "overhang_reverse_threshold",
                    ConfigValue::FloatOrPercent {
                        value: 50.0,
                        is_percent: true,
                    },
                ),
                ("bridge_flow", ConfigValue::Float(1.0)),
                ("thick_bridges", ConfigValue::Bool(false)),
                (
                    "seam_candidate_angle_threshold_deg",
                    ConfigValue::Float(30.0),
                ),
            ],
        );
        let path_opt = live_module(
            &engine,
            PATH_OPT_ID,
            "Layer::PathOptimization",
            "path-optimization-default/path-optimization-default.wasm",
            // Fail-closed migration key (path-optimization-default.toml
            // manifest default): a required read since the fallback removal.
            [(
                "path_optimization_emit_layer_markers",
                ConfigValue::Bool(true),
            )],
        );

        let committed_layer_one = Arc::new(Mutex::new(None));
        let plan = plan(&arachne.module, &path_opt.module);
        let runner = LiveArachneThenPathOpt {
            dispatcher: Arc::new(dispatcher),
            arachne,
            path_opt,
            committed_layer_one: Arc::clone(&committed_layer_one),
        };

        let mesh = Arc::new(slicer_ir::MeshIR::default());
        let mut blackboard = Blackboard::new(mesh, 2);
        blackboard
            .commit_slice_ir(Arc::new(vec![slice(0), slice(1)]))
            .expect("slice fixture must be accepted");

        let mut map = RegionMapIR::default();
        let config = map.intern_config(ResolvedConfig {
            wall_loops: 3,
            layer_height: 0.2,
            line_width: 0.45,
            extensions: [
                (
                    "wall_sequence".to_string(),
                    ConfigValue::String(wall_sequence.to_string()),
                ),
                ("nozzle_diameter".to_string(), ConfigValue::Float(0.4)),
            ]
            .into_iter()
            .collect(),
            ..Default::default()
        });
        for global_layer_index in 0..2 {
            map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: "arachne-fixture".to_string(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config,
                    ..Default::default()
                },
            );
        }
        blackboard
            .commit_region_map(Arc::new(map))
            .expect("region map fixture must be accepted");
        slicer_runtime::build_and_commit_layer_selection_index(&plan, &mut blackboard, None)
            .expect("live fixture selection index must be accepted");

        let layers = execute_per_layer(&plan, &blackboard, &runner, &Default::default())
            .expect("live Arachne and path optimization must execute");
        let layer_one = &layers[1].ordered_entities;
        let committed = committed_layer_one
            .lock()
            .expect("Arachne capture mutex poisoned")
            .clone()
            .expect("layer 1 must contain a live Arachne perimeter commit");
        let source_walls = &committed.regions[0].walls;

        let identities: Vec<u32> = layer_one
            .iter()
            .map(|entity| {
                source_walls
                    .iter()
                    .find(|wall| wall.path == entity.path)
                    .map(|wall| wall.perimeter_index)
                    .expect("optimized entity must originate from live Arachne output")
            })
            .collect();
        let roles: Vec<_> = layer_one.iter().map(|entity| entity.role.clone()).collect();

        assert_eq!(
            identities, expected_identities,
            "wall_sequence={wall_sequence}"
        );
        assert_eq!(roles, expected_roles, "wall_sequence={wall_sequence}");
    }
}

struct LiveArachneThenPathOpt {
    dispatcher: Arc<WasmRuntimeDispatcher>,
    arachne: LiveModule,
    path_opt: LiveModule,
    committed_layer_one: Arc<Mutex<Option<slicer_ir::PerimeterIR>>>,
}

impl LayerStageRunner for LiveArachneThenPathOpt {
    fn run_stage(
        &self,
        stage_id: &StageId,
        layer: &slicer_ir::GlobalLayer,
        _module: &CompiledModuleLive<'_>,
        input: LayerStageInput<'_>,
    ) -> Result<Option<LayerStageCommit>, LayerStageError> {
        let module = match stage_id.as_str() {
            "Layer::Perimeters" => &self.arachne,
            "Layer::PathOptimization" => &self.path_opt,
            other => panic!("unexpected stage in fixture: {other}"),
        };
        let live = module.as_live();
        let commit = self.dispatcher.run_stage(stage_id, layer, &live, input)?;
        if layer.index == 1 {
            if let Some(LayerStageCommit::Perimeters(perimeter)) = &commit {
                *self
                    .committed_layer_one
                    .lock()
                    .expect("Arachne capture mutex poisoned") = Some(perimeter.clone());
            }
        }
        Ok(commit)
    }
}

struct LiveModule {
    module: CompiledModule,
    pool: Arc<WasmInstancePool>,
    component: Arc<WasmComponent>,
}

impl LiveModule {
    fn as_live(&self) -> CompiledModuleLive<'_> {
        CompiledModuleLive::new(
            self.module.module_id(),
            Arc::clone(&self.pool),
            Some(Arc::clone(&self.component)),
            self.module.claims(),
            Arc::clone(self.module.config_view()),
        )
    }
}

fn live_module(
    engine: &WasmEngine,
    id: &str,
    stage: &str,
    relative_wasm: &str,
    config: impl IntoIterator<Item = (&'static str, ConfigValue)>,
) -> LiveModule {
    let wasm_path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("modules/core-modules")
        .join(relative_wasm);
    assert!(
        wasm_path.exists(),
        "live guest missing: {}",
        wasm_path.display()
    );
    let component = Arc::new(
        engine
            .compile_component(&std::fs::read(&wasm_path).expect("read live guest"))
            .expect("compile live guest"),
    );
    let loaded = slicer_runtime::manifest::LoadedModuleBuilder::new(id, semver(), stage, wasm_path)
        .min_host_version(SemVer {
            major: 0,
            minor: 1,
            patch: 0,
        })
        .min_ir_schema(SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        })
        .max_ir_schema(SemVer {
            major: 5,
            minor: 0,
            patch: 0,
        })
        .layer_parallel_safe(true)
        .build();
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
        .expect("build live guest pool"),
    );
    let config = ConfigView::from_map(
        config
            .into_iter()
            .map(|(key, value)| (key.into(), value))
            .collect(),
    );
    LiveModule {
        module: CompiledModuleBuilder::new(id.to_string())
            .config_view(Arc::new(config))
            .build(),
        pool,
        component,
    }
}

fn slice(layer: u32) -> SliceIR {
    let side = slicer_ir::mm_to_units(10.0);
    SliceIR {
        global_layer_index: layer,
        z: 0.2 * (layer as f32 + 1.0),
        regions: vec![SlicedRegion {
            object_id: "arachne-fixture".to_string(),
            region_id: 0,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 { x: 0, y: 0 },
                        Point2 { x: side, y: 0 },
                        Point2 { x: side, y: side },
                        Point2 { x: 0, y: side },
                    ],
                },
                holes: Vec::new(),
            }],
            effective_layer_height: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn plan(arachne: &CompiledModule, path_opt: &CompiledModule) -> ExecutionPlan {
    let stages = |stage_id: &str, module: &CompiledModule| CompiledStage {
        stage_id: stage_id.to_string(),
        // Selection indexing snapshots the plan config, not the runner's module config.
        modules: vec![CompiledModuleBuilder::new(module.module_id().to_string())
            .config_view(Arc::clone(module.config_view()))
            .build()],
    };
    ExecutionPlan {
        per_layer_stages: vec![
            stages("Layer::Perimeters", arachne),
            stages("Layer::PathOptimization", path_opt),
        ],
        global_layers: Arc::new(
            (0..2)
                .map(|index| slicer_ir::GlobalLayer {
                    index,
                    z: 0.2 * (index as f32 + 1.0),
                    active_regions: vec![ActiveRegion {
                        object_id: "arachne-fixture".to_string(),
                        region_id: 0,
                        effective_layer_height: 0.2,
                        ..Default::default()
                    }],
                    is_sync_layer: index == 0,
                    ..Default::default()
                })
                .collect(),
        ),
        ..Default::default()
    }
}
