//! Packet `orca-feature-gaps_50_polyhole-slice-prepass` kernel tests.
//!
//! Ungated (no `host-algos` feature required) so the bare
//! `cargo test -p slicer-core --test algo_polyhole_tdd` run proves the kernel
//! compiles for wasm32 guests. Expectations are hand-derived from canonical
//! `create_polyholes` and `PrintObject::_transform_hole_to_polyholes`
//! (`PrintObject.cpp`).

use std::f64::consts::PI;

use slicer_core::algos::polyhole::{
    create_polyholes as create_polyholes_kernel, transform_holes_to_polyholes, PolyholeLayer,
    PolyholeParams, PolyholeRegion, PolyholeThreshold, PolyholeUpdate,
};
use slicer_ir::polygon_measure::signed_area_units2_i128;
use slicer_ir::{ExPolygon, Point2, Polygon, RegionKey, UNITS_PER_MM};

fn key(layer: u32, object: &str, region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: object.to_string(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x0, y0),
                Point2::from_mm(x1, y0),
                Point2::from_mm(x1, y1),
                Point2::from_mm(x0, y1),
            ],
        },
        holes: Vec::new(),
    }
}

fn point_mm(x_mm: f64, y_mm: f64) -> Point2 {
    Point2::from_mm(x_mm as f32, y_mm as f32)
}

/// Clockwise circular hole with optional alternating peak-to-peak radial
/// jitter in millimetres.
fn circle_hole(
    center_x_mm: f64,
    center_y_mm: f64,
    radius_mm: f64,
    points: usize,
    jitter_pp_mm: f64,
) -> Polygon {
    let mut ring = Vec::with_capacity(points);
    for index in 0..points {
        // Negative angle steps wind clockwise (hole orientation).
        let angle = -2.0 * PI * index as f64 / points as f64;
        let jitter = if jitter_pp_mm != 0.0 {
            if index % 2 == 0 {
                jitter_pp_mm / 2.0
            } else {
                -jitter_pp_mm / 2.0
            }
        } else {
            0.0
        };
        let radius = radius_mm + jitter;
        ring.push(point_mm(
            center_x_mm + radius * angle.cos(),
            center_y_mm + radius * angle.sin(),
        ));
    }
    Polygon { points: ring }
}

fn plate_with_hole(hole: Polygon) -> ExPolygon {
    ExPolygon {
        contour: rect(0.0, 0.0, 20.0, 20.0).contour,
        holes: vec![hole],
    }
}

fn circular_plate(radius_mm: f64, points: usize, jitter_pp_mm: f64) -> Vec<ExPolygon> {
    vec![plate_with_hole(circle_hole(
        10.0,
        10.0,
        radius_mm,
        points,
        jitter_pp_mm,
    ))]
}

fn enabled_params() -> PolyholeParams {
    PolyholeParams {
        enabled: true,
        twisted: false,
        ..PolyholeParams::default()
    }
}

fn region(layer: u32, polygons: Vec<ExPolygon>, params: PolyholeParams) -> PolyholeRegion {
    PolyholeRegion {
        key: key(layer, "obj", 0),
        polygons,
        uncompensated_polygons: None,
        params,
    }
}

fn layer(
    global_layer_index: u32,
    print_z_mm: f64,
    height_mm: f64,
    polygons: Vec<ExPolygon>,
    params: PolyholeParams,
) -> PolyholeLayer {
    PolyholeLayer {
        global_layer_index,
        print_z_mm,
        height_mm,
        regions: vec![region(global_layer_index, polygons, params)],
    }
}

fn stack(
    layer_count: u32,
    polygons_per_layer: Vec<Vec<ExPolygon>>,
    params: PolyholeParams,
) -> Vec<PolyholeLayer> {
    (0..layer_count)
        .map(|index| {
            layer(
                index,
                f64::from(index + 1) * 0.2,
                0.2,
                polygons_per_layer[index as usize].clone(),
                params.clone(),
            )
        })
        .collect()
}

fn hole_of(update: &PolyholeUpdate) -> &Polygon {
    assert_eq!(
        update.polygons.len(),
        1,
        "fixture plate must remain one polygon"
    );
    assert_eq!(
        update.polygons[0].holes.len(),
        1,
        "fixture must keep one hole"
    );
    &update.polygons[0].holes[0]
}

