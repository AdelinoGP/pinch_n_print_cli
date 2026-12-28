//! TDD scaffold: wipe-tower placement validation against config-supplied bed polygon.
//!
//! Packet 58_gcode-toolchange-purge-integration, Step 2 scaffolding.
//! AC6 — tower vertices are inside the bed polygon.
//!
//! Bed-containment only. The object-footprint non-intersection half of AC6 is
//! deferred to a follow-up packet (DEV-054, closed) — the test name now
//! reflects this scope rather than over-claiming "outside_objects".

#![allow(missing_docs)]

use std::collections::{BTreeMap, HashMap};

use slicer_ir::{ConfigValue, ConfigView, ExtrusionRole, Point3WithWidth, RegionKey};
use slicer_sdk::host::{with_tool_topology, ToolTopology};
use slicer_sdk::test_prelude::{
    print_entity, tool_change, ConfigViewBuilder, LayerCollectionFixtureBuilder,
};
use slicer_sdk::traits::{
    FinalizationModule, FinalizationOutputBuilder, LayerCollectionView, MergeOp,
};
use wipe_tower::WipeTower;

/// Build a minimal ConfigView for the given key-value pairs.
fn config_from_pairs(pairs: &[(&str, ConfigValue)]) -> slicer_ir::ConfigView {
    let mut builder = ConfigViewBuilder::new();
    for (k, v) in pairs {
        match v {
            ConfigValue::Bool(b) => builder = builder.bool(*k, *b),
            ConfigValue::Float(f) => builder = builder.float(*k, *f),
            ConfigValue::Int(i) => builder = builder.int(*k, *i),
            ConfigValue::String(s) => builder = builder.string(*k, s.clone()),
            ConfigValue::List(l) => builder = builder.list(*k, l.clone()),
            ConfigValue::Percent(p) => builder = builder.float(*k, *p),
            ConfigValue::FloatOrPercent { value, .. } => builder = builder.float(*k, *value),
        }
    }
    builder.build()
}

/// Build a minimal single-layer IR with one ToolChange after entity 0.
fn layer_with_tool_change() -> slicer_ir::LayerCollectionIR {
    let entity = print_entity(
        1,
        ExtrusionRole::OuterWall,
        vec![
            Point3WithWidth {
                x: 5.0,
                y: 5.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 6.0,
                y: 5.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                ..Default::default()
            },
        ],
        RegionKey {
            global_layer_index: 0,
            object_id: "cube".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        0,
    );
    LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(0.2)
        .add_entity(entity)
        .add_tool_change(tool_change(0, 0, 1))
        .build()
}

/// AC6 — tower geometry within config-supplied bed polygon (bed-containment half).
///
/// Setup: `enable_prime_tower=true`, `printable_area=[0,0, 250,0, 250,250, 0,250]`
/// (250×250 mm bed), `wipe_tower_x=10.0`, `wipe_tower_y=10.0`,
/// `prime_tower_width=60.0`. When the wipe-tower module emits purge paths for
/// the first layer, `run_finalization` must return `Ok`, at least one
/// `WipeTower` entity must be produced, and all path points of every
/// `WipeTower` entity must lie within `[0, 250] × [0, 250]`.
///
/// The "outside object footprint" half of AC6 is deferred to a follow-up
/// packet (DEV-054, closed) and intentionally NOT asserted here. The
/// test name reflects only the assertions that actually run.
#[test]
fn tower_geometry_within_config_bed_only() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(70.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        (
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::Float(0.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(250.0),
                ConfigValue::Float(0.0),
                ConfigValue::Float(250.0),
            ]),
        ),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");

    let ir_layer = layer_with_tool_change();
    let mut layers = vec![ir_layer.clone()];
    let sdk_layers: Vec<LayerCollectionView> = vec![LayerCollectionView::new(ir_layer)];
    let mut output = FinalizationOutputBuilder::new();

    let result = tower.run_finalization(&sdk_layers, &mut output, &config);
    assert!(
        result.is_ok(),
        "AC6 FAIL: run_finalization returned Err for a valid tower inside bed polygon: {:?}",
        result.unwrap_err()
    );

    // Apply the insertions to get the final layer state.
    output
        .apply_to(&mut layers)
        .expect("apply_to must succeed for valid insertions");

    // Collect all WipeTower entities from the modified layer.
    let wipe_entities: Vec<&slicer_ir::PrintEntity> = layers[0]
        .ordered_entities
        .iter()
        .filter(|e| matches!(e.role, ExtrusionRole::WipeTower))
        .collect();

    assert!(
        !wipe_entities.is_empty(),
        "AC6 FAIL: no WipeTower entities in layer after run_finalization"
    );

    // All path points of WipeTower entities must lie within [0, 250] × [0, 250].
    for entity in &wipe_entities {
        for pt in &entity.path.points {
            assert!(
                pt.x >= 0.0 && pt.x <= 250.0,
                "AC6 FAIL: WipeTower point X={:.3} lies outside [0, 250] bed bounds",
                pt.x
            );
            assert!(
                pt.y >= 0.0 && pt.y <= 250.0,
                "AC6 FAIL: WipeTower point Y={:.3} lies outside [0, 250] bed bounds",
                pt.y
            );
        }
    }

    // Object-footprint non-intersection is deferred to a follow-up packet
    // (DEV-054, closed). When that lands, replace this comment with the
    // assertion and rename the test back to include "outside_objects".
}

