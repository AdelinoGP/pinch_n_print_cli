//! TDD tests for top-surface-ironing rev 0.2 (Layer::Infill).
//!
//! After the slicing-promotion refactor, ironing runs as a Layer::Infill
//! module that reads polygon-precise top_solid_fill from SliceRegionView
//! (populated by PrePass::ShellClassification) and emits low-flow Ironing
//! paths via InfillOutputBuilder.
//!
//! Coordinate system: 1 unit = 100 nm; use `Point2::from_mm` for fixtures.

#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_ir::{ConfigValue, ConfigView, ExPolygon, ExtrusionRole, Point2, Polygon};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::test_prelude::square_polygon;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::SliceRegionView;
use top_surface_ironing::TopSurfaceIroning;

fn empty_paint_view() -> slicer_sdk::traits::PaintRegionLayerView {
    slicer_sdk::traits::PaintRegionLayerView::new(0)
}

// ---------------------------------------------------------------------------
// Fixture helpers
// ---------------------------------------------------------------------------

fn config_with(pairs: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map = HashMap::new();
    for (k, v) in pairs {
        map.insert(k.to_string(), v.clone());
    }
    ConfigView::from_map(map)
}

/// Canonical manifest-default map, with top ironing active via the canonical
/// `topmost` mode so existing emission fixtures keep exercising the active
/// path. Overrides replace or add individual keys.
fn config_with_overrides(overrides: &[(&str, ConfigValue)]) -> ConfigView {
    let mut map: HashMap<String, ConfigValue> = HashMap::from([
        (
            "ironing_type".to_string(),
            ConfigValue::String("topmost".to_string()),
        ),
        ("ironing_angle".to_string(), ConfigValue::Float(0.0)),
        ("ironing_angle_fixed".to_string(), ConfigValue::Bool(false)),
        ("ironing_inset".to_string(), ConfigValue::Float(0.0)),
        ("infill_direction".to_string(), ConfigValue::Float(45.0)),
        ("ironing_speed".to_string(), ConfigValue::Float(20.0)),
        ("ironing_flow".to_string(), ConfigValue::Float(10.0)),
        ("ironing_spacing".to_string(), ConfigValue::Float(0.1)),
        (
            "ironing_pattern".to_string(),
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
    for (k, v) in overrides {
        map.insert((*k).to_string(), v.clone());
    }
    ConfigView::from_map(map)
}

fn default_config() -> ConfigView {
    config_with_overrides(&[])
}

/// U-shaped polygon: 10×10 square with a 4×6 rectangular notch cut into the
/// top edge. The notch spans x ∈ [-2, 2], y ∈ [-1, 5]. A scan-line ironing
/// algorithm should produce two disjoint segments per row in the upper band
/// y ∈ (-1, 5) — one in the left column [-5, -2], one in the right column
/// [2, 5] — because the notch separates them.
///
/// The previous walk-in clip algorithm (find clipped_start then clipped_end
/// from each side) cannot produce disjoint segments and would emit a single
/// stroke crossing the notch.
fn u_shape_polygon() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-5.0, -5.0),
                Point2::from_mm(5.0, -5.0),
                Point2::from_mm(5.0, 5.0),
                Point2::from_mm(2.0, 5.0),
                Point2::from_mm(2.0, -1.0),
                Point2::from_mm(-2.0, -1.0),
                Point2::from_mm(-2.0, 5.0),
                Point2::from_mm(-5.0, 5.0),
            ],
        },
        holes: vec![],
    }
}

/// L-shaped polygon, used to verify clip-to-polygon behaviour: a 10×10 square
/// with the upper-right 5×5 quadrant removed.
fn l_shape_polygon() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(-5.0, -5.0),
                Point2::from_mm(5.0, -5.0),
                Point2::from_mm(5.0, 0.0),
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(0.0, 5.0),
                Point2::from_mm(-5.0, 5.0),
            ],
        },
        holes: vec![],
    }
}

