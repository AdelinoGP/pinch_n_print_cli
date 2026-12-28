//! Packet 20: prime-tower body parity — depth planning, finish-layer assembly,
//! forced filament, smooth timelapse, gap corridor, canonical spellings, and
//! belt-printer composition.
//!
//! Oracles: `WipeTower2::plan_tower`, `WipeTower2::finish_layer`,
//! `WipeTower::generate_wipe_tower_blocks`, `WipeTower::get_limit_depth_by_height`,
//! `WipeTower::plan_tower_new`, `PrintConfig.cpp::init_fff_params`.

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey, ToolChange,
};
use slicer_sdk::error::ModuleError;
use slicer_sdk::test_prelude::print_entity;
use slicer_sdk::traits::{
    FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};
use wipe_tower::{TowerPlan, WipeTower};

// ── fixtures ────────────────────────────────────────────────────────────────

fn printable_area() -> ConfigValue {
    ConfigValue::List(vec![
        ConfigValue::Float(0.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(250.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(250.0),
    ])
}

fn base_map() -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(true)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        ("prime_tower_width".to_string(), ConfigValue::Float(60.0)),
        ("prime_volume".to_string(), ConfigValue::Float(45.0)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        ("retract_length".to_string(), ConfigValue::Float(2.0)),
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        // Packet 04 owns wall shapes/rotation/extra flow and changed the
        // canonical default wall to `rib`; these packet-20 body tests pin the
        // rectangle wall so their shape/count assertions stay isolated.
        (
            "wipe_tower_wall_type".to_string(),
            ConfigValue::String("rectangle".to_string()),
        ),
        ("printable_area".to_string(), printable_area()),
    ])
}

fn config_with(extras: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map = base_map();
    for (key, value) in extras {
        map.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(map)
}

fn tower_for(extras: &[(&str, ConfigValue)]) -> (WipeTower, ConfigView) {
    let config = config_with(extras);
    let tower = WipeTower::from_config(&config).expect("fixture config must be valid");
    (tower, config)
}

fn make_entity(entity_id: u64, layer_index: u32, z: f32, tool: u32) -> PrintEntity {
    print_entity(
        entity_id,
        ExtrusionRole::OuterWall,
        vec![Point3WithWidth {
            x: 5.0,
            y: 5.0,
            z,
            width: 0.4,
            flow_factor: 1.0,
            ..Default::default()
        }],
        RegionKey {
            global_layer_index: layer_index,
            object_id: "part".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        tool,
    )
}

fn make_layer(
    layer_index: u32,
    z: f32,
    tools: &[u32],
    tool_changes: Vec<ToolChange>,
) -> LayerCollectionIR {
    let entities = tools
        .iter()
        .enumerate()
        .map(|(position, &tool)| {
            make_entity(
                u64::from(layer_index) * 100 + position as u64 + 1,
                layer_index,
                z,
                tool,
            )
        })
        .collect();
    LayerCollectionIR {
        global_layer_index: layer_index,
        z,
        ordered_entities: entities,
        tool_changes,
        ..Default::default()
    }
}

fn tc(after_entity_index: u32, from_tool: u32, to_tool: u32) -> ToolChange {
    ToolChange {
        after_entity_index,
        from_tool,
        to_tool,
    }
}

fn plan_for(tower: &WipeTower, layers: &[LayerCollectionIR]) -> TowerPlan {
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    tower
        .plan_tower_depths(&views)
        .expect("plan_tower_depths must succeed")
}

fn run_for(
    tower: &WipeTower,
    config: &ConfigView,
    layers: &[LayerCollectionIR],
) -> Result<FinalizationOutputBuilder, ModuleError> {
    let views: Vec<LayerCollectionView> = layers
        .iter()
        .cloned()
        .map(LayerCollectionView::new)
        .collect();
    let mut output = FinalizationOutputBuilder::new();
    tower.run_finalization(&views, &mut output, config)?;
    Ok(output)
}

#[derive(Debug, Clone)]
struct BodyPush {
    layer: u32,
    path: ExtrusionPath3D,
    tool_index: u32,
    region_key: RegionKey,
    priority: u32,
}

fn body_pushes(output: &FinalizationOutputBuilder) -> Vec<BodyPush> {
    output
        .priority_pushes()
        .filter(|(_, path, ..)| matches!(path.role, ExtrusionRole::WipeTower))
        .map(|(layer, path, tool_index, region_key, priority)| BodyPush {
            layer,
            path: path.clone(),
            tool_index,
            region_key: region_key.clone(),
            priority,
        })
        .collect()
}

#[derive(Debug, Clone)]
struct PurgeInsert {
    layer: u32,
    path: ExtrusionPath3D,
    tool_index: u32,
    region_key: RegionKey,
}

fn purge_inserts(output: &FinalizationOutputBuilder) -> Vec<PurgeInsert> {
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                layer,
                path,
                tool_index,
                region_key,
                ..
            } if matches!(path.role, ExtrusionRole::WipeTower) => Some(PurgeInsert {
                layer: *layer,
                path: path.clone(),
                tool_index: *tool_index,
                region_key: region_key.clone(),
            }),
            _ => None,
        })
        .collect()
}