/// Regression (ticket 100): an Orca 3MF plate serialises `printable_area` as
/// point strings (`["0x0", "50x0", "50x50", "0x50"]`), not interleaved
/// numbers. The old reader filtered every non-numeric entry out, so the
/// polygon silently collapsed to nothing and the module fell back to its
/// 250×250 mm default bed — a 60 mm tower at x=10 would then be *accepted* on
/// a 50 mm bed.
///
/// Setup: 50×50 mm bed in Orca point-string form, `wipe_tower_x=10.0`,
/// `prime_tower_width=60.0` — the tower spans x ∈ [10, 70], past the bed's
/// 50 mm edge. `run_finalization` must return `Err`; an `Ok` means the point
/// strings were dropped and the default bed was used instead.
#[test]
fn orca_point_string_bed_is_parsed_not_silently_defaulted() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        (
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::String("0x0".into()),
                ConfigValue::String("50x0".into()),
                ConfigValue::String("50x50".into()),
                ConfigValue::String("0x50".into()),
            ]),
        ),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");

    let ir_layer = layer_with_tool_change();
    let sdk_layers: Vec<LayerCollectionView> = vec![LayerCollectionView::new(ir_layer)];
    let mut output = FinalizationOutputBuilder::new();

    assert!(
        tower
            .run_finalization(&sdk_layers, &mut output, &config)
            .is_err(),
        "a 60 mm tower at x=10 must be rejected by the 50 mm Orca point-string bed; \
         Ok means the point strings were dropped and the 250×250 default bed was used"
    );
}

/// The same Orca point-string bed, sized so the tower *does* fit, must be
/// accepted — the adapter widens what is understood, it does not reject.
#[test]
fn orca_point_string_bed_accepts_a_tower_that_fits() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        (
            "printable_area",
            ConfigValue::List(vec![
                ConfigValue::String("0x0".into()),
                ConfigValue::String("250x0".into()),
                ConfigValue::String("250x210".into()),
                ConfigValue::String("0x210".into()),
            ]),
        ),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");

    let ir_layer = layer_with_tool_change();
    let sdk_layers: Vec<LayerCollectionView> = vec![LayerCollectionView::new(ir_layer)];
    let mut output = FinalizationOutputBuilder::new();

    assert!(
        tower
            .run_finalization(&sdk_layers, &mut output, &config)
            .is_ok(),
        "a 60 mm tower at x=10 fits the 250×210 Orca plate and must be accepted"
    );
}

// ── Ticket 129: the footprint is `width × depth`, never `width × width` ──────
//
// `run_finalization` used to validate the corners of a `tower_width` square.
// The box `generate_purge_paths` actually emits is `tower_width` wide and
// `rows * line_width` DEEP, with `rows = trunc(purge_volume / (line_width ·
// layer_height · tower_width)) + 1` (packet 04: the quotient is a row count,
// not a millimetre extent) — the same width/depth split canonical draws
// between `WipeTower::width` and `WipeTower::get_depth` (paired by
// `Print.cpp`'s `construct_mesh` call). The square model rejected towers
// that fit.