/// Build a SliceRegionView with the given shell-index settings and an
/// optional `top_solid_fill` polygon list.
fn region_with(
    top_shell_index: Option<u8>,
    bottom_shell_index: Option<u8>,
    top_solid_fill: Vec<ExPolygon>,
) -> SliceRegionView {
    let mut region = SliceRegionView::default();
    region.set_object_id("obj-test".to_string());
    region.set_region_id(0);
    region.set_z(1.0);
    region.set_effective_layer_height(0.2);
    region.set_top_shell_index(top_shell_index);
    region.set_bottom_shell_index(bottom_shell_index);
    // Synthetic fixtures use the same polygon for the full-width exposed top
    // surface and the layer footprint; the wall-clipped fill polygon is set
    // independently where a test exercises the post-partition geometry.
    region.set_polygons(top_solid_fill.clone());
    region.set_top_surface_polygons(top_solid_fill.clone());
    region.set_top_solid_fill(top_solid_fill);
    region
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[test]
fn topmost_layer_with_top_solid_fill_emits_ironing_paths() {
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    let paths = output.ironing_paths();
    assert!(!paths.is_empty(), "expected at least one ironing path");
    for p in paths {
        assert_eq!(p.role, ExtrusionRole::Ironing);
        assert!(p.points.len() >= 2);
    }
}

#[test]
fn missing_top_shell_index_emits_no_ironing() {
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(None, None, vec![]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    assert!(
        output.ironing_paths().is_empty(),
        "regions with top_shell_index=None must not emit ironing"
    );
}

#[test]
fn interior_top_shell_layers_emit_no_ironing() {
    // top_shell_index = Some(1) means the region is 1 layer below the exposed
    // top — only Some(0) (the actual topmost exposed surface) gets ironed.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(Some(1), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    assert!(
        output.ironing_paths().is_empty(),
        "depth-1 top-shell layer must not be ironed"
    );
}

#[test]
fn absent_required_ironing_key_is_a_config_defect_not_a_default() {
    // Packet-06 fail-closed contract: the declared P14 geometry keys are
    // required reads, so a view that omits `ironing_angle` is a host-side
    // contract violation and the module must abort naming the key.
    let mut map = HashMap::from([
        (
            "ironing_type".to_string(),
            ConfigValue::String("topmost".to_string()),
        ),
        ("ironing_angle_fixed".to_string(), ConfigValue::Bool(false)),
        ("ironing_inset".to_string(), ConfigValue::Float(0.0)),
        ("infill_direction".to_string(), ConfigValue::Float(45.0)),
        ("ironing_speed".to_string(), ConfigValue::Float(20.0)),
        ("ironing_flow".to_string(), ConfigValue::Float(10.0)),
        ("ironing_spacing".to_string(), ConfigValue::Float(0.1)),
        (
            "ironing_pattern".to_string(),
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
    map.remove("ironing_angle_fixed");
    map.insert("ironing_angle".to_string(), ConfigValue::Float(0.0));
    let cfg = ConfigView::from_map(map);
    let err = TopSurfaceIroning::from_config(&cfg)
        .expect_err("a view omitting declared key ironing_angle_fixed must fail closed");
    assert!(
        err.to_string().contains("ironing_angle_fixed"),
        "the failure must name the missing key, got: {err}"
    );
}

#[test]
fn disabled_config_emits_no_ironing() {
    let cfg = config_with_overrides(&[(
        "ironing_type",
        ConfigValue::String("no ironing".to_string()),
    )]);
    let module = TopSurfaceIroning::from_config(&cfg).unwrap();
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &cfg)
        .unwrap();

    assert!(output.ironing_paths().is_empty());
}

#[test]
fn spacing_governs_stroke_count_lower_bound() {
    // 10mm × 10mm square at 0.1mm spacing → ≥ 80 vertices (40+ strokes ×
    // 2 endpoints). Loose lower bound — clip-to-polygon trimming reduces the
    // exact count but the square is convex so every row should clip cleanly.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    let total_points: usize = output.ironing_paths().iter().map(|p| p.points.len()).sum();
    assert!(
        total_points >= 80,
        "expected ≥ 80 ironing points for 10mm² @ 0.1mm spacing, got {total_points}"
    );
}

#[test]
fn bottom_only_region_emits_no_ironing() {
    // bottom_shell_index=Some(0) (exposed bottom) — ironing is a top-surface
    // feature; bottom exposure must not trigger it.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(None, Some(0), vec![]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    assert!(output.ironing_paths().is_empty());
}

#[test]
fn zero_flow_config_rejected_at_from_config() {
    let cfg = config_with_overrides(&[("ironing_flow", ConfigValue::Float(0.0))]);
    let err =
        TopSurfaceIroning::from_config(&cfg).expect_err("ironing_flow = 0.0 must be rejected");
    let msg = err.message.to_string();
    assert!(
        msg.contains("ironing_flow"),
        "error message must mention ironing_flow, got '{msg}'"
    );
}

#[test]
fn ironing_flow_percent_magnitude_resolves_at_consumption() {
    // `ironing_flow` is coPercent magnitude (10 = 10%) — canonical
    // `PrintConfigDef::init_fff_params`
    // (`OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp`) — and the ÷100
    // happens at consumption, exactly canonical
    // `ConfigOptionPercent::get_abs_value`
    // (`OrcaSlicerDocumented/src/libslic3r/Config.hpp`). Regression for the
    // domain migration: the old fraction-domain declaration authored 0.10
    // for this same emission, and `slice --config` files authoring canonical
    // percent magnitudes (the Orca project wire) were rejected as out of
    // range.
    let cfg = default_config();
    let module = TopSurfaceIroning::from_config(&cfg).unwrap();
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &cfg)
        .unwrap();

    let paths = output.ironing_paths();
    assert!(!paths.is_empty(), "expected ironing paths");
    for path in paths {
        for point in &path.points {
            assert!(
                (point.flow_factor - 0.10).abs() < 1e-6,
                "ironing_flow = 10 (coPercent magnitude) must resolve to \
                 flow_factor 0.10 at consumption, got {}",
                point.flow_factor
            );
        }
    }
}

#[test]
fn unsupported_pattern_rejected_at_from_config() {
    let cfg = config_with_overrides(&[(
        "ironing_pattern",
        ConfigValue::String("concentric".to_string()),
    )]);
    let err =
        TopSurfaceIroning::from_config(&cfg).expect_err("non-rectilinear pattern must be rejected");
    let msg = err.message.to_string();
    assert!(
        msg.contains("ironing_pattern"),
        "error message must mention ironing_pattern, got '{msg}'"
    );
}

#[test]
fn l_shape_clip_keeps_strokes_inside_concave_polygon() {
    // L-shape: lower 10×5 strip plus left 5×5 column. Strokes whose midpoints
    // fall in the cut-out 5×5 quadrant must not be emitted (or must be clipped
    // away). We verify by computing the bounding-box-centred midpoint of every
    // stroke and confirming it lies inside the L-shape polygon.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(Some(0), None, vec![l_shape_polygon()]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    let paths = output.ironing_paths();
    assert!(!paths.is_empty(), "L-shape must still produce some strokes");
    // Stroke endpoints come in (start, end) pairs. For each pair, midpoint
    // X must lie within the L-shape's solid mass, i.e. not in the upper-right
    // cut-out (x > 0 && y > 0).
    for path in paths {
        for pair in path.points.as_chunks::<2>().0 {
            let midx = (pair[0].x + pair[1].x) / 2.0;
            let midy = (pair[0].y + pair[1].y) / 2.0;
            assert!(
                !(midx > 0.0 && midy > 0.0),
                "stroke midpoint ({midx:.2}, {midy:.2}) leaked into the L-shape cut-out"
            );
        }
    }
}

#[test]
fn u_shape_top_fill_produces_disjoint_segments_per_row() {
    // Scan-line algorithm requirement: a non-convex polygon whose scan line
    // intersects the contour in more than two points must emit one stroke per
    // [x_{2k}, x_{2k+1}] interval — multiple disjoint strokes per row.
    //
    // The old walk-in clip algorithm (clip endpoints inward from x_start/x_end
    // by stepping 0.05 mm and testing point_in_polygon) cannot produce disjoint
    // segments — it always emits a single [clipped_start, clipped_end] stroke
    // per row that crosses any internal notch. For benchy layer 59 this
    // produced a catastrophic O(span/step · P) inner loop that trapped the
    // WASM module before any ironing could be emitted.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region = region_with(Some(0), None, vec![u_shape_polygon()]);
    let mut output = InfillOutputBuilder::new();

    let start = std::time::Instant::now();
    module
        .run_infill(
            0,
            &[region],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();
    let elapsed = start.elapsed();
    assert!(
        elapsed.as_millis() < 500,
        "U-shape ironing must complete in < 500ms (got {}ms) — \
         scan-line algorithm required, not per-row walk-in clipping",
        elapsed.as_millis()
    );

    let paths = output.ironing_paths();
    assert!(!paths.is_empty(), "U-shape must produce ironing paths");

    // Walk every (start, end) pair. In the upper notch band (y > -1):
    //   1. No pair may have its midpoint inside the notch (|x| < 2 && y > -1).
    //   2. We must observe at least one pair in the left column (midx < -2)
    //      and one in the right column (midx > 2) — proving disjoint emission.
    let mut saw_left_band = false;
    let mut saw_right_band = false;
    for path in paths {
        for pair in path.points.as_chunks::<2>().0 {
            let midx = (pair[0].x + pair[1].x) / 2.0;
            let midy = (pair[0].y + pair[1].y) / 2.0;
            assert!(
                !(midx.abs() < 2.0 && midy > -1.0),
                "stroke midpoint ({midx:.2}, {midy:.2}) leaked into the U-shape notch"
            );
            if midy > -1.0 && midx < -2.0 {
                saw_left_band = true;
            }
            if midy > -1.0 && midx > 2.0 {
                saw_right_band = true;
            }
        }
    }
    assert!(
        saw_left_band && saw_right_band,
        "expected disjoint strokes in both upper columns; got left={saw_left_band} right={saw_right_band}"
    );
}

#[test]
fn cross_region_isolation_does_not_emit_for_uncovered_regions() {
    // Two regions on the same layer; only region A has top_shell_index=Some(0).
    // Region B (top_shell_index=None) must not contribute any ironing path.
    let module = TopSurfaceIroning::from_config(&default_config()).unwrap();
    let region_a = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let region_b = region_with(None, None, vec![]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(
            0,
            &[region_a, region_b],
            &empty_paint_view(),
            &mut output,
            &default_config(),
        )
        .unwrap();

    // The output is region-agnostic at this layer, but the stroke count must
    // match the single-region case (smoke check that B did not contribute).
    let total_points: usize = output.ironing_paths().iter().map(|p| p.points.len()).sum();
    let mut a_only_output = InfillOutputBuilder::new();
    let region_a_only = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    module
        .run_infill(
            0,
            &[region_a_only],
            &empty_paint_view(),
            &mut a_only_output,
            &default_config(),
        )
        .unwrap();
    let expected: usize = a_only_output
        .ironing_paths()
        .iter()
        .map(|p| p.points.len())
        .sum();
    assert_eq!(total_points, expected);
}

// ---------------------------------------------------------------------------
// Regression: D-209-adjacent whole-path containment (root cause: one path per
// polygon concatenated disjoint scan intervals across a hole)
// ---------------------------------------------------------------------------

/// 8 mm square with a rectangular hole `[3,5] x [2,6]` mm.
fn holed_square() -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(8.0, 0.0),
                Point2::from_mm(8.0, 8.0),
                Point2::from_mm(0.0, 8.0),
            ],
        },
        holes: vec![Polygon {
            points: vec![
                Point2::from_mm(3.0, 2.0),
                Point2::from_mm(3.0, 6.0),
                Point2::from_mm(5.0, 6.0),
                Point2::from_mm(5.0, 2.0),
            ],
        }],
    }
}