fn grid_ys(pushes: &[BodyPush], layer: u32) -> Vec<f32> {
    let mut ys: Vec<f32> = pushes
        .iter()
        .filter(|push| push.layer == layer && push.path.points.len() == 2)
        .map(|push| push.path.points[0].y)
        .collect();
    ys.sort_by(|a, b| a.partial_cmp(b).expect("finite grid y"));
    ys
}

fn assert_close(actual: f32, expected: f32, what: &str) {
    assert!(
        (actual - expected).abs() <= 1e-3,
        "{what}: expected {expected}, got {actual}"
    );
}

fn assert_depths(actual: &[f32], expected: &[f32], what: &str) {
    assert_eq!(
        actual.len(),
        expected.len(),
        "{what}: depth count mismatch, got {actual:?}"
    );
    for (index, (&got, &want)) in actual.iter().zip(expected).enumerate() {
        assert!(
            (got - want).abs() <= 1e-3,
            "{what}: layer {index} expected depth {want}, got {got} (all: {actual:?})"
        );
    }
}

// ── AC-3: canonical backward max-propagation (`WipeTower2::plan_tower`) ─────

/// Raw tool-change depths `(6.0, 2.0, 4.0)` at `pitch = 0.4` (100% gap,
/// `line_width = 0.4`, `prime_tower_width = 60`): rows = trunc(volume / 4.8) +
/// 1 gives 15 rows for volume 70 (6.0 mm), 5 rows for 20 (2.0 mm), and 10 rows
/// for 45 (4.0 mm). Canonical `WipeTower2::plan_tower` walks top-down, seeding
/// every lower layer to the top layer's depth and then clamping each layer to
/// at least its own toolchange depth: layer 2 = 4.0 → layers 1/0 seeded 4.0 →
/// layer 1 = max(4.0, 2.0) = 4.0 → layer 0 = max(4.0, 6.0) = 6.0. The
/// tower-wide max is 6.0 + line_width = 6.4.
#[test]
fn plan_tower_depths_backward_max_propagation_matches_canonical() {
    let extras = [
        ("prime_tower_infill_gap", ConfigValue::Percent(100.0)),
        (
            "filament_prime_volume",
            ConfigValue::List(vec![
                ConfigValue::Float(45.0),
                ConfigValue::Float(70.0),
                ConfigValue::Float(20.0),
                ConfigValue::Float(45.0),
            ]),
        ),
    ];
    let (tower, _config) = tower_for(&extras);
    let layers = vec![
        make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)]),
        make_layer(1, 0.4, &[1], vec![tc(0, 1, 2)]),
        make_layer(2, 0.6, &[2], vec![tc(0, 2, 3)]),
    ];

    // Packet 67 `WipeTower2::set_toolchange` also reserves the canonical
    // ramming depth for every block: with the default SEMM parameters,
    // ram_line_width = 1.2 * 0.4 = 0.48, usable_width = 60 - 3 * 0.4 = 58.8,
    // volume = 0.25 * 86.1 = 21.525, quotient 21.525 / (0.48 * 0.2 * 58.8) =
    // 3.813 -> (trunc + 1) = 4 rows * 0.48 = 1.92 mm. Raw block depths are
    // therefore (6.0 + 1.92, 2.0 + 1.92, 4.0 + 1.92) = (7.92, 3.92, 5.92).
    let plan = plan_for(&tower, &layers);
    assert_depths(
        &plan.tool_change_depths[0],
        &[7.92],
        "layer 0 raw tool-change block depth (6.0 wipe + 1.92 ramming)",
    );
    assert_depths(
        &plan.tool_change_depths[1],
        &[3.92],
        "layer 1 raw tool-change block depth (2.0 wipe + 1.92 ramming)",
    );
    assert_depths(
        &plan.tool_change_depths[2],
        &[5.92],
        "layer 2 raw tool-change block depth (4.0 wipe + 1.92 ramming)",
    );
    // Canonical `WipeTower2::plan_tower`: raw (7.92, 3.92, 5.92) -> planned
    // (7.92, 5.92, 5.92).
    assert_depths(
        &plan.layer_depths,
        &[7.92, 5.92, 5.92],
        "backward max-propagation (WipeTower2::plan_tower)",
    );
    assert_close(
        plan.max_depth,
        7.92 + 0.4,
        "tower-wide max depth = max layer depth + line_width",
    );
    assert_eq!(
        plan.body_layers,
        vec![0, 1, 2],
        "every spanned layer emits tower body with default no_sparse_layers=false"
    );
}