/// A layer with print geometry but no tool change: nothing for the tower to do.
fn layer_without_tool_change() -> slicer_ir::LayerCollectionIR {
    let entity = print_entity(
        1,
        ExtrusionRole::OuterWall,
        vec![
            Point3WithWidth {
                x: 5.0,
                y: 5.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
            Point3WithWidth {
                x: 6.0,
                y: 5.0,
                z: 0.2,
                width: 0.4,
                flow_factor: 1.0,
                ..Default::default()
            },
        ],
        RegionKey {
            global_layer_index: 0,
            object_id: "cube".to_string(),
            region_id: 0,
            variant_chain: Vec::new(),
        },
        0,
    );
    LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(0.2)
        .add_entity(entity)
        .build()
}

/// The 220 x 200 mm bed of `resources/support_test_modifier_normal_in_tree_gui.3mf`,
/// in the Orca point-string spelling its project settings use.
fn bed_220x200() -> ConfigValue {
    ConfigValue::List(vec![
        ConfigValue::String("0x0".into()),
        ConfigValue::String("220x0".into()),
        ConfigValue::String("220x200".into()),
        ConfigValue::String("0x200".into()),
    ])
}

/// Ticket 129 regression, with the failing fixture's measured numbers.
///
/// `support_test_modifier_normal_in_tree_gui.3mf` places the tower at
/// `(3, 172.972)`, `prime_tower_width = 60`, on a 220 x 200 mm bed; the sidecar
/// `..._gui.config.json` sets `line_width = 0.42` and the layer height is 0.2.
/// With the canonical 150% `prime_tower_infill_gap`, the purge box is
/// rows = trunc(45 / (0.42 * 0.2 * 60)) + 1 = 9 rows x 0.63 mm pitch = 5.67 mm
/// deep, reaching y = 178.642 — comfortably on the bed. The first-layer brim
/// is disabled here (`prime_tower_brim_width = 0.0`) so this test isolates the
/// depth-vs-square footprint; the brim is covered by the AC-15 cases below.
/// The old `width x width` square reached y = 172.972 + 60 = 232.972 and failed
/// the slice with "wipe-tower corner (63.000, 232.972) lies outside bed polygon".
#[test]
fn shallow_tower_near_far_bed_edge_is_accepted() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(3.0)),
        ("wipe_tower_y", ConfigValue::Float(172.972)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.42)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("prime_tower_brim_width", ConfigValue::Float(0.0)),
        ("printable_area", bed_220x200()),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");
    let sdk_layers: Vec<LayerCollectionView> =
        vec![LayerCollectionView::new(layer_with_tool_change())];
    let mut output = FinalizationOutputBuilder::new();

    let result = tower.run_finalization(&sdk_layers, &mut output, &config);
    assert!(
        result.is_ok(),
        "a 60 x 3.78 mm tower at (3, 172.972) fits the 220 x 200 mm bed and must be \
         accepted; Err means the footprint is still being modelled as a \
         tower_width square: {:?}",
        result.unwrap_err()
    );
}

/// The other side of the same check: a purge volume large enough that the REAL
/// depth overruns the far bed edge must still be rejected, naming the y it
/// reaches. Load-bearing — this fails if the depth term is dropped rather than
/// corrected.
///
/// Same bed and position, `prime_volume = 400` mm^3: rows =
/// trunc(400 / (0.42 * 0.2 * 60)) + 1 = 80, so at the canonical 150% pitch
/// (0.63 mm) the deepest planned layer is 80 x 0.63 = 50.4 mm and tower-wide
/// `max_depth` adds one perimeter line_width (0.42 mm) as
/// `WipeTower2::plan_tower` does, reaching y = 172.972 + 50.82 = 223.792 > 200.
/// (Brim is disabled to isolate the depth term; the old 200 mm^3 volume would
/// be 40 rows x 0.63 = 25.2 mm, reaching y = 198.592 — the tower would fit
/// and the rejection would pass vacuously.)
#[test]
fn deep_tower_overrunning_far_bed_edge_is_rejected() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(3.0)),
        ("wipe_tower_y", ConfigValue::Float(172.972)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(400.0)),
        ("line_width", ConfigValue::Float(0.42)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("prime_tower_brim_width", ConfigValue::Float(0.0)),
        ("printable_area", bed_220x200()),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");
    let sdk_layers: Vec<LayerCollectionView> =
        vec![LayerCollectionView::new(layer_with_tool_change())];
    let mut output = FinalizationOutputBuilder::new();

    let err = tower
        .run_finalization(&sdk_layers, &mut output, &config)
        .expect_err("a 50.4 mm deep tower at y = 172.972 overruns the 200 mm bed edge");
    assert!(err.fatal, "bed rejection must stay fatal: {}", err.message);
    // Wipe rows: 80 * 0.63 = 50.4 mm; `WipeTower2::set_toolchange` also
    // reserves the canonical ramming depth for the default SEMM parameters:
    // ram_line_width = 1.2 * 0.42 = 0.504, usable_width = 60 - 3 * 0.42 =
    // 58.74, volume = 0.25 * 86.1 = 21.525, quotient 21.525 / (0.504 * 0.2 *
    // 58.74) = 3.635 -> (trunc + 1) = 4 rows * 0.504 = 2.016 mm. Planned depth
    // = 50.4 + 2.016 = 52.416; max_depth adds one line width (0.42) = 52.836;
    // y = 172.972 + 52.836 = 225.808.
    assert!(
        err.message.contains("225.808") && err.message.contains("printable_area"),
        "the error must name the y the real footprint reaches (225.808 = 172.972 + \
         50.4 rows + 2.016 ramming + 0.42 line width), not the square's 232.972, \
         and name printable_area. Got: {}",
        err.message
    );
}

