//! TDD: travel retract/no-retract policy on path-optimization-default.
//!
//! Verifies that path-optimization-default emits matched Retract/Move/Unretract
//! for external inter-region travel and suppresses them for intra-region travel.

#![allow(missing_docs)]

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, Point2, Point3WithWidth,
    Polygon, RegionKey, WallLoop,
};
use slicer_sdk::layer_collection_builder::LayerCollectionBuilder;
use slicer_sdk::postpass_builders::GcodeOutputBuilder;
use slicer_sdk::postpass_types::{GcodeCommand, GcodeOutputCommand};
use slicer_sdk::test_prelude::PerimeterRegionViewBuilder;
use slicer_sdk::test_support::fixtures::extrusion_path3d_base;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::{OrderedEntityView, PerimeterRegionView};
use std::collections::HashMap;

#[rustfmt::skip]
fn make_wall_loop(x1: f32, y1: f32, x2: f32, y2: f32, z: f32) -> WallLoop {
    let p = |x, y| Point3WithWidth { x, y, z, width: 0.4, ..Default::default() };
    PerimeterRegionViewBuilder::new().add_outer_wall(ExtrusionPath3D {
    points: vec![p(x1, y1), p(x2, y2)],
    ..extrusion_path3d_base(ExtrusionRole::OuterWall)
}).build().wall_loops()[0].clone()
}

fn config_with_retract(retraction_length: f64) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert(
        "retraction_length".to_string(),
        ConfigValue::Float(retraction_length),
    );
    // Disable markers so they don't interfere with command-sequence assertions.
    fields.insert(
        "path_optimization_emit_layer_markers".to_string(),
        ConfigValue::Bool(false),
    );
    ConfigView::from_map(fields)
}

fn config_with_retract_and_z_hop(retraction_length: f64, z_hop: f64) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert(
        "retraction_length".to_string(),
        ConfigValue::Float(retraction_length),
    );
    fields.insert("z_hop".to_string(), ConfigValue::Float(z_hop));
    fields.insert(
        "path_optimization_emit_layer_markers".to_string(),
        ConfigValue::Bool(false),
    );
    ConfigView::from_map(fields)
}

/// AC-ext: two separate regions emit one matched Retract → Move(e=None) → Unretract.
#[test]
fn external_travel_emits_matched_retract_and_unretract() {
    let config = config_with_retract(0.8);

    let mut region_a = PerimeterRegionView::default();
    region_a.set_object_id("obj-a");
    region_a.set_region_id(0);
    region_a.set_wall_loops(vec![make_wall_loop(0.0, 0.0, 10.0, 0.0, 0.2)]);
    region_a.set_infill_areas(vec![]);
    region_a.set_seam_candidates(vec![]);
    region_a.set_resolved_seam(None);
    let mut region_b = PerimeterRegionView::default();
    region_b.set_object_id("obj-a");
    region_b.set_region_id(1);
    region_b.set_wall_loops(vec![make_wall_loop(50.0, 50.0, 60.0, 50.0, 0.2)]);
    region_b.set_infill_areas(vec![]);
    region_b.set_seam_candidates(vec![]);
    region_b.set_resolved_seam(None);

    let module = path_optimization_default::PathOptimizationDefault::from_config(&config)
        .expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    let mut collection = LayerCollectionBuilder::new();
    module
        .run_path_optimization(
            0,
            &[region_a, region_b],
            &mut output,
            &mut collection,
            &config,
        )
        .expect("run_path_optimization must succeed");

    let commands = output.commands();

    let retract_pos = commands.iter().position(|c| {
        matches!(
            c,
            GcodeOutputCommand::Command(GcodeCommand::Retract { length, .. })
                if (*length - 0.8_f32).abs() < 1e-4
        )
    });
    let move_pos = commands.iter().position(|c| {
        matches!(
            c,
            GcodeOutputCommand::Command(GcodeCommand::Move { e: None, .. })
        )
    });
    let unretract_pos = commands.iter().position(|c| {
        matches!(
            c,
            GcodeOutputCommand::Command(GcodeCommand::Unretract { length, .. })
                if (*length - 0.8_f32).abs() < 1e-4
        )
    });

    assert!(
        retract_pos.is_some(),
        "external travel must emit Retract {{length:0.8}}, got: {commands:#?}"
    );
    assert!(
        move_pos.is_some(),
        "external travel must emit Move {{e:None}}, got: {commands:#?}"
    );
    assert!(
        unretract_pos.is_some(),
        "external travel must emit Unretract {{length:0.8}}, got: {commands:#?}"
    );

    let (ri, mi, ui) = (
        retract_pos.unwrap(),
        move_pos.unwrap(),
        unretract_pos.unwrap(),
    );
    assert!(
        ri < mi && mi < ui,
        "order must be Retract({ri}) < Move({mi}) < Unretract({ui}), commands: {commands:#?}"
    );
}