// ── AC-3b: framework uniformity (`WipeTower::generate_wipe_tower_blocks`) ───

#[test]
fn plan_tower_depths_framework_forces_every_layer_to_first_depth() {
    let extras = [
        ("prime_tower_infill_gap", ConfigValue::Percent(100.0)),
        ("prime_volume", ConfigValue::Float(20.0)),
    ];
    let (plain, _plain_cfg) = tower_for(&extras);
    let mut framework_extras = extras.to_vec();
    framework_extras.push(("prime_tower_enable_framework", ConfigValue::Bool(true)));
    let (framework, _fw_cfg) = tower_for(&framework_extras);

    // Each tool change reserves 5 rows * 0.4 = 2.0 mm at volume 20 plus the
    // packet-67 canonical ramming depth 1.92 mm (4 rows * 0.48; see the
    // backward-propagation fixture derivation) = 3.92 mm per block.
    let layers = vec![
        make_layer(
            0,
            0.2,
            &[1, 1, 1],
            vec![tc(0, 0, 1), tc(1, 0, 1), tc(2, 0, 1)],
        ),
        make_layer(1, 0.4, &[1], vec![tc(0, 0, 1)]),
        make_layer(2, 0.6, &[1], vec![tc(0, 0, 1)]),
    ];

    let plain_plan = plan_for(&plain, &layers);
    assert_depths(
        &plain_plan.tool_change_depths[0],
        &[3.92, 3.92, 3.92],
        "layer 0 three blocks (2.0 wipe + 1.92 ramming each)",
    );
    assert_depths(
        &plain_plan.layer_depths,
        &[11.76, 3.92, 3.92],
        "framework=false preserves per-layer depth",
    );

    let framework_plan = plan_for(&framework, &layers);
    assert_depths(
        &framework_plan.layer_depths,
        &[11.76, 11.76, 11.76],
        "framework=true forces every layer to 3 * block_depth",
    );
    assert_close(framework_plan.max_depth, 12.16, "framework max depth");
}

// ── AC-4: idle layers (`wipe_tower_no_sparse_layers`) ───────────────────────