/// A single-filament print has no tool changes, so no purge path — and
/// therefore no tower footprint to place. It must not be rejected for the
/// placement of a tower that is never built, even with the nominal position
/// off the bed.
#[test]
fn single_filament_print_skips_bed_validation() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(300.0)),
        ("wipe_tower_y", ConfigValue::Float(300.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.42)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("printable_area", bed_220x200()),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");
    let sdk_layers: Vec<LayerCollectionView> =
        vec![LayerCollectionView::new(layer_without_tool_change())];
    let mut output = FinalizationOutputBuilder::new();

    assert!(
        tower
            .run_finalization(&sdk_layers, &mut output, &config)
            .is_ok(),
        "no tool changes means no tower geometry; the slice must not fail on the \
         placement of a tower that is never emitted"
    );
}

/// A `printable_area` below the three-vertex minimum (four values): unusable as
/// a polygon, so the module must fall back to its declared 250×250 mm default
/// bed (packet 04 Step 5: one parse policy, decided at construction).
fn unusable_printable_area() -> ConfigValue {
    ConfigValue::List(vec![
        ConfigValue::Float(0.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(100.0),
        ConfigValue::Float(0.0),
    ])
}

/// AC-6 (packet 04): `printable_area` has one policy. A four-value list is below
/// the three-vertex minimum, so it is unusable as a polygon; the module must
/// fall back to its declared 250×250 mm default bed at construction and
/// `run_finalization` must consume that decision instead of re-parsing the key
/// (which today returns the "need at least 6" fatal error). A tower at (10, 10)
/// with a 45 mm^3 purge fits the default bed and must be accepted.
#[test]
fn unusable_printable_area_uses_the_declared_default_bed() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("printable_area", unusable_printable_area()),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");
    let sdk_layers: Vec<LayerCollectionView> =
        vec![LayerCollectionView::new(layer_with_tool_change())];
    let mut output = FinalizationOutputBuilder::new();

    let result = tower.run_finalization(&sdk_layers, &mut output, &config);
    assert!(
        result.is_ok(),
        "a four-value printable_area is unusable, so the declared 250x250 default bed applies and a tower at (10, 10) must be accepted; Err means run_finalization re-parsed the key: {:?}",
        result.unwrap_err()
    );
}

/// AC-N1 (packet 04): the fallback bed is the declared default, not a padded
/// box — containment is still enforced against the real 250×250 mm polygon
/// after the unification. `wipe_tower_x = 200.0` is deliberate: the corner
/// iteration tests `(tower_x, tower_y)` first, so the left corner
/// (200.000, 10.000) is inside the default bed and only the right corner
/// (260.000, 10.000) is outside; the message can therefore name 260 only by
/// measuring the tower's right edge against the polygon, not by echoing the
/// configured `tower_x` (200.000).
#[test]
fn unusable_printable_area_still_rejects_a_tower_off_the_default_bed() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(200.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        // Isolate the right-edge x coordinate: default brim would widen it to
        // 262.857 and mask which term produced the message.
        ("prime_tower_brim_width", ConfigValue::Float(0.0)),
        ("printable_area", unusable_printable_area()),
    ]);

    let tower = WipeTower::from_config(&config).expect("from_config must succeed");
    let sdk_layers: Vec<LayerCollectionView> =
        vec![LayerCollectionView::new(layer_with_tool_change())];
    let mut output = FinalizationOutputBuilder::new();

    let err = tower
        .run_finalization(&sdk_layers, &mut output, &config)
        .expect_err("a 60 mm tower at x = 200 overruns the 250 mm default bed's right edge");
    assert!(err.fatal, "bed rejection must stay fatal: {}", err.message);
    assert!(
        err.message.contains("260"),
        "the error must name the tower's right edge (260.000) measured against the default polygon, not the configured tower_x (200.000). Got: {}",
        err.message
    );
}

// ── Packet 20 AC-15: widened footprint with brim + bed_exclude_area ─────────

fn bed_250() -> ConfigValue {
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

fn width_check_layer() -> slicer_ir::LayerCollectionIR {
    layer_with_tool_change()
}

/// The printable_area check must include `brim_extent = loops * spacing`.
/// Tower at x = 2.0 is inside the 250 mm bed without brim (x 2..62) but the
/// default 3.0 mm brim (8 loops * 0.35708 = 2.8566 mm) pushes the left corner
/// to -0.857, which must be rejected naming printable_area and that corner.
#[test]
fn brim_extent_widens_the_printable_area_check() {
    let config = config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(2.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("printable_area", bed_250()),
    ]);
    let tower = WipeTower::from_config(&config).expect("config");
    let layers = vec![LayerCollectionView::new(width_check_layer())];
    let mut output = FinalizationOutputBuilder::new();
    let err = tower
        .run_finalization(&layers, &mut output, &config)
        .expect_err("brim-expanded tower at x=2 must leave the 250 mm bed");
    assert!(err.fatal, "bed rejection must be fatal: {}", err.message);
    assert!(
        err.message.contains("printable_area") && err.message.contains("-0.857"),
        "error must name printable_area and the brim-expanded corner (-0.857); got: {}",
        err.message
    );
}

