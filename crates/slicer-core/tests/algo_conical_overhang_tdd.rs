//! Packet `orca-feature-gaps_43_conical-overhang-slice-prepass` kernel tests.
//!
//! Ungated (no `host-algos` feature required) so the bare
//! `cargo test -p slicer-core --test algo_conical_overhang_tdd` run proves the
//! kernel compiles for wasm32 guests. Every expectation is hand-derived from
//! canonical `PrintObject::apply_conical_overhang` (`PrintObjectSlice.cpp`).

use slicer_core::algos::conical_overhang::{
    apply_conical_overhang, ConicalOverhangLayer, ConicalOverhangParams, ConicalOverhangRegion,
    ConicalOverhangUpdate,
};
use slicer_core::polygon_ops::{expolygon_area, intersection_ex};
use slicer_ir::{ExPolygon, Point2, Polygon, RegionKey, UNITS_PER_MM};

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
        holes: vec![],
    }
}

fn hole_cw(x0: f32, y0: f32, x1: f32, y1: f32) -> Polygon {
    Polygon {
        points: vec![
            Point2::from_mm(x0, y0),
            Point2::from_mm(x0, y1),
            Point2::from_mm(x1, y1),
            Point2::from_mm(x1, y0),
        ],
    }
}

fn key(layer: u32, object: &str, region_id: u64) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: object.to_string(),
        region_id,
        variant_chain: Vec::new(),
    }
}

fn region(
    layer: u32,
    object: &str,
    region_id: u64,
    polygons: Vec<ExPolygon>,
    enabled: bool,
) -> ConicalOverhangRegion {
    ConicalOverhangRegion {
        key: key(layer, object, region_id),
        polygons,
        enabled,
    }
}

fn params(angle_deg: f64, layer_height_mm: f32, hole_size_mm2: f64) -> ConicalOverhangParams {
    ConicalOverhangParams {
        angle_deg,
        layer_height_mm,
        hole_size_mm2,
    }
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / (UNITS_PER_MM * UNITS_PER_MM)
}

fn bbox_units(polys: &[ExPolygon]) -> (i64, i64, i64, i64) {
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut min_y = i64::MAX;
    let mut max_y = i64::MIN;
    for ex in polys {
        for p in &ex.contour.points {
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            min_y = min_y.min(p.y);
            max_y = max_y.max(p.y);
        }
    }
    (min_x, max_x, min_y, max_y)
}

fn apply_to_layers(
    layers: &[ConicalOverhangLayer],
    updates: &[ConicalOverhangUpdate],
) -> Vec<Vec<Vec<ExPolygon>>> {
    let mut out: Vec<Vec<Vec<ExPolygon>>> = layers
        .iter()
        .map(|layer| layer.regions.iter().map(|r| r.polygons.clone()).collect())
        .collect();
    for update in updates {
        for (layer_idx, layer) in layers.iter().enumerate() {
            if layer.global_layer_index != update.key.global_layer_index {
                continue;
            }
            for (region_idx, region) in layer.regions.iter().enumerate() {
                if region.key == update.key {
                    out[layer_idx][region_idx] = update.polygons.clone();
                }
            }
        }
    }
    out
}

/// AC-2: disabled default emits zero updates across cube, 45° overhang step,
/// and holed-plate fixtures.
#[test]
fn disabled_is_identity() {
    let disabled_params = params(45.0, 0.2, 0.0);

    // Cube: two identical layers.
    let cube = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(
                0,
                "cube",
                0,
                vec![rect(0.0, 0.0, 10.0, 10.0)],
                false,
            )],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(
                1,
                "cube",
                0,
                vec![rect(0.0, 0.0, 10.0, 10.0)],
                false,
            )],
        },
    ];
    // 45° overhang step: upper extends 4 mm on +X.
    let step = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(
                0,
                "step",
                0,
                vec![rect(0.0, 0.0, 10.0, 10.0)],
                false,
            )],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(
                1,
                "step",
                0,
                vec![rect(0.0, 0.0, 14.0, 10.0)],
                false,
            )],
        },
    ];
    // Holed plate: upper solid cap over a lower hole.
    let mut lower = rect(0.0, 0.0, 20.0, 20.0);
    lower.holes.push(hole_cw(8.0, 8.0, 12.0, 12.0));
    let holed = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(0, "plate", 0, vec![lower], false)],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(
                1,
                "plate",
                0,
                vec![rect(0.0, 0.0, 20.0, 20.0)],
                false,
            )],
        },
    ];

    for (name, layers) in [("cube", &cube), ("step", &step), ("holed", &holed)] {
        let updates = apply_conical_overhang(layers, &disabled_params);
        assert!(
            updates.is_empty(),
            "{name}: make_overhang_printable=false must emit zero updates, got {updates:?}"
        );
    }
}