#[test]
fn idle_layers_follow_wipe_tower_no_sparse_layers() {
    // Five layers; tool changes only on layers 1 and 4.
    let layers: Vec<LayerCollectionIR> = (0..5)
        .map(|index| {
            let z = 0.2 * (index as f32 + 1.0);
            let tcs = if index == 1 || index == 4 {
                vec![tc(0, 0, 1)]
            } else {
                Vec::new()
            };
            make_layer(index, z, &[0], tcs)
        })
        .collect();

    let (dense, dense_cfg) = tower_for(&[]);
    let dense_plan = plan_for(&dense, &layers);
    assert_eq!(
        dense_plan.body_layers,
        vec![0, 1, 2, 3, 4],
        "no_sparse_layers=false emits body on every spanned layer"
    );
    let dense_out = run_for(&dense, &dense_cfg, &layers).expect("dense run");
    let mut dense_body_layers: Vec<u32> = body_pushes(&dense_out)
        .iter()
        .map(|push| push.layer)
        .collect();
    dense_body_layers.sort_unstable();
    dense_body_layers.dedup();
    assert_eq!(
        dense_body_layers,
        vec![0, 1, 2, 3, 4],
        "no_sparse_layers=false body entities must cover all five layers"
    );

    let (sparse, sparse_cfg) =
        tower_for(&[("wipe_tower_no_sparse_layers", ConfigValue::Bool(true))]);
    let sparse_plan = plan_for(&sparse, &layers);
    assert_eq!(
        sparse_plan.body_layers,
        vec![1, 4],
        "no_sparse_layers=true emits body only on tool-change layers"
    );
    let sparse_out = run_for(&sparse, &sparse_cfg, &layers).expect("sparse run");
    let mut sparse_body_layers: Vec<u32> = body_pushes(&sparse_out)
        .iter()
        .map(|push| push.layer)
        .collect();
    sparse_body_layers.sort_unstable();
    sparse_body_layers.dedup();
    assert_eq!(
        sparse_body_layers,
        vec![1, 4],
        "no_sparse_layers=true must omit idle layers 0, 2 and 3"
    );
}

// ── AC-5: finish_layer assembly order and anchor-free channel ───────────────

#[test]
fn finish_layer_assembly_order_and_coexistence_with_anchored_purges() {
    let (tower, config) = tower_for(&[]);
    let layers = vec![make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)])];
    let output = run_for(&tower, &config, &layers).expect("body run");
    let pushes = body_pushes(&output);
    assert!(
        !pushes.is_empty(),
        "finish_layer must push body entities through the priority channel"
    );

    // Canonical order: inner perimeter -> grid infill -> outer wall -> brim.
    assert_eq!(
        pushes[0].path.points.len(),
        5,
        "first body path is the closed inner perimeter"
    );
    let inner_min_x = pushes[0]
        .path
        .points
        .iter()
        .map(|point| point.x)
        .fold(f32::INFINITY, f32::min);
    assert_close(
        inner_min_x,
        10.0 + 0.4,
        "inner perimeter inset by line_width",
    );

    let outer_index = pushes
        .iter()
        .position(|push| {
            push.path.points.len() == 4
                && push
                    .path
                    .points
                    .iter()
                    .all(|point| point.x >= 10.0 - 1e-3 && point.x <= 70.0 + 1e-3)
        })
        .expect("one open outer wall path at the tower bounds");
    assert!(
        pushes[1..outer_index]
            .iter()
            .all(|push| push.path.points.len() == 2),
        "every path between inner perimeter and outer wall must be a 2-point grid line"
    );
    assert!(
        outer_index > 1,
        "grid infill must be emitted between inner perimeter and outer wall"
    );
    assert!(
        pushes[outer_index + 1..]
            .iter()
            .all(|push| push.path.points.len() == 5
                && push.path.points.iter().any(|point| point.x < 10.0 - 1e-3)),
        "paths after the outer wall must be outward-offset brim loops"
    );

    for push in &pushes {
        assert_eq!(push.priority, 8000, "WipeTower.default_priority");
        assert_eq!(push.region_key.object_id, "__wipe_tower__");
        assert!(
            matches!(push.path.role, ExtrusionRole::WipeTower),
            "body paths carry ExtrusionRole::WipeTower"
        );
    }
    assert_eq!(
        pushes
            .iter()
            .filter(|push| push.path.points.len() == 5
                && push.path.points.iter().any(|point| point.x < 10.0 - 1e-3))
            .count(),
        8,
        "default 3.0 mm brim at spacing 0.357 yields 8 loops"
    );

    let purges = purge_inserts(&output);
    assert!(
        purges.iter().all(|insert| insert.layer == 0),
        "purge inserts remain anchored to the tool-change layer"
    );
    for insert in &purges {
        assert_eq!(insert.tool_index, 1, "purge carries the incoming tool");
        assert_eq!(insert.region_key.object_id, "__wipe_tower__");
    }
    assert!(
        !purges.is_empty(),
        "anchored purge blocks must coexist with priority body pushes"
    );

    // Both channels apply cleanly to the same layer: 1 original entity plus all
    // inserted purge entities and all pushed body entities.
    let mut merged = layers.clone();
    output.apply_to(&mut merged).expect("apply_to must succeed");
    let wipe_count = merged[0]
        .ordered_entities
        .iter()
        .filter(|entity| matches!(entity.role, ExtrusionRole::WipeTower))
        .count();
    assert_eq!(
        wipe_count,
        purges.len() + pushes.len(),
        "merged layer must carry every anchored purge and pushed body entity"
    );
}