/// Canonical default (`reduce_infill_retraction = false`): a same-region
/// wall-loop transition retracts.
///
/// Packet orca-feature-gaps_24 restored canonical `GCode::needs_retraction`
/// (`GCode.cpp`): with `reduce_infill_retraction` false (canonical default),
/// travel between two wall loops is retracted. The pre-packet test treated
/// same-region wall loops as implicitly suppressed; this is the updated
/// canonical-correct baseline.
#[test]
fn same_region_wall_loop_travel_retracts_at_default() {
    let config = config_with_retract(0.8);

    let mut region = PerimeterRegionView::default();
    region.set_object_id("obj-a");
    region.set_region_id(0);
    region.set_wall_loops(vec![
        make_wall_loop(0.0, 0.0, 10.0, 0.0, 0.2),
        make_wall_loop(1.0, 1.0, 9.0, 1.0, 0.2),
    ]);
    region.set_infill_areas(vec![]);
    region.set_seam_candidates(vec![]);
    region.set_resolved_seam(None);

    let module = path_optimization_default::PathOptimizationDefault::from_config(&config)
        .expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    let mut collection = LayerCollectionBuilder::new();
    module
        .run_path_optimization(0, &[region], &mut output, &mut collection, &config)
        .expect("run_path_optimization must succeed");

    let commands = output.commands();

    let retract_count = commands
        .iter()
        .filter(|c| matches!(c, GcodeOutputCommand::Command(GcodeCommand::Retract { .. })))
        .count();
    let unretract_count = commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Unretract { .. })
            )
        })
        .count();

    assert_eq!(
        retract_count, 1,
        "reduce_infill_retraction=false must retract between wall loops, got {retract_count}: {commands:#?}"
    );
    assert_eq!(
        unretract_count, 1,
        "reduce_infill_retraction=false must pair the wall-loop retract with an unretract, got {unretract_count}: {commands:#?}"
    );
}

/// Square sparse-infill polygon in millimetres, `[0, 10] × [0, 10]`.
fn square_infill_area() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: Vec::new(),
    }
}

/// Ordered entity view for a consecutive-transition fixture.
#[allow(clippy::too_many_arguments)]
fn ordered_entity(
    original_index: u32,
    object_id: &str,
    region_id: u64,
    role: ExtrusionRole,
    start: (f32, f32),
    end: (f32, f32),
) -> OrderedEntityView {
    let point = |(x, y): (f32, f32)| Point3WithWidth {
        x,
        y,
        z: 0.2,
        width: 0.4,
        flow_factor: 1.0,
        ..Default::default()
    };
    // exhaustive: fixture pins every OrderedEntityView field for the travel model
    OrderedEntityView {
        original_index,
        tool_index: 0,
        region_key: RegionKey {
            global_layer_index: 0,
            object_id: object_id.to_string(),
            region_id,
            variant_chain: Vec::new(),
        },
        role,
        start_point: point(start),
        end_point: point(end),
        point_count: 2,
        order_lock: None,
    }
}

/// Config for the `reduce_infill_retraction` matrix: markers off, z_hop 0.4,
/// retraction length 0.8, and explicit density / mode overrides.
fn reduce_infill_config(reduce_infill_retraction: bool, sparse_infill_density: f64) -> ConfigView {
    let mut fields = HashMap::new();
    fields.insert(
        "path_optimization_emit_layer_markers".to_string(),
        ConfigValue::Bool(false),
    );
    fields.insert("retraction_length".to_string(), ConfigValue::Float(0.8));
    fields.insert("z_hop".to_string(), ConfigValue::Float(0.4));
    fields.insert(
        "reduce_infill_retraction".to_string(),
        ConfigValue::Bool(reduce_infill_retraction),
    );
    fields.insert(
        "sparse_infill_density".to_string(),
        ConfigValue::Float(sparse_infill_density),
    );
    ConfigView::from_map(fields)
}

