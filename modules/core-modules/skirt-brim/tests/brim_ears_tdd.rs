#![allow(missing_docs)]

use std::collections::HashMap;

use skirt_brim::SkirtBrim;
use slicer_ir::{
    point_in_polygon_winding, ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole,
    Point2, Point3WithWidth, Polygon, PrintEntity, RegionKey,
};
use slicer_sdk::host::OffsetJoinType;
use slicer_sdk::test_prelude::{print_entity, LayerCollectionFixtureBuilder};
use slicer_sdk::traits::{FinalizationModule, FinalizationOutputBuilder, LayerCollectionView};

const LINE_WIDTH: f32 = 0.4;
const WALL_WIDTH: f32 = 0.4;
const Z: f32 = 0.2;
/// Arc tolerance the module uses for brim offsets (`SCALED_RESOLUTION` in
/// canonical `Brim.cpp`), repeated here as the independent oracle's input.
const ARC_TOLERANCE_MM: f32 = 0.0125;

fn base_config(brim_type: &str) -> HashMap<String, ConfigValue> {
    HashMap::from([
        ("skirt_brim_enabled".to_string(), ConfigValue::Bool(true)),
        ("skirt_loops".to_string(), ConfigValue::Int(0)),
        ("skirt_distance".to_string(), ConfigValue::Float(3.0)),
        ("skirt_height".to_string(), ConfigValue::Int(1)),
        ("brim_width".to_string(), ConfigValue::Float(5.0)),
        ("brim_object_gap".to_string(), ConfigValue::Float(0.0)),
        (
            "brim_type".to_string(),
            ConfigValue::String(brim_type.to_string()),
        ),
        ("brim_ears_max_angle".to_string(), ConfigValue::Float(125.0)),
        (
            "brim_ears_detection_length".to_string(),
            ConfigValue::Float(1.0),
        ),
        ("min_skirt_length".to_string(), ConfigValue::Float(0.0)),
        (
            "line_width".to_string(),
            ConfigValue::Float(f64::from(LINE_WIDTH)),
        ),
    ])
}

fn config_with(brim_type: &str, overrides: &[(&str, ConfigValue)]) -> ConfigView {
    let mut fields = base_config(brim_type);
    for (key, value) in overrides {
        fields.insert((*key).to_string(), value.clone());
    }
    ConfigView::from_map(fields)
}

fn region_key(object_id: &str) -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: object_id.to_string(),
        region_id: 1,
        variant_chain: Vec::new(),
    }
}

fn wall_loop(object_id: &str, points: &[(f32, f32)]) -> PrintEntity {
    let mut path_points: Vec<Point3WithWidth> = points
        .iter()
        .map(|&(x, y)| Point3WithWidth {
            x,
            y,
            z: Z,
            width: WALL_WIDTH,
            flow_factor: 1.0,
            ..Default::default()
        })
        .collect();
    assert!(
        path_points.len() >= 3,
        "outer-wall fixture loop needs at least three vertices"
    );
    let first = path_points[0];
    let last = *path_points.last().expect("non-empty loop");
    if (first.x - last.x).abs() > 1e-6 || (first.y - last.y).abs() > 1e-6 {
        path_points.push(first);
    }
    print_entity(
        1,
        ExtrusionRole::OuterWall,
        path_points,
        region_key(object_id),
        0,
    )
}

fn slice_object(
    brim_type: &str,
    overrides: &[(&str, ConfigValue)],
    entities: Vec<PrintEntity>,
) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    let cfg = config_with(brim_type, overrides);
    let sb = SkirtBrim::from_config(&cfg).expect("brim ears fixture config must be valid");
    let layer = entities
        .into_iter()
        .fold(
            LayerCollectionFixtureBuilder::new()
                .global_layer_index(0)
                .z(Z),
            |builder, entity| builder.add_entity(entity),
        )
        .build();
    let layers = vec![layer];
    let views: Vec<_> = layers.into_iter().map(LayerCollectionView::new).collect();
    let mut output = FinalizationOutputBuilder::new();
    sb.run_finalization(&views, &mut output, &cfg)
        .expect("run_finalization must succeed");
    output.entity_pushes().to_vec()
}