// ── AC-6 / AC-7: bridging spacing and first-layer solid infill ──────────────

#[test]
fn sparse_grid_spacing_uses_bridging_or_pitch_floor() {
    let layers = vec![
        make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)]),
        make_layer(1, 0.4, &[0], vec![tc(0, 0, 1)]),
    ];

    // bridging 4.0, pitch 0.6, volume 70 -> depth 9.0, inner depth 8.2 >= 4.0.
    let (bridging, bridging_cfg) = tower_for(&[
        ("prime_volume", ConfigValue::Float(70.0)),
        ("wipe_tower_bridging", ConfigValue::Float(4.0)),
    ]);
    let out = run_for(&bridging, &bridging_cfg, &layers).expect("bridging run");
    let ys = grid_ys(&body_pushes(&out), 1);
    assert!(
        ys.len() >= 2,
        "need at least two sparse grid lines, got {ys:?}"
    );
    for pair in ys.windows(2) {
        assert_close(
            pair[1] - pair[0],
            4.0,
            "sparse grid spacing = max(pitch, wipe_tower_bridging)",
        );
    }

    // Default bridging 10.0 with volume 45 -> depth 6.0, inner depth 5.2 < 10:
    // spacing falls back to the 0.6 mm pitch floor.
    let (default, default_cfg) = tower_for(&[]);
    let out = run_for(&default, &default_cfg, &layers).expect("default bridging run");
    let ys = grid_ys(&body_pushes(&out), 1);
    assert!(ys.len() >= 2, "need at least two grid lines, got {ys:?}");
    for pair in ys.windows(2) {
        assert_close(
            pair[1] - pair[0],
            0.6,
            "sub-bridging inner depth uses scan pitch floor",
        );
    }
}

#[test]
fn first_tower_layer_is_solid_pitch_and_later_layers_are_sparse() {
    let layers = vec![
        make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)]),
        make_layer(1, 0.4, &[0], vec![tc(0, 0, 1)]),
    ];
    let (tower, config) = tower_for(&[
        ("prime_volume", ConfigValue::Float(70.0)),
        ("wipe_tower_bridging", ConfigValue::Float(4.0)),
    ]);
    let out = run_for(&tower, &config, &layers).expect("solid/sparse run");
    let pushes = body_pushes(&out);

    let first_ys = grid_ys(&pushes, 0);
    assert!(first_ys.len() >= 2, "first layer grid lines missing");
    for pair in first_ys.windows(2) {
        assert_close(pair[1] - pair[0], 0.6, "first layer solid pitch");
    }

    let later_ys = grid_ys(&pushes, 1);
    assert!(later_ys.len() >= 2, "later layer sparse grid lines missing");
    for pair in later_ys.windows(2) {
        assert_close(pair[1] - pair[0], 4.0, "later layer sparse bridging");
    }
    assert!(
        first_ys.len() > later_ys.len(),
        "solid first layer must contain more grid lines than sparse layer"
    );
}

// ── AC-8 / AC-N2: forced filament and fatal out-of-range check ──────────────

fn two_tool_layer() -> LayerCollectionIR {
    // Incoming tool is tool 0 (1-based filament 1); tool 1 is the leaving tool.
    // Forced `wipe_tower_filament = 2` must stamp tool index 1 instead.
    make_layer(0, 0.2, &[1, 0], vec![tc(0, 1, 0)])
}

