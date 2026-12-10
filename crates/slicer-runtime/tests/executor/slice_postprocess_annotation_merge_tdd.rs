//! `apply(SlicePostProcess)` merges segment-annotation updates into the staged
//! `SliceIR`: each semantic present replaces that semantic's entry, other
//! semantics stay, and the shape must match the region's polygons after the
//! same commit's polygon updates.

use std::collections::HashMap;

use slicer_ir::{
    ExPolygon, LayerStageCommit, PaintSemantic, PaintValue, Point2, Polygon, RegionKey, SliceIR,
    SlicedRegion,
};
use slicer_runtime::{apply_for_test, LayerArena, StageApplyContext};

type Annotations = HashMap<PaintSemantic, Vec<Vec<Option<PaintValue>>>>;

fn polygon(points: &[(i64, i64)]) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
        },
        holes: Vec::new(),
    }
}

fn triangle() -> ExPolygon {
    polygon(&[(0, 0), (100, 0), (0, 100)])
}

fn square() -> ExPolygon {
    polygon(&[(0, 0), (100, 0), (100, 100), (0, 100)])
}

fn key() -> RegionKey {
    RegionKey {
        global_layer_index: 0,
        object_id: "obj".into(),
        region_id: 7,
        variant_chain: vec![("material".into(), PaintValue::ToolIndex(2))],
    }
}

fn arena_with_triangle_region() -> LayerArena {
    let mut region = SlicedRegion {
        object_id: "obj".into(),
        region_id: 7,
        variant_chain: key().variant_chain,
        polygons: vec![triangle()],
        ..Default::default()
    };
    region.segment_annotations.insert(
        PaintSemantic::Material,
        vec![vec![Some(PaintValue::ToolIndex(1)); 3]],
    );
    region.segment_annotations.insert(
        PaintSemantic::FuzzySkin,
        vec![vec![Some(PaintValue::Flag(true)); 3]],
    );
    let mut arena = LayerArena::new();
    arena
        .set_slice(SliceIR {
            global_layer_index: 0,
            z: 0.2,
            regions: vec![region],
            ..Default::default()
        })
        .expect("set_slice");
    arena
}

fn apply(
    arena: &mut LayerArena,
    polygon_updates: Vec<(RegionKey, Vec<ExPolygon>)>,
    annotations: Vec<(RegionKey, Annotations)>,
) -> Result<(), slicer_ir::LayerStageError> {
    apply_for_test(
        arena,
        LayerStageCommit::SlicePostProcess {
            polygon_updates,
            path_z_updates: Vec::new(),
            segment_annotations_updates: annotations,
        },
        // exhaustive: the slice-postprocess apply context pins every field
        &StageApplyContext {
            stage_id: "Layer::SlicePostProcess",
            module_id: "test",
            layer_index: 0,
            seam_plan: None,
            config_view: None,
            committed_slices: None,
        },
    )
}

#[test]
fn update_replaces_its_semantic_and_keeps_the_others() {
    let mut arena = arena_with_triangle_region();
    let update = vec![vec![
        Some(PaintValue::ToolIndex(3)),
        None,
        Some(PaintValue::ToolIndex(4)),
    ]];
    apply(
        &mut arena,
        Vec::new(),
        vec![(
            key(),
            HashMap::from([(PaintSemantic::Material, update.clone())]),
        )],
    )
    .expect("well-shaped update commits");

    let region = &arena.slice().expect("slice restored").regions[0];
    assert_eq!(region.segment_annotations[&PaintSemantic::Material], update);
    assert_eq!(
        region.segment_annotations[&PaintSemantic::FuzzySkin],
        vec![vec![Some(PaintValue::Flag(true)); 3]],
        "a semantic absent from the update is untouched"
    );
}

#[test]
fn update_is_shaped_against_the_same_commits_polygon_updates() {
    let mut arena = arena_with_triangle_region();
    // Four values match the replacement square, not the original triangle.
    let update = vec![vec![Some(PaintValue::Scalar(0.5)); 4]];
    apply(
        &mut arena,
        vec![(key(), vec![square()])],
        vec![(
            key(),
            HashMap::from([(PaintSemantic::Material, update.clone())]),
        )],
    )
    .expect("annotation shaped for the replaced polygon commits");
    let region = &arena.slice().expect("slice restored").regions[0];
    assert_eq!(region.polygons, vec![square()]);
    assert_eq!(region.segment_annotations[&PaintSemantic::Material], update);
}

#[test]
fn misshaped_or_unknown_updates_are_rejected() {
    let cases: [(&str, RegionKey, Vec<Vec<Option<PaintValue>>>, &str); 3] = [
        (
            "vertex count",
            key(),
            vec![vec![None; 4]],
            "has 4 values for 3 contour points",
        ),
        (
            "polygon count",
            key(),
            vec![vec![None; 3], vec![None; 3]],
            "2 polygon entries",
        ),
        (
            "unknown chain",
            RegionKey {
                variant_chain: vec![("material".into(), PaintValue::ToolIndex(9))],
                ..key()
            },
            vec![vec![None; 3]],
            "targets unknown region",
        ),
    ];
    for (label, target, values, expected) in cases {
        let mut arena = arena_with_triangle_region();
        let error = apply(
            &mut arena,
            Vec::new(),
            vec![(target, HashMap::from([(PaintSemantic::Material, values)]))],
        )
        .expect_err(label);
        assert!(error.to_string().contains(expected), "{label}: {error}");
    }
}