fn slice_contour(
    brim_type: &str,
    overrides: &[(&str, ConfigValue)],
    contour: &[(f32, f32)],
) -> Vec<(u32, ExtrusionPath3D, RegionKey)> {
    slice_object(brim_type, overrides, vec![wall_loop("obj", contour)])
}

fn brim_points(pushes: &[(u32, ExtrusionPath3D, RegionKey)]) -> Vec<(f32, f32)> {
    pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .flat_map(|(_, path, _)| path.points.iter().map(|p| (p.x, p.y)))
        .collect()
}

fn brim_path_length(pushes: &[(u32, ExtrusionPath3D, RegionKey)]) -> f32 {
    pushes
        .iter()
        .filter(|(_, path, _)| path.role == ExtrusionRole::Brim)
        .map(|(_, path, _)| {
            path.points
                .windows(2)
                .map(|pair| {
                    let dx = pair[1].x - pair[0].x;
                    let dy = pair[1].y - pair[0].y;
                    (dx * dx + dy * dy).sqrt()
                })
                .sum::<f32>()
        })
        .sum()
}

fn nearest_distance(points: &[(f32, f32)], target: (f32, f32)) -> f32 {
    points
        .iter()
        .map(|&(x, y)| ((x - target.0).powi(2) + (y - target.1).powi(2)).sqrt())
        .fold(f32::INFINITY, f32::min)
}

/// A point within one millimetre of `corner` is an ear anchored at that
/// corner: ear anchors sit on the deposited outline (at most ~0.3 mm from a
/// wall-centreline vertex) and the innermost emitted loop is one half-spacing
/// (~0.2 mm) outside the island.
fn has_ear_at(points: &[(f32, f32)], corner: (f32, f32)) -> bool {
    nearest_distance(points, corner) <= 1.0
}

fn plus_shape() -> Vec<(f32, f32)> {
    vec![
        (10.0, 0.0),
        (20.0, 0.0),
        (20.0, 10.0),
        (30.0, 10.0),
        (30.0, 20.0),
        (20.0, 20.0),
        (20.0, 30.0),
        (10.0, 30.0),
        (10.0, 20.0),
        (0.0, 20.0),
        (0.0, 10.0),
        (10.0, 10.0),
    ]
}

/// The eight convex corners of [`plus_shape`] shifted outward by half the
/// outer-wall width (`0.2 mm`), i.e. the deposited outline's convex corners.
const PLUS_DEPOSITED_CONVEX_CORNERS: &[(f32, f32)] = &[
    (9.8, -0.2),
    (20.2, -0.2),
    (30.2, 9.8),
    (30.2, 20.2),
    (20.2, 30.2),
    (9.8, 30.2),
    (-0.2, 20.2),
    (-0.2, 9.8),
];

