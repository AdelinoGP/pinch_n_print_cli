//! Packet `orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower` TDD guard.
//!
//! Oracle: OrcaSlicer `PrintConfig.cpp` (`init_fff_params`: `flush_into_infill`
//! false, `flush_into_objects` false, `flush_into_support` true),
//! `WipingExtrusions::is_overriddable`, `WipingExtrusions::is_support_overriddable`
//! and `WipingExtrusions::mark_wiping_extrusions` (`ToolOrdering.cpp`);
//! `WipeTower2::get_wipe_depth` (`WipeTower2.cpp`) fixes the emitted row count.

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{
    ConfigValue, ConfigView, ExtrusionPath3D, ExtrusionRole, LayerCollectionIR, Point3WithWidth,
    PrintEntity, RegionKey,
};
use slicer_sdk::test_prelude::{print_entity, tool_change, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{
    FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};
use toml::Value;
use wipe_tower::WipeTower;

const WHOLE_PRINT_ONLY: &[&str] = &[
    "object",
    "layer_range",
    "modifier",
    "paint_semantic",
    "extruder",
    "tool",
];

/// Fixture geometry: 0.4 mm line, 0.2 mm layer, 60 mm tower width.
/// `cross_section` per full-width scan row = `0.4 * 0.2 * 60 = 4.8` mm^3;
/// scan pitch = `150% * 0.4 = 0.6` mm; planned purge = `prime_volume = 45` mm^3.
const FIXTURE_LINE_WIDTH: f32 = 0.4;
const FIXTURE_LAYER_HEIGHT: f32 = 0.2;
const FIXTURE_TOWER_WIDTH: f32 = 60.0;
const FIXTURE_PRIME_VOLUME: f32 = 45.0;
const FIXTURE_CROSS_SECTION: f32 = 4.8;
const FIXTURE_PITCH: f32 = 0.6;

/// One 200 mm extrusion at 0.4 mm × 0.2 mm × flow 1.0 = 16.0 mm^3.
const ABSORBING_LENGTH_MM: f32 = 200.0;
const ABSORBING_VOLUME: f32 = 16.0;

/// With `V = 16`, `45 - 16 = 29` mm^3 > minimal purge 15; rows =
/// `trunc(29 / 4.8) + 1 = 7`, box depth = `7 * 0.6 = 4.2` mm.
const ABSORBED_ROWS: usize = 7;
/// Baseline 45 mm^3: rows = `trunc(45 / 4.8) + 1 = 10`, box depth = `6.0` mm.
const BASELINE_ROWS: usize = 10;

fn manifest() -> Value {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("wipe-tower.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("wipe-tower.toml must be readable: {e}"));
    text.parse::<Value>()
        .expect("wipe-tower.toml must parse as TOML")
}

fn schema_entry<'a>(manifest: &'a Value, key: &str) -> &'a Value {
    manifest
        .get("config")
        .and_then(|config| config.get("schema"))
        .and_then(|schema| schema.get(key))
        .unwrap_or_else(|| panic!("wipe-tower.toml is missing [config.schema.{key}]"))
}

fn assert_flush_schema_key(manifest: &Value, key: &str, default: bool) {
    let entry = schema_entry(manifest, key);
    assert_eq!(
        entry.get("type").and_then(Value::as_str),
        Some("bool"),
        "{key}: canonical coBool"
    );
    assert_eq!(
        entry.get("default").and_then(Value::as_bool),
        Some(default),
        "{key}: canonical default"
    );
    assert_eq!(
        entry.get("vector_scope").and_then(Value::as_str),
        Some("none"),
        "{key}: scalar-global read (one value governs every layer)"
    );
    assert!(
        entry.get("min").is_none() && entry.get("max").is_none(),
        "{key}: bool rows carry no min/max"
    );
    let denied: Vec<&str> = entry
        .get("denied_scopes")
        .and_then(Value::as_array)
        .unwrap_or_else(|| panic!("{key}: denied_scopes array"))
        .iter()
        .map(|scope| {
            scope
                .as_str()
                .unwrap_or_else(|| panic!("{key}: denied_scopes entries must be strings"))
        })
        .collect();
    assert_eq!(
        denied, WHOLE_PRINT_ONLY,
        "{key}: whole-print denial roster including extruder alongside tool"
    );
}