/// Ironing over a holed polygon must never extrude a segment across the hole.
///
/// Root cause: the scanner emitted ONE `ExtrusionPath3D` per polygon by
/// concatenating every row's intervals into a single point vector. Consecutive
/// points from two disjoint intervals of the same row therefore became an
/// implicit segment straight through the gap. With a 1 mm row spacing the
/// formerly failing extruded move on this fixture was `(5,3) -> (3,3)` mm:
/// both endpoints lie on material, but the whole segment crosses the hole
/// interior at `y = 3`.
#[test]
fn hole_crossing_regression_no_ironing_segment_enters_the_hole() {
    use slicer_ir::Point2;
    use slicer_sdk::test_support::property_testing::domains::BoundaryRule;
    use slicer_sdk::test_support::property_testing::oracles::segment_in_region;

    let cfg = config_with_overrides(&[("ironing_spacing", ConfigValue::Float(1.0))]);
    let module = TopSurfaceIroning::from_config(&cfg).unwrap();
    let poly = holed_square();
    let region = region_with(Some(0), None, vec![poly.clone()]);
    let mut output = InfillOutputBuilder::new();

    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &cfg)
        .unwrap();

    let paths = output.ironing_paths();
    assert!(
        !paths.is_empty(),
        "the holed fixture must emit ironing paths"
    );

    let mut left_intervals = 0_usize;
    let mut right_intervals = 0_usize;
    for path in paths {
        for pair in path.points.as_chunks::<2>().0 {
            let midx = (pair[0].x + pair[1].x) / 2.0;
            if midx < 3.0 {
                left_intervals += 1;
            } else if midx > 5.0 {
                right_intervals += 1;
            }
        }
    }
    assert!(
        left_intervals > 0 && right_intervals > 0,
        "expected nonempty ironing rows on both sides of the hole, got \
         left={left_intervals} right={right_intervals}"
    );

    let region_shape = [poly];
    for path in paths {
        assert!(
            path.points.len() >= 2,
            "an emitted ironing path must carry at least two points"
        );
        for segment in path.points.windows(2) {
            let a = Point2::from_mm(segment[0].x, segment[0].y);
            let b = Point2::from_mm(segment[1].x, segment[1].y);
            let inside = segment_in_region([a, b], &region_shape, BoundaryRule::Inclusive)
                .expect("exact integer containment predicate");
            assert!(
                inside,
                "ironing segment ({}, {}) -> ({}, {}) mm leaves the top-fill region",
                segment[0].x, segment[0].y, segment[1].x, segment[1].y
            );
            // The formerly failing move is the interior gap crossing at y = 3
            // (and its neighbours at y = 4 and y = 5). Assert the sharper,
            // named property so the regression message is unambiguous.
            let midy = (segment[0].y + segment[1].y) / 2.0;
            let midx = (segment[0].x + segment[1].x) / 2.0;
            assert!(
                !(midx > 3.0 && midx < 5.0 && midy > 2.0 && midy < 6.0),
                "ironing segment ({}, {}) -> ({}, {}) mm crosses the hole interior",
                segment[0].x,
                segment[0].y,
                segment[1].x,
                segment[1].y
            );
        }
    }
}