#[test]
fn forced_wipe_tower_filament_stamps_body_tool_index() {
    let layers = vec![two_tool_layer()];

    let (auto, auto_cfg) = tower_for(&[]);
    let auto_pushes = body_pushes(&run_for(&auto, &auto_cfg, &layers).expect("auto run"));
    assert!(!auto_pushes.is_empty());
    assert!(
        auto_pushes.iter().all(|push| push.tool_index == 0),
        "auto mode keeps the layer's incoming tool (tc.to_tool = 0)"
    );

    let (forced, forced_cfg) = tower_for(&[("wipe_tower_filament", ConfigValue::Int(2))]);
    let forced_pushes = body_pushes(&run_for(&forced, &forced_cfg, &layers).expect("forced run"));
    assert!(!forced_pushes.is_empty());
    let is_brim = |path: &ExtrusionPath3D| {
        path.points
            .iter()
            .any(|point| point.x < 10.0 - 1e-4 || point.x > 70.0 + 1e-4)
    };
    let forced_body: Vec<&BodyPush> = forced_pushes
        .iter()
        .filter(|push| !is_brim(&push.path))
        .collect();
    assert!(
        !forced_body.is_empty(),
        "forced run must have body geometry"
    );
    assert!(
        forced_body.iter().all(|push| push.tool_index == 1),
        "1-based wipe_tower_filament = 2 stamps non-brim body entities with tool_index = 1"
    );
    assert!(
        forced_pushes
            .iter()
            .filter(|push| is_brim(&push.path))
            .all(|push| push.tool_index == 0),
        "first-layer brim keeps tool_index = 0 (AC-2b)"
    );
}

#[test]
fn wipe_tower_filament_out_of_range_is_fatal() {
    let (tower, config) = tower_for(&[("wipe_tower_filament", ConfigValue::Int(5))]);
    let layers = vec![two_tool_layer()];
    let err = run_for(&tower, &config, &layers)
        .expect_err("wipe_tower_filament = 5 on a 2-tool print must fail fatally");
    assert!(err.fatal, "out-of-range filament error must be fatal");
    assert!(
        err.message.contains("wipe_tower_filament")
            && err.message.contains('5')
            && err.message.contains("1..=2"),
        "error must name the key, offending value and valid range; got: {}",
        err.message
    );
}

// ── AC-9 / AC-14: smooth timelapse and canonical 0/1 spellings ─────────────

fn single_tool_layers() -> Vec<LayerCollectionIR> {
    (0..3)
        .map(|index| {
            let z = 0.2 * (index as f32 + 1.0);
            make_layer(index, z, &[0], Vec::new())
        })
        .collect()
}

#[test]
fn smooth_timelapse_emits_wall_only_equalised_tower_every_layer() {
    let layers = single_tool_layers();
    let (smooth, smooth_cfg) =
        tower_for(&[("timelapse_type", ConfigValue::String("smooth".into()))]);
    let plan = plan_for(&smooth, &layers);
    assert!(plan.smooth, "timelapse_type=smooth must set smooth plan");
    assert_eq!(
        plan.body_layers,
        vec![0, 1, 2],
        "smooth timelapse emits a tower layer on every object layer"
    );
    assert_depths(
        &plan.layer_depths,
        &[plan.layer_depths[0]; 3],
        "smooth timelapse equalises all layer depths",
    );
    let out = run_for(&smooth, &smooth_cfg, &layers).expect("smooth run");
    let pushes = body_pushes(&out);
    for layer in 0..3u32 {
        let layer_pushes: Vec<&BodyPush> =
            pushes.iter().filter(|push| push.layer == layer).collect();
        let walls: Vec<&&BodyPush> = layer_pushes
            .iter()
            .filter(|push| push.path.points.len() == 4)
            .collect();
        assert_eq!(
            walls.len(),
            1,
            "smooth layer {layer} must emit exactly one open outer wall (no inner perimeter/grid)"
        );
        assert!(
            layer_pushes.iter().all(|push| push.path.points.len() == 4
                || (layer == 0
                    && push.path.points.len() == 5
                    && push.path.points.iter().any(|point| point.x < 10.0 - 1e-3))),
            "smooth layer {layer} may carry only the wall and first-layer brim loops"
        );
    }
    assert_eq!(
        pushes.iter().filter(|push| push.layer == 0).count(),
        1 + 8,
        "smooth first tower layer emits the wall plus its 8 default brim loops"
    );

    let (traditional, traditional_cfg) =
        tower_for(&[("timelapse_type", ConfigValue::String("traditional".into()))]);
    assert!(
        plan_for(&traditional, &layers).body_layers.is_empty(),
        "traditional timelapse on a single-filament print emits no tower"
    );
    let out = run_for(&traditional, &traditional_cfg, &layers).expect("traditional run");
    assert!(
        body_pushes(&out).is_empty(),
        "traditional single-filament print must emit zero body entities"
    );
}