fn printable_area_250() -> ConfigValue {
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

/// Bound-view base config: every required read plus the canonical fixture
/// geometry. Flush-into keys are absent unless the caller overrides them, so
/// the module's canonical defaults apply.
fn base_map(pairs: &[(&str, ConfigValue)]) -> HashMap<String, ConfigValue> {
    let mut map = HashMap::from([
        ("enable_prime_tower".to_string(), ConfigValue::Bool(true)),
        ("wipe_tower_x".to_string(), ConfigValue::Float(10.0)),
        ("wipe_tower_y".to_string(), ConfigValue::Float(10.0)),
        (
            "prime_tower_width".to_string(),
            ConfigValue::Float(f64::from(FIXTURE_TOWER_WIDTH)),
        ),
        (
            "prime_volume".to_string(),
            ConfigValue::Float(f64::from(FIXTURE_PRIME_VOLUME)),
        ),
        (
            "line_width".to_string(),
            ConfigValue::Float(f64::from(FIXTURE_LINE_WIDTH)),
        ),
        ("retract_length".to_string(), ConfigValue::Float(2.0)),
        ("layer_height".to_string(), ConfigValue::Float(0.2)),
        ("printable_area".to_string(), printable_area_250()),
    ]);
    for (key, value) in pairs {
        map.insert((*key).to_string(), value.clone());
    }
    map
}

fn config_from_declared(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let map = base_map(pairs);
    ConfigView::from_declared(&map, map.keys().map(String::as_str))
}

fn tower(pairs: &[(&str, ConfigValue)]) -> WipeTower {
    WipeTower::from_config(&config_from_declared(pairs)).expect("fixture config must be valid")
}

fn all_flags_false() -> [(&'static str, ConfigValue); 3] {
    [
        ("flush_into_infill", ConfigValue::Bool(false)),
        ("flush_into_support", ConfigValue::Bool(false)),
        ("flush_into_objects", ConfigValue::Bool(false)),
    ]
}

fn extrusion(tool: u32, role: ExtrusionRole, length_mm: f32) -> PrintEntity {
    let mut entity = print_entity(
        u64::from(tool) + 1,
        role,
        vec![
            // exhaustive: fixture pins the polyline point fields needed for volume.
            Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: FIXTURE_LAYER_HEIGHT,
                width: FIXTURE_LINE_WIDTH,
                flow_factor: 0.0,
                ..Default::default()
            },
            // exhaustive: fixture pins the polyline point fields needed for volume.
            Point3WithWidth {
                x: length_mm,
                y: 0.0,
                z: FIXTURE_LAYER_HEIGHT,
                width: FIXTURE_LINE_WIDTH,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        RegionKey {
            global_layer_index: 0,
            object_id: "fixture-object".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        0,
    );
    entity.tool_index = tool;
    entity.path.tool_index = Some(tool);
    entity
}

/// Single-layer fixture: entity 0 is the anchor (tool 0, suspended), the
/// supplied entities sit after it in `ordered_entities`, and the tool change
/// `0 -> 1` anchors after entity 0.
fn toolchange_layer(entities: Vec<PrintEntity>) -> LayerCollectionIR {
    let mut builder = LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(FIXTURE_LAYER_HEIGHT)
        .add_entity(extrusion(0, ExtrusionRole::OuterWall, 1.0))
        .add_tool_change(tool_change(0, 0, 1));
    for entity in entities {
        builder = builder.add_entity(entity);
    }
    builder.build()
}

type WipeInsert = (u32, ExtrusionPath3D, RegionKey);

fn run_tower(wt: &WipeTower, config: &ConfigView, layer: LayerCollectionIR) -> Vec<WipeInsert> {
    let views = vec![LayerCollectionView::new(layer)];
    let mut output = FinalizationOutputBuilder::new();
    wt.run_finalization(&views, &mut output, config)
        .expect("run_finalization must succeed");
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt {
                layer,
                path,
                region_key,
                ..
            } if matches!(path.role, ExtrusionRole::WipeTower) => {
                Some((*layer, path.clone(), region_key.clone()))
            }
            _ => None,
        })
        .collect()
}

/// Two-point positive-flow WipeTower paths are the rectilinear scan rows;
/// the travel (flow 0) and default-on ramming zigzag (four points) are
/// excluded.
fn scan_rows<'a>(inserts: &'a [WipeInsert]) -> Vec<&'a ExtrusionPath3D> {
    inserts
        .iter()
        .filter(|(_, path, _)| {
            path.points.len() == 2 && path.points.iter().any(|point| point.flow_factor > 0.0)
        })
        .map(|(_, path, _)| path)
        .collect()
}

