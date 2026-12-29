#![allow(missing_docs)]

use std::collections::HashMap;

use slicer_core::algos::prepass_slice::{
    batch_slice_objects_by_layer, classify_unsupported_bridge_areas,
    execute_prepass_slice_single_layer, execute_prepass_slice_single_layer_with_cache,
    PrepassSliceCache,
};
use slicer_core::polygon_ops::{difference, intersection};
use slicer_ir::{
    ActiveRegion, BoundingBox3, ConfigValue, ExPolygon, GlobalLayer, IndexedTriangleSet, MeshIR,
    ObjectConfig, ObjectMesh, Point2, Point3, Polygon, RegionId, RegionKey, RegionMapIR,
    RegionPlan, ResolvedConfig, SemVer, SlicedRegion, Transform3d,
};

fn sv(major: u32, minor: u32, patch: u32) -> SemVer {
    SemVer {
        major,
        minor,
        patch,
    }
}

fn p3(x: f32, y: f32, z: f32) -> Point3 {
    Point3 { x, y, z }
}

fn identity_transform() -> Transform3d {
    let mut m = [0.0_f64; 16];
    m[0] = 1.0;
    m[5] = 1.0;
    m[10] = 1.0;
    m[15] = 1.0;
    Transform3d { matrix: m }
}

fn build_volume() -> BoundingBox3 {
    BoundingBox3 {
        min: p3(0.0, 0.0, 0.0),
        max: p3(200.0, 200.0, 200.0),
    }
}

fn cube_mesh() -> MeshIR {
    MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "cube".to_string(),
            mesh: IndexedTriangleSet {
                vertices: vec![
                    p3(0.0, 0.0, 0.0),
                    p3(10.0, 0.0, 0.0),
                    p3(10.0, 10.0, 0.0),
                    p3(0.0, 10.0, 0.0),
                    p3(0.0, 0.0, 10.0),
                    p3(10.0, 0.0, 10.0),
                    p3(10.0, 10.0, 10.0),
                    p3(0.0, 10.0, 10.0),
                ],
                indices: vec![
                    0, 1, 2, 0, 2, 3, // bottom (z=0)
                    4, 6, 5, 4, 7, 6, // top (z=10)
                    0, 4, 5, 0, 5, 1, // front
                    1, 5, 6, 1, 6, 2, // right
                    2, 6, 7, 2, 7, 3, // back
                    3, 7, 4, 3, 4, 0, // left
                ],
            },
            transform: identity_transform(),
            config: ObjectConfig {
                data: HashMap::new(),
            },
            modifier_volumes: vec![],
            paint_data: None,
            ..Default::default()
        }],
        build_volume: build_volume(),
    }
}

fn make_global_layer(index: u32, z: f32, object_id: &str) -> GlobalLayer {
    GlobalLayer {
        index,
        z,
        active_regions: vec![ActiveRegion {
            object_id: object_id.to_string(),
            region_id: RegionId::default(),
            resolved_config: slicer_ir::ResolvedConfig::default(),
            effective_layer_height: 0.2,
            ..Default::default()
        }],
        ..Default::default()
    }
}

#[test]
fn slice_at_mid_height_produces_nonempty_polygons() {
    let mesh = cube_mesh();
    let layer = make_global_layer(0, 5.0, "cube");

    let result =
        execute_prepass_slice_single_layer(&mesh, &layer, None).expect("slice must succeed");

    assert_eq!(result.global_layer_index, 0);
    assert!((result.z - 5.0).abs() < 1e-6);
    assert_eq!(result.regions.len(), 1);

    let region = &result.regions[0];
    assert_eq!(region.object_id, "cube");
    assert!(
        !region.polygons.is_empty(),
        "slice at z=5 through a 10mm cube must produce polygons"
    );
}

#[test]
fn slice_below_mesh_produces_empty_polygons() {
    let mesh = cube_mesh();
    let layer = make_global_layer(0, -1.0, "cube");

    let result =
        execute_prepass_slice_single_layer(&mesh, &layer, None).expect("slice must succeed");

    assert_eq!(result.regions.len(), 1);
    assert!(
        result.regions[0].polygons.is_empty(),
        "slice below mesh must produce no polygons"
    );
}

#[test]
fn slice_above_mesh_produces_empty_polygons() {
    let mesh = cube_mesh();
    let layer = make_global_layer(0, 15.0, "cube");

    let result =
        execute_prepass_slice_single_layer(&mesh, &layer, None).expect("slice must succeed");

    assert_eq!(result.regions.len(), 1);
    assert!(
        result.regions[0].polygons.is_empty(),
        "slice above mesh must produce no polygons"
    );
}

