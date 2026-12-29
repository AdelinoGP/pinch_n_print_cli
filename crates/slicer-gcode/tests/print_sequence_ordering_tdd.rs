#![allow(missing_docs)]

//! Packet `orca-feature-gaps_41_print-sequence-tool-ordering` AC-2..AC-6:
//! print-sequence driven per-layer tool visitation order.
//!
//! Synthetic two-tool layers drive `DefaultGCodeEmitter::with_resolved_config`.
//! Each fixture entity's extruding move carries a distinct X coordinate
//! (`ordinal * 10 + 5`), so the emitted command stream recovers the per-layer
//! entity/tool visitation order without inspecting emitter internals.

use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
use slicer_ir::{
    ConfigValue, ExtrusionPath3D, ExtrusionRole, GCodeCommand, GCodeIR, LayerCollectionIR,
    Point3WithWidth, PrintEntity, RegionKey, ResolvedConfig,
};
use slicer_sdk::test_support::fixtures::{extrusion_path3d_base, print_entity_base};

const ENTITY_X_STRIDE: f32 = 10.0;

fn float_list(values: &[f64]) -> ConfigValue {
    ConfigValue::List(values.iter().copied().map(ConfigValue::Float).collect())
}

fn fixture_entity(
    layer_index: u32,
    ordinal: usize,
    tool: u32,
    order_lock: Option<u64>,
) -> PrintEntity {
    let z = 0.2 * (layer_index + 1) as f32;
    let x0 = ordinal as f32 * ENTITY_X_STRIDE;
    let point = |x: f32| Point3WithWidth {
        x,
        y: 0.0,
        z,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    let mut entity = PrintEntity {
        entity_id: u64::from(layer_index) * 100 + ordinal as u64 + 1,
        path: ExtrusionPath3D {
            points: vec![point(x0), point(x0 + 5.0)],
            ..extrusion_path3d_base(ExtrusionRole::OuterWall)
        },
        tool_index: tool,
        region_key: RegionKey {
            global_layer_index: layer_index,
            object_id: "obj".to_string(),
            region_id: u64::from(tool),
            variant_chain: Vec::new(),
        },
        ..print_entity_base(ExtrusionRole::OuterWall)
    };
    entity.path.order_lock = order_lock;
    entity
}

fn fixture_layer(layer_index: u32, tools: &[u32], locks: &[(usize, u64)]) -> LayerCollectionIR {
    let entities: Vec<PrintEntity> = tools
        .iter()
        .enumerate()
        .map(|(ordinal, &tool)| {
            let lock = locks
                .iter()
                .find_map(|&(index, tag)| (index == ordinal).then_some(tag));
            fixture_entity(layer_index, ordinal, tool, lock)
        })
        .collect();
    let mut tool_changes = Vec::new();
    for i in 0..entities.len().saturating_sub(1) {
        let from_tool = entities[i].tool_index;
        let to_tool = entities[i + 1].tool_index;
        if from_tool != to_tool {
            tool_changes.push(slicer_ir::ToolChange {
                after_entity_index: i as u32,
                from_tool,
                to_tool,
            });
        }
    }
    LayerCollectionIR {
        global_layer_index: layer_index,
        z: 0.2 * (layer_index + 1) as f32,
        ordered_entities: entities,
        tool_changes,
        ..Default::default()
    }
}

/// `[0, 1, 0]` on every layer keeps `apply_cross_layer_tool_rotation` inert
/// (every layer starts and ends on tool 0), so assertions isolate the
/// print-sequence re-sort.
fn uniform_layers(count: u32) -> Vec<LayerCollectionIR> {
    (0..count)
        .map(|layer_index| fixture_layer(layer_index, &[0, 1, 0], &[]))
        .collect()
}

fn emit_with_config(layers: &[LayerCollectionIR], config: ResolvedConfig) -> GCodeIR {
    let emitter =
        DefaultGCodeEmitter::new("print-sequence-test".to_string()).with_resolved_config(config);
    emitter
        .emit_gcode(layers)
        .expect("print-sequence fixture must emit")
}

/// Per-layer entity ordinal stream and collapsed tool visitation order parsed
/// from the emitted `GCodeIR` commands. Entities are separated by
/// `;LAYER_CHANGE` markers; each extruding move's X decodes its fixture ordinal.
fn emitted_visitation(
    gcode: &GCodeIR,
    layers: &[LayerCollectionIR],
) -> (Vec<Vec<usize>>, Vec<Vec<u32>>) {
    let mut entity_order: Vec<Vec<usize>> = Vec::new();
    for command in &gcode.commands {
        match command {
            GCodeCommand::Raw { text } if text == ";LAYER_CHANGE" => entity_order.push(Vec::new()),
            GCodeCommand::Move {
                x: Some(x),
                e: Some(_),
                ..
            } => {
                let Some(current) = entity_order.last_mut() else {
                    continue;
                };
                let ordinal = (*x / ENTITY_X_STRIDE).floor() as usize;
                if current.last() != Some(&ordinal) {
                    current.push(ordinal);
                }
            }
            _ => {}
        }
    }
    assert_eq!(
        entity_order.len(),
        layers.len(),
        "every fixture layer must emit one ;LAYER_CHANGE marker"
    );
    let tool_orders = entity_order
        .iter()
        .enumerate()
        .map(|(layer_idx, ordinals)| {
            let mut tools: Vec<u32> = Vec::new();
            for &ordinal in ordinals {
                let tool = layers[layer_idx]
                    .ordered_entities
                    .get(ordinal)
                    .unwrap_or_else(|| {
                        panic!(
                            "layer {layer_idx}: emitted ordinal {ordinal} is out of fixture range {}",
                            layers[layer_idx].ordered_entities.len()
                        )
                    })
                    .tool_index;
                if tools.last() != Some(&tool) {
                    tools.push(tool);
                }
            }
            tools
        })
        .collect();
    (entity_order, tool_orders)
}

/// AC-2: canonical defaults are inert — emitted tool order per layer is
/// byte-identical to the pre-packet baseline (absent keys and explicit
/// canonical defaults produce the same commands).
#[test]
fn defaults_are_identity() {
    let layers = uniform_layers(4);
    let baseline = emit_with_config(&layers, ResolvedConfig::default());
    let (entity_order, tool_orders) = emitted_visitation(&baseline, &layers);
    for layer_index in 0..layers.len() {
        assert_eq!(
            entity_order[layer_index],
            vec![0, 1, 2],
            "layer {layer_index} keeps authored entity order at defaults"
        );
        assert_eq!(
            tool_orders[layer_index],
            vec![0, 1, 0],
            "layer {layer_index} keeps baseline tool order at defaults"
        );
    }

    let mut explicit_defaults = ResolvedConfig::default();
    explicit_defaults
        .extensions
        .insert("first_layer_print_sequence".to_string(), float_list(&[0.0]));
    explicit_defaults.extensions.insert(
        "other_layers_print_sequence".to_string(),
        float_list(&[0.0]),
    );
    explicit_defaults.extensions.insert(
        "other_layers_print_sequence_nums".to_string(),
        ConfigValue::Int(0),
    );
    let with_explicit = emit_with_config(&layers, explicit_defaults);
    assert_eq!(
        baseline.commands, with_explicit.commands,
        "explicit canonical defaults must be byte-identical to the absent-key baseline"
    );
}

/// AC-3: `first_layer_print_sequence = [1, 0]` re-sorts layer 0 to `[1, 0]`,
/// leaves layers >= 1 at baseline order, and default `[0]` changes nothing.
#[test]
fn first_layer_sequence_resorts_layer_zero_only() {
    let layers = uniform_layers(3);

    let mut configured = ResolvedConfig::default();
    configured.extensions.insert(
        "first_layer_print_sequence".to_string(),
        float_list(&[1.0, 0.0]),
    );
    let gcode = emit_with_config(&layers, configured);
    let (entity_order, tool_orders) = emitted_visitation(&gcode, &layers);
    assert_eq!(
        tool_orders[0],
        vec![1, 0],
        "layer 0 must visit tool 1 then tool 0"
    );
    assert_eq!(
        entity_order[0],
        vec![1, 0, 2],
        "layer 0 stable-partitions tool-1 entities ahead of tool-0 entities"
    );
    for layer_index in 1..layers.len() {
        assert_eq!(
            tool_orders[layer_index],
            vec![0, 1, 0],
            "layer {layer_index} must keep baseline order"
        );
        assert_eq!(
            entity_order[layer_index],
            vec![0, 1, 2],
            "layer {layer_index} entities stay authored"
        );
    }

    let mut default_first = ResolvedConfig::default();
    default_first
        .extensions
        .insert("first_layer_print_sequence".to_string(), float_list(&[0.0]));
    let default_gcode = emit_with_config(&layers, default_first);
    let (default_entities, default_tools) = emitted_visitation(&default_gcode, &layers);
    assert_eq!(
        default_tools[0],
        vec![0, 1, 0],
        "default [0] is baseline order"
    );
    assert_eq!(default_entities[0], vec![0, 1, 2]);
}

/// AC-4: `other_layers_print_sequence = [1, 0]` with nums 1 covers layers 1..2
/// and sorts each covered layer to `[1, 0]`; nums 0 leaves all layers baseline.
#[test]
fn other_layer_sequence_and_zero_count() {
    let layers = uniform_layers(4);

    let mut configured = ResolvedConfig::default();
    configured.extensions.insert(
        "other_layers_print_sequence".to_string(),
        float_list(&[1.0, 0.0]),
    );
    configured.extensions.insert(
        "other_layers_print_sequence_nums".to_string(),
        ConfigValue::Int(1),
    );
    let (_, tool_orders) = emitted_visitation(&emit_with_config(&layers, configured), &layers);
    assert_eq!(tool_orders[0], vec![0, 1, 0], "layer 0 is never covered");
    assert_eq!(tool_orders[1], vec![1, 0], "layer 1 is covered");
    assert_eq!(tool_orders[2], vec![1, 0], "layer 2 is covered");
    assert_eq!(tool_orders[3], vec![0, 1, 0], "layer 3 is beyond coverage");

    let mut zero_count = ResolvedConfig::default();
    zero_count.extensions.insert(
        "other_layers_print_sequence".to_string(),
        float_list(&[1.0, 0.0]),
    );
    zero_count.extensions.insert(
        "other_layers_print_sequence_nums".to_string(),
        ConfigValue::Int(0),
    );
    let (_, baseline_orders) = emitted_visitation(&emit_with_config(&layers, zero_count), &layers);
    for (layer_index, order) in baseline_orders.iter().enumerate() {
        assert_eq!(
            order,
            &vec![0, 1, 0],
            "layer {layer_index} stays baseline with nums=0"
        );
    }
}

/// AC-5: nums 2 covers the first two full cycles (layers 1..4) and leaves
/// layer 5 (beyond `len(seq) * nums`) at baseline.
#[test]
fn repeat_count_covers_first_n_cycles_only() {
    let layers = uniform_layers(6);
    let mut configured = ResolvedConfig::default();
    configured.extensions.insert(
        "other_layers_print_sequence".to_string(),
        float_list(&[1.0, 0.0]),
    );
    configured.extensions.insert(
        "other_layers_print_sequence_nums".to_string(),
        ConfigValue::Int(2),
    );
    let (_, tool_orders) = emitted_visitation(&emit_with_config(&layers, configured), &layers);
    assert_eq!(tool_orders[0], vec![0, 1, 0], "layer 0 stays baseline");
    for layer_index in 1..=4 {
        assert_eq!(
            tool_orders[layer_index],
            vec![1, 0],
            "layer {layer_index} is in a covered cycle"
        );
    }
    assert_eq!(tool_orders[5], vec![0, 1, 0], "layer 5 is beyond coverage");
}

/// AC-6: locked entities stay pinned at their authored indices while unlocked
/// entities stable-partition around them (ADR-0062).
#[test]
fn locked_entities_pinned_at_authored_positions() {
    // Authored layer: [tool0, tool1(lock), tool1(lock), tool0, tool1].
    let layers = vec![fixture_layer(0, &[0, 1, 1, 0, 1], &[(1, 42), (2, 42)])];
    let mut configured = ResolvedConfig::default();
    configured.extensions.insert(
        "first_layer_print_sequence".to_string(),
        float_list(&[1.0, 0.0]),
    );
    let gcode = emit_with_config(&layers, configured);
    let (entity_order, tool_orders) = emitted_visitation(&gcode, &layers);
    assert_eq!(
        entity_order[0],
        vec![4, 1, 2, 0, 3],
        "unlocked tool-1 entity 4 moves to the front; locked run 1..2 stays pinned; tool-0 entities follow"
    );
    assert_eq!(
        &entity_order[0][1..=2],
        &[1, 2],
        "locked entities remain at authored indices 1 and 2"
    );
    assert_eq!(tool_orders[0], vec![1, 0]);
}