/// Assert the emitted scan-row count and the box depth `rows * scan_pitch`
/// (`WipeTower2::get_wipe_depth`: `rows = trunc(volume / cross_section) + 1`).
fn assert_scan_depth(inserts: &[WipeInsert], expected_rows: usize, context: &str) {
    let rows = scan_rows(inserts);
    assert_eq!(
        rows.len(),
        expected_rows,
        "{context}: emitted scan-row count"
    );
    let mut ys: Vec<f32> = rows.iter().map(|path| path.points[0].y).collect();
    ys.sort_by(|a, b| a.partial_cmp(b).expect("finite scan-row y"));
    let measured_depth =
        ys.last().expect("nonempty rows") - ys.first().expect("nonempty rows") + FIXTURE_PITCH;
    let expected_depth = expected_rows as f32 * FIXTURE_PITCH;
    assert!(
        (measured_depth - expected_depth).abs() <= 1e-3,
        "{context}: scan box depth must be {expected_depth} mm (rows {expected_rows} × pitch {FIXTURE_PITCH}), got {measured_depth}"
    );
}

/// AC-1: the manifest declares all three canonical defaults and the module
/// reads each one from a declared bound view; the `from_declared` whitelist
/// hides undeclared keys so the module falls back to the canonical defaults.
#[test]
fn schema_declares_flush_into_keys() {
    let manifest = manifest();
    assert_flush_schema_key(&manifest, "flush_into_infill", false);
    assert_flush_schema_key(&manifest, "flush_into_support", true);
    assert_flush_schema_key(&manifest, "flush_into_objects", false);

    // Absent keys -> canonical defaults false / true / false.
    let default_tower = tower(&[]);
    assert!(!default_tower.flush_into_infill());
    assert!(default_tower.flush_into_support());
    assert!(!default_tower.flush_into_objects());

    // Explicit flipped values (infill true, support false, objects true).
    let flipped_config = config_from_declared(&[
        ("flush_into_infill", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(false)),
        ("flush_into_objects", ConfigValue::Bool(true)),
    ]);
    let flipped = WipeTower::from_config(&flipped_config).expect("flipped config");
    assert!(flipped.flush_into_infill());
    assert!(!flipped.flush_into_support());
    assert!(flipped.flush_into_objects());

    // Undeclared keys are filtered out by the bound-view whitelist, so the
    // module reads its canonical defaults instead of the authored values.
    let map = base_map(&[
        ("flush_into_infill", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(false)),
        ("flush_into_objects", ConfigValue::Bool(true)),
    ]);
    let declared_only_required = [
        "enable_prime_tower",
        "wipe_tower_x",
        "wipe_tower_y",
        "prime_tower_width",
        "prime_volume",
        "line_width",
        "retract_length",
        "layer_height",
        "printable_area",
    ];
    let filtered = ConfigView::from_declared(&map, declared_only_required);
    let undeclared = WipeTower::from_config(&filtered).expect("undeclared-flag config");
    assert!(!undeclared.flush_into_infill());
    assert!(undeclared.flush_into_support());
    assert!(!undeclared.flush_into_objects());
}