fn exclude_config(exclude: ConfigValue) -> slicer_ir::ConfigView {
    config_from_pairs(&[
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("printable_area", bed_250()),
        ("bed_exclude_area", exclude),
    ])
}

fn run_exclude(config: &slicer_ir::ConfigView) -> Result<(), slicer_sdk::error::ModuleError> {
    let tower = WipeTower::from_config(config).expect("config");
    let layers = vec![LayerCollectionView::new(width_check_layer())];
    let mut output = FinalizationOutputBuilder::new();
    tower
        .run_finalization(&layers, &mut output, config)
        .map(|_| ())
}

/// AC-15: a tower corner inside a non-degenerate `bed_exclude_area` fails
/// fatally naming the key and offending corner, in both the Orca point-string
/// spelling and the interleaved-float spelling. The default 3.0 mm brim puts
/// the first corner at (7.143, 7.143).
#[test]
fn bed_exclude_area_rejects_a_tower_corner_inside_both_spellings() {
    for exclude in [
        ConfigValue::List(vec![
            ConfigValue::String("0x0".into()),
            ConfigValue::String("10x0".into()),
            ConfigValue::String("10x10".into()),
            ConfigValue::String("0x10".into()),
        ]),
        ConfigValue::List(vec![
            ConfigValue::Float(0.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(10.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(10.0),
            ConfigValue::Float(10.0),
            ConfigValue::Float(0.0),
            ConfigValue::Float(10.0),
        ]),
    ] {
        let config = exclude_config(exclude);
        let err =
            run_exclude(&config).expect_err("a corner inside bed_exclude_area must fail fatally");
        assert!(err.fatal, "excluded-bed rejection must be fatal");
        assert!(
            err.message.contains("bed_exclude_area") && err.message.contains("7.143"),
            "error must name bed_exclude_area and the offending corner (7.143); got: {}",
            err.message
        );
    }
}

/// AC-15: absent/empty/odd/<6-value `bed_exclude_area` polygons exclude
/// nothing (`PrintConfig.cpp::get_bed_excluded_area`), while a non-degenerate
/// polygon elsewhere on the bed still accepts the tower. The control polygon
/// over the corner fails above, so these passes are not vacuous.
#[test]
fn degenerate_or_distant_bed_exclude_area_excludes_nothing() {
    for exclude in [
        ConfigValue::List(vec![ConfigValue::String("0x0".into())]),
        ConfigValue::List(vec![
            ConfigValue::String("0x0".into()),
            ConfigValue::String("10x0".into()),
        ]),
        ConfigValue::List(vec![ConfigValue::Float(0.0), ConfigValue::Float(0.0)]),
        ConfigValue::List(vec![
            ConfigValue::String("100x100".into()),
            ConfigValue::String("120x100".into()),
            ConfigValue::String("120x120".into()),
            ConfigValue::String("100x120".into()),
        ]),
    ] {
        let config = exclude_config(exclude);
        run_exclude(&config).expect("degenerate or distant bed_exclude_area must not reject");
    }
}

// ── Packet 04 AC-8: rotated wall vertices against bed + exclusion ──────────

fn rotation_config(
    rotation: f64,
    printable_area: ConfigValue,
    exclude: Option<ConfigValue>,
) -> slicer_ir::ConfigView {
    let mut pairs = vec![
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(10.0)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("prime_tower_brim_width", ConfigValue::Float(0.0)),
        (
            "wipe_tower_wall_type",
            ConfigValue::String("rectangle".into()),
        ),
        ("wipe_tower_rotation_angle", ConfigValue::Float(rotation)),
        ("printable_area", printable_area),
    ];
    if let Some(exclude) = exclude {
        pairs.push(("bed_exclude_area", exclude));
    }
    config_from_pairs(&pairs)
}

fn run_rotation(config: &slicer_ir::ConfigView) -> Result<(), slicer_sdk::error::ModuleError> {
    let tower = WipeTower::from_config(config).expect("config");
    let layers = vec![LayerCollectionView::new(width_check_layer())];
    let mut output = FinalizationOutputBuilder::new();
    tower
        .run_finalization(&layers, &mut output, config)
        .map(|_| ())
}

/// `GCode.cpp::transform_wt_pt` / `Print.cpp::first_layer_wipe_tower_corners`:
/// rotation about `(tower_x, tower_y)` can push a wall vertex off a bed edge
/// even when the unrotated rectangle fits. Bed [0,80] x [0,25]: the unrotated
/// 60 x 6 tower at (10, 10) spans x 10..70, y 10..16 (inside), while rotating
/// 45° sends corner (70, 10) to (52.426, 52.426), outside y <= 25.
#[test]
fn rotated_wall_vertex_outside_printable_area_is_rejected_fatally() {
    let narrow_bed = ConfigValue::List(vec![
        ConfigValue::Float(0.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(80.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(80.0),
        ConfigValue::Float(25.0),
        ConfigValue::Float(0.0),
        ConfigValue::Float(25.0),
    ]);
    let unrotated = rotation_config(0.0, narrow_bed.clone(), None);
    run_rotation(&unrotated).expect("unrotated tower fits the 80x25 bed");

    let rotated = rotation_config(45.0, narrow_bed, None);
    let err = run_rotation(&rotated)
        .expect_err("45 deg rotated wall vertex (52.426, 52.426) exits y <= 25");
    assert!(err.fatal, "rotated bed rejection must be fatal");
    assert!(
        err.message.contains("printable_area") && err.message.contains("52.426"),
        "error must name printable_area and the offending rotated vertex (52.426); got: {}",
        err.message
    );
}

/// Same rotation guard against `bed_exclude_area`: bed 250x250 clears the
/// unrotated footprint, exclude [40,40]-[60,60] catches rotated corner
/// (70, 10) -> (52.426, 52.426).
#[test]
fn rotated_wall_vertex_inside_bed_exclude_area_is_rejected_fatally() {
    let exclude = ConfigValue::List(vec![
        ConfigValue::Float(40.0),
        ConfigValue::Float(40.0),
        ConfigValue::Float(60.0),
        ConfigValue::Float(40.0),
        ConfigValue::Float(60.0),
        ConfigValue::Float(60.0),
        ConfigValue::Float(40.0),
        ConfigValue::Float(60.0),
    ]);
    let unrotated = rotation_config(0.0, bed_250(), Some(exclude.clone()));
    run_rotation(&unrotated).expect("unrotated tower clears the [40,40]-[60,60] exclusion");

    let rotated = rotation_config(45.0, bed_250(), Some(exclude));
    let err =
        run_rotation(&rotated).expect_err("45 deg rotated wall vertex enters the bed exclude area");
    assert!(err.fatal, "excluded-bed rejection must be fatal");
    assert!(
        err.message.contains("bed_exclude_area") && err.message.contains("52.426"),
        "error must name bed_exclude_area and the offending rotated vertex (52.426); got: {}",
        err.message
    );
}

// ── Packet 67 AC-13/AC-14: multi-extruder shared bed & printable height ────

fn topology(tool_count: u32, extruder_count: u32, filament_map: Vec<u32>) -> ToolTopology {
    ToolTopology {
        tool_count,
        extruder_count,
        filament_map,
    }
}

fn two_extruder_topology() -> ToolTopology {
    topology(2, 2, vec![0, 1])
}

fn single_extruder_topology() -> ToolTopology {
    topology(2, 1, vec![0, 0])
}

fn run_with_topology(
    config: &ConfigView,
    topo: ToolTopology,
    layers: &[slicer_ir::LayerCollectionIR],
) -> Result<FinalizationOutputBuilder, slicer_sdk::error::ModuleError> {
    with_tool_topology(topo, || {
        let tower = WipeTower::from_config(config)?;
        let views: Vec<LayerCollectionView> = layers
            .iter()
            .cloned()
            .map(LayerCollectionView::new)
            .collect();
        let mut output = FinalizationOutputBuilder::new();
        tower.run_finalization(&views, &mut output, config)?;
        Ok(output)
    })
}

fn multi_extruder_base_pairs(tower_x: f64) -> Vec<(&'static str, ConfigValue)> {
    vec![
        ("enable_prime_tower", ConfigValue::Bool(true)),
        ("wipe_tower_x", ConfigValue::Float(tower_x)),
        ("wipe_tower_y", ConfigValue::Float(10.0)),
        ("prime_tower_width", ConfigValue::Float(60.0)),
        ("prime_volume", ConfigValue::Float(45.0)),
        ("line_width", ConfigValue::Float(0.4)),
        ("retract_length", ConfigValue::Float(2.0)),
        ("printable_area", bed_250()),
    ]
}

fn inserted_tool_indices(output: &FinalizationOutputBuilder) -> Vec<u32> {
    output
        .merge_ops()
        .filter_map(|op| match op {
            MergeOp::InsertEntityAt { tool_index, .. } => Some(*tool_index),
            _ => None,
        })
        .collect()
}

fn body_push_count(output: &FinalizationOutputBuilder) -> usize {
    output.priority_pushes().count()
}

/// AC-13: `Print::get_extruder_shared_printable_polygon` ->
/// `WipeTower::set_shared_print_bed`. Two extruders with areas
/// `0x0,200x0,200x200,0x200` and `50x0,250x0,250x200,50x200`: a tower at
/// x = 10 is inside `printable_area` and extruder 0 but outside extruder 1, so
/// it fails fatally naming `extruder_printable_area`, extruder 1, and the
/// offending corner (10 - brim 2.857 = 7.143); moving it to x = 60 succeeds.
#[test]
fn ac13_extruder_printable_area_shared_bed_intersection() {
    let area = ConfigValue::String("0x0,200x0,200x200,0x200#50x0,250x0,250x200,50x200".to_string());
    let layer = layer_with_tool_change();

    let mut rejected_pairs = multi_extruder_base_pairs(10.0);
    rejected_pairs.push(("extruder_printable_area", area.clone()));
    let rejected = config_from_pairs(&rejected_pairs);
    let err = run_with_topology(&rejected, two_extruder_topology(), &[layer.clone()])
        .expect_err("tower at x=10 lies outside extruder 1's printable polygon");
    assert!(
        err.fatal,
        "shared-bed rejection must be fatal: {}",
        err.message
    );
    assert!(
        err.message.contains("extruder_printable_area")
            && err.message.contains("extruder 1")
            && err.message.contains("7.143"),
        "error must name extruder_printable_area, extruder 1, and the corner (7.143, 7.143); got: {}",
        err.message
    );

    let mut accepted_pairs = multi_extruder_base_pairs(60.0);
    accepted_pairs.push(("extruder_printable_area", area.clone()));
    let accepted = config_from_pairs(&accepted_pairs);
    run_with_topology(&accepted, two_extruder_topology(), &[layer.clone()])
        .expect("tower at x=60 lies inside both extruders' polygons");

    // Degenerate extruder polygon (< 3 vertices) falls back to printable_area.
    let mut degenerate_pairs = multi_extruder_base_pairs(10.0);
    degenerate_pairs.push((
        "extruder_printable_area",
        ConfigValue::String("0x0,200x0,200x200,0x200#50x0,250x0".to_string()),
    ));
    let degenerate = config_from_pairs(&degenerate_pairs);
    run_with_topology(&degenerate, two_extruder_topology(), &[layer.clone()])
        .expect("degenerate extruder polygon falls back to printable_area");

    // Single extruder (extruder_count = 1) ignores extruder_printable_area.
    let mut single_pairs = multi_extruder_base_pairs(10.0);
    single_pairs.push(("extruder_printable_area", area));
    let single = config_from_pairs(&single_pairs);
    run_with_topology(&single, single_extruder_topology(), &[layer.clone()])
        .expect("single-extruder print falls back to printable_area");

    // Same polygons supplied through per-extruder child views.
    let mut root = HashMap::new();
    for (key, value) in multi_extruder_base_pairs(10.0) {
        root.insert(key.to_string(), value);
    }
    let extruder_views = BTreeMap::from([
        (
            0u32,
            ConfigView::from_map(HashMap::from([(
                "extruder_printable_area".to_string(),
                ConfigValue::String("0x0,200x0,200x200,0x200".to_string()),
            )])),
        ),
        (
            1u32,
            ConfigView::from_map(HashMap::from([(
                "extruder_printable_area".to_string(),
                ConfigValue::String("50x0,250x0,250x200,50x200".to_string()),
            )])),
        ),
    ]);
    let scoped = ConfigView::from_map(root).with_scoped_views(BTreeMap::new(), extruder_views);
    let err = run_with_topology(&scoped, two_extruder_topology(), &[layer])
        .expect_err("per-extruder child views enforce the shared polygon too");
    assert!(
        err.fatal && err.message.contains("extruder 1"),
        "{}",
        err.message
    );
}

fn layer_at_z_with_tool_changes(
    z: f32,
    tool_changes: Vec<slicer_ir::ToolChange>,
) -> slicer_ir::LayerCollectionIR {
    let entity = |entity_id: u64, x: f32| {
        print_entity(
            entity_id,
            ExtrusionRole::OuterWall,
            vec![
                Point3WithWidth {
                    x,
                    y: 5.0,
                    z,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                },
                Point3WithWidth {
                    x: x + 1.0,
                    y: 5.0,
                    z,
                    width: 0.4,
                    flow_factor: 1.0,
                    ..Default::default()
                },
            ],
            RegionKey {
                global_layer_index: 0,
                object_id: "cube".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            0,
        )
    };
    let mut builder = LayerCollectionFixtureBuilder::new()
        .global_layer_index(0)
        .z(z)
        .add_entity(entity(1, 5.0))
        .add_entity(entity(2, 7.0));
    for tc in tool_changes {
        builder = builder.add_tool_change(tc);
    }
    builder.build()
}

/// AC-14: `WipeTower::is_valid_last_layer`. With `extruder_count = 2`,
/// `filament_map = [0, 1]`, extruder 0 height 100.0 and extruder 1 height 1.0,
/// on a last layer at z = 2.0 tool 1's purge and finish-layer are skipped while
/// tool 0's emit normally; 0.0 (unset) or a single-extruder machine skips
/// nothing.
#[test]
fn ac14_extruder_printable_height_last_layer_skip() {
    let mut pairs = multi_extruder_base_pairs(10.0);
    pairs.push((
        "extruder_printable_height",
        ConfigValue::List(vec![ConfigValue::Float(100.0), ConfigValue::Float(1.0)]),
    ));
    let config = config_from_pairs(&pairs);
    let z = 2.0;

    // Incoming tool 1 (extruder 1, height 1.0) above the limit: its purge
    // block and finish-layer body are skipped (auto_tool = tool 1).
    let tool1_layer = layer_at_z_with_tool_changes(z, vec![tool_change(0, 0, 1)]);
    let tool1_output =
        run_with_topology(&config, two_extruder_topology(), &[tool1_layer]).expect("tool 1 skip");
    assert!(
        inserted_tool_indices(&tool1_output).is_empty(),
        "tool 1's last-layer purge above height 1.0 must be skipped, got {:?}",
        inserted_tool_indices(&tool1_output)
    );
    assert_eq!(
        body_push_count(&tool1_output),
        0,
        "tool 1's finish-layer body above height 1.0 must be skipped"
    );

    // Incoming tool 0 (extruder 0, height 100.0) emits normally.
    let tool0_layer = layer_at_z_with_tool_changes(z, vec![tool_change(0, 1, 0)]);
    let tool0_output =
        run_with_topology(&config, two_extruder_topology(), &[tool0_layer]).expect("tool 0 emit");
    assert!(
        inserted_tool_indices(&tool0_output).contains(&0),
        "tool 0's purge below height 100.0 must emit, got {:?}",
        inserted_tool_indices(&tool0_output)
    );
    assert!(
        body_push_count(&tool0_output) > 0,
        "tool 0's finish-layer body must emit on z = 2.0 <= 100.0"
    );

    // Both tools on the last layer: tool 1's block skipped, tool 0's emitted.
    let both_layer =
        layer_at_z_with_tool_changes(z, vec![tool_change(0, 0, 1), tool_change(1, 1, 0)]);
    let both_output =
        run_with_topology(&config, two_extruder_topology(), &[both_layer]).expect("mixed layer");
    let indices = inserted_tool_indices(&both_output);
    assert!(
        indices.contains(&0) && !indices.contains(&1),
        "only tool 0's purge may emit on z = 2.0, got {indices:?}"
    );
    assert!(body_push_count(&both_output) > 0, "tool 0 body emits");

    // 0.0 unset sentinel and single-extruder prints skip nothing.
    let mut unset_pairs = multi_extruder_base_pairs(10.0);
    unset_pairs.push((
        "extruder_printable_height",
        ConfigValue::List(vec![ConfigValue::Float(0.0), ConfigValue::Float(0.0)]),
    ));
    let unset = config_from_pairs(&unset_pairs);
    let layer = layer_at_z_with_tool_changes(z, vec![tool_change(0, 0, 1)]);
    let unset_output =
        run_with_topology(&unset, two_extruder_topology(), &[layer.clone()]).expect("unset height");
    assert!(
        inserted_tool_indices(&unset_output).contains(&1) && body_push_count(&unset_output) > 0,
        "0.0 height means unset: nothing skipped"
    );
    let single_output =
        run_with_topology(&config, single_extruder_topology(), &[layer]).expect("single extruder");
    assert!(
        inserted_tool_indices(&single_output).contains(&1) && body_push_count(&single_output) > 0,
        "extruder_count = 1 skips nothing"
    );

    // Per-extruder child views resolve the same height values.
    let mut root = HashMap::new();
    for (key, value) in multi_extruder_base_pairs(10.0) {
        root.insert(key.to_string(), value);
    }
    let extruder_views = BTreeMap::from([
        (
            0u32,
            ConfigView::from_map(HashMap::from([(
                "extruder_printable_height".to_string(),
                ConfigValue::Float(100.0),
            )])),
        ),
        (
            1u32,
            ConfigView::from_map(HashMap::from([(
                "extruder_printable_height".to_string(),
                ConfigValue::Float(1.0),
            )])),
        ),
    ]);
    let scoped = ConfigView::from_map(root).with_scoped_views(BTreeMap::new(), extruder_views);
    let tool1_layer = layer_at_z_with_tool_changes(z, vec![tool_change(0, 0, 1)]);
    let scoped_output =
        run_with_topology(&scoped, two_extruder_topology(), &[tool1_layer]).expect("scoped height");
    assert!(
        inserted_tool_indices(&scoped_output).is_empty() && body_push_count(&scoped_output) == 0,
        "child extruder view height 1.0 must skip tool 1 at z = 2.0"
    );
}