fn hole_points_clockwise(points: &[Point2]) -> bool {
    signed_area_units2_i128(points) < 0
}

/// AC-2: canonical `create_polyholes` formula on center (0, 0), radius 5.0 mm,
/// nozzle 0.4 mm.
#[test]
fn create_polyholes() {
    let center = Point2 { x: 0, y: 0 };
    let radius = 5.0 * UNITS_PER_MM;
    let nozzle = 0.4 * UNITS_PER_MM;

    let single = create_polyholes_kernel(center, radius, nozzle, false, 50);
    assert_eq!(single.len(), 1, "twisted=false must emit one polygon");
    let polygon = &single[0];
    assert_eq!(
        polygon.points.len(),
        20,
        "round(4 * 5.0 * 0.4 / 0.4) = 20 edges"
    );
    assert!(
        hole_points_clockwise(&polygon.points),
        "hole polygon must be clockwise"
    );
    let expected_radius = radius / (PI / 20.0).cos();
    for point in &polygon.points {
        let actual = ((point.x as f64).hypot(point.y as f64) - expected_radius).abs();
        assert!(
            actual <= 1.0,
            "vertex radius must be 5/cos(pi/20) mm within 1 unit, got {} vs {}",
            point.x as f64,
            expected_radius
        );
    }

    let twisted = create_polyholes_kernel(center, radius, nozzle, true, 50);
    assert_eq!(twisted.len(), 5, "twisted=true emits five polygons");
    assert!(
        twisted.iter().all(|entry| entry.points.len() == 20),
        "every twist slot carries 20 vertices"
    );
    assert!(
        twisted
            .iter()
            .all(|entry| hole_points_clockwise(&entry.points)),
        "every twist slot is clockwise"
    );

    // Canonical slot map: i_poly -> slot is [0, 3, 1, 4, 2], so slot k holds
    // i_poly = [0, 2, 4, 1, 3]. The rotation is 2*pi/(20*5).
    let rotation = 2.0 * PI / (20.0 * 5.0);
    let step = 2.0 * PI / 20.0;
    let slot_i_poly = [0usize, 2, 4, 1, 3];
    for (slot, polygon) in twisted.iter().enumerate() {
        let first = polygon.points[0];
        let angle = (first.y as f64).atan2(first.x as f64);
        let expected = rotation * slot_i_poly[slot] as f64;
        let mut delta = (angle - expected).rem_euclid(step);
        if delta > step / 2.0 {
            delta = step - delta;
        }
        assert!(
            delta < 1.0e-4,
            "slot {slot} must carry i_poly {} (rotation offset {expected}), angular delta {delta}",
            slot_i_poly[slot]
        );
    }
}

/// AC-3: disabled default emits zero updates across a 3-layer circular-hole
/// fixture and leaves the input polygons unchanged.
#[test]
fn disabled_is_identity() {
    let layers = stack(
        3,
        vec![circular_plate(3.0, 32, 0.0); 3],
        PolyholeParams::default(),
    );
    let baseline = layers.clone();
    let updates = transform_holes_to_polyholes(&layers);
    assert!(
        updates.is_empty(),
        "hole_to_polyhole=false must emit zero updates, got {updates:?}"
    );
    assert_eq!(layers, baseline, "disabled kernel must not mutate inputs");
}

/// AC-4 (contiguous replacement): a 3-layer 3 mm-radius circular hole replaces
/// all three holes while outer contours stay untouched.
#[test]
fn contiguous_three_layer_replaces_holes_and_preserves_outer_contours() {
    let original = circular_plate(3.0, 32, 0.0);
    let layers = stack(3, vec![original.clone(); 3], enabled_params());
    let updates = transform_holes_to_polyholes(&layers);
    assert_eq!(updates.len(), 3, "all three layers must be rewritten");
    for (index, update) in updates.iter().enumerate() {
        assert_eq!(update.key.global_layer_index, index as u32);
        let polygon = &update.polygons[0];
        assert_eq!(
            polygon.contour, original[0].contour,
            "outer contour must stay untouched"
        );
        let hole = hole_of(update);
        assert_ne!(
            hole.points, original[0].holes[0].points,
            "layer {index} hole must be replaced by a polyhole"
        );
        assert_eq!(
            hole.points.len(),
            12,
            "3 mm radius / 0.4 mm nozzle gives round(4*3) = 12 edges"
        );
        assert!(
            hole_points_clockwise(&hole.points),
            "replacement polyhole must stay clockwise"
        );
        assert!(
            update.uncompensated_polygons.is_none(),
            "no uncompensated footprint present -> none emitted"
        );
    }
}