/// AC-2: the canonical `true` default for `flush_into_support` is inert on a
/// wall + sparse layer without support entities, and absorbs a measured
/// support volume `V_s` when support entities are present.
#[test]
fn default_support_gate_is_subject_gated() {
    let default_config = config_from_declared(&[]);
    let default_tower = WipeTower::from_config(&default_config).expect("default config");
    let baseline_config = config_from_declared(&all_flags_false());
    let baseline_tower = WipeTower::from_config(&baseline_config).expect("baseline config");

    // No support subject: wall + sparse layer emits identical tower inserts
    // under the canonical default (support=true) and the all-false baseline.
    let no_support_layer = toolchange_layer(vec![
        extrusion(1, ExtrusionRole::OuterWall, 100.0),
        extrusion(1, ExtrusionRole::SparseInfill, ABSORBING_LENGTH_MM),
    ]);
    let default_inserts = run_tower(&default_tower, &default_config, no_support_layer.clone());
    let baseline_inserts = run_tower(&baseline_tower, &baseline_config, no_support_layer);
    assert_eq!(
        default_inserts, baseline_inserts,
        "default support=true must be inert without support entities"
    );
    assert_scan_depth(&default_inserts, BASELINE_ROWS, "default inert baseline");

    // Support subject present: default support=true absorbs V_s = 16 mm^3,
    // leaving 45 - 16 = 29 mm^3 -> trunc(29 / 4.8) + 1 = 7 scan rows.
    let support_layer = toolchange_layer(vec![extrusion(
        1,
        ExtrusionRole::SupportMaterial,
        ABSORBING_LENGTH_MM,
    )]);
    let absorbed_inserts = run_tower(&default_tower, &default_config, support_layer);
    assert_scan_depth(
        &absorbed_inserts,
        ABSORBED_ROWS,
        "default support absorbs V_s",
    );
    let effective = default_tower.effective_purge_volume(0, 1, ABSORBING_VOLUME);
    assert!(
        (effective - (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME)).abs() <= 1e-3,
        "effective purge after absorbing V_s must be 45 - 16 = 29 mm^3, got {effective}"
    );
    let continuous_depth = (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME) / FIXTURE_CROSS_SECTION;
    assert!(
        (effective / FIXTURE_CROSS_SECTION - continuous_depth).abs() <= 1e-3,
        "(45 - V_s) / cross_section must be {continuous_depth}, got {}",
        effective / FIXTURE_CROSS_SECTION
    );
}

/// AC-3: `flush_into_infill = true` absorbs only sparse (`erInternalInfill`)
/// entities of the incoming tool; walls and internal-solid fill stay unabsorbed.
#[test]
fn infill_flag_absorbs_sparse_only() {
    let config = config_from_declared(&[("flush_into_infill", ConfigValue::Bool(true))]);
    let wt = WipeTower::from_config(&config).expect("infill config");

    // Sparse infill absorbs 16 mm^3 -> 7 rows.
    let sparse_layer = toolchange_layer(vec![extrusion(
        1,
        ExtrusionRole::SparseInfill,
        ABSORBING_LENGTH_MM,
    )]);
    let sparse_inserts = run_tower(&wt, &config, sparse_layer);
    assert_scan_depth(&sparse_inserts, ABSORBED_ROWS, "infill absorbs sparse");
    let effective = wt.effective_purge_volume(0, 1, ABSORBING_VOLUME);
    assert!(
        (effective - (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME)).abs() <= 1e-3,
        "infill effective purge must be 45 - 16 = 29 mm^3, got {effective}"
    );
    let continuous_depth = (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME) / FIXTURE_CROSS_SECTION;
    assert!(
        (effective / FIXTURE_CROSS_SECTION - continuous_depth).abs() <= 1e-3,
        "(45 - V) / cross_section must be {continuous_depth}, got {}",
        effective / FIXTURE_CROSS_SECTION
    );

    // Wall entities are not sparse: depth stays at the 10-row baseline.
    let wall_layer = toolchange_layer(vec![extrusion(
        1,
        ExtrusionRole::OuterWall,
        ABSORBING_LENGTH_MM,
    )]);
    let wall_inserts = run_tower(&wt, &config, wall_layer);
    assert_scan_depth(&wall_inserts, BASELINE_ROWS, "infill ignores walls");
    assert!(
        (wt.effective_purge_volume(0, 1, 0.0) - FIXTURE_PRIME_VOLUME).abs() <= 1e-3,
        "wall-only layer must keep the unabsorbed 45 mm^3 purge"
    );

    // Internal solid infill is canonical `erSolidInfill`, not `erInternalInfill`:
    // it never passes the infill-only gate.
    let solid_layer = toolchange_layer(vec![extrusion(
        1,
        ExtrusionRole::InternalSolidInfill,
        ABSORBING_LENGTH_MM,
    )]);
    let solid_inserts = run_tower(&wt, &config, solid_layer);
    assert_scan_depth(
        &solid_inserts,
        BASELINE_ROWS,
        "infill ignores internal solid infill",
    );
}