/// AC-3: angle 45° with `layer_height = 0.2` mm on a two-layer overhang step
/// (layer 0: `[0,10]²`, layer 1: `[0,14]×[0,10]`).
///
/// Upper layer insets by `tan(45°) * 0.2 = 0.2` mm to `[0.2,13.8]×[0.2,9.8]`;
/// the uncovered strip unions into layer 0, so layer 0 X-max = 13.8 mm
/// (within 1 internal unit).
#[test]
fn angle_45_insets_upper_and_grows_lower() {
    let layers = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(0, "step", 0, vec![rect(0.0, 0.0, 10.0, 10.0)], true)],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(1, "step", 0, vec![rect(0.0, 0.0, 14.0, 10.0)], true)],
        },
    ];
    let updates = apply_conical_overhang(&layers, &params(45.0, 0.2, 0.0));
    assert_eq!(updates.len(), 1, "only layer 0 changes: {updates:?}");
    assert_eq!(updates[0].key.global_layer_index, 0);

    let expected_max_x = 138_000_i64; // 13.8 mm in 1e-4 mm units
    let (_, max_x, _, _) = bbox_units(&updates[0].polygons);
    assert!(
        (max_x - expected_max_x).abs() <= 1,
        "layer 0 X-max must be 13.8 mm (138000 units ±1), got {max_x}"
    );
    let final_layers = apply_to_layers(&layers, &updates);
    let (min_x, _, min_y, max_y) = bbox_units(&final_layers[0][0]);
    assert_eq!((min_x, min_y, max_y), (0, 0, 100_000));
}

/// AC-4: enabled with `make_overhang_printable_angle = 90.0` is a no-op
/// (canonical exact `== 90.0` early return).
#[test]
fn angle_90_is_noop() {
    let layers = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(0, "step", 0, vec![rect(0.0, 0.0, 10.0, 10.0)], true)],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(1, "step", 0, vec![rect(0.0, 0.0, 14.0, 10.0)], true)],
        },
    ];
    let updates = apply_conical_overhang(&layers, &params(90.0, 0.2, 0.0));
    assert!(updates.is_empty(), "angle == 90.0 must emit zero updates");
}

/// AC-5: covered-hole preservation. A 4×4 mm hole (area 16 mm²) in the layer-0
/// plate is fully covered by the solid layer-1 cap.
///
/// With `hole_size = 0.0` the hole closes (layer 0 becomes solid, 400 mm²).
/// With `hole_size = 20.0 > 16.0` the hole is cut out of `upper_poly` before
/// insetting, so layer 0 retains the 16 mm² hole within tolerance.
#[test]
fn hole_size_preserves_covered_hole() {
    let mut lower = rect(0.0, 0.0, 20.0, 20.0);
    lower.holes.push(hole_cw(8.0, 8.0, 12.0, 12.0));
    assert!(
        (area_mm2(std::slice::from_ref(&lower)) - 384.0).abs() < 1e-6,
        "fixture precondition: 20x20 plate minus 4x4 hole = 384 mm^2"
    );
    let layers = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(0, "plate", 0, vec![lower], true)],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(
                1,
                "plate",
                0,
                vec![rect(0.0, 0.0, 20.0, 20.0)],
                true,
            )],
        },
    ];

    let closed = apply_conical_overhang(&layers, &params(45.0, 0.2, 0.0));
    assert_eq!(closed.len(), 1, "hole_size=0 must repaint layer 0");
    let closed_layers = apply_to_layers(&layers, &closed);
    let closed_polys = &closed_layers[0][0];
    assert!(
        (area_mm2(closed_polys) - 400.0).abs() < 1e-2,
        "hole_size=0 must close the 16 mm^2 hole (area 400), got {:.4}",
        area_mm2(closed_polys)
    );
    assert!(
        closed_polys.iter().all(|poly| poly.holes.is_empty()),
        "hole_size=0 must leave no hole contour: {closed_polys:?}"
    );

    let preserved = apply_conical_overhang(&layers, &params(45.0, 0.2, 20.0));
    let preserved_layers = apply_to_layers(&layers, &preserved);
    let preserved_polys = &preserved_layers[0][0];
    let preserved_area = area_mm2(preserved_polys);
    assert!(
        (preserved_area - 384.0).abs() < 0.05,
        "hole_size>A must preserve the 16 mm^2 hole (area 384), got {preserved_area:.4}"
    );
    let holed = preserved_polys
        .iter()
        .map(|poly| poly.holes.len())
        .sum::<usize>();
    assert_eq!(
        holed, 1,
        "the preserved hole contour must survive: {preserved_polys:?}"
    );
}