/// Run one transition fixture: `previous` entity owns region 0; `destination`
/// is the second entity. `destination_views` are the destination's region
/// views (with sparse_infill_area set by the caller).
fn run_transition(
    config: &ConfigView,
    previous: OrderedEntityView,
    destination: OrderedEntityView,
    regions: &[PerimeterRegionView],
) -> Vec<GcodeOutputCommand> {
    let module = path_optimization_default::PathOptimizationDefault::from_config(config)
        .expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    let mut collection = LayerCollectionBuilder::new();
    collection.set_ordered_entities(vec![previous, destination]);
    module
        .run_path_optimization(0, regions, &mut output, &mut collection, config)
        .expect("run_path_optimization must succeed");
    output.commands().to_vec()
}

fn counts(commands: &[GcodeOutputCommand]) -> (usize, usize, usize, usize) {
    let retracts = commands
        .iter()
        .filter(|c| matches!(c, GcodeOutputCommand::Command(GcodeCommand::Retract { .. })))
        .count();
    let unretracts = commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Unretract { .. })
            )
        })
        .count();
    let z_hops = commands
        .iter()
        .filter(|c| matches!(c, GcodeOutputCommand::ZHop { .. }))
        .count();
    let moves = commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Move { e: None, .. })
            )
        })
        .count();
    (retracts, unretracts, z_hops, moves)
}

fn region_with_infill(
    object_id: &str,
    region_id: u64,
    areas: Vec<ExPolygon>,
) -> PerimeterRegionView {
    let mut region = PerimeterRegionView::default();
    region.set_object_id(object_id);
    region.set_region_id(region_id);
    region.set_wall_loops(vec![]);
    region.set_infill_areas(vec![]);
    region.set_sparse_infill_area(areas);
    region.set_seam_candidates(vec![]);
    region.set_resolved_seam(None);
    region
}