/// Wayfinder ticket 168: a configured ironing speed reaches the emitter
/// exactly once. The module contributes the neutral factor, and the host
/// selects `filament_ironing_speed` (when non-zero) or `ironing_speed` as the
/// Ironing base. Before the fix, `ironing_speed = 30` emitted F1080
/// (18 mm/s) because the module divided by its private 50 mm/s base on top of
/// the host base.
#[test]
fn configured_ironing_speed_emits_exact_feedrates() {
    use slicer_gcode::{DefaultGCodeEmitter, GCodeEmitter};
    use slicer_ir::{FeedrateConfig, GCodeCommand, LayerCollectionIR, PrintEntity, ResolvedConfig};
    use slicer_sdk::test_support::fixtures::print_entity_base;

    fn feeds_for(paths: &[slicer_ir::ExtrusionPath3D], feedrate: FeedrateConfig) -> Vec<f32> {
        let layer = LayerCollectionIR {
            // Non-first layer: packet 37's canonical first-layer speed override
            // replaces the ironing base with `initial_layer_infill_speed` on
            // layer 0; this test isolates the module's neutral speed_factor.
            global_layer_index: 1,
            z: 1.0,
            ordered_entities: paths
                .iter()
                .enumerate()
                .map(|(index, path)| PrintEntity {
                    entity_id: index as u64,
                    path: path.clone(),
                    ..print_entity_base(path.role.clone())
                })
                .collect(),
            ..Default::default()
        };
        let emitter = DefaultGCodeEmitter::new_with_config("1.0".into(), feedrate)
            .with_resolved_config(ResolvedConfig::default());
        let gcode = emitter.emit_gcode(&[layer]).expect("emit ironing gcode");
        gcode
            .commands
            .iter()
            .filter_map(|command| match command {
                GCodeCommand::Move {
                    role: move_role,
                    e: Some(e),
                    f: Some(f),
                    ..
                } if *move_role == ExtrusionRole::Ironing && *e > 0.0 => Some(*f),
                _ => None,
            })
            .collect()
    }

    let config = config_with_overrides(&[("ironing_speed", ConfigValue::Float(30.0))]);
    let module = TopSurfaceIroning::from_config(&config).unwrap();
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &config)
        .unwrap();

    let paths = output.ironing_paths().to_vec();
    assert!(
        paths.iter().all(|path| path.speed_factor == 1.0),
        "ironing paths must carry the neutral factor"
    );
    let feeds = feeds_for(
        &paths,
        FeedrateConfig {
            ironing_speed: 30.0,
            filament_ironing_speed: 0.0,
            ..Default::default()
        },
    );
    assert!(!feeds.is_empty(), "the module must emit Ironing moves");
    assert!(
        feeds.iter().all(|feed| *feed == 1800.0),
        "ironing_speed=30 must emit F1800, got {feeds:?}"
    );

    // The host override is authoritative too: a non-zero filament_ironing_speed
    // must not be scaled by the module.
    let overridden = feeds_for(
        &paths,
        FeedrateConfig {
            ironing_speed: 30.0,
            filament_ironing_speed: 40.0,
            ..Default::default()
        },
    );
    assert!(
        overridden.iter().all(|feed| *feed == 2400.0),
        "filament_ironing_speed=40 must emit F2400, got {overridden:?}"
    );
}

// ---------------------------------------------------------------------------
// Packet 18: canonical ironing_type / ironing_angle / ironing_inset invariants
// ---------------------------------------------------------------------------

fn run_with(cfg: &ConfigView, regions: &[SliceRegionView]) -> InfillOutputBuilder {
    let module = TopSurfaceIroning::from_config(cfg).expect("module config must parse");
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, regions, &empty_paint_view(), &mut output, cfg)
        .expect("run_infill must succeed");
    output
}

fn region_with_fills(
    top_shell_index: Option<u8>,
    bottom_shell_index: Option<u8>,
    top_solid_fill: Vec<ExPolygon>,
    bottom_solid_fill: Vec<ExPolygon>,
    internal_solid_fill: Vec<ExPolygon>,
) -> SliceRegionView {
    let mut region = region_with(top_shell_index, bottom_shell_index, top_solid_fill);
    region.set_bottom_solid_fill(bottom_solid_fill);
    region.set_internal_solid_fill(internal_solid_fill);
    region
}