/// Canonical `compute_slice_z` samples a layer at its band **midpoint**, not at
/// its print top. This frustum's cross-section shrinks with Z (side length
/// `10 − 0.5·z`), so a top-plane implementation lands on the wrong area and is
/// rejected: at `z = 4.0` with a 0.4 mm band the mid plane is `3.8`
/// (`8.1² = 65.61 mm²`) while the top plane is `4.0` (`8.0² = 64.0 mm²`).
#[test]
fn slice_uses_the_layer_midpoint_not_the_print_top() {
    fn p(x: f32, y: f32, z: f32) -> Point3 {
        p3(x, y, z)
    }
    let mesh = MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "frustum".to_string(),
            mesh: IndexedTriangleSet {
                vertices: vec![
                    p(0.0, 0.0, 0.0),
                    p(10.0, 0.0, 0.0),
                    p(10.0, 10.0, 0.0),
                    p(0.0, 10.0, 0.0),
                    p(2.5, 2.5, 10.0),
                    p(7.5, 2.5, 10.0),
                    p(7.5, 7.5, 10.0),
                    p(2.5, 7.5, 10.0),
                ],
                indices: vec![
                    0, 1, 2, 0, 2, 3, // bottom
                    4, 6, 5, 4, 7, 6, // top
                    0, 4, 5, 0, 5, 1, // front
                    1, 5, 6, 1, 6, 2, // right
                    2, 6, 7, 2, 7, 3, // back
                    3, 7, 4, 3, 4, 0, // left
                ],
            },
            transform: identity_transform(),
            config: ObjectConfig {
                data: HashMap::new(),
            },
            modifier_volumes: vec![],
            paint_data: None,
            ..Default::default()
        }],
        build_volume: build_volume(),
    };
    let mut layer = make_global_layer(0, 4.0, "frustum");
    layer.active_regions[0].effective_layer_height = 0.4;

    let result = execute_prepass_slice_single_layer(&mesh, &layer, None)
        .expect("slice must succeed at the layer midpoint");

    let area_mm2: f64 = result.regions[0]
        .polygons
        .iter()
        .map(|expoly| {
            let points = &expoly.contour.points;
            let mut twice_area = 0.0_f64;
            for i in 0..points.len() {
                let a = points[i];
                let b = points[(i + 1) % points.len()];
                twice_area += a.x as f64 * b.y as f64 - b.x as f64 * a.y as f64;
            }
            twice_area.abs() / 2.0 / 1.0e8
        })
        .sum();

    assert!(
        (area_mm2 - 65.61).abs() < 0.01,
        "expected the 3.8 mm mid-plane area 65.61 mm², got {area_mm2}"
    );
    assert!(
        (area_mm2 - 64.0).abs() > 0.5,
        "a top-plane slice (64.0 mm²) must be rejected, got {area_mm2}"
    );
}

#[test]
fn unknown_object_returns_error() {
    let mesh = cube_mesh();
    let layer = make_global_layer(0, 5.0, "nonexistent");
    let err = execute_prepass_slice_single_layer(&mesh, &layer, None)
        .expect_err("must fail for unknown object");

    match err {
        slicer_core::algos::prepass_slice::LayerSliceError::UnknownObject {
            layer_index,
            ref object_id,
        } => {
            assert_eq!(layer_index, 0);
            assert_eq!(object_id, "nonexistent");
        }
        other => panic!("expected UnknownObject, got {other:?}"),
    }
}

fn square_expoly(cx: f32, cy: f32, half_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(cx - half_mm, cy - half_mm),
                Point2::from_mm(cx + half_mm, cy - half_mm),
                Point2::from_mm(cx + half_mm, cy + half_mm),
                Point2::from_mm(cx - half_mm, cy + half_mm),
            ],
        },
        holes: vec![],
    }
}