#[test]
fn timelapse_canonical_zero_one_spellings_and_unknown_fails() {
    let layers = single_tool_layers();
    let (word_smooth, _) = tower_for(&[("timelapse_type", ConfigValue::String("smooth".into()))]);
    let (one_smooth, one_cfg) = tower_for(&[("timelapse_type", ConfigValue::String("1".into()))]);
    assert_eq!(
        plan_for(&word_smooth, &layers).layer_depths,
        plan_for(&one_smooth, &layers).layer_depths,
        "timelapse_type=1 must equal smooth"
    );
    let one_out = run_for(&one_smooth, &one_cfg, &layers).expect("timelapse_type=1 run");
    assert_eq!(
        body_pushes(&one_out).len(),
        3 + 8,
        "timelapse_type=1 emits one wall per object layer plus the first-layer brim"
    );

    let (word_traditional, _) =
        tower_for(&[("timelapse_type", ConfigValue::String("traditional".into()))]);
    let (zero_traditional, _) = tower_for(&[("timelapse_type", ConfigValue::String("0".into()))]);
    assert_eq!(
        plan_for(&word_traditional, &layers).body_layers,
        plan_for(&zero_traditional, &layers).body_layers,
        "timelapse_type=0 must equal traditional"
    );
    assert!(
        plan_for(&zero_traditional, &layers).body_layers.is_empty(),
        "timelapse_type=0 selects traditional silence on a single-tool print"
    );

    let config = config_with(&[("timelapse_type", ConfigValue::String("spiral".into()))]);
    let err = match WipeTower::from_config(&config) {
        Ok(_) => panic!("unknown timelapse_type spelling must fail fatally"),
        Err(error) => error,
    };
    assert!(err.fatal, "unknown timelapse_type must be fatal");
    assert!(
        err.message.contains("timelapse_type") && err.message.contains("spiral"),
        "error must name timelapse_type and the offending value; got: {}",
        err.message
    );
}

// ── AC-11: gap corridor (`prime_tower_skip_points`) ─────────────────────────

#[test]
fn skip_points_controls_open_gap_corridor_vs_closed_outer_wall() {
    let layers = vec![make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)])];

    let (open_tower, open_cfg) = tower_for(&[]);
    let open_pushes = body_pushes(&run_for(&open_tower, &open_cfg, &layers).expect("open run"));
    let open_wall = open_pushes
        .iter()
        .find(|push| {
            push.path.points.len() == 4
                && push
                    .path
                    .points
                    .iter()
                    .all(|point| point.x >= 10.0 - 1e-3 && point.x <= 70.0 + 1e-3)
        })
        .expect("default skip_points=true emits an open 4-point outer wall");
    assert_ne!(
        open_wall.path.points.first().map(|p| (p.x, p.y)),
        open_wall.path.points.last().map(|p| (p.x, p.y)),
        "open gap corridor means the outer wall polyline is not closed"
    );

    let (closed_tower, closed_cfg) =
        tower_for(&[("prime_tower_skip_points", ConfigValue::Bool(false))]);
    let closed_pushes =
        body_pushes(&run_for(&closed_tower, &closed_cfg, &layers).expect("closed run"));
    let closed_wall = closed_pushes
        .iter()
        .find(|push| {
            push.path.points.len() == 5
                && push
                    .path
                    .points
                    .iter()
                    .all(|point| point.x >= 10.0 - 1e-3 && point.x <= 70.0 + 1e-3)
        })
        .expect("skip_points=false emits a 5-point closed outer wall");
    assert_eq!(
        closed_wall.path.points.first().map(|p| (p.x, p.y)),
        closed_wall.path.points.last().map(|p| (p.x, p.y)),
        "skip_points=false closes the outer wall loop with a repeated vertex"
    );
}

// ── AC-N4: belt-printer composition ─────────────────────────────────────────