/// AC-4 (threshold): 0.05 mm peak-to-peak jitter is rejected at 0.01 mm and
/// accepted at 0.5 mm; percent thresholds resolve against the mean radius.
#[test]
fn threshold_jitter_acceptance() {
    let jittered = vec![circular_plate(3.0, 32, 0.05); 2];

    let strict = PolyholeParams {
        enabled: true,
        threshold: PolyholeThreshold {
            value: 0.01,
            is_percent: false,
        },
        twisted: false,
        ..PolyholeParams::default()
    };
    let rejected = transform_holes_to_polyholes(&stack(2, jittered.clone(), strict));
    assert!(
        rejected.is_empty(),
        "0.05 mm jitter must be rejected at 0.01 mm threshold, got {rejected:?}"
    );

    let loose = PolyholeParams {
        enabled: true,
        threshold: PolyholeThreshold {
            value: 0.5,
            is_percent: false,
        },
        twisted: false,
        ..PolyholeParams::default()
    };
    let accepted = transform_holes_to_polyholes(&stack(2, jittered.clone(), loose));
    assert_eq!(
        accepted.len(),
        2,
        "0.05 mm jitter must be accepted at 0.5 mm threshold"
    );

    // Percent resolution against mean radius ~3 mm: 2% = 0.06 mm accepts;
    // 0.1% = 0.003 mm clamps to SCALED_EPSILON = 1 unit and rejects.
    let percent_accept = PolyholeParams {
        enabled: true,
        threshold: PolyholeThreshold {
            value: 2.0,
            is_percent: true,
        },
        twisted: false,
        ..PolyholeParams::default()
    };
    assert_eq!(
        transform_holes_to_polyholes(&stack(2, jittered.clone(), percent_accept)).len(),
        2,
        "2% of mean radius (~0.06 mm) must accept the 0.05 mm jitter"
    );
    let percent_reject = PolyholeParams {
        enabled: true,
        threshold: PolyholeThreshold {
            value: 0.1,
            is_percent: true,
        },
        twisted: false,
        ..PolyholeParams::default()
    };
    assert!(
        transform_holes_to_polyholes(&stack(2, jittered, percent_reject)).is_empty(),
        "0.1% of mean radius (~0.003 mm) must reject the 0.05 mm jitter"
    );
}

/// AC-4 (twist): `twisted = false` reuses one rotation; `twisted = true`
/// rotates by `layer_index % 5` (layer 5 repeats layer 0).
#[test]
fn twisted_varies_polyhole_by_layer_index_mod_five() {
    let plates = vec![circular_plate(3.0, 32, 0.0); 6];
    let untwisted = transform_holes_to_polyholes(&stack(6, plates.clone(), enabled_params()));
    assert_eq!(untwisted.len(), 6);
    let baseline_hole = hole_of(&untwisted[0]).points.clone();
    for update in &untwisted[1..] {
        assert_eq!(
            hole_of(update).points,
            baseline_hole,
            "twisted=false must reuse a single rotation on every layer"
        );
    }

    let twisted_params = PolyholeParams {
        enabled: true,
        twisted: true,
        ..PolyholeParams::default()
    };
    let twisted = transform_holes_to_polyholes(&stack(6, plates, twisted_params));
    assert_eq!(twisted.len(), 6);
    let holes: Vec<Vec<Point2>> = twisted
        .iter()
        .map(|update| hole_of(update).points.clone())
        .collect();
    for first in 0..5 {
        for second in (first + 1)..5 {
            assert_ne!(
                holes[first], holes[second],
                "layers {first} and {second} must use distinct twist rotations"
            );
        }
    }
    assert_eq!(
        holes[0], holes[5],
        "layer 5 must repeat layer 0 at layer_index % 5"
    );
}