/// Canonical classification: every unsupported component that survives
/// `opening_ex(..., 0.1 x width, Miter, 3.0)` is a bridge. The enclosed gap and
/// the free-edge band deliberately coexist in one layer; the retired
/// enclosure gate kept only the gap, canonical keeps both (0.1 x 0.4 mm =
/// 0.04 mm removes nothing at a 4 mm feature width).
#[test]
fn whole_set_classification_keeps_gap_and_free_edge() {
    let body = square_expoly(2.0, 0.0, 22.0);
    let gap = square_expoly(0.0, 0.0, 2.0);
    let free_edge = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(20.0, -22.0),
                Point2::from_mm(24.0, -22.0),
                Point2::from_mm(24.0, 22.0),
                Point2::from_mm(20.0, 22.0),
            ],
        },
        holes: vec![],
    };
    let previous = difference(
        std::slice::from_ref(&body),
        &[gap.clone(), free_edge.clone()],
    );
    let mut region = SlicedRegion {
        polygons: vec![body.clone()],
        infill_areas: vec![body.clone()],
        ..Default::default()
    };
    classify_unsupported_bridge_areas(&mut region, &[body], Some(&previous), 0.4);

    assert!(region.is_bridge, "both components are canonical bridges");
    assert_eq!(
        region.bridge_areas.len(),
        2,
        "canonical keeps the enclosed gap AND the free-edge band; only the          opening (0.04 mm at a 0.4 mm width) may drop a component"
    );
    // 4x4 gap + 4x44 band = 192 mm2 (1 mm2 = 1e8 units2).
    let total_mm2: f64 = region
        .bridge_areas
        .iter()
        .map(expolygon_area_units2)
        .sum::<f64>()
        / 1.0e8;
    assert!(
        (total_mm2 - 192.0).abs() < 1.92,
        "opened bridge area must be 192 mm2 +/- 1%, got {total_mm2:.2} mm2"
    );
}

/// The canonical opening removes the sub-printable sliver tail: a feature
/// narrower than `2 x 0.1 x width` (0.08 mm at the default 0.4 mm width) is not
/// bridge area. A 0.06 mm-wide band vanishes, the 4 mm gap survives in full.
#[test]
fn whole_set_opening_drops_sub_width_sliver() {
    let body = square_expoly(0.0, 0.0, 30.0);
    let gap = square_expoly(0.0, 0.0, 2.0);
    let sliver = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(10.0, -25.0),
                Point2::from_mm(10.06, -25.0),
                Point2::from_mm(10.06, 25.0),
                Point2::from_mm(10.0, 25.0),
            ],
        },
        holes: vec![],
    };
    let previous = difference(std::slice::from_ref(&body), &[gap.clone(), sliver.clone()]);
    let mut region = SlicedRegion {
        polygons: vec![body.clone()],
        infill_areas: vec![body.clone()],
        ..Default::default()
    };
    classify_unsupported_bridge_areas(&mut region, &[body], Some(&previous), 0.4);

    assert!(region.is_bridge, "the 4 mm gap must survive the opening");
    assert_eq!(
        region.bridge_areas.len(),
        1,
        "the 0.06 mm sliver is narrower than 2 x 0.1 x 0.4 mm = 0.08 mm and must          be opened away; only the 4 mm gap remains"
    );
    assert!(
        intersection(&region.bridge_areas, std::slice::from_ref(&sliver)).is_empty(),
        "no part of the sub-width sliver may be reported as bridge area"
    );
    let total_mm2 = expolygon_area_units2(&region.bridge_areas[0]) / 1.0e8;
    assert!(
        (total_mm2 - 16.0).abs() < 0.16,
        "the surviving gap must be reported in full (16 mm2 +/- 1%), got {total_mm2:.2} mm2"
    );
}

/// The classifier clips the unsupported set to the region's own printable
/// area before opening; a shared object cross-section must not leak across a
/// region boundary.
#[test]
fn whole_set_classification_clips_to_the_region_infill_area() {
    let current = square_expoly(5.0, 5.0, 5.0); // x,y in [0,10]
    let region_area = square_expoly(2.5, 5.0, 2.5); // x in [0,5], y in [2.5,7.5]
    let mut region = SlicedRegion {
        polygons: vec![region_area.clone()],
        infill_areas: vec![region_area.clone()],
        ..Default::default()
    };
    classify_unsupported_bridge_areas(&mut region, &[current], Some(&[]), 0.4);

    assert!(region.is_bridge);
    let total_mm2: f64 = region
        .bridge_areas
        .iter()
        .map(expolygon_area_units2)
        .sum::<f64>()
        / 1.0e8;
    assert!(
        (total_mm2 - 25.0).abs() < 0.25,
        "the classified area must be clipped to the region's 5x5 mm infill area, got {total_mm2:.2} mm2"
    );
}