/// Five regions at disjoint 20 mm X bands:
/// band 0 = exposed top (top_shell_index Some(0)) with full-width top surface,
/// band 1 = deeper top shell (Some(1)) with top_solid_fill and no exposed
///          `stTop` surface (covered by the layer above),
/// band 2 = exposed bottom (Some(0)) with full-width bottom surface,
/// band 3 = internal solid fill with a non-solid sparse hole (so the region
///          is not completely solid),
/// band 4 = bridge-only region with no solid fills.
fn banded_surface_regions() -> Vec<SliceRegionView> {
    let mut bridge_only = SliceRegionView::default();
    bridge_only.set_object_id("obj-bridge".to_string());
    bridge_only.set_region_id(0);
    bridge_only.set_z(1.0);
    bridge_only.set_is_bridge(true);
    bridge_only.set_polygons(vec![square_polygon(90.0, 0.0, 8.0)]);
    bridge_only.set_bridge_areas(vec![square_polygon(90.0, 0.0, 8.0)]);
    vec![
        region_with_fills(
            Some(0),
            None,
            vec![square_polygon(10.0, 0.0, 8.0)],
            vec![],
            vec![],
        ),
        {
            let mut covered_shell = region_with_fills(
                Some(1),
                None,
                vec![square_polygon(30.0, 0.0, 8.0)],
                vec![],
                vec![],
            );
            covered_shell.set_top_surface_polygons(Vec::new());
            covered_shell
        },
        {
            let bottom = square_polygon(50.0, 0.0, 8.0);
            let mut region = region_with_fills(None, Some(0), vec![], vec![bottom.clone()], vec![]);
            region.set_polygons(vec![bottom.clone()]);
            region.set_bottom_surface_polygons(vec![bottom]);
            region
        },
        {
            let mut region = region_with_fills(
                None,
                None,
                vec![],
                vec![],
                vec![square_polygon(70.0, 0.0, 6.0)],
            );
            region.set_polygons(vec![square_polygon(70.0, 0.0, 8.0)]);
            region.set_sparse_infill_area(vec![square_polygon(78.0, 0.0, 1.0)]);
            region
        },
        bridge_only,
    ]
}

fn emitted_bands(paths: &[slicer_ir::ExtrusionPath3D]) -> std::collections::BTreeSet<i32> {
    let mut bands = std::collections::BTreeSet::new();
    for path in paths {
        let first = path.points.first().expect("an emitted path carries points");
        let band = (first.x / 20.0).floor() as i32;
        for point in &path.points {
            assert_eq!(
                (point.x / 20.0).floor() as i32,
                band,
                "an emitted path must stay inside one surface-fill band"
            );
        }
        bands.insert(band);
    }
    bands
}

fn assert_all_paths_ironing(paths: &[slicer_ir::ExtrusionPath3D]) {
    assert!(!paths.is_empty(), "fixture must emit at least one path");
    for path in paths {
        assert_eq!(
            path.role,
            ExtrusionRole::Ironing,
            "every emitted path must carry ExtrusionRole::Ironing"
        );
    }
}

#[test]
fn ironing_type_no_ironing_emits_no_paths() {
    let cfg = config_with_overrides(&[(
        "ironing_type",
        ConfigValue::String("no ironing".to_string()),
    )]);
    let output = run_with(&cfg, &banded_surface_regions());
    assert!(
        output.ironing_paths().is_empty(),
        "ironing_type = no ironing must emit no ironing paths"
    );
}

#[test]
fn ironing_type_topmost_emits_only_exposed_top_shell_region() {
    let cfg =
        config_with_overrides(&[("ironing_type", ConfigValue::String("topmost".to_string()))]);
    let output = run_with(&cfg, &banded_surface_regions());
    assert_all_paths_ironing(output.ironing_paths());
    assert_eq!(
        emitted_bands(output.ironing_paths()),
        std::collections::BTreeSet::from([0]),
        "topmost must select only the top_shell_index == Some(0) region"
    );
}

#[test]
fn ironing_type_top_emits_only_exposed_top_surface_regions() {
    let cfg = config_with_overrides(&[("ironing_type", ConfigValue::String("top".to_string()))]);
    let output = run_with(&cfg, &banded_surface_regions());
    assert_all_paths_ironing(output.ironing_paths());
    assert_eq!(
        emitted_bands(output.ironing_paths()),
        std::collections::BTreeSet::from([0]),
        "top selects every top-shell region but only exposed stTop surfaces emit; \
         covered deeper shell solid fill and bottom/internal fills do not"
    );
}

#[test]
fn ironing_type_solid_emits_solid_fills_and_excludes_bridge_only() {
    let cfg = config_with_overrides(&[("ironing_type", ConfigValue::String("solid".to_string()))]);
    let output = run_with(&cfg, &banded_surface_regions());
    assert_all_paths_ironing(output.ironing_paths());
    assert_eq!(
        emitted_bands(output.ironing_paths()),
        std::collections::BTreeSet::from([0, 1, 2, 3]),
        "solid must emit top, bottom, and internal solid fills and skip the bridge-only region"
    );
    // The internal-solid bucket (band 3) is a non-completely-solid region and
    // must stay on its internal-fill footprint rather than the sparse hole.
    for path in output.ironing_paths() {
        let first = path.points.first().expect("an emitted path carries points");
        if (first.x / 20.0).floor() as i32 == 3 {
            for point in &path.points {
                assert!(
                    point.x <= 75.01,
                    "solid ironing must not cover the non-solid sparse hole (point x={})",
                    point.x
                );
            }
        }
    }
}

#[test]
fn ironing_type_unknown_value_is_rejected() {
    let cfg =
        config_with_overrides(&[("ironing_type", ConfigValue::String("sideways".to_string()))]);
    let err =
        TopSurfaceIroning::from_config(&cfg).expect_err("unknown ironing_type must be rejected");
    assert!(
        err.to_string().contains("ironing_type"),
        "rejection must name ironing_type, got: {err}"
    );
}

fn segment_angles_deg(paths: &[slicer_ir::ExtrusionPath3D]) -> Vec<f64> {
    let mut angles = Vec::new();
    for path in paths {
        for pair in path.points.as_chunks::<2>().0 {
            let dx = f64::from(pair[1].x - pair[0].x);
            let dy = f64::from(pair[1].y - pair[0].y);
            if dx.hypot(dy) < 1.0e-6 {
                continue;
            }
            angles.push(dy.atan2(dx).to_degrees().rem_euclid(180.0));
        }
    }
    angles
}