/// AC-4 (max_edges): 6 caps a 12 mm-radius hole to a hexagon while 50 yields
/// the canonical 48-gon.
#[test]
fn max_edges_caps_vertex_count() {
    let plates = vec![circular_plate(12.0, 64, 0.0); 2];
    let capped_params = PolyholeParams {
        enabled: true,
        twisted: false,
        max_edges: 6,
        ..PolyholeParams::default()
    };
    let capped = transform_holes_to_polyholes(&stack(2, plates.clone(), capped_params));
    assert_eq!(capped.len(), 2);
    for update in &capped {
        assert_eq!(
            hole_of(update).points.len(),
            6,
            "max_edges=6 must cap the 12 mm hole to 6 vertices"
        );
    }
    let uncapped_params = PolyholeParams {
        enabled: true,
        twisted: false,
        max_edges: 50,
        ..PolyholeParams::default()
    };
    let uncapped = transform_holes_to_polyholes(&stack(2, plates, uncapped_params));
    assert_eq!(uncapped.len(), 2);
    for update in &uncapped {
        assert_eq!(
            hole_of(update).points.len(),
            48,
            "max_edges=50 must yield round(4 * 12) = 48 vertices"
        );
    }
}

/// AC-N1: holes with <= 8 points and clockwise L-shaped reflex holes are
/// rejected; a regular 9-point circle is the positive control.
#[test]
fn non_convex_or_low_point_rejected() {
    // 8-point circle: points.len() > 8 guard rejects it.
    let eight_point = vec![circular_plate(3.0, 8, 0.0); 2];
    assert!(
        transform_holes_to_polyholes(&stack(2, eight_point, enabled_params())).is_empty(),
        "an 8-point circle must be rejected by the > 8 point guard"
    );
    // Positive control: 9-point regular circle passes the guard.
    let nine_point = vec![circular_plate(3.0, 9, 0.0); 2];
    assert_eq!(
        transform_holes_to_polyholes(&stack(2, nine_point, enabled_params())).len(),
        2,
        "a 9-point regular circle must be accepted"
    );

    // Clockwise L-shaped hole with inserted edge midpoints (> 8 points): the
    // reflex vertex at (10, 10) makes the polygon non-convex.
    let corners = [
        (8.0, 8.0),
        (8.0, 14.0),
        (10.0, 14.0),
        (10.0, 10.0),
        (14.0, 10.0),
        (14.0, 8.0),
    ];
    let mut l_shape = Vec::new();
    for index in 0..corners.len() {
        let (x0, y0) = corners[index];
        let (x1, y1) = corners[(index + 1) % corners.len()];
        l_shape.push(point_mm(x0, y0));
        l_shape.push(point_mm((x0 + x1) / 2.0, (y0 + y1) / 2.0));
    }
    assert!(
        l_shape.len() > 8,
        "L-shape fixture must exceed the point-count guard"
    );
    let l_hole = Polygon { points: l_shape };
    assert!(
        hole_points_clockwise(&l_hole.points),
        "L-shape fixture must be wound clockwise"
    );
    let l_plate = vec![plate_with_hole(l_hole)];
    let l_layers = stack(2, vec![l_plate; 2], enabled_params());
    // Confirm the two layers really carry the >8-point reflex hole.
    assert_eq!(l_layers[0].regions[0].polygons[0].holes[0].points.len(), 12);
    assert!(
        transform_holes_to_polyholes(&l_layers).is_empty(),
        "a clockwise L-shaped hole must be rejected as non-convex"
    );
}