fn two_island_mesh() -> MeshIR {
    let mut vertices = Vec::with_capacity(16);
    let mut indices = Vec::with_capacity(36);
    for (x_min, x_max) in [(0.0_f32, 1.0_f32), (1.05_f32, 2.05_f32)] {
        let base = vertices.len() as u32;
        vertices.extend([
            p3(x_min, 0.0, 0.0),
            p3(x_max, 0.0, 0.0),
            p3(x_max, 1.0, 0.0),
            p3(x_min, 1.0, 0.0),
            p3(x_min, 0.0, 10.0),
            p3(x_max, 0.0, 10.0),
            p3(x_max, 1.0, 10.0),
            p3(x_min, 1.0, 10.0),
        ]);
        for index in [
            0_u32, 1, 2, 0, 2, 3, // bottom (z=0)
            4, 6, 5, 4, 7, 6, // top (z=10)
            0, 4, 5, 0, 5, 1, // front
            1, 5, 6, 1, 6, 2, // right
            2, 6, 7, 2, 7, 3, // back
            3, 7, 4, 3, 4, 0, // left
        ] {
            indices.push(base + index);
        }
    }

    MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "islands".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: identity_transform(),
            config: ObjectConfig {
                data: HashMap::new(),
            },
            modifier_volumes: vec![],
            paint_data: None,
            ..Default::default()
        }],
        build_volume: build_volume(),
    }
}

fn region_map_with_config(config: ResolvedConfig) -> RegionMapIR {
    let key = RegionKey {
        global_layer_index: 0,
        object_id: "islands".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(config);
    region_map.entries.insert(
        key,
        RegionPlan {
            config,
            ..Default::default()
        },
    );
    region_map
}

fn expolygon_area_units2(expolygon: &ExPolygon) -> f64 {
    fn polygon_area_units2(polygon: &Polygon) -> f64 {
        let points = &polygon.points;
        if points.len() < 3 {
            return 0.0;
        }
        let twice_area: f64 = points
            .iter()
            .enumerate()
            .map(|(index, point)| {
                let next = &points[(index + 1) % points.len()];
                point.x as f64 * next.y as f64 - next.x as f64 * point.y as f64
            })
            .sum();
        twice_area.abs() / 2.0
    }

    polygon_area_units2(&expolygon.contour)
        - expolygon.holes.iter().map(polygon_area_units2).sum::<f64>()
}

fn expolygon_bounds_units(expolygon: &ExPolygon) -> (i64, i64, i64, i64) {
    let mut points = expolygon.contour.points.iter();
    let first = points.next().expect("island contour must be non-empty");
    let mut min_x = first.x;
    let mut min_y = first.y;
    let mut max_x = first.x;
    let mut max_y = first.y;
    for point in points {
        min_x = min_x.min(point.x);
        min_y = min_y.min(point.y);
        max_x = max_x.max(point.x);
        max_y = max_y.max(point.y);
    }
    (min_x, min_y, max_x, max_y)
}

fn expected_bounds_units(
    min_x_mm: f32,
    min_y_mm: f32,
    max_x_mm: f32,
    max_y_mm: f32,
) -> (i64, i64, i64, i64) {
    let expected_min = Point2::from_mm(min_x_mm, min_y_mm);
    let expected_max = Point2::from_mm(max_x_mm, max_y_mm);
    (
        expected_min.x,
        expected_min.y,
        expected_max.x,
        expected_max.y,
    )
}

#[test]
fn prepass_slice_closing_radius_gate_applies_only_when_positive() {
    let mesh = two_island_mesh();
    let layer = make_global_layer(0, 5.0, "islands");

    let zero_region_map = region_map_with_config(ResolvedConfig {
        slice_closing_radius: 0.0,
        ..ResolvedConfig::default()
    });
    let zero_radius = execute_prepass_slice_single_layer(&mesh, &layer, Some(&zero_region_map))
        .expect("zero-radius slice must succeed");
    assert_eq!(zero_radius.regions.len(), 1);
    let zero_polygons = &zero_radius.regions[0].polygons;
    assert_eq!(zero_polygons.len(), 2);
    let mut zero_bounds: Vec<_> = zero_polygons.iter().map(expolygon_bounds_units).collect();
    zero_bounds.sort_by(|left, right| left.0.partial_cmp(&right.0).expect("finite bounds"));
    assert_eq!(zero_bounds[0], expected_bounds_units(0.0, 0.0, 1.0, 1.0));
    assert_eq!(zero_bounds[1], expected_bounds_units(1.05, 0.0, 2.05, 1.0));

    let expected_unit_square = Point2::from_mm(1.0, 1.0);
    let expected_area_units2 = 2.0 * expected_unit_square.x as f64 * expected_unit_square.y as f64;
    assert_eq!(expected_area_units2, 200_000_000.0);
    let actual_area_units2: f64 = zero_polygons.iter().map(expolygon_area_units2).sum();
    assert_eq!(
        actual_area_units2, 200_000_000.0,
        "zero-radius area was {actual_area_units2} unit²"
    );

    let positive_region_map = region_map_with_config(ResolvedConfig {
        slice_closing_radius: 0.04,
        ..ResolvedConfig::default()
    });
    let positive_radius =
        execute_prepass_slice_single_layer(&mesh, &layer, Some(&positive_region_map))
            .expect("positive-radius slice must succeed");
    assert_eq!(positive_radius.regions.len(), 1);
    let positive_polygons = &positive_radius.regions[0].polygons;
    assert_eq!(positive_polygons.len(), 1);
    assert_eq!(
        expolygon_bounds_units(&positive_polygons[0]),
        expected_bounds_units(0.0, 0.0, 2.05, 1.0,)
    );
}

/// A slab (x 0..10, y 0..10, z 2..3) on a pillar (x 4..6, y 0..10, z 0..2):
/// the first slab layer overhangs the pillar on both sides.
fn slab_on_pillar_mesh() -> MeshIR {
    let mut vertices = Vec::with_capacity(16);
    let mut indices = Vec::with_capacity(72);
    for (x_min, x_max, z_min, z_max) in
        [(4.0_f32, 6.0_f32, 0.0_f32, 2.0_f32), (0.0, 10.0, 2.0, 3.0)]
    {
        let base = vertices.len() as u32;
        vertices.extend([
            p3(x_min, 0.0, z_min),
            p3(x_max, 0.0, z_min),
            p3(x_max, 10.0, z_min),
            p3(x_min, 10.0, z_min),
            p3(x_min, 0.0, z_max),
            p3(x_max, 0.0, z_max),
            p3(x_max, 10.0, z_max),
            p3(x_min, 10.0, z_max),
        ]);
        for index in [
            0_u32, 1, 2, 0, 2, 3, // bottom
            4, 6, 5, 4, 7, 6, // top
            0, 4, 5, 0, 5, 1, // front
            1, 5, 6, 1, 6, 2, // right
            2, 6, 7, 2, 7, 3, // back
            3, 7, 4, 3, 4, 0, // left
        ] {
            indices.push(base + index);
        }
    }
    MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "slab".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: identity_transform(),
            ..Default::default()
        }],
        build_volume: build_volume(),
    }
}