/// AC-1: `brim_ears` emits ear polygons only around the convex corners of a
/// plus/cross shape. Total brim length is strictly below the same object's
/// `outer_only` band, at least one (in fact every) convex corner has brim
/// within one `line_width`, and every emitted point stays in a convex
/// corner's neighbourhood (none along the concave armpits or straight runs).
#[test]
fn brim_ears_emits_only_at_convex_corners() {
    let plus = plus_shape();
    let outer = slice_contour("outer_only", &[], &plus);
    let ears = slice_contour("brim_ears", &[], &plus);

    let outer_len = brim_path_length(&outer);
    let ears_len = brim_path_length(&ears);
    assert!(
        outer_len > 0.0,
        "control: outer_only must emit a positive-length brim band"
    );
    assert!(ears_len > 0.0, "brim_ears must emit ear geometry");
    assert!(
        ears_len < outer_len,
        "brim_ears total length {ears_len} must be strictly less than outer_only {outer_len}"
    );

    let points = brim_points(&ears);
    for &corner in PLUS_DEPOSITED_CONVEX_CORNERS {
        let nearest = nearest_distance(&points, corner);
        assert!(
            nearest <= LINE_WIDTH,
            "convex corner {corner:?} has no ear within one line_width ({LINE_WIDTH} mm): nearest brim point {nearest} mm away"
        );
    }
    // Every emitted point lies within one ear radius (`size_ear` = quantised
    // width 4.8 - spacing 0.4 = 4.4 mm) plus the half-wall anchor compensation
    // (~0.29 mm) of a convex corner. Concave corners are >= 10 mm from every
    // convex corner, so this excludes ears along the concave armpits and the
    // straight edges between corners.
    let neighbourhood = 5.0; // brim_width
    let mut checked_points = 0usize;
    for &point in &points {
        let nearest = PLUS_DEPOSITED_CONVEX_CORNERS
            .iter()
            .map(|&corner| ((point.0 - corner.0).powi(2) + (point.1 - corner.1).powi(2)).sqrt())
            .fold(f32::INFINITY, f32::min);
        assert!(
            nearest <= neighbourhood,
            "brim_ears emitted point {point:?} {nearest} mm from the nearest convex corner (limit {neighbourhood})"
        );
        checked_points += 1;
    }
    assert!(checked_points > 0, "ear point population must be non-empty");
}

/// A convex hexagon with interior angles 90, 90, 110, 120, 150 and 160
/// degrees. Under canonical `make_brim_ears_auto` (`Polygon::convex_points`,
/// a corner qualifies when its turning angle exceeds `180 - max_angle`):
/// - at `brim_ears_max_angle = 100` (threshold 80 deg) only the two 90-degree
///   corners qualify (turns 90 > 80; 110/120 have turns 70/60);
/// - at the canonical default `125` (threshold 55 deg) the 90, 110 and
///   120-degree corners qualify;
/// - the 150 and 160-degree corners (turns 30 and 20) qualify at neither.
///
/// AC-2 stated a 150-degree corner would qualify at the default 125; under
/// canonical's angle convention its turning angle is 180 - 150 = 30 degrees,
/// below the 55-degree threshold, so the fixture uses 110/120-degree corners
/// that actually straddle the 100/125 thresholds and keeps a literal
/// 150-degree corner as an excluded control (recorded as a packet deviation).
#[test]
fn max_angle_selects_which_corners_become_ears() {
    let contour = vec![
        (10.0, 0.0),
        (40.0, 0.0),
        (40.0, 36.5359),
        (34.0, 40.0),
        (0.0, 40.0),
        (0.0, 3.6397),
    ];
    let corner_90_a = (40.0, 0.0);
    let corner_90_b = (0.0, 40.0);
    let corner_110 = (0.0, 3.6397);
    let corner_120 = (40.0, 36.5359);
    let corner_150 = (34.0, 40.0);
    let corner_160 = (10.0, 0.0);

    let at_100 = slice_contour(
        "brim_ears",
        &[("brim_ears_max_angle", ConfigValue::Float(100.0))],
        &contour,
    );
    let at_125 = slice_contour(
        "brim_ears",
        &[("brim_ears_max_angle", ConfigValue::Float(125.0))],
        &contour,
    );
    let pts_100 = brim_points(&at_100);
    let pts_125 = brim_points(&at_125);
    assert!(
        !pts_100.is_empty(),
        "max_angle 100 must still emit ear brim"
    );
    assert!(!pts_125.is_empty(), "max_angle 125 must emit ear brim");

    // At 100 degrees only the 90-degree corners qualify.
    for &corner in &[corner_90_a, corner_90_b] {
        assert!(
            has_ear_at(&pts_100, corner),
            "90-degree corner {corner:?} must produce an ear at max_angle 100"
        );
    }
    for &corner in &[corner_110, corner_120, corner_150, corner_160] {
        assert!(
            !has_ear_at(&pts_100, corner),
            "corner {corner:?} must not produce an ear at max_angle 100 (turn below 80 deg)"
        );
    }

    // At the canonical default 125 the 110- and 120-degree corners join the
    // 90-degree corners; the 150- and 160-degree corners stay excluded.
    for &corner in &[corner_90_a, corner_90_b, corner_110, corner_120] {
        assert!(
            has_ear_at(&pts_125, corner),
            "corner {corner:?} must produce an ear at max_angle 125"
        );
    }
    for &corner in &[corner_150, corner_160] {
        assert!(
            !has_ear_at(&pts_125, corner),
            "corner {corner:?} must not produce an ear at max_angle 125 (turn below 55 deg)"
        );
    }

    let anchors_100 = [corner_90_a, corner_90_b]
        .iter()
        .filter(|&&corner| has_ear_at(&pts_100, corner))
        .count();
    let anchors_125 = [corner_90_a, corner_90_b, corner_110, corner_120]
        .iter()
        .filter(|&&corner| has_ear_at(&pts_125, corner))
        .count();
    assert_eq!(anchors_100, 2);
    assert_eq!(anchors_125, 4);
    assert!(
        at_125.len() > at_100.len(),
        "raising brim_ears_max_angle from 100 to 125 must emit more ear entities ({} vs {})",
        at_125.len(),
        at_100.len()
    );
}