/// AC-7: `reduce_infill_retraction` suppression matrix.
///
/// Canonical `GCode::needs_retraction` (`GCode.cpp`) skips retraction (and
/// the paired unretract / Z-hop) iff the destination is non-perimeter,
/// `reduce_infill_retraction` is true, `sparse_infill_density > 0`, and the
/// travel segment lies fully inside an internal/sparse-infill region. Every
/// negative control must emit the full retract/Z-hop/unretract sequence in
/// BOTH modes.
#[test]
fn reduce_infill_retraction_suppresses_only_contained_non_perimeter_travel() {
    // Positive case: same RegionKey, SparseInfill destination, segment
    // (5,5) → (6,6) fully inside the [0,10]² sparse area, density 20%.
    let same_region_positive = || {
        let previous = ordered_entity(
            0,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (1.0, 1.0),
            (5.0, 5.0),
        );
        let destination = ordered_entity(
            1,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (6.0, 6.0),
            (9.0, 9.0),
        );
        let regions = vec![region_with_infill("obj-a", 0, vec![square_infill_area()])];
        (previous, destination, regions)
    };

    let (previous, destination, regions) = same_region_positive();
    let enabled = reduce_infill_config(true, 20.0);
    let disabled = reduce_infill_config(false, 20.0);

    let suppressed = run_transition(&enabled, previous.clone(), destination.clone(), &regions);
    let (retracts, unretracts, z_hops, _) = counts(&suppressed);
    assert_eq!(
        (retracts, unretracts, z_hops),
        (0, 0, 0),
        "reduce_infill_retraction=true must suppress Retract, ZHop, and Unretract \
         for a fully contained non-perimeter travel; commands: {suppressed:#?}"
    );

    let emitted = run_transition(&disabled, previous.clone(), destination.clone(), &regions);
    let (retracts, unretracts, z_hops, moves) = counts(&emitted);
    assert_eq!(
        (retracts, unretracts, z_hops, moves),
        (1, 1, 1, 1),
        "reduce_infill_retraction=false must emit full Retract/ZHop/Move/Unretract; \
         commands: {emitted:#?}"
    );
    let retract_pos = emitted
        .iter()
        .position(|c| matches!(c, GcodeOutputCommand::Command(GcodeCommand::Retract { .. })))
        .unwrap();
    let z_hop_pos = emitted
        .iter()
        .position(|c| matches!(c, GcodeOutputCommand::ZHop { .. }))
        .unwrap();
    let move_pos = emitted
        .iter()
        .position(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Move { e: None, .. })
            )
        })
        .unwrap();
    let unretract_pos = emitted
        .iter()
        .position(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Unretract { .. })
            )
        })
        .unwrap();
    assert!(
        retract_pos < z_hop_pos && z_hop_pos < move_pos && move_pos < unretract_pos,
        "canonical order must be Retract < ZHop < Move < Unretract; commands: {emitted:#?}"
    );

    // Negative controls: every missing premise emits the retract sequence in
    // BOTH modes.
    let assert_both_modes_retract =
        |label: &str,
         previous: OrderedEntityView,
         destination: OrderedEntityView,
         regions: &[PerimeterRegionView]| {
            for (mode, config) in [("true", &enabled), ("false", &disabled)] {
                let commands =
                    run_transition(config, previous.clone(), destination.clone(), regions);
                let (retracts, unretracts, z_hops, _) = counts(&commands);
                assert_eq!(
                    (retracts, unretracts, z_hops),
                    (1, 1, 1),
                    "{label}: reduce_infill_retraction={mode} must still retract; \
                 commands: {commands:#?}"
                );
            }
        };

    // Perimeter destination: OuterWall is never suppressed.
    {
        let previous = ordered_entity(
            0,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (1.0, 1.0),
            (5.0, 5.0),
        );
        let destination = ordered_entity(
            1,
            "obj-a",
            0,
            ExtrusionRole::OuterWall,
            (6.0, 6.0),
            (9.0, 9.0),
        );
        assert_both_modes_retract("perimeter destination", previous, destination, &regions);
    }

    // sparse_infill_density == 0.
    {
        let zero_density = reduce_infill_config(true, 0.0);
        let commands = run_transition(
            &zero_density,
            previous.clone(),
            destination.clone(),
            &regions,
        );
        let (retracts, unretracts, z_hops, _) = counts(&commands);
        assert_eq!(
            (retracts, unretracts, z_hops),
            (1, 1, 1),
            "sparse_infill_density=0 must retract even with reduce_infill_retraction=true; \
             commands: {commands:#?}"
        );
    }

    // Empty sparse_infill_area.
    {
        let empty_regions = vec![region_with_infill("obj-a", 0, vec![])];
        assert_both_modes_retract(
            "empty sparse_infill_area",
            previous.clone(),
            destination.clone(),
            &empty_regions,
        );
    }

    // Segment crossing the contour edge (destination outside the area).
    {
        let crossing = ordered_entity(
            1,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (15.0, 5.0),
            (16.0, 6.0),
        );
        assert_both_modes_retract("contour crossing", previous.clone(), crossing, &regions);
    }

    // Segment crossing a hole edge: both endpoints inside the outer contour and
    // outside the hole, but the straight travel passes through the hole.
    {
        let mut holed = square_infill_area();
        holed.holes.push(Polygon {
            points: vec![
                Point2::from_mm(4.0, 4.0),
                Point2::from_mm(4.0, 6.0),
                Point2::from_mm(6.0, 6.0),
                Point2::from_mm(6.0, 4.0),
            ],
        });
        let holed_regions = vec![region_with_infill("obj-a", 0, vec![holed])];
        let before_hole = ordered_entity(
            0,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (1.0, 5.0),
            (2.0, 5.0),
        );
        let after_hole = ordered_entity(
            1,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (8.0, 5.0),
            (9.0, 5.0),
        );
        assert_both_modes_retract("hole crossing", before_hole, after_hole, &holed_regions);
        // Control: a segment clear of the hole inside the same polygon is
        // suppressed at true and retracts at false.
        let clear_before = ordered_entity(
            0,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (1.0, 2.0),
            (2.0, 2.0),
        );
        let clear_after = ordered_entity(
            1,
            "obj-a",
            0,
            ExtrusionRole::SparseInfill,
            (3.0, 2.0),
            (9.0, 2.0),
        );
        let suppressed = run_transition(
            &enabled,
            clear_before.clone(),
            clear_after.clone(),
            &holed_regions,
        );
        assert_eq!(
            counts(&suppressed).0,
            0,
            "a segment clear of the hole must be suppressed"
        );
        let emitted = run_transition(&disabled, clear_before, clear_after, &holed_regions);
        assert_eq!(
            counts(&emitted).0,
            1,
            "the same hole-clear segment must retract at reduce_infill_retraction=false"
        );
    }

    // Differing RegionKey: entities belong to different regions even though
    // the destination region's sparse area contains the segment.
    {
        let destination = ordered_entity(
            1,
            "obj-a",
            1,
            ExtrusionRole::SparseInfill,
            (6.0, 6.0),
            (9.0, 9.0),
        );
        let two_regions = vec![
            region_with_infill("obj-a", 0, vec![square_infill_area()]),
            region_with_infill("obj-a", 1, vec![square_infill_area()]),
        ];
        assert_both_modes_retract(
            "different RegionKey",
            previous.clone(),
            destination,
            &two_regions,
        );
    }
}