/// Packet 60, AC-11 (second half): `PrePass::Slice` leaves bridges
/// unclassified. Bridge classification moved to the start of
/// `PrePass::ShellClassification` (D3), so slicing a layer that genuinely
/// overhangs the one below must still write `is_bridge == false` and empty
/// `bridge_areas` on every region.
///
/// Drives the production composition `execute_prepass_slice_all_layers` uses
/// (`batch_slice_objects_by_layer` + `execute_prepass_slice_single_layer_with_cache`
/// per plan layer). The fixture precondition runs the classifier itself on the
/// same layers and proves the overhang layer *would* be a bridge, so the
/// assertion is not vacuous.
#[test]
fn slice_leaves_bridges_unclassified() {
    let mesh = slab_on_pillar_mesh();
    // Layer 9 spans z 1.8..2.0 (pillar), layer 10 spans z 2.0..2.2 (slab).
    let layers: Vec<GlobalLayer> = (0..15_u32)
        .map(|i| make_global_layer(i, 0.2 * (i + 1) as f32, "slab"))
        .collect();
    let raw = batch_slice_objects_by_layer(&mesh, &layers, None).expect("slice batch succeeds");
    let slices: Vec<_> = layers
        .iter()
        .map(|layer| {
            let cache = PrepassSliceCache {
                raw_polygons: raw.get(&layer.index).expect("raw layer"),
            };
            execute_prepass_slice_single_layer_with_cache(&mesh, layer, None, &cache)
                .expect("slice layer")
        })
        .collect();

    // Precondition: the classifier flags the first slab layer against the
    // pillar below (two 4 x 10 mm overhangs).
    let mut probe = slices[10].regions[0].clone();
    classify_unsupported_bridge_areas(
        &mut probe,
        &slices[10].regions[0].polygons,
        Some(&slices[9].regions[0].polygons),
        0.4,
    );
    assert!(
        probe.is_bridge,
        "fixture precondition: layer 10 overhangs layer 9 and is a bridge when classified"
    );
    let probe_mm2: f64 = probe
        .bridge_areas
        .iter()
        .map(expolygon_area_units2)
        .sum::<f64>()
        / 1.0e8;
    assert!(
        (probe_mm2 - 80.0).abs() < 0.8,
        "fixture precondition: two 4 x 10 mm overhangs, got {probe_mm2:.3} mm2"
    );

    for slice in &slices {
        for region in &slice.regions {
            assert!(
                !region.is_bridge,
                "PrePass::Slice must not classify bridges (layer {})",
                slice.global_layer_index
            );
            assert!(
                region.bridge_areas.is_empty(),
                "PrePass::Slice must leave bridge_areas empty (layer {})",
                slice.global_layer_index
            );
        }
    }
}