/// Rectangle whose top straight edge carries a shallow 0.8 mm sawtooth of
/// 2 mm pitch. Each sawtooth peak is a ~103-degree interior corner (77-degree
/// turn, a convex ear anchor at the default 125-degree threshold), but its
/// deviation from the straight edge is only 0.8 mm.
fn noisy_contour() -> (Vec<(f32, f32)>, Vec<(f32, f32)>) {
    let mut contour = vec![(10.0, 10.0), (50.0, 10.0), (50.0, 30.0), (42.0, 30.0)];
    let mut peaks = Vec::new();
    for step in 0..11 {
        let px = 40.0 - 2.0 * (step as f32);
        contour.push((px + 1.0, 29.2)); // valley, 0.8 mm below the edge
        contour.push((px, 30.0)); // peak, 77.3-degree left turn
        peaks.push((px, 30.0));
    }
    contour.push((19.0, 29.2));
    contour.push((18.0, 30.0));
    contour.push((10.0, 30.0));
    (contour, peaks)
}

/// AC-3: `brim_ears_detection_length` decimates the contour before detection.
/// At 3.0 mm the 0.8 mm sawtooth collapses to the straight edge and no ear
/// anchor remains along it; at 0.0 (decimation disabled) every raw sawtooth
/// peak becomes an ear anchor.
#[test]
fn detection_length_decimates_noise_before_detection() {
    let (contour, peaks) = noisy_contour();
    let decimated = slice_contour(
        "brim_ears",
        &[("brim_ears_detection_length", ConfigValue::Float(3.0))],
        &contour,
    );
    let raw = slice_contour(
        "brim_ears",
        &[("brim_ears_detection_length", ConfigValue::Float(0.0))],
        &contour,
    );
    let decimated_points = brim_points(&decimated);
    let raw_points = brim_points(&raw);
    assert!(
        !decimated_points.is_empty(),
        "the four rectangle corners must still produce ears after decimation"
    );
    assert!(
        !raw_points.is_empty(),
        "raw-contour detection must emit brim for the sawtooth and corners"
    );

    let decimated_peak_ears = peaks
        .iter()
        .filter(|&&peak| has_ear_at(&decimated_points, peak))
        .count();
    let raw_peak_ears = peaks
        .iter()
        .filter(|&&peak| has_ear_at(&raw_points, peak))
        .count();
    assert_eq!(
        decimated_peak_ears, 0,
        "detection_length 3.0 must decimate the 0.8 mm sawtooth away, leaving no peak ear"
    );
    assert_eq!(
        raw_peak_ears,
        peaks.len(),
        "detection_length 0.0 must detect an ear at every raw sawtooth peak"
    );
    assert_ne!(
        decimated_peak_ears, raw_peak_ears,
        "the emitted ear counts must differ between decimated and raw runs"
    );
}