/// AC-z-hop (module level): external travel with z_hop=0.2 emits a ZHop entry
/// alongside the retract/unretract pair.
#[test]
fn external_travel_with_z_hop_emits_z_hop_and_retract_pair() {
    let config = config_with_retract_and_z_hop(0.8, 0.2);

    let mut region_a = PerimeterRegionView::default();
    region_a.set_object_id("obj-a");
    region_a.set_region_id(0);
    region_a.set_wall_loops(vec![make_wall_loop(0.0, 0.0, 10.0, 0.0, 0.2)]);
    region_a.set_infill_areas(vec![]);
    region_a.set_seam_candidates(vec![]);
    region_a.set_resolved_seam(None);
    let mut region_b = PerimeterRegionView::default();
    region_b.set_object_id("obj-a");
    region_b.set_region_id(1);
    region_b.set_wall_loops(vec![make_wall_loop(50.0, 50.0, 60.0, 50.0, 0.2)]);
    region_b.set_infill_areas(vec![]);
    region_b.set_seam_candidates(vec![]);
    region_b.set_resolved_seam(None);

    let module = path_optimization_default::PathOptimizationDefault::from_config(&config)
        .expect("from_config must succeed");
    let mut output = GcodeOutputBuilder::new();
    let mut collection = LayerCollectionBuilder::new();
    module
        .run_path_optimization(
            0,
            &[region_a, region_b],
            &mut output,
            &mut collection,
            &config,
        )
        .expect("run_path_optimization must succeed");

    let commands = output.commands();

    let z_hop = commands.iter().find(|c| {
        matches!(c, GcodeOutputCommand::ZHop { hop_height, .. } if (*hop_height - 0.2_f32).abs() < 1e-4)
    });
    assert!(
        z_hop.is_some(),
        "z_hop=0.2 must emit ZHop{{hop_height:0.2}}, got: {commands:#?}"
    );

    let retract = commands
        .iter()
        .filter(|c| matches!(c, GcodeOutputCommand::Command(GcodeCommand::Retract { .. })))
        .count();
    let unretract = commands
        .iter()
        .filter(|c| {
            matches!(
                c,
                GcodeOutputCommand::Command(GcodeCommand::Unretract { .. })
            )
        })
        .count();
    assert_eq!(retract, 1, "must have exactly one Retract with z_hop");
    assert_eq!(unretract, 1, "must have exactly one Unretract with z_hop");
}

/// Determinism: repeated runs on the same two-region fixture produce byte-identical output.
#[test]
fn travel_policy_output_is_deterministic() {
    let config = config_with_retract(0.8);

    let make_regions = || {
        vec![
            {
                let mut tmp = PerimeterRegionView::default();
                tmp.set_object_id("obj-a");
                tmp.set_region_id(0);
                tmp.set_wall_loops(vec![make_wall_loop(0.0, 0.0, 10.0, 0.0, 0.2)]);
                tmp.set_infill_areas(vec![]);
                tmp.set_seam_candidates(vec![]);
                tmp.set_resolved_seam(None);
                tmp
            },
            {
                let mut tmp = PerimeterRegionView::default();
                tmp.set_object_id("obj-a");
                tmp.set_region_id(1);
                tmp.set_wall_loops(vec![make_wall_loop(50.0, 50.0, 60.0, 50.0, 0.2)]);
                tmp.set_infill_areas(vec![]);
                tmp.set_seam_candidates(vec![]);
                tmp.set_resolved_seam(None);
                tmp
            },
        ]
    };

    let module = path_optimization_default::PathOptimizationDefault::from_config(&config)
        .expect("from_config must succeed");

    let mut out1 = GcodeOutputBuilder::new();
    let mut collection1 = LayerCollectionBuilder::new();
    module
        .run_path_optimization(0, &make_regions(), &mut out1, &mut collection1, &config)
        .expect("first run must succeed");

    let mut out2 = GcodeOutputBuilder::new();
    let mut collection2 = LayerCollectionBuilder::new();
    module
        .run_path_optimization(0, &make_regions(), &mut out2, &mut collection2, &config)
        .expect("second run must succeed");

    let cmds1 = out1.commands();
    let cmds2 = out2.commands();

    assert_eq!(cmds1.len(), cmds2.len(), "command count must match");
    for (a, b) in cmds1.iter().zip(cmds2.iter()) {
        assert_eq!(
            format!("{a:?}"),
            format!("{b:?}"),
            "commands must be byte-identical across runs"
        );
    }
}