fn belt_extras() -> Vec<(&'static str, ConfigValue)> {
    vec![
        ("belt_printer", ConfigValue::Bool(true)),
        ("belt_slice_rotation", ConfigValue::String("x".into())),
        ("belt_slice_rotation_angle", ConfigValue::Float(45.0)),
        ("build_plate_tilt_x", ConfigValue::Float(45.0)),
        ("belt_z_shift", ConfigValue::Float(-15.0)),
    ]
}

#[test]
fn belt_purge_tower_early_return_wins_even_for_smooth_timelapse() {
    let mut extras = belt_extras();
    extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(true)));
    extras.push(("timelapse_type", ConfigValue::String("smooth".into())));
    let (tower, config) = tower_for(&extras);
    let layers = single_tool_layers();
    let output = run_for(&tower, &config, &layers).expect("belt purge run must succeed");
    assert_eq!(
        output.priority_pushes().count(),
        0,
        "belt purge tower takes over: zero body pushes even with smooth timelapse"
    );
    assert_eq!(
        purge_inserts(&output).len(),
        0,
        "belt purge tower takes over: zero purge inserts"
    );
}

#[test]
fn belt_floor_clips_every_body_and_purge_path_above_floor() {
    let mut extras = belt_extras();
    extras.push(("belt_purge_tower_enabled", ConfigValue::Bool(false)));
    let (tower, config) = tower_for(&extras);
    let layers = vec![make_layer(0, 0.2, &[0], vec![tc(0, 0, 1)])];
    let output = run_for(&tower, &config, &layers).expect("belt clip run must succeed");

    let pushes = body_pushes(&output);
    let purges = purge_inserts(&output);
    assert!(
        !pushes.is_empty(),
        "clipping must leave the above-floor body segments"
    );
    assert!(
        !purges.is_empty(),
        "clipping must leave the above-floor purge segments"
    );

    // Floor for rotation x at 45 deg with belt_z_shift = -15 is z_floor = y - 15,
    // so only points with y <= 15.2 lie above the layer's z = 0.2 plane.
    let mut max_y = f32::NEG_INFINITY;
    for path in pushes
        .iter()
        .map(|push| &push.path)
        .chain(purges.iter().map(|insert| &insert.path))
    {
        for point in &path.points {
            assert!(
                point.z + 1e-3 >= point.y - 15.0,
                "clipped point ({}, {}, {}) lies below the belt floor",
                point.x,
                point.y,
                point.z
            );
            max_y = max_y.max(point.y);
        }
    }
    assert!(
        max_y <= 15.3,
        "outer wall/brim reaching y=16..18.857 must be clipped at the floor (y<=15.2), got max y {max_y}"
    );
}

// ── AC-N5: disabled tower inertness ─────────────────────────────────────────

#[test]
fn disabled_tower_emits_nothing_even_with_smooth_timelapse() {
    let (tower, config) = tower_for(&[
        ("enable_prime_tower", ConfigValue::Bool(false)),
        ("timelapse_type", ConfigValue::String("smooth".into())),
    ]);
    assert!(
        !tower.smooth_timelapse_enabled(),
        "smooth timelapse requires enable_prime_tower"
    );
    let layers = single_tool_layers();
    assert!(
        plan_for(&tower, &layers).body_layers.is_empty(),
        "disabled tower plans no body layers"
    );
    let output = run_for(&tower, &config, &layers).expect("disabled run must succeed");
    assert_eq!(output.priority_pushes().count(), 0);
    assert_eq!(
        output
            .merge_ops()
            .filter(|op| matches!(op, MergeOp::InsertEntityAt { .. }))
            .count(),
        0
    );
}

// ── Depth plan sanity for smooth: equalised depth from limit_depth_by_height ─

#[test]
fn smooth_single_filament_depth_matches_height_limited_minimum() {
    let layers = single_tool_layers();
    let (tower, _config) = tower_for(&[("timelapse_type", ConfigValue::String("smooth".into()))]);
    let plan = plan_for(&tower, &layers);
    // `WipeTower::get_limit_depth_by_height`: below the 5 mm breakpoint the
    // minimum tower depth is 5.0 mm.
    assert_depths(&plan.layer_depths, &[5.0, 5.0, 5.0], "smooth min depth");
    assert_eq!(plan.body_layers, vec![0, 1, 2]);
}