/// AC-6: two regions on layer 0 receive attributed growth from their matching
/// enabled upper regions; the grown strip is subtracted from the sibling region
/// so regions remain disjoint.
#[test]
fn multi_region_growth_stays_disjoint() {
    let layers = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![
                region(0, "multi", 1, vec![rect(0.0, 0.0, 10.0, 10.0)], true),
                region(0, "multi", 2, vec![rect(12.0, 0.0, 20.0, 10.0)], true),
            ],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![
                region(1, "multi", 1, vec![rect(0.0, 0.0, 15.0, 10.0)], true),
                region(1, "multi", 2, vec![rect(15.0, 0.0, 22.0, 10.0)], true),
            ],
        },
    ];
    let updates = apply_conical_overhang(&layers, &params(45.0, 0.2, 0.0));
    assert_eq!(
        updates.len(),
        2,
        "both lower regions must change: {updates:?}"
    );
    let final_layers = apply_to_layers(&layers, &updates);
    let a = &final_layers[0][0];
    let b = &final_layers[0][1];

    // Region A grows from X-max 10 to 15 (inset upper A X-max 15).
    let (_, a_max_x, _, _) = bbox_units(a);
    assert!(
        (a_max_x - 150_000).abs() <= 1,
        "region A X-max must grow to 15.0 mm, got {a_max_x}"
    );
    // Region B grows from X-max 20 to 21.8 (inset upper union X-max 22 - 0.2).
    let (_, b_max_x, _, _) = bbox_units(b);
    assert!(
        (b_max_x - 218_000).abs() <= 1,
        "region B X-max must grow to 21.8 mm, got {b_max_x}"
    );
    // Hand-derived areas: A = [0,10]x[0,10] (100) + [10,15]x[0.2,9.8] (48) =
    // 148 mm^2. B = [12,20]x[0,10] (80) minus subtracted [12,15]x[0.2,9.8]
    // (28.8) plus own growth [20,21.8]x[0.2,9.8] (17.28) = 68.48 mm^2.
    assert!(
        (area_mm2(a) - 148.0).abs() < 0.05,
        "region A area must be 148 mm^2, got {:.4}",
        area_mm2(a)
    );
    assert!(
        (area_mm2(b) - 68.48).abs() < 0.05,
        "region B area must be 68.48 mm^2 after subtraction + growth, got {:.4}",
        area_mm2(b)
    );

    let overlap = intersection_ex(a, b);
    let overlap_area = area_mm2(&overlap);
    assert!(
        overlap_area < 1e-4,
        "regions must stay disjoint after growth/subtraction, overlap {overlap_area:.6} mm^2"
    );
}

/// AC-N1: an upper layer already fully covered by layer 0 produces zero
/// updates (no unnecessary `set_polygons`).
#[test]
fn covered_upper_layer_emits_no_update() {
    let layers = vec![
        ConicalOverhangLayer {
            global_layer_index: 0,
            regions: vec![region(0, "cap", 0, vec![rect(0.0, 0.0, 10.0, 10.0)], true)],
        },
        ConicalOverhangLayer {
            global_layer_index: 1,
            regions: vec![region(1, "cap", 0, vec![rect(2.0, 2.0, 8.0, 8.0)], true)],
        },
    ];
    let updates = apply_conical_overhang(&layers, &params(45.0, 0.2, 0.0));
    assert!(
        updates.is_empty(),
        "fully covered upper layer must emit zero updates: {updates:?}"
    );
}