/// AC-2 (packet `orca-feature-gaps_74`): canonical `compute_slice_z` arithmetic
/// (`zaa_slice_plane_z` + `batch_slice_objects_by_layer`).
#[test]
fn zaa_compute_slice_z() {
    use slicer_core::algos::prepass_slice::zaa_slice_plane_z;
    use slicer_ir::ConfigValue;

    // Layer 0 keeps the midpoint regardless of zaa_min_z.
    assert_eq!(
        zaa_slice_plane_z(0, 0.2, 0.2, Some(0.05)).expect("layer 0 midpoint"),
        0.10
    );
    // Disabled (`None`) keeps the midpoint on every layer.
    assert_eq!(
        zaa_slice_plane_z(1, 0.4, 0.2, None).expect("disabled midpoint"),
        0.30
    );
    // Layer >= 1 with ZAA active slices at lo + zaa_min_z.
    assert_eq!(
        zaa_slice_plane_z(1, 0.4, 0.2, Some(0.05)).expect("layer 1 zaa plane"),
        0.25
    );
    // Negative control: zaa_min_z > hi - lo rejects with InvalidZaaMinZ.
    let error = zaa_slice_plane_z(1, 0.4, 0.2, Some(0.3))
        .expect_err("zaa_min_z larger than layer height must reject");
    assert_eq!(
        error,
        slicer_core::algos::prepass_slice::InvalidZaaMinZError {
            z_offset: 0.3,
            lo: 0.2 - 0.0,
            hi: 0.4,
        }
    );

    // A 10x10x0.245 mm box: at layer 1's band [0.2, 0.4], the midpoint
    // plane 0.30 misses it while lo + 0.04 = 0.24 hits it.
    let thin_box = MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "thin".to_string(),
            mesh: IndexedTriangleSet {
                vertices: vec![
                    p3(0.0, 0.0, 0.0),
                    p3(10.0, 0.0, 0.0),
                    p3(10.0, 10.0, 0.0),
                    p3(0.0, 10.0, 0.0),
                    p3(0.0, 0.0, 0.245),
                    p3(10.0, 0.0, 0.245),
                    p3(10.0, 10.0, 0.245),
                    p3(0.0, 10.0, 0.245),
                ],
                indices: vec![
                    0, 1, 2, 0, 2, 3, // bottom
                    4, 6, 5, 4, 7, 6, // top
                    0, 4, 5, 0, 5, 1, // front
                    1, 5, 6, 1, 6, 2, // right
                    2, 6, 7, 2, 7, 3, // back
                    3, 7, 4, 3, 4, 0, // left
                ],
            },
            transform: identity_transform(),
            ..Default::default()
        }],
        build_volume: build_volume(),
    };

    let mut region_map = RegionMapIR::default();
    let mut region = |region_id: u64, enabled: bool, min_z: f32| {
        let key = RegionKey {
            global_layer_index: 1,
            object_id: "thin".to_string(),
            region_id,
            variant_chain: Vec::new(),
        };
        let mut config = ResolvedConfig::default();
        config
            .extensions
            .insert("zaa_enabled".to_string(), ConfigValue::Bool(enabled));
        config.extensions.insert(
            "zaa_min_z".to_string(),
            ConfigValue::Float(f64::from(min_z)),
        );
        let config_id = region_map.intern_config(config);
        region_map.entries.insert(
            key,
            RegionPlan {
                config: config_id,
                ..Default::default()
            },
        );
    };
    // Two enabled regions (0.08 and 0.04) and one disabled (0.01): min = 0.04.
    region(0, true, 0.08);
    region(1, true, 0.04);
    region(2, false, 0.01);

    let active_region = |region_id: u64| ActiveRegion {
        object_id: "thin".to_string(),
        region_id,
        resolved_config: ResolvedConfig::default(),
        effective_layer_height: 0.2,
        ..Default::default()
    };
    let layers = vec![
        GlobalLayer {
            index: 0,
            z: 0.2,
            active_regions: vec![active_region(0)],
            ..Default::default()
        },
        GlobalLayer {
            index: 1,
            z: 0.4,
            active_regions: vec![active_region(0), active_region(1), active_region(2)],
            ..Default::default()
        },
    ];

    let raw = batch_slice_objects_by_layer(&thin_box, &layers, Some(&region_map))
        .expect("ZAA batch slice succeeds");
    let layer0 = raw
        .get(&0)
        .and_then(|m| m.get("thin"))
        .expect("layer 0 sliced");
    assert!(!layer0.is_empty(), "layer 0 midpoint 0.10 hits the box");
    let layer1 = raw
        .get(&1)
        .and_then(|m| m.get("thin"))
        .expect("layer 1 sliced");
    assert!(
        !layer1.is_empty(),
        "layer 1 slices at lo + min(0.08, 0.04) = 0.24 (hits 0.245 top), not midpoint 0.30"
    );

    // Without the region map, layer 1 falls back to midpoint 0.30 and misses.
    let raw_disabled = batch_slice_objects_by_layer(&thin_box, &layers, None)
        .expect("disabled batch slice succeeds");
    let layer1_disabled = raw_disabled
        .get(&1)
        .and_then(|m| m.get("thin"))
        .expect("layer 1 sliced");
    assert!(
        layer1_disabled.is_empty(),
        "midpoint 0.30 is above the 0.245 box"
    );
}