/// AC-4: `flush_into_objects = true` absorbs walls and solids; support roles
/// are excluded unless `flush_into_support` is also true.
#[test]
fn objects_flag_absorbs_walls_and_solids() {
    let config = config_from_declared(&[
        ("flush_into_objects", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(false)),
    ]);
    let wt = WipeTower::from_config(&config).expect("objects config");

    // Wall (8 mm^3 at 100 mm) + top solid (8 mm^3 at 100 mm) = 16 mm^3 -> 7 rows.
    let wall_and_solid = toolchange_layer(vec![
        extrusion(1, ExtrusionRole::OuterWall, 100.0),
        extrusion(1, ExtrusionRole::TopSolidInfill, 100.0),
    ]);
    let absorbed_inserts = run_tower(&wt, &config, wall_and_solid);
    assert_scan_depth(
        &absorbed_inserts,
        ABSORBED_ROWS,
        "objects absorbs walls and solids",
    );
    let effective = wt.effective_purge_volume(0, 1, ABSORBING_VOLUME);
    assert!(
        (effective - (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME)).abs() <= 1e-3,
        "objects effective purge must be 45 - 16 = 29 mm^3, got {effective}"
    );
    let continuous_depth = (FIXTURE_PRIME_VOLUME - ABSORBING_VOLUME) / FIXTURE_CROSS_SECTION;
    assert!(
        (effective / FIXTURE_CROSS_SECTION - continuous_depth).abs() <= 1e-3,
        "(45 - V) / cross_section must be {continuous_depth}, got {}",
        effective / FIXTURE_CROSS_SECTION
    );

    // Support entities are not objects when the support gate is off.
    let support_layer = || {
        toolchange_layer(vec![extrusion(
            1,
            ExtrusionRole::SupportMaterial,
            ABSORBING_LENGTH_MM,
        )])
    };
    let support_off_inserts = run_tower(&wt, &config, support_layer());
    assert_scan_depth(
        &support_off_inserts,
        BASELINE_ROWS,
        "objects ignores support while support flag is false",
    );
    assert!(
        (wt.effective_purge_volume(0, 1, 0.0) - FIXTURE_PRIME_VOLUME).abs() <= 1e-3,
        "objects-only gate must leave a support-only layer at 45 mm^3"
    );

    // With the independent support gate on, the same support entity counts.
    let support_on_config = config_from_declared(&[
        ("flush_into_objects", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(true)),
    ]);
    let support_on = WipeTower::from_config(&support_on_config).expect("support-on config");
    let support_on_inserts = run_tower(&support_on, &support_on_config, support_layer());
    assert_scan_depth(
        &support_on_inserts,
        ABSORBED_ROWS,
        "objects plus support absorbs support entities",
    );
}

/// AC-5: `flush_into_support = false` ignores support entities exactly; the
/// explicit `false` equals the all-flags-false baseline.
#[test]
fn support_false_ignores_support_entities() {
    let baseline_config = config_from_declared(&all_flags_false());
    let baseline_tower = WipeTower::from_config(&baseline_config).expect("baseline config");
    let support_off_config =
        config_from_declared(&[("flush_into_support", ConfigValue::Bool(false))]);
    let support_off_tower =
        WipeTower::from_config(&support_off_config).expect("support-false config");

    let support_layer = || {
        toolchange_layer(vec![
            extrusion(1, ExtrusionRole::SupportMaterial, ABSORBING_LENGTH_MM),
            extrusion(1, ExtrusionRole::SupportInterface, ABSORBING_LENGTH_MM),
        ])
    };
    let baseline_inserts = run_tower(&baseline_tower, &baseline_config, support_layer());
    let support_off_inserts = run_tower(&support_off_tower, &support_off_config, support_layer());
    assert_eq!(
        support_off_inserts, baseline_inserts,
        "support=false must match the all-flags-false baseline exactly"
    );
    assert_scan_depth(
        &support_off_inserts,
        BASELINE_ROWS,
        "support=false ignores support entities",
    );
    assert!(
        (support_off_tower.effective_purge_volume(0, 1, 0.0) - FIXTURE_PRIME_VOLUME).abs() <= 1e-3,
        "support=false effective purge must stay 45 mm^3"
    );
}