/// AC-4: `brim_ears_detection_length = 0.0` disables decimation entirely. The
/// ear set equals the raw-contour anchor set (four corners plus all eleven
/// sawtooth peaks), whereas the canonical default 1.0 decimates the same
/// 0.8 mm sawtooth away.
#[test]
fn zero_detection_length_disables_decimation() {
    let (contour, peaks) = noisy_contour();
    let raw = slice_contour(
        "brim_ears",
        &[("brim_ears_detection_length", ConfigValue::Float(0.0))],
        &contour,
    );
    let default_decimated = slice_contour("brim_ears", &[], &contour);
    let raw_points = brim_points(&raw);
    let default_points = brim_points(&default_decimated);

    let rectangle_corners = [(50.0, 10.0), (50.0, 30.0), (10.0, 10.0), (10.0, 30.0)];
    for &corner in &rectangle_corners {
        assert!(
            has_ear_at(&raw_points, corner),
            "raw ear set must include rectangle corner {corner:?}"
        );
    }
    for &peak in &peaks {
        assert!(
            has_ear_at(&raw_points, peak),
            "raw ear set must include sawtooth peak {peak:?}"
        );
    }
    assert_eq!(
        peaks
            .iter()
            .filter(|&&peak| has_ear_at(&raw_points, peak))
            .count(),
        peaks.len(),
        "every raw sawtooth peak is an anchor on the undecimated contour"
    );
    assert_eq!(
        peaks
            .iter()
            .filter(|&&peak| has_ear_at(&default_points, peak))
            .count(),
        0,
        "the default detection length 1.0 decimates the 0.8 mm sawtooth away"
    );
    assert!(
        raw_points.len() > default_points.len(),
        "disabling decimation must expose the raw-contour ears ({} points vs decimated {})",
        raw_points.len(),
        default_points.len()
    );
}

/// AC-5: each ear is the ear polygon minus the gap-offset object island. With
/// no emitted ear point inside the independently computed island, the ear is
/// an annulus outside the part rather than a disc overlapping it — checked at
/// the default gap 0 and at gap 1.0.
#[test]
fn ear_geometry_excludes_the_object_island() {
    let square_centerline = vec![(15.0, 15.0), (25.0, 15.0), (25.0, 25.0), (15.0, 25.0)];

    for gap in [0.0_f32, 1.0] {
        let pushes = slice_contour(
            "brim_ears",
            &[("brim_object_gap", ConfigValue::Float(f64::from(gap)))],
            &square_centerline,
        );
        let points = brim_points(&pushes);
        assert!(
            !points.is_empty(),
            "gap {gap}: the four square corners must emit ears"
        );

        // Independent island oracle: deposited outline = wall centerline
        // offset outward by half the wall width (0.2 mm, miter); gap-offset
        // island = that outline offset outward by brim_object_gap (round).
        let centerline = [ExPolygon {
            contour: Polygon {
                points: square_centerline
                    .iter()
                    .map(|&(x, y)| Point2::from_mm(x, y))
                    .collect(),
            },
            holes: Vec::new(),
        }];
        let deposited = slicer_sdk::host::offset_polygons(
            &centerline,
            0.5 * WALL_WIDTH,
            OffsetJoinType::Miter,
            ARC_TOLERANCE_MM,
        );
        let island = slicer_sdk::host::offset_polygons(
            &deposited,
            gap,
            OffsetJoinType::Round,
            ARC_TOLERANCE_MM,
        );
        assert!(
            !island.is_empty(),
            "gap {gap}: oracle island must be non-empty"
        );

        let mut checked = 0usize;
        for &(x, y) in &points {
            for poly in &island {
                assert!(
                    !point_in_polygon_winding(poly, f64::from(x), f64::from(y), 0.0),
                    "gap {gap}: emitted ear point ({x}, {y}) lies inside the gap-offset object island"
                );
            }
            checked += 1;
        }
        assert!(
            checked > 0,
            "gap {gap}: emitted point population is non-empty"
        );
    }
}