/// Square-annulus prism object (`object_id = "annulus"`): outer 10x10 mm,
/// square through-hole 3..7 mm, z 0..10 mm. Closed manifold shell.
fn annulus_mesh() -> MeshIR {
    let v = |x: f32, y: f32, z: f32| p3(x, y, z);
    let vertices = vec![
        v(0.0, 0.0, 0.0),
        v(10.0, 0.0, 0.0),
        v(10.0, 10.0, 0.0),
        v(0.0, 10.0, 0.0),
        v(0.0, 0.0, 10.0),
        v(10.0, 0.0, 10.0),
        v(10.0, 10.0, 10.0),
        v(0.0, 10.0, 10.0),
        v(3.0, 3.0, 0.0),
        v(7.0, 3.0, 0.0),
        v(7.0, 7.0, 0.0),
        v(3.0, 7.0, 0.0),
        v(3.0, 3.0, 10.0),
        v(7.0, 3.0, 10.0),
        v(7.0, 7.0, 10.0),
        v(3.0, 7.0, 10.0),
    ];
    #[rustfmt::skip]
    let indices = vec![
        0, 1, 5,  0, 5, 4,
        1, 2, 6,  1, 6, 5,
        2, 3, 7,  2, 7, 6,
        3, 0, 4,  3, 4, 7,
        8, 9, 13,  8, 13, 12,
        9, 10, 14,  9, 14, 13,
        10, 11, 15,  10, 15, 14,
        11, 8, 12,  11, 12, 15,
        0, 1, 9,  0, 9, 8,
        1, 2, 10,  1, 10, 9,
        2, 3, 11,  2, 11, 10,
        3, 0, 8,  3, 8, 11,
        4, 13, 5,  4, 12, 13,
        5, 14, 6,  5, 13, 14,
        6, 15, 7,  6, 14, 15,
        7, 12, 4,  7, 15, 12,
    ];
    MeshIR {
        schema_version: sv(1, 0, 0),
        objects: vec![ObjectMesh {
            id: "annulus".to_string(),
            mesh: IndexedTriangleSet { vertices, indices },
            transform: identity_transform(),
            ..Default::default()
        }],
        build_volume: build_volume(),
    }
}

