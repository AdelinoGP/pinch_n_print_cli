//! Packet 60, AC-8b (SDK leg): the `PrePass::SliceTransform` /
//! `PrePass::SlicePostProcess` output builder records every `set_polygons`,
//! `set_uncompensated_polygons` and `set_path_z` call verbatim and in call
//! order — no dedupe, no merge, no reordering, no dropped path-Z.

use slicer_sdk::prelude::*;

fn key(layer: u32, object: &str, region: u64, chain: Vec<(String, PaintValue)>) -> RegionKey {
    RegionKey {
        global_layer_index: layer,
        object_id: object.to_string(),
        region_id: region,
        variant_chain: chain,
    }
}

fn square(origin_mm: f32, side_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(origin_mm, origin_mm),
                Point2::from_mm(origin_mm + side_mm, origin_mm),
                Point2::from_mm(origin_mm + side_mm, origin_mm + side_mm),
                Point2::from_mm(origin_mm, origin_mm + side_mm),
            ],
        },
        holes: Vec::new(),
    }
}

#[test]
fn slice_postprocess_builder_records_calls_verbatim() {
    let painted = vec![("material".to_string(), PaintValue::ToolIndex(2))];
    let a = key(0, "obj-a", 1, Vec::new());
    let b = key(3, "obj-b", 7, painted.clone());

    let mut output = SlicePostProcessOutput::new();
    // Two calls for the same key must both be kept, in order.
    output
        .set_polygons(a.clone(), vec![square(0.0, 10.0)])
        .unwrap();
    output
        .set_polygons(b.clone(), vec![square(1.0, 2.0), square(5.0, 1.0)])
        .unwrap();
    output.set_polygons(a.clone(), Vec::new()).unwrap();
    output
        .set_uncompensated_polygons(b.clone(), vec![square(0.5, 3.0)])
        .unwrap();
    let z_updates = [
        PathZUpdate {
            key: a.clone(),
            path_index: 4,
            vertex_index: 9,
            z: 0.35,
        },
        PathZUpdate {
            key: b.clone(),
            path_index: 0,
            vertex_index: 0,
            z: 1.2,
        },
    ];
    for update in &z_updates {
        output.set_path_z(update.clone()).unwrap();
    }

    assert_eq!(
        output.polygon_updates(),
        &[
            (a.clone(), vec![square(0.0, 10.0)]),
            (b.clone(), vec![square(1.0, 2.0), square(5.0, 1.0)]),
            (a, Vec::new()),
        ]
    );
    assert_eq!(
        output.uncompensated_updates(),
        &[(b, vec![square(0.5, 3.0)])]
    );
    assert_eq!(output.path_z_updates(), &z_updates);
    assert_eq!(
        slicer_sdk::paint_wire::check_prepass_slice_postprocess_output(&output),
        Ok(()),
        "a representable output must pass the shared native/WASM check"
    );
}

#[test]
fn slice_postprocess_builder_starts_empty() {
    let output = SlicePostProcessOutput::default();
    assert!(output.polygon_updates().is_empty());
    assert!(output.uncompensated_updates().is_empty());
    assert!(output.path_z_updates().is_empty());
}