fn assert_all_segments_at(paths: &[slicer_ir::ExtrusionPath3D], expected_deg: f64) {
    let angles = segment_angles_deg(paths);
    assert!(!angles.is_empty(), "fixture must emit scan segments");
    for angle in &angles {
        let delta = (angle - expected_deg).abs();
        let wrapped = delta.min(180.0 - delta);
        assert!(
            wrapped < 0.5,
            "expected every scan segment at {expected_deg} deg, found {angle} deg"
        );
    }
}

#[test]
fn ironing_angle_non_fixed_uses_infill_direction_plus_offset() {
    // Canonical `Layer::make_ironing`: non-fixed angle = base solid-fill
    // direction + `ironing_angle`; base here is the shared `infill_direction`.
    let cfg = config_with_overrides(&[
        ("infill_direction", ConfigValue::Float(30.0)),
        ("ironing_angle", ConfigValue::Float(15.0)),
        ("ironing_angle_fixed", ConfigValue::Bool(false)),
    ]);
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let output = run_with(&cfg, &[region]);
    assert_all_paths_ironing(output.ironing_paths());
    assert_all_segments_at(output.ironing_paths(), 45.0);
}

#[test]
fn ironing_angle_fixed_is_absolute_and_ignores_infill_direction() {
    let fixed_with_direction = |direction: f64| {
        config_with_overrides(&[
            ("infill_direction", ConfigValue::Float(direction)),
            ("ironing_angle", ConfigValue::Float(90.0)),
            ("ironing_angle_fixed", ConfigValue::Bool(true)),
        ])
    };
    let out_30 = run_with(
        &fixed_with_direction(30.0),
        &[region_with(
            Some(0),
            None,
            vec![square_polygon(0.0, 0.0, 10.0)],
        )],
    );
    let out_0 = run_with(
        &fixed_with_direction(0.0),
        &[region_with(
            Some(0),
            None,
            vec![square_polygon(0.0, 0.0, 10.0)],
        )],
    );
    assert_all_paths_ironing(out_30.ironing_paths());
    assert_all_segments_at(out_30.ironing_paths(), 90.0);
    let points_30: Vec<(f32, f32)> = out_30
        .ironing_paths()
        .iter()
        .flat_map(|path| path.points.iter().map(|point| (point.x, point.y)))
        .collect();
    let points_0: Vec<(f32, f32)> = out_0
        .ironing_paths()
        .iter()
        .flat_map(|path| path.points.iter().map(|point| (point.x, point.y)))
        .collect();
    assert_eq!(
        points_30, points_0,
        "fixed angle must not move when infill_direction changes"
    );

    // The same polygon with fixed = false uses base + offset (120 deg), so the
    // two angle configurations are observably different.
    let non_fixed = config_with_overrides(&[
        ("infill_direction", ConfigValue::Float(30.0)),
        ("ironing_angle", ConfigValue::Float(90.0)),
        ("ironing_angle_fixed", ConfigValue::Bool(false)),
    ]);
    let out_non_fixed = run_with(
        &non_fixed,
        &[region_with(
            Some(0),
            None,
            vec![square_polygon(0.0, 0.0, 10.0)],
        )],
    );
    assert_all_segments_at(out_non_fixed.ironing_paths(), 120.0);
    let fixed_angle = segment_angles_deg(out_30.ironing_paths())[0];
    let non_fixed_angle = segment_angles_deg(out_non_fixed.ironing_paths())[0];
    assert!(
        (fixed_angle - non_fixed_angle).abs() > 1.0,
        "fixed and non-fixed configurations must produce different directions"
    );
}

fn point_bounds(paths: &[slicer_ir::ExtrusionPath3D]) -> (f32, f32, f32, f32) {
    let mut bounds = (
        f32::INFINITY,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NEG_INFINITY,
    );
    for path in paths {
        for point in &path.points {
            bounds.0 = bounds.0.min(point.x);
            bounds.1 = bounds.1.min(point.y);
            bounds.2 = bounds.2.max(point.x);
            bounds.3 = bounds.3.max(point.y);
        }
    }
    bounds
}

#[test]
fn ironing_inset_shrinks_points_inside_offset_polygon() {
    let angle_zero = [
        ("ironing_angle_fixed", ConfigValue::Bool(true)),
        ("ironing_angle", ConfigValue::Float(0.0)),
    ];
    let inset_cfg = config_with_overrides(&[
        angle_zero[0].clone(),
        angle_zero[1].clone(),
        ("ironing_inset", ConfigValue::Float(1.0)),
    ]);
    let zero_inset_cfg = config_with_overrides(&[
        angle_zero[0].clone(),
        angle_zero[1].clone(),
        ("ironing_inset", ConfigValue::Float(0.0)),
    ]);
    let out_inset = run_with(
        &inset_cfg,
        &[region_with(
            Some(0),
            None,
            vec![square_polygon(0.0, 0.0, 10.0)],
        )],
    );
    let out_zero = run_with(
        &zero_inset_cfg,
        &[region_with(
            Some(0),
            None,
            vec![square_polygon(0.0, 0.0, 10.0)],
        )],
    );
    assert_all_paths_ironing(out_inset.ironing_paths());
    assert_all_paths_ironing(out_zero.ironing_paths());
    let eps = 1.0e-4_f32;
    for path in out_inset.ironing_paths() {
        for point in &path.points {
            assert!(
                point.x >= -4.0 - eps
                    && point.x <= 4.0 + eps
                    && point.y >= -4.0 - eps
                    && point.y <= 4.0 + eps,
                "point ({}, {}) lies outside the 1 mm inward offset [-4, 4]^2",
                point.x,
                point.y
            );
        }
    }
    let (zero_min_x, zero_min_y, zero_max_x, zero_max_y) = point_bounds(out_zero.ironing_paths());
    assert!(
        zero_min_x < -4.0 - eps
            || zero_min_y < -4.0 - eps
            || zero_max_x > 4.0 + eps
            || zero_max_y > 4.0 + eps,
        "un-inset run bounds ({zero_min_x}, {zero_min_y}, {zero_max_x}, {zero_max_y}) must include a point outside the 1 mm offset"
    );
}