fn annulus_region_map(slicing_mode: Option<&str>) -> RegionMapIR {
    let mut config = ResolvedConfig {
        slice_closing_radius: 0.0,
        ..ResolvedConfig::default()
    };
    if let Some(mode) = slicing_mode {
        config.extensions.insert(
            "slicing_mode".to_string(),
            ConfigValue::String(mode.to_string()),
        );
    }
    let key = RegionKey {
        global_layer_index: 0,
        object_id: "annulus".to_string(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(config);
    region_map.entries.insert(
        key,
        RegionPlan {
            config,
            ..Default::default()
        },
    );
    region_map
}

fn prepass_annulus_area_mm2(slice: &slicer_ir::SliceIR) -> f64 {
    slice.regions[0]
        .polygons
        .iter()
        .map(expolygon_area_units2)
        .sum::<f64>()
        / 1.0e8
}

#[test]
fn slicing_mode_default_reproduces_baseline() {
    let mesh = annulus_mesh();
    let layer = make_global_layer(0, 5.0, "annulus");

    let baseline =
        execute_prepass_slice_single_layer(&mesh, &layer, None).expect("baseline slice succeeds");
    let omitted =
        execute_prepass_slice_single_layer(&mesh, &layer, Some(&annulus_region_map(None)))
            .expect("region-map slice without slicing_mode succeeds");
    let explicit_regular = execute_prepass_slice_single_layer(
        &mesh,
        &layer,
        Some(&annulus_region_map(Some("regular"))),
    )
    .expect("region-map slice with regular succeeds");
    let explicit_even_odd = execute_prepass_slice_single_layer(
        &mesh,
        &layer,
        Some(&annulus_region_map(Some("even_odd"))),
    )
    .expect("region-map slice with even_odd succeeds");

    assert_eq!(
        omitted.regions[0].polygons, baseline.regions[0].polygons,
        "absent slicing_mode must match the pre-packet baseline"
    );
    assert_eq!(
        explicit_regular.regions[0].polygons, baseline.regions[0].polygons,
        "regular must match the pre-packet baseline"
    );
    assert_eq!(
        explicit_even_odd.regions[0].polygons, baseline.regions[0].polygons,
        "even_odd must match regular on a valid manifold annulus"
    );
    let holes: usize = baseline.regions[0]
        .polygons
        .iter()
        .map(|ep| ep.holes.len())
        .sum();
    assert_eq!(holes, 1, "precondition: baseline annulus carries one hole");
}

#[test]
fn slicing_mode_close_holes_changes_slice_ir() {
    let mesh = annulus_mesh();
    let layer = make_global_layer(0, 5.0, "annulus");
    let regular_map = annulus_region_map(Some("regular"));
    let close_map = annulus_region_map(Some("close_holes"));

    let regular = execute_prepass_slice_single_layer(&mesh, &layer, Some(&regular_map))
        .expect("regular region-map slice succeeds");
    let closed = execute_prepass_slice_single_layer(&mesh, &layer, Some(&close_map))
        .expect("close_holes region-map slice succeeds");

    assert_eq!(regular.regions.len(), 1);
    assert_eq!(closed.regions.len(), 1);
    let regular_holes: usize = regular.regions[0]
        .polygons
        .iter()
        .map(|ep| ep.holes.len())
        .sum();
    let closed_holes: usize = closed.regions[0]
        .polygons
        .iter()
        .map(|ep| ep.holes.len())
        .sum();
    assert_eq!(
        regular_holes, 1,
        "regular region-map config must carry the annulus hole"
    );
    assert_eq!(
        closed_holes, 0,
        "close_holes region-map config must close every hole in SliceIR"
    );
    let regular_area = prepass_annulus_area_mm2(&regular);
    let closed_area = prepass_annulus_area_mm2(&closed);
    assert!(
        (regular_area - 84.0).abs() < 0.84,
        "regular annulus area {regular_area} mm2 must equal 84 mm2"
    );
    assert!(
        (closed_area - 100.0).abs() <= 1.0,
        "close_holes area {closed_area} mm2 must equal the 100 mm2 outer contour within 1%"
    );

    // Production cache path: batch raw polygons are default EvenOdd; the
    // region's close_holes selection must still reach the cached slice.
    let layers = vec![layer.clone()];
    let raw = batch_slice_objects_by_layer(&mesh, &layers, Some(&regular_map))
        .expect("batch slice succeeds");
    let cache = PrepassSliceCache {
        raw_polygons: raw.get(&0).expect("layer 0 raw polygons"),
    };
    let cached_regular =
        execute_prepass_slice_single_layer_with_cache(&mesh, &layer, Some(&regular_map), &cache)
            .expect("cached regular slice succeeds");
    let cached_closed =
        execute_prepass_slice_single_layer_with_cache(&mesh, &layer, Some(&close_map), &cache)
            .expect("cached close_holes slice succeeds");
    assert_eq!(
        cached_regular.regions[0]
            .polygons
            .iter()
            .map(|ep| ep.holes.len())
            .sum::<usize>(),
        1,
        "cached regular slice carries the hole"
    );
    assert_eq!(
        cached_closed.regions[0]
            .polygons
            .iter()
            .map(|ep| ep.holes.len())
            .sum::<usize>(),
        0,
        "cached close_holes slice closes the hole"
    );
    assert_eq!(
        cached_closed.regions[0].polygons, closed.regions[0].polygons,
        "cached close_holes must equal the direct mode-aware slice"
    );
}
