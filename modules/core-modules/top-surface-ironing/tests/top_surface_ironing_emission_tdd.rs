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

fn default_config() -> ConfigView {
    config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ])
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
fn absent_ironing_enabled_is_a_config_defect_not_a_default() {
    // Packet-06 fail-closed contract: `ironing_enabled` is a declared key
    // (top-surface-ironing.toml, default false), so a bound view always
    // carries it — the host seeds the registry default at resolution
    // (`seed_registry_defaults`). A view that omits it is a host-side
    // contract violation, not a "default to off" case: the module must
    // abort rather than silently pick a value. (The old absent-key
    // fallback is gone; a missing key can no longer select OFF.)
    let cfg = config_with(&[
        // deliberately NO ironing_enabled key
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
    let err = TopSurfaceIroning::from_config(&cfg)
        .expect_err("a view omitting declared key ironing_enabled must fail closed");
    assert!(
        err.to_string().contains("ironing_enabled"),
        "the failure must name the missing key, got: {err}"
    );
}

#[test]
fn disabled_config_emits_no_ironing() {
    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(false)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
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
    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(0.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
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
    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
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
    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("concentric".to_string()),
        ),
    ]);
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

    let cfg = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(20.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(1.0)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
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

    let config = config_with(&[
        ("ironing_enabled", ConfigValue::Bool(true)),
        ("ironing_speed", ConfigValue::Float(30.0)),
        ("ironing_flow", ConfigValue::Float(10.0)),
        ("ironing_spacing", ConfigValue::Float(0.1)),
        (
            "ironing_pattern",
            ConfigValue::String("rectilinear".to_string()),
        ),
    ]);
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