#[test]
fn ironing_inset_zero_uses_half_line_width_inset() {
    let cfg_for_inset = |inset: f64| {
        config_with_overrides(&[
            ("ironing_angle_fixed", ConfigValue::Bool(true)),
            ("ironing_angle", ConfigValue::Float(0.0)),
            ("ironing_inset", ConfigValue::Float(inset)),
        ])
    };
    let make_region = || region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let out_zero = run_with(&cfg_for_inset(0.0), &[make_region()]);
    let out_explicit = run_with(&cfg_for_inset(0.2), &[make_region()]);
    assert_all_paths_ironing(out_zero.ironing_paths());
    let points_zero: Vec<(f32, f32)> = out_zero
        .ironing_paths()
        .iter()
        .flat_map(|path| path.points.iter().map(|point| (point.x, point.y)))
        .collect();
    let points_explicit: Vec<(f32, f32)> = out_explicit
        .ironing_paths()
        .iter()
        .flat_map(|path| path.points.iter().map(|point| (point.x, point.y)))
        .collect();
    assert_eq!(
        points_zero, points_explicit,
        "zero inset must equal the half-line-width (0.2 mm) inset"
    );
    let (min_x, min_y, max_x, max_y) = point_bounds(out_zero.ironing_paths());
    let eps = 1.0e-4_f32;
    assert!(
        (min_x + 4.8).abs() < eps
            && (min_y + 4.8).abs() < eps
            && max_x <= 4.8 + eps
            && max_y <= 4.8 + eps
            && (max_x - 4.8).abs() < 0.11
            && (max_y - 4.8).abs() < 0.11,
        "effective 0.2 mm inset must shrink the centered 10 mm square to [-4.8, 4.8]^2, got ({min_x}, {min_y}, {max_x}, {max_y})"
    );
}