/// AC-N1: a four-point contour with a tolerance large enough to decimate it
/// below four points keeps the original contour (canonical's guard) instead
/// of degenerating; all four corners still produce ears.
#[test]
fn decimation_is_skipped_below_four_points() {
    let square = vec![(15.0, 15.0), (25.0, 15.0), (25.0, 25.0), (15.0, 25.0)];
    let pushes = slice_contour(
        "brim_ears",
        &[("brim_ears_detection_length", ConfigValue::Float(100.0))],
        &square,
    );
    let points = brim_points(&pushes);
    assert!(!points.is_empty(), "a 4-point contour must keep its ears");
    for &corner in &square {
        assert!(
            has_ear_at(&points, corner),
            "corner {corner:?} must produce an ear when decimation is skipped below four points"
        );
    }
}

/// AC-N3: `brim_type = "painted"` stays rejected by name (missing
/// point-valued paint carrier) while `brim_ears` is accepted.
#[test]
fn painted_remains_rejected() {
    let ears = SkirtBrim::from_config(&config_with("brim_ears", &[]))
        .expect("brim_ears must be accepted as a shipped brim_type");
    assert_eq!(ears.brim_type(), "brim_ears");

    let painted_cfg = config_with("painted", &[]);
    let error = match SkirtBrim::from_config(&painted_cfg) {
        Ok(_) => panic!("brim_type = painted must remain rejected"),
        Err(error) => error,
    };
    assert!(error.fatal, "painted rejection must be fatal");
    assert!(
        error.message.contains("painted"),
        "error must name the rejected value: {}",
        error.message
    );
    assert!(
        error.message.contains("paint carrier"),
        "error must name the missing point-valued paint carrier: {}",
        error.message
    );
}

/// Inner ears use the concave points of reversed (CCW) hole contours.
/// An L-shaped hole has one concave vertex in its reversed cavity polygon;
/// `brim_ears` must place an inner ear there, while `outer_only` emits no
/// brim inside the hole.
#[test]
fn inner_ears_anchor_on_concave_hole_corner() {
    let outer = vec![(0.0, 0.0), (40.0, 0.0), (40.0, 40.0), (0.0, 40.0)];
    // L-shaped cavity, listed CW as an ExPolygon hole loop.
    let hole_cw = vec![
        (10.0, 10.0),
        (10.0, 30.0),
        (20.0, 30.0),
        (20.0, 20.0),
        (30.0, 20.0),
        (30.0, 10.0),
    ];
    let entities = vec![wall_loop("holed", &outer), wall_loop("holed", &hole_cw)];

    let ears = slice_object("brim_ears", &[], entities.clone());
    let outer_only = slice_object("outer_only", &[], entities);
    let ear_points = brim_points(&ears);
    let outer_points = brim_points(&outer_only);
    assert!(
        !ear_points.is_empty(),
        "brim_ears must emit outer and inner ears"
    );
    assert!(!outer_points.is_empty(), "control: outer_only emits brim");

    let inside_hole = |&(x, y): &(f32, f32)| x > 10.5 && x < 29.5 && y > 10.5 && y < 29.5;
    let outer_inside = outer_points.iter().filter(|p| inside_hole(p)).count();
    assert_eq!(
        outer_inside, 0,
        "outer_only must emit no brim inside the hole"
    );
    let ear_inside = ear_points.iter().filter(|p| inside_hole(p)).count();
    assert!(
        ear_inside > 0,
        "brim_ears must emit an inner ear inside the L-shaped hole"
    );
    // The single concave vertex of the reversed L cavity sits near (20, 20).
    let nearest_reflex = nearest_distance(&ear_points, (20.0, 20.0));
    assert!(
        nearest_reflex <= 2.0,
        "inner ear must anchor on the hole's concave (reflex) corner; nearest brim point to (20, 20) is {nearest_reflex} mm"
    );
}