/// AC-N2: bridge roles (`BridgeInfill`, `InternalBridgeInfill`) never count
/// even with `flush_into_objects = true` (DEV-186(c)).
#[test]
fn bridge_roles_never_count() {
    let baseline_config = config_from_declared(&all_flags_false());
    let baseline_tower = WipeTower::from_config(&baseline_config).expect("baseline config");
    let objects_config = config_from_declared(&[
        ("flush_into_objects", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(false)),
    ]);
    let objects_tower = WipeTower::from_config(&objects_config).expect("objects config");

    let bridge_layer = || {
        toolchange_layer(vec![
            extrusion(1, ExtrusionRole::BridgeInfill, ABSORBING_LENGTH_MM),
            extrusion(1, ExtrusionRole::InternalBridgeInfill, ABSORBING_LENGTH_MM),
        ])
    };
    let baseline_inserts = run_tower(&baseline_tower, &baseline_config, bridge_layer());
    let objects_inserts = run_tower(&objects_tower, &objects_config, bridge_layer());
    assert_eq!(
        objects_inserts, baseline_inserts,
        "bridge roles must never count under flush_into_objects"
    );
    assert_scan_depth(
        &objects_inserts,
        BASELINE_ROWS,
        "bridges excluded from objects gate",
    );
}

/// Self-roles (`WipeTower`, `PrimeTower`) never absorb purge even with the
/// objects gate open.
#[test]
fn self_roles_never_count() {
    let config = config_from_declared(&[
        ("flush_into_objects", ConfigValue::Bool(true)),
        ("flush_into_support", ConfigValue::Bool(false)),
    ]);
    let wt = WipeTower::from_config(&config).expect("objects config");
    let layer = toolchange_layer(vec![
        extrusion(1, ExtrusionRole::WipeTower, ABSORBING_LENGTH_MM),
        extrusion(1, ExtrusionRole::PrimeTower, ABSORBING_LENGTH_MM),
    ]);
    let inserts = run_tower(&wt, &config, layer);
    assert_scan_depth(
        &inserts,
        BASELINE_ROWS,
        "tower self-roles excluded from objects gate",
    );
}

/// The planned tower footprint (`plan_tower_depths` → `TowerPlan::max_depth`,
/// consumed by the bed-bounds validator) shrinks by the absorbed rows:
/// `(10 - 7) * 0.6 = 1.8` mm less deep, never deeper.
#[test]
fn absorbed_volume_shrinks_the_planned_max_depth() {
    let baseline_config = config_from_declared(&all_flags_false());
    let baseline_tower = WipeTower::from_config(&baseline_config).expect("baseline config");
    let absorbed_config = config_from_declared(&[("flush_into_infill", ConfigValue::Bool(true))]);
    let absorbed_tower = WipeTower::from_config(&absorbed_config).expect("infill config");

    let layer = toolchange_layer(vec![extrusion(
        1,
        ExtrusionRole::SparseInfill,
        ABSORBING_LENGTH_MM,
    )]);
    let views = vec![LayerCollectionView::new(layer)];
    let baseline_plan = baseline_tower
        .plan_tower_depths(&views)
        .expect("baseline plan");
    let absorbed_plan = absorbed_tower
        .plan_tower_depths(&views)
        .expect("absorbed plan");

    let expected_shrink = (BASELINE_ROWS - ABSORBED_ROWS) as f32 * FIXTURE_PITCH;
    let measured_shrink = baseline_plan.max_depth - absorbed_plan.max_depth;
    assert!(
        (measured_shrink - expected_shrink).abs() <= 1e-3,
        "max_depth must shrink by {expected_shrink} mm (3 fewer rows × {FIXTURE_PITCH} pitch), got {measured_shrink} (baseline {}, absorbed {})",
        baseline_plan.max_depth,
        absorbed_plan.max_depth
    );
    assert!(
        absorbed_plan.tool_change_depths[0][0] < baseline_plan.tool_change_depths[0][0],
        "per-toolchange planned depth must shrink with absorbed volume"
    );
}