fn fixed_zero_angle_config(inset_mm: f64) -> ConfigView {
    config_with_overrides(&[
        ("ironing_type", ConfigValue::String("topmost".to_string())),
        ("ironing_angle_fixed", ConfigValue::Bool(true)),
        ("ironing_angle", ConfigValue::Float(0.0)),
        ("ironing_inset", ConfigValue::Float(inset_mm)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
    ])
}

#[test]
fn ironing_covers_wall_footprint_to_outer_contour_minus_inset() {
    // The post-partition `top_solid_fill` is wall-clipped to 18.4 mm
    // (±9.2 mm), while the full outer contour is 20 mm (±10 mm). Ironing must
    // follow the outer contour, not the wall-clipped fill: ±9.8 mm for the
    // default 0.2 mm inset and ±9.0 mm for a 1.0 mm configured inset.
    let outer = square_polygon(0.0, 0.0, 20.0);
    let wall_clipped = square_polygon(0.0, 0.0, 18.4);
    let make_region = || {
        let mut region = region_with(Some(0), None, vec![wall_clipped.clone()]);
        region.set_polygons(vec![outer.clone()]);
        region.set_top_surface_polygons(vec![outer.clone()]);
        region
    };

    let out_zero = run_with(&fixed_zero_angle_config(0.0), &[make_region()]);
    assert_all_paths_ironing(out_zero.ironing_paths());
    let (min_x, min_y, max_x, max_y) = point_bounds(out_zero.ironing_paths());
    let tol = 0.11_f32;
    assert!(
        (min_x + 9.8).abs() <= tol
            && (min_y + 9.8).abs() <= tol
            && (max_x - 9.8).abs() <= tol
            && (max_y - 9.8).abs() <= tol,
        "zero inset must reach the outer-contour offset [-9.8, 9.8]^2, \
         got ({min_x}, {min_y}, {max_x}, {max_y})"
    );
    assert!(
        min_x < -9.2 - 0.3 && max_x > 9.2 + 0.3,
        "ironing must extend over the wall footprint beyond the ±9.2 mm \
         wall-clipped fill, got ({min_x}, {max_x})"
    );

    let out_one = run_with(&fixed_zero_angle_config(1.0), &[make_region()]);
    assert_all_paths_ironing(out_one.ironing_paths());
    let (one_min_x, one_min_y, one_max_x, one_max_y) = point_bounds(out_one.ironing_paths());
    assert!(
        (one_min_x + 9.0).abs() <= tol
            && (one_min_y + 9.0).abs() <= tol
            && (one_max_x - 9.0).abs() <= tol
            && (one_max_y - 9.0).abs() <= tol,
        "1.0 mm inset must shrink the 20 mm outer contour to [-9.0, 9.0]^2, \
         got ({one_min_x}, {one_min_y}, {one_max_x}, {one_max_y})"
    );
    assert!(
        (max_x - one_max_x) > 0.6 && (min_x - one_min_x) < -0.6,
        "1.0 mm inset must move each edge ~0.8 mm inward relative to the \
         zero-inset effective 0.2 mm inset: zero=({min_x}, {max_x}), \
         one=({one_min_x}, {one_max_x})"
    );
}

fn square_with_square_hole(outer_side: f32, hole_side: f32) -> ExPolygon {
    let outer = square_polygon(0.0, 0.0, outer_side);
    let hole = square_polygon(0.0, 0.0, hole_side);
    let mut hole_points = hole.contour.points;
    // Interior holes carry clockwise winding in the IR.
    hole_points.reverse();
    ExPolygon {
        contour: outer.contour,
        holes: vec![Polygon {
            points: hole_points,
        }],
    }
}

#[test]
fn stepped_deck_excludes_area_under_upper_tower_for_top_and_topmost() {
    let outer = square_polygon(0.0, 0.0, 20.0);
    let exposed_deck = square_with_square_hole(20.0, 6.0);
    let wall_clipped_exposed = square_with_square_hole(18.4, 6.0);
    let make_region = || {
        let mut region = region_with(Some(0), None, vec![wall_clipped_exposed.clone()]);
        region.set_polygons(vec![outer.clone()]);
        region.set_top_surface_polygons(vec![exposed_deck.clone()]);
        region
    };

    for mode in ["top", "topmost"] {
        let cfg = config_with_overrides(&[
            ("ironing_type", ConfigValue::String(mode.to_string())),
            ("ironing_angle_fixed", ConfigValue::Bool(true)),
            ("ironing_angle", ConfigValue::Float(0.0)),
            ("ironing_inset", ConfigValue::Float(0.0)),
            ("ironing_spacing", ConfigValue::Float(0.2)),
        ]);
        let output = run_with(&cfg, &[make_region()]);
        assert_all_paths_ironing(output.ironing_paths());
        let mut saw_over_wall = false;
        let mut saw_deck = false;
        for path in output.ironing_paths() {
            for point in &path.points {
                assert!(
                    !(point.x.abs() < 3.0 - 1.0e-3 && point.y.abs() < 3.0 - 1.0e-3),
                    "mode {mode}: point ({}, {}) lies under the upper tower",
                    point.x,
                    point.y
                );
                if point.x.abs() > 9.2 + 0.3 || point.y.abs() > 9.2 + 0.3 {
                    saw_over_wall = true;
                }
                if point.x.abs() > 3.2 || point.y.abs() > 3.2 {
                    saw_deck = true;
                }
            }
        }
        assert!(saw_deck, "mode {mode}: exposed deck must still be ironed");
        assert!(
            saw_over_wall,
            "mode {mode}: ironing must reach over the deck's wall footprint \
             beyond the ±9.2 mm wall-clipped fill"
        );
    }
}

#[test]
fn covered_top_shell_layer_emits_no_ironing_for_top_and_topmost() {
    let outer = square_polygon(0.0, 0.0, 10.0);
    let inner = square_polygon(0.0, 0.0, 8.0);
    for mode in ["top", "topmost"] {
        let mut region = region_with(Some(1), None, vec![inner.clone()]);
        region.set_polygons(vec![outer.clone()]);
        region.set_top_surface_polygons(Vec::new());
        let cfg = config_with_overrides(&[("ironing_type", ConfigValue::String(mode.to_string()))]);
        let output = run_with(&cfg, &[region]);
        assert!(
            output.ironing_paths().is_empty(),
            "mode {mode}: a covered top-shell layer (no exposed stTop surface) \
             must not be ironed"
        );
    }
}

#[test]
fn solid_mode_irons_full_width_exposed_faces_and_whole_solid_layer() {
    let outer = square_polygon(0.0, 0.0, 20.0);
    let wall_clipped = square_polygon(0.0, 0.0, 18.4);
    // Non-completely-solid layer: exposed top and bottom faces are ironed on
    // their full slice width (over the walls) while a sparse hole keeps the
    // region out of the `iron_completely` branch.
    let mut region = region_with(Some(0), Some(0), vec![wall_clipped.clone()]);
    region.set_bottom_surface_polygons(vec![outer.clone()]);
    region.set_bottom_solid_fill(vec![wall_clipped.clone()]);
    region.set_polygons(vec![outer.clone()]);
    region.set_top_surface_polygons(vec![outer.clone()]);
    region.set_sparse_infill_area(vec![square_polygon(0.0, 0.0, 2.0)]);
    let solid_cfg = config_with_overrides(&[
        ("ironing_type", ConfigValue::String("solid".to_string())),
        ("ironing_angle_fixed", ConfigValue::Bool(true)),
        ("ironing_angle", ConfigValue::Float(0.0)),
        ("ironing_inset", ConfigValue::Float(0.0)),
        ("ironing_spacing", ConfigValue::Float(0.2)),
    ]);
    let output = run_with(&solid_cfg, &[region]);
    assert_all_paths_ironing(output.ironing_paths());
    let (min_x, min_y, max_x, max_y) = point_bounds(output.ironing_paths());
    let tol = 0.21_f32;
    assert!(
        (min_x + 9.8).abs() <= tol
            && (min_y + 9.8).abs() <= tol
            && (max_x - 9.8).abs() <= tol
            && (max_y - 9.8).abs() <= tol,
        "solid mode must iron the full-width exposed faces over the walls \
         ([-9.8, 9.8]^2), got ({min_x}, {min_y}, {max_x}, {max_y})"
    );

    // Completely solid layer (no sparse/bridge hole): canonical `solid` irons
    // the whole slice footprint, not just the wall-clipped fill.
    let mut solid_layer = region_with(Some(1), None, vec![wall_clipped]);
    solid_layer.set_polygons(vec![outer.clone()]);
    solid_layer.set_top_surface_polygons(Vec::new());
    let output = run_with(&solid_cfg, &[solid_layer]);
    assert_all_paths_ironing(output.ironing_paths());
    let (min_x, min_y, max_x, max_y) = point_bounds(output.ironing_paths());
    assert!(
        (min_x + 9.8).abs() <= tol
            && (min_y + 9.8).abs() <= tol
            && (max_x - 9.8).abs() <= tol
            && (max_y - 9.8).abs() <= tol,
        "solid mode must iron the entire slice footprint on a completely solid \
         layer ([-9.8, 9.8]^2), got ({min_x}, {min_y}, {max_x}, {max_y})"
    );
}

#[test]
fn legacy_ironing_enabled_is_not_a_top_mode() {
    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_angle", ConfigValue::Float(0.0)),
        ("ironing_angle_fixed", ConfigValue::Bool(false)),
        ("ironing_inset", ConfigValue::Float(0.0)),
        ("infill_direction", ConfigValue::Float(45.0)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
    let module = TopSurfaceIroning::from_config(&cfg)
        .expect("a view without ironing_type must default to no ironing");
    assert!(
        !module.enabled(),
        "legacy ironing_enabled must not enable the canonical top module"
    );
    let region = region_with(Some(0), None, vec![square_polygon(0.0, 0.0, 10.0)]);
    let mut output = InfillOutputBuilder::new();
    module
        .run_infill(0, &[region], &empty_paint_view(), &mut output, &cfg)
        .expect("run_infill with canonical default mode");
    assert!(
        output.ironing_paths().is_empty(),
        "legacy ironing_enabled=true must emit no ironing path"
    );
}
