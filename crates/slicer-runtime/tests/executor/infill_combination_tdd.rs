//! Packet `orca-feature-gaps_45` AC-7: the five-way fill partition invariant
//! survives `sync_perimeter_infill_areas_into_slice` with infill-combination
//! carriers present. Combined sparse areas stay inside the effective wall
//! inset `W`, disjoint from bridge/bottom/top/internal-solid buckets and from
//! the void mask.

use slicer_core::polygon_ops::{difference, expolygon_area, intersection, union};
use slicer_ir::{
    ExPolygon, ObjectId, PerimeterIR, PerimeterRegion, Point2, Polygon, SliceIR, SlicedRegion,
    CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::region_partition::sync_perimeter_infill_areas_into_slice;
use slicer_runtime::LayerArena;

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

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum::<f64>() / 1e8
}

#[test]
fn infill_combination_partition_invariant() {
    let outer = rect(-10.0, -10.0, 10.0, 10.0);
    let wall_inset = rect(-8.0, -8.0, 8.0, 8.0);
    let combined_inside = rect(-2.0, -2.0, 2.0, 2.0);
    let combined_over_top = rect(4.0, 4.0, 6.0, 6.0);
    let void_inside = rect(-6.0, -2.0, -4.0, 2.0);
    let void_over_bridge = rect(-7.0, -7.0, -5.0, -5.0);

    let region = SlicedRegion {
        object_id: ObjectId::from("obj"),
        region_id: 0,
        polygons: vec![outer],
        infill_areas: vec![wall_inset.clone()],
        bridge_areas: vec![rect(-8.0, -8.0, -4.0, -4.0)],
        bottom_solid_fill: vec![rect(4.0, -8.0, 8.0, -4.0)],
        top_solid_fill: vec![rect(4.0, 4.0, 8.0, 8.0)],
        internal_solid_fill: vec![rect(-8.0, 4.0, -4.0, 8.0)],
        sparse_infill_height_mm: Some(0.4),
        combined_sparse_infill_areas: vec![combined_inside.clone(), combined_over_top],
        sparse_infill_void_areas: vec![void_inside.clone(), void_over_bridge],
        ..Default::default()
    };
    let slice = SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: 0,
        z: 0.2,
        regions: vec![region],
    };
    let perimeter = PerimeterIR {
        schema_version: slicer_ir::SemVer {
            major: 1,
            minor: 0,
            patch: 0,
        },
        global_layer_index: 0,
        regions: vec![PerimeterRegion {
            object_id: ObjectId::from("obj"),
            region_id: 0,
            walls: Vec::new(),
            infill_areas: vec![wall_inset.clone()],
            ..Default::default()
        }],
    };
    let mut arena = LayerArena::new();
    arena.set_slice(slice).expect("stage slice");
    arena.set_perimeter(perimeter).expect("stage perimeter");
    sync_perimeter_infill_areas_into_slice(&mut arena, 0).expect("partition fills");
    let slice = arena.slice().expect("partitioned slice");
    let partitioned = &slice.regions[0];

    let buckets = [
        ("bridge_areas", &partitioned.bridge_areas),
        ("bottom_solid_fill", &partitioned.bottom_solid_fill),
        ("top_solid_fill", &partitioned.top_solid_fill),
        ("internal_solid_fill", &partitioned.internal_solid_fill),
        ("sparse_infill_area", &partitioned.sparse_infill_area),
    ];
    for (name, bucket) in buckets {
        assert!(
            !bucket.is_empty(),
            "{name} must be non-empty in the partition fixture"
        );
    }
    for i in 0..buckets.len() {
        for j in (i + 1)..buckets.len() {
            let (name_a, a) = buckets[i];
            let (name_b, b) = buckets[j];
            assert!(
                intersection(a, b).is_empty(),
                "{name_a} and {name_b} must be pairwise disjoint"
            );
        }
    }
    let all: Vec<ExPolygon> = buckets
        .iter()
        .flat_map(|(_, bucket)| bucket.iter().cloned())
        .collect();
    let bucket_union = union(&all, &[]);
    assert!(
        difference(std::slice::from_ref(&wall_inset), &bucket_union).is_empty(),
        "the five disjoint buckets must cover the wall inset"
    );
    assert!(
        difference(&bucket_union, std::slice::from_ref(&wall_inset)).is_empty(),
        "the five buckets must stay inside the wall inset"
    );

    let combined = &partitioned.combined_sparse_infill_areas;
    assert!(
        !combined.is_empty() && area_mm2(combined) > 0.0,
        "combined sparse area must survive partition"
    );
    assert!(
        difference(combined, &partitioned.sparse_infill_area).is_empty(),
        "combined sparse area must be clipped to the sparse bucket"
    );
    assert!(
        difference(combined, std::slice::from_ref(&wall_inset)).is_empty(),
        "combined sparse area must stay inside wall inset W"
    );
    assert!(
        difference(combined, std::slice::from_ref(&combined_inside)).is_empty(),
        "the portion of combined area overlapping top_solid_fill must be clipped away"
    );
    for (name, bucket) in &buckets[..4] {
        assert!(
            intersection(combined, bucket).is_empty(),
            "combined sparse area must be disjoint from {name}"
        );
    }
    assert_eq!(
        partitioned.sparse_infill_height_mm,
        Some(0.4),
        "combined height survives when the combined area is non-empty"
    );

    let void = &partitioned.sparse_infill_void_areas;
    assert!(
        !void.is_empty() && area_mm2(void) > 0.0,
        "void mask must survive inside the sparse bucket"
    );
    assert!(
        difference(void, &partitioned.sparse_infill_area).is_empty(),
        "void mask is a subset of the sparse bucket"
    );
    assert!(
        difference(void, std::slice::from_ref(&void_inside)).is_empty(),
        "void mask portion overlapping bridge_areas must be clipped away"
    );
    assert!(
        intersection(void, combined).is_empty(),
        "void mask and combined areas must stay disjoint"
    );
    for (name, bucket) in &buckets[..4] {
        assert!(
            intersection(void, bucket).is_empty(),
            "void mask must be disjoint from {name}"
        );
    }
}
