// per_layer_config_override_tdd.rs — LayerOverrides per-layer config plumbing
// (wall_loops is read per invocation; wall speeds are host-owned and the module
// must carry the neutral factor — wayfinder ticket 134).

use crate::common::classic_perimeters_baseline;
use classic_perimeters::ClassicPerimeters;
use slicer_ir::{ConfigView, ExPolygon, Point2, Polygon};
use slicer_sdk::builders::PerimeterOutputBuilder;
use slicer_sdk::traits::{LayerModule, PaintRegionLayerView};
use slicer_sdk::views::SliceRegionView;

fn square_region(z: f32) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_z(z);
    region.set_polygons(vec![ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(10.0, 0.0),
                Point2::from_mm(10.0, 10.0),
                Point2::from_mm(0.0, 10.0),
            ],
        },
        holes: vec![],
    }]);
    region
}

fn config_with_wall_count(n: i64) -> ConfigView {
    classic_perimeters_baseline()
        .int("wall_loops", n)
        // Already-expanded base width (bound-view shape): the percent-typed
        // overlap keys resolve against the role width derived from it.
        .float("line_width", 0.4)
        .build()
}

/// Base-module config for `from_config`: the bound-view baseline plus the
/// declared `wall_loops` at its manifest default (3), mirroring the
/// production `seed_registry_defaults` step. The per-layer configs below
/// carry their own `wall_loops` (where the test requires an override), so
/// this value only satisfies the fail-closed `require_int` read.
fn base_module_config() -> ConfigView {
    classic_perimeters_baseline().int("wall_loops", 3).build()
}

#[test]
fn per_layer_config_wall_count_override() {
    let base_module =
        ClassicPerimeters::from_config(&base_module_config()).expect("from_config should succeed");

    // Layer 0: base wall_loops = 2 (default)
    let region0 = square_region(0.2);
    let mut output0 = PerimeterOutputBuilder::new();
    let config0 = config_with_wall_count(2);
    base_module
        .run_perimeters(
            0,
            &[region0],
            &PaintRegionLayerView::new(0),
            &mut output0,
            &config0,
        )
        .expect("run_perimeters for layer 0 should succeed");
    assert_eq!(
        output0.wall_loops().len(),
        2,
        "layer 0 with wall_loops=2 should emit 2 walls"
    );

    // Layer 5: wall_loops = 5 (override)
    let region5 = square_region(1.0);
    let mut output5 = PerimeterOutputBuilder::new();
    let config5 = config_with_wall_count(5);
    base_module
        .run_perimeters(
            5,
            &[region5],
            &PaintRegionLayerView::new(0),
            &mut output5,
            &config5,
        )
        .expect("run_perimeters for layer 5 should succeed");
    assert_eq!(
        output5.wall_loops().len(),
        5,
        "layer 5 with wall_loops=5 should emit 5 walls"
    );
}

#[test]
fn per_layer_config_wall_count_zero_emits_only_infill() {
    let base_module =
        ClassicPerimeters::from_config(&base_module_config()).expect("from_config should succeed");

    let region = square_region(0.2);
    let mut output = PerimeterOutputBuilder::new();
    let config = config_with_wall_count(0);
    base_module
        .run_perimeters(
            0,
            &[region],
            &PaintRegionLayerView::new(0),
            &mut output,
            &config,
        )
        .expect("run_perimeters with wall_loops=0 should succeed");

    assert!(
        output.wall_loops().is_empty(),
        "wall_loops=0 should emit no walls"
    );
    assert!(
        !output.infill_areas().is_empty(),
        "wall_loops=0 should emit infill areas"
    );
}

#[test]
fn per_layer_config_missing_wall_count_falls_back_to_from_config() {
    let config = classic_perimeters_baseline()
        .int("wall_loops", 3)
        .float("line_width", 0.4)
        .build();
    let module = ClassicPerimeters::from_config(&config)
        .expect("from_config with wall_loops=3 should succeed");

    let region = square_region(0.2);
    let mut output = PerimeterOutputBuilder::new();
    // No wall_loops in the per-layer config → falls back to the from_config
    // value (3); the bound-view baseline carries every other required key.
    let empty_config = classic_perimeters_baseline()
        .float("line_width", 0.4)
        .build();
    module
        .run_perimeters(
            0,
            &[region],
            &PaintRegionLayerView::new(0),
            &mut output,
            &empty_config,
        )
        .expect("run_perimeters with empty per-layer config should succeed");

    assert_eq!(
        output.wall_loops().len(),
        3,
        "fallback to from_config wall_loops=3 should emit 3 walls"
    );
}

#[test]
fn per_layer_speed_overrides_do_not_reintroduce_module_scaling() {
    // Wayfinder ticket 134 retired classic-perimeters' private `BASE_SPEED`
    // division: wall speeds are host-owned, `DefaultGCodeEmitter` resolves the
    // configured absolute feedrate, and the module must stamp the neutral
    // factor even when the per-layer view carries non-default speeds. A
    // reintroduced module-side divide fails this test.
    let module =
        ClassicPerimeters::from_config(&base_module_config()).expect("from_config should succeed");

    let region = square_region(0.2);
    let mut output = PerimeterOutputBuilder::new();
    let config = classic_perimeters_baseline()
        .int("wall_loops", 2)
        .float("line_width", 0.4)
        .float("outer_wall_speed", 30.0)
        .float("inner_wall_speed", 40.0)
        .build();
    module
        .run_perimeters(
            0,
            &[region],
            &PaintRegionLayerView::new(0),
            &mut output,
            &config,
        )
        .expect("run_perimeters with speed overrides should succeed");

    let walls = output.wall_loops();
    assert_eq!(walls.len(), 2, "should emit 2 walls");
    let outer_wall = &walls[0];
    assert_eq!(outer_wall.perimeter_index, 0);
    assert_eq!(
        outer_wall.path.speed_factor, 1.0,
        "outer_wall_speed is host-owned; the module must carry the neutral factor"
    );
    let inner_wall = &walls[1];
    assert_eq!(inner_wall.perimeter_index, 1);
    assert_eq!(
        inner_wall.path.speed_factor, 1.0,
        "inner_wall_speed is host-owned; the module must carry the neutral factor"
    );
}