/// AC-N2: a 32-point resampled square is rejected; an inscribed uneven-gap
/// 32-gon that passes the vertex-radius test is still rejected by the
/// edge-midpoint radius test.
#[test]
fn square_hole_rejected_by_midpoint_test() {
    // 32-point resampled square [8, 12] x [8, 12], clockwise, 8 points/side.
    let mut square_ring = Vec::new();
    let corners = [(8.0, 8.0), (8.0, 12.0), (12.0, 12.0), (12.0, 8.0)];
    for side in 0..4 {
        let (x0, y0) = corners[side];
        let (x1, y1) = corners[(side + 1) % 4];
        for step in 0..8 {
            let t = step as f64 / 8.0;
            square_ring.push(point_mm(x0 + (x1 - x0) * t, y0 + (y1 - y0) * t));
        }
    }
    assert_eq!(square_ring.len(), 32);
    let square = Polygon {
        points: square_ring,
    };
    assert!(hole_points_clockwise(&square.points));
    let square_layers = stack(2, vec![vec![plate_with_hole(square)]; 2], enabled_params());
    assert!(
        transform_holes_to_polyholes(&square_layers).is_empty(),
        "32-point resampled square must be rejected"
    );

    // Inscribed 32-gon with alternating angular gaps: every vertex sits on the
    // 3 mm circle (vertex test passes) but the edge midpoints alternate
    // between R*cos(0.04) and R*cos(0.156), a ~0.34 mm spread (> 2 * 0.01 mm).
    let radius = 3.0;
    let small_gap = 0.08_f64;
    let large_gap = (2.0 * PI - 16.0 * small_gap) / 16.0;
    let mut angle = 0.0_f64;
    let mut uneven_ring = Vec::new();
    for index in 0..32 {
        uneven_ring.push(point_mm(
            10.0 + radius * angle.cos(),
            10.0 + radius * angle.sin(),
        ));
        angle += if index % 2 == 0 {
            -small_gap
        } else {
            -large_gap
        };
    }
    let uneven = Polygon {
        points: uneven_ring,
    };
    assert!(hole_points_clockwise(&uneven.points));
    let uneven_layers = stack(2, vec![vec![plate_with_hole(uneven)]; 2], enabled_params());
    assert!(
        transform_holes_to_polyholes(&uneven_layers).is_empty(),
        "uneven-gap inscribed 32-gon must fail the edge-midpoint radius test"
    );
}

/// AC-N3: a lone single-layer circular hole is rejected on layer 3 but
/// rescued on layer 0.
#[test]
fn lone_layer_zero_rescue_only() {
    let polygons = circular_plate(3.0, 32, 0.0);

    let layer_three = vec![PolyholeLayer {
        global_layer_index: 3,
        print_z_mm: 0.8,
        height_mm: 0.2,
        regions: vec![region(3, polygons.clone(), enabled_params())],
    }];
    assert!(
        transform_holes_to_polyholes(&layer_three).is_empty(),
        "a lone layer-3 hole must not be rescued"
    );

    let layer_zero = vec![PolyholeLayer {
        global_layer_index: 0,
        print_z_mm: 0.2,
        height_mm: 0.2,
        regions: vec![region(0, polygons, enabled_params())],
    }];
    let rescued = transform_holes_to_polyholes(&layer_zero);
    assert_eq!(rescued.len(), 1, "a lone layer-0 hole must be rescued");
    assert_eq!(rescued[0].key.global_layer_index, 0);
}

/// AC-N4: a Z gap breaks vertical grouping; single holes on non-zero layers
/// are neither grouped nor replaced.
#[test]
fn z_gap_breaks_group() {
    let polygons = circular_plate(3.0, 32, 0.0);
    // Layer 0 is solid; layers 1 and 2 both carry the hole, but layer 2's
    // print_z jumps to 10.0 mm so the contiguous-layer check breaks.
    let layers = vec![
        layer(
            0,
            0.2,
            0.2,
            vec![rect(0.0, 0.0, 20.0, 20.0)],
            enabled_params(),
        ),
        layer(1, 0.4, 0.2, polygons.clone(), enabled_params()),
        layer(2, 10.0, 0.2, polygons.clone(), enabled_params()),
    ];
    assert!(
        transform_holes_to_polyholes(&layers).is_empty(),
        "Z gap must prevent grouping and replacement on non-zero layers"
    );

    // Adjacent global indices whose Z bands still overlap-gap by a full 0.2 mm
    // also break the group.
    let gap_by_z = vec![
        layer(
            0,
            0.2,
            0.2,
            vec![rect(0.0, 0.0, 20.0, 20.0)],
            enabled_params(),
        ),
        layer(1, 0.4, 0.2, polygons.clone(), enabled_params()),
        layer(2, 0.8, 0.2, polygons, enabled_params()),
    ];
    assert!(
        transform_holes_to_polyholes(&gap_by_z).is_empty(),
        "print_z gap > EPSILON must break the group even on consecutive indices"
    );
}
