//! TASK-109 round-trip witness for the `world-finalization` world.
//! Authored purely via `#[slicer_module]` — no hand-rolled
//! `wit_bindgen::generate!` or `export!(Component)` block.

use slicer_ir::ConfigView;
use slicer_ir::{ExtrusionPath3D, ExtrusionRole, Point3WithWidth, RegionKey};
use slicer_sdk::error::ModuleError;
use slicer_sdk::slicer_module;
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};
use witness::{SdkFinalizationLayerWitness, SdkFinalizationLayerWitness1};

pub struct SdkFinalizationModule;

#[slicer_module]
impl FinalizationModule for SdkFinalizationModule {
    fn from_config(_config: &ConfigView) -> Result<Self, ModuleError> {
        Ok(Self)
    }

    fn run_finalization(
        &self,
        layers: &[LayerCollectionView],
        output: &mut FinalizationOutputBuilder,
        config: &ConfigView,
    ) -> Result<(), ModuleError> {
        // Region-key chain witness: push one entity on layer 0 keyed by the
        // first input entity's region key (`1`, echo), or by a key holding a
        // `PaintValue::Custom` (`2`, must be a fatal code-12 error).
        if let Some(case) = config.get_int("region_chain_case") {
            let echoed = layers
                .first()
                .and_then(|layer| {
                    layer
                        .ordered_entities()
                        .first()
                        .map(|e| e.region_key.clone())
                })
                .ok_or_else(|| ModuleError::fatal(5, "region_chain_case needs an input entity"))?;
            let key = if case == 2 {
                RegionKey {
                    variant_chain: vec![(
                        "route".into(),
                        slicer_ir::PaintValue::Custom("x".into()),
                    )],
                    ..echoed
                }
            } else {
                echoed
            };
            output
                .push_entity_to_layer(
                    0,
                    ExtrusionPath3D {
                        points: Vec::new(),
                        role: ExtrusionRole::OuterWall,
                        speed_factor: 1.0,
                        tool_index: None,
                        order_lock: None,
                    },
                    0,
                    RegionKey {
                        object_id: "region-chain-witness".into(),
                        ..key
                    },
                )
                .map_err(|e| ModuleError::fatal(5, e))?;
            return Ok(());
        }
        if let Some(target) = config.get_int("annotation_target") {
            output
                .push_fan_speed(0, 255)
                .map_err(|e| ModuleError::fatal(3, e))?;
            if target == -1 {
                output
                    .push_entity_to_layer(
                        0,
                        ExtrusionPath3D {
                            points: Vec::new(),
                            role: ExtrusionRole::OuterWall,
                            speed_factor: 1.0,
                            tool_index: None,
                            order_lock: None,
                        },
                        0,
                        RegionKey {
                            global_layer_index: 0,
                            object_id: "rollback-witness".into(),
                            region_id: 1,
                            variant_chain: Vec::new(),
                        },
                    )
                    .map_err(|e| ModuleError::fatal(4, e))?;
                output
                    .set_entity_order(0, vec![(99, false)])
                    .map_err(|e| ModuleError::fatal(4, e))?;
                return Ok(());
            }
            output
                .push_annotation(
                    target as u32,
                    slicer_ir::LayerAnnotation {
                        after_entity_index: 0,
                        kind: slicer_ir::LayerAnnotationKind::Comment("annotation witness".into()),
                    },
                )
                .map_err(|e| ModuleError::fatal(3, e))?;
            return Ok(());
        }
        // Intentional-error path: preserved from the earlier TASK-109
        // round-trip step so a test can still assert the typed
        // `ModuleError { code, fatal, message }` marshalling.
        if let Some(code) = config.get_int("intentional_error_code") {
            return Err(ModuleError::fatal(
                code as u32,
                "sdk-finalization-guest: intentional typed error from config",
            ));
        }

        // Non-fatal witness: `common.wit`'s `module-error.fatal` doc and
        // `slicer_sdk::error::ModuleError` define `fatal = false` as
        // "host logs and continues" — a degraded success, not a stage abort.
        // Its own key keeps the fatal round-trip witness above intact while
        // making the continuation path observable from a host test.
        if let Some(code) = config.get_int("intentional_non_fatal_error_code") {
            return Err(ModuleError::non_fatal(
                code as u32,
                "sdk-finalization-guest: intentional non-fatal error from config",
            ));
        }

        // Deep-copy input witness: emit one synthetic extrusion per
        // observed layer encoding the observed `(layer_index, z,
        // entity_count, tool_changes.len(), z_hops.len())` plus a
        // second point carrying the first ordered entity / first z-hop
        // witness payloads. A host test can then assert the
        // synthesised entity's numbers match the source
        // `LayerCollectionIR`, which is only possible if the input
        // deep-copy pipeline actually forwarded real completed-layer
        // data from the wit-bindgen resource accessors.
        for layer in layers {
            let ordered_entities = layer.ordered_entities();
            let tc = layer.tool_changes();
            let z_hops = layer.z_hops();

            // Encode via witness crate so field meanings are defined once.
            let w0 = SdkFinalizationLayerWitness {
                layer_index: layer.layer_index() as f32,
                layer_z: layer.z(),
                entity_count: layer.entity_count() as f32,
                tool_changes_len: tc.len() as f32,
                z_hops_len: z_hops.len() as f32,
            };
            let w1 = SdkFinalizationLayerWitness1 {
                first_entity_topo: ordered_entities
                    .first()
                    .map(|e| e.topo_order as f32)
                    .unwrap_or(-1.0),
                first_entity_point_count: ordered_entities
                    .first()
                    .map(|e| e.path.points.len() as f32)
                    .unwrap_or(-1.0),
                first_entity_speed_factor: ordered_entities
                    .first()
                    .map(|e| e.path.speed_factor)
                    .unwrap_or(-1.0),
                first_zhop_after_entity: z_hops
                    .first()
                    .map(|hop| hop.after_entity_index as f32)
                    .unwrap_or(-1.0),
                first_zhop_height: z_hops.first().map(|hop| hop.hop_height).unwrap_or(-1.0),
            };
            let marker = ExtrusionPath3D {
                points: w0.encode(&w1),
                role: ExtrusionRole::Custom("task-109-finalization-witness".into()),
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            };
            output
                .push_entity_to_layer(
                    layer.layer_index(),
                    marker,
                    0,
                    RegionKey {
                        global_layer_index: layer.layer_index(),
                        object_id: "__task109_fin_witness__".into(),
                        region_id: 109,
                        variant_chain: Vec::new(),
                    },
                )
                .map_err(|e| ModuleError::fatal(1, e))?;
        }

        // Synthetic-layer witness: if the config requests it, emit one
        // synthetic layer at the documented `synthetic_layer_z` so the
        // drain-back path gets exercised even without existing layers.
        if let Some(z) = config.get_float("synthetic_layer_z") {
            let synth = ExtrusionPath3D {
                points: vec![Point3WithWidth {
                    overhang_distance_mm: None,
                    x: 0.0,
                    y: 0.0,
                    z: z as f32,
                    width: 0.4,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                }],
                role: ExtrusionRole::Custom("task-109-finalization-synth".into()),
                speed_factor: 1.0,
                tool_index: None,
                order_lock: None,
            };
            output
                .insert_synthetic_layer(z as f32, vec![synth])
                .map_err(|e| ModuleError::fatal(2, e))?;
        }

        Ok(())
    }
}
