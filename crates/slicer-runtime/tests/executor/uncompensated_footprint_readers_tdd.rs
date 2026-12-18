//! Packet 60, Step 4: the reference-footprint readers (D8, AC-10) and the
//! relocated bridge classifier (D3, AC-11).
//!
//! AC-10 fixture: one 10 x 10 mm object over two layers. Layer 0's printable
//! `polygons` are shrunk by 0.2 mm (`[0.2, 9.8]²`, an elephant-foot-compensated
//! layer) and layer 1's are the full `[0, 10]²`. Diffed against layer 0's
//! printable polygons, layer 1 overhangs by a 0.2 mm rim:
//! `10² − 9.6² = 100 − 92.16 = 7.84 mm²`. With
//! `uncompensated_polygons = Some([0, 10]²)` on layer 0 the reference footprint
//! (`SliceIR::object_reference_footprint`, canonical `lslices`) covers layer 1
//! exactly, so no reader may report that rim. Every arm asserts on the reader's
//! own output (`SurfaceClassificationIR.overhang_areas`, `bridge_areas` /
//! `bottom_solid_fill`, `SupportAnalysisIR.candidates`), never on the fixture.
//!
//! `cargo test -p slicer-runtime --test executor -- uncompensated_footprint_readers`
//! `cargo test -p slicer-runtime --test executor -- bridge_classification_after_slice_transform`

#![allow(missing_docs)]

use std::collections::HashMap;
use std::sync::Arc;

use slicer_core::algos::paint_segmentation::execute_paint_segmentation;
use slicer_core::polygon_ops::expolygon_area;
use slicer_ir::{
    ActiveRegion, ConfigValue, ExPolygon, FacetPaintData, GlobalLayer, IndexedTriangleSet,
    LayerPlanIR, MeshIR, ObjectMesh, PaintLayer, PaintSemantic, PaintValue, Point2, Point3,
    Polygon, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig, SliceIR, SlicedRegion,
    SurfaceClassificationIR, Transform3d, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::builtins::overhang_annotation_producer::commit_overhang_annotation_builtin;
use slicer_runtime::builtins::support_analysis_producer::commit_support_analysis_builtin;
use slicer_runtime::slice_postprocess_commit::{apply_slice_mutator_output, SliceMutatorStage};
use slicer_runtime::{commit_shell_classification_builtin, commit_slice_builtin, Blackboard};

const OBJECT: &str = "obj";

fn rect_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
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

/// An explicit identity diagonal, independent of `Transform3d::default()`
/// (which has been the identity since packet 10 step 3).
fn identity() -> Transform3d {
    let mut matrix = [0.0_f64; 16];
    matrix[0] = 1.0;
    matrix[5] = 1.0;
    matrix[10] = 1.0;
    matrix[15] = 1.0;
    Transform3d { matrix }
}

fn area_mm2(polygons: &[ExPolygon]) -> f64 {
    polygons.iter().map(expolygon_area).sum::<f64>() / 1.0e8
}

/// Expected rim area (mm²) of `[0,10]² \ [0.2,9.8]²`.
const RIM_MM2: f64 = 100.0 - 9.6 * 9.6;

fn material(tool: u32) -> Vec<(String, PaintValue)> {
    vec![("material".to_owned(), PaintValue::ToolIndex(tool))]
}

fn plan(layers: u32) -> LayerPlanIR {
    LayerPlanIR {
        global_layers: (0..layers)
            .map(|index| GlobalLayer {
                index,
                z: 0.2 * (index + 1) as f32,
                active_regions: vec![ActiveRegion {
                    object_id: OBJECT.to_owned(),
                    effective_layer_height: 0.2,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            })
            .collect(),
        ..LayerPlanIR::default()
    }
}

/// The run config every reader resolves: support on with a steep (80°)
/// threshold, so the angle offset (`0.2 / tan 81°` ≈ 0.03 mm) is well inside
/// the 0.2 mm rim, and bridges do not veto support, so the rim is visible to
/// `PrePass::SupportAnalysis` in the `None` arm.
fn run_config() -> ResolvedConfig {
    ResolvedConfig {
        line_width: 0.4,
        top_shell_layers: 3,
        // One bottom shell keeps Pass 2's shrinking-shadow cascade out of
        // layer 1, so its `bottom_solid_fill` is Pass 1's diff alone.
        bottom_shell_layers: 1,
        support_enabled: true,
        support_threshold_angle: 80.0,
        bridge_no_support: false,
        ..ResolvedConfig::default()
    }
}

/// One entry per layer for the base chain, plus the painted `material(1)`
/// chain so `PrePass::PaintSegmentation` may split this object.
fn region_map(layers: u32) -> RegionMapIR {
    let mut region_map = RegionMapIR::default();
    let config = region_map.intern_config(run_config());
    for global_layer_index in 0..layers {
        for variant_chain in [Vec::new(), material(1)] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: OBJECT.to_owned(),
                    region_id: 0,
                    variant_chain,
                },
                RegionPlan {
                    config,
                    ..RegionPlan::default()
                },
            );
        }
    }
    region_map
}

/// The object's open vertical walls, matching the fixture's printable
/// outlines: `[0.2, 9.8]²` for z `0..0.3` (layer 0, compensated) and
/// `[0, 10]²` for z `0.3..0.6` (layer 1), plus the layer-0 ring's bottom
/// face. The ring boundary sits off every
/// layer plane (paint collection samples each layer at its print top, 0.2 and
/// 0.4 mm), so each layer sees exactly one ring. The layer-0 ring is painted tool 1
/// on every wall, the layer-1 ring is unpainted, so paint segmentation moves
/// all of layer 0 out of the base region into a freshly built `material(1)`
/// region. Only the paint arm reads the paint; every arm needs the object id
/// in `MeshIR`.
fn painted_mesh() -> MeshIR {
    let mut mesh = IndexedTriangleSet::default();
    let mut facet_values = Vec::new();
    for (lo, hi, z0, z1, paint) in [
        (
            0.2_f32,
            9.8_f32,
            0.0_f32,
            0.3_f32,
            Some(PaintValue::ToolIndex(1)),
        ),
        (0.0, 10.0, 0.3, 0.6, None),
    ] {
        let base = mesh.vertices.len() as u32;
        for z in [z0, z1] {
            for (x, y) in [(lo, lo), (hi, lo), (hi, hi), (lo, hi)] {
                mesh.vertices.push(Point3 { x, y, z });
            }
        }
        for k in 0..4_u32 {
            let a = base + k;
            let b = base + (k + 1) % 4;
            mesh.indices.extend([a, b, b + 4, a, b + 4, a + 4]);
            facet_values.extend([paint.clone(), paint.clone()]);
        }
        if paint.is_some() {
            // Painted bottom face: on the first layer an unpainted bottom face
            // suppresses all vertical paint (canonical bottom-face dominance),
            // so the layer-0 ring needs its bottom painted too.
            mesh.indices
                .extend([base, base + 2, base + 1, base, base + 3, base + 2]);
            facet_values.extend([paint.clone(), paint.clone()]);
        }
    }
    MeshIR {
        objects: vec![ObjectMesh {
            id: OBJECT.to_owned(),
            mesh,
            transform: identity(),
            paint_data: Some(FacetPaintData {
                layers: vec![PaintLayer {
                    semantic: PaintSemantic::Material,
                    facet_values,
                    strokes: Vec::new(),
                }],
            }),
            ..ObjectMesh::default()
        }],
        ..MeshIR::default()
    }
}

/// The AC-10 two-layer fixture. `uncompensated` is layer 0's carrier.
fn footprint_fixture(uncompensated: Option<Vec<ExPolygon>>) -> Blackboard {
    let shrunk = vec![rect_mm(0.2, 0.2, 9.8, 9.8)];
    let full = vec![rect_mm(0.0, 0.0, 10.0, 10.0)];
    let layer = |index: u32, polygons: Vec<ExPolygon>, unc: Option<Vec<ExPolygon>>| SliceIR {
        schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
        global_layer_index: index,
        z: 0.2 * (index + 1) as f32,
        regions: vec![SlicedRegion {
            object_id: OBJECT.to_owned(),
            region_id: 0,
            polygons: polygons.clone(),
            infill_areas: polygons,
            effective_layer_height: 0.2,
            uncompensated_polygons: unc,
            ..SlicedRegion::default()
        }],
    };
    let mut bb = Blackboard::new(Arc::new(painted_mesh()), 2);
    bb.commit_layer_plan(Arc::new(plan(2))).expect("layer plan");
    bb.commit_region_map(Arc::new(region_map(2)))
        .expect("region map");
    bb.commit_surface_classification(Arc::new(SurfaceClassificationIR::default()))
        .expect("surface classification");
    bb.commit_slice_ir(Arc::new(vec![
        layer(0, shrunk, uncompensated),
        layer(1, full, None),
    ]))
    .expect("slice ir");
    bb
}

fn with_footprint() -> Blackboard {
    footprint_fixture(Some(vec![rect_mm(0.0, 0.0, 10.0, 10.0)]))
}

fn without_footprint() -> Blackboard {
    footprint_fixture(None)
}

fn overhang_area_on_layer_1(bb: &mut Blackboard) -> f64 {
    let raw: HashMap<String, ConfigValue> =
        HashMap::from([("line_width".to_owned(), ConfigValue::Float(0.4))]);
    commit_overhang_annotation_builtin(bb, &raw).expect("PrePass::OverhangAnnotation");
    let classification = bb.surface_classification().expect("classification");
    classification
        .overhang_areas
        .get(OBJECT)
        .and_then(|layers| layers.get(&1))
        .map_or(0.0, |areas| area_mm2(areas))
}

fn layer_1_region(bb: &Blackboard) -> SlicedRegion {
    bb.slice_ir().expect("slice ir")[1].regions[0].clone()
}

/// Run `PrePass::PaintSegmentation` on the committed slices, exactly as the
/// driver's built-in does, and assert layer 0 really was split.
fn paint_split(bb: &mut Blackboard) {
    let split = execute_paint_segmentation(
        Arc::clone(bb.mesh()),
        Arc::clone(bb.slice_ir().expect("slice ir")),
        Arc::clone(bb.region_map().expect("region map")),
    )
    .expect("PrePass::PaintSegmentation");
    // Precondition: the split really rebuilt layer 0 — its printable area now
    // lives in a painted region that paint segmentation built from defaults.
    let painted_area: f64 = split[0]
        .regions
        .iter()
        .filter(|region| region.object_id == OBJECT && region.variant_chain == material(1))
        .map(|region| area_mm2(&region.polygons))
        .sum();
    assert!(
        (painted_area - 9.6 * 9.6).abs() < 1.0e-3,
        "fixture precondition: layer 0 must be split into the material(1) region, \
         got {painted_area:.4} mm² there"
    );
    bb.replace_slice_ir(split).expect("replace slice ir");
}

/// Total candidate area (mm²) `PrePass::SupportAnalysis` reports on layer 1.
fn support_candidate_area_on_layer_1(bb: &mut Blackboard) -> f64 {
    commit_support_analysis_builtin(bb, &run_config()).expect("PrePass::SupportAnalysis");
    bb.support_analysis()
        .expect("support analysis")
        .candidates
        .iter()
        .filter(|candidate| candidate.source.global_layer_index == 1)
        .map(|candidate| area_mm2(&candidate.geometry))
        .sum()
}

// ---------------------------------------------------------------------------
// AC-10: OverhangAnnotation
// ---------------------------------------------------------------------------

#[test]
fn uncompensated_footprint_readers_overhang_annotation() {
    let present = overhang_area_on_layer_1(&mut with_footprint());
    assert_eq!(
        present, 0.0,
        "with the un-compensated footprint, layer 1 does not overhang layer 0"
    );
    let absent = overhang_area_on_layer_1(&mut without_footprint());
    assert!(
        (absent - RIM_MM2).abs() < 1.0e-3,
        "without the footprint the 0.2 mm rim ({RIM_MM2:.4} mm²) is an overhang, got {absent:.4}"
    );
}

// ---------------------------------------------------------------------------
// AC-10: ShellClassification (relocated bridge classifier + Pass 1)
// ---------------------------------------------------------------------------

#[test]
fn uncompensated_footprint_readers_shell_classification() {
    let mut bb = with_footprint();
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");
    let region = layer_1_region(&bb);
    assert!(
        !region.is_bridge && region.bridge_areas.is_empty(),
        "with the footprint layer 1 has no unsupported bottom, got {:.4} mm² of bridge",
        area_mm2(&region.bridge_areas)
    );
    assert!(
        region.bottom_solid_fill.is_empty(),
        "with the footprint Pass 1 finds no exposed bottom on layer 1, got {:.4} mm²",
        area_mm2(&region.bottom_solid_fill)
    );

    let mut bb = without_footprint();
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");
    let region = layer_1_region(&bb);
    // Bridge: rim minus the 1-unit safety offset; the 0.04 mm opening keeps a
    // 0.2 mm band whole.
    let bridge = area_mm2(&region.bridge_areas);
    assert!(
        region.is_bridge,
        "without the footprint the rim is a bridge"
    );
    assert!(
        (bridge - RIM_MM2).abs() < 1.0e-2,
        "bridge area must be the {RIM_MM2:.4} mm² rim, got {bridge:.4}"
    );
    let bottom = area_mm2(&region.bottom_solid_fill);
    assert!(
        (bottom - RIM_MM2).abs() < 1.0e-2,
        "Pass 1 bottom must be the {RIM_MM2:.4} mm² rim, got {bottom:.4}"
    );
}

// ---------------------------------------------------------------------------
// AC-10: SupportAnalysis, with and without a PaintSegmentation split
// ---------------------------------------------------------------------------

#[test]
fn uncompensated_footprint_readers_support_analysis() {
    let present = support_candidate_area_on_layer_1(&mut with_footprint());
    assert_eq!(
        present, 0.0,
        "with the footprint no support candidate sits on layer 1's lip"
    );
    let absent = support_candidate_area_on_layer_1(&mut without_footprint());
    assert!(
        absent > 0.5 * RIM_MM2,
        "without the footprint the rim is a support contact, got {absent:.4} mm²"
    );
}

#[test]
fn uncompensated_footprint_readers_support_analysis_after_paint_split() {
    let mut bb = with_footprint();
    paint_split(&mut bb);
    let footprint = bb.slice_ir().expect("slice ir")[0].object_reference_footprint(OBJECT);
    assert!(
        (area_mm2(&footprint) - 100.0).abs() < 1.0e-3,
        "the split must keep layer 0's 100 mm² reference footprint, got {:.4}",
        area_mm2(&footprint)
    );
    let present = support_candidate_area_on_layer_1(&mut bb);
    assert_eq!(
        present, 0.0,
        "after a paint split, the footprint still hides layer 1's lip"
    );

    let mut bb = without_footprint();
    paint_split(&mut bb);
    let absent = support_candidate_area_on_layer_1(&mut bb);
    assert!(
        absent > 0.5 * RIM_MM2,
        "after a paint split without the footprint the rim is a support contact, \
         got {absent:.4} mm²"
    );
}

// ---------------------------------------------------------------------------
// AC-11: bridges are computed once, after the transform
// ---------------------------------------------------------------------------

/// A 10 x 10 x 1 mm box: every layer fully supports the next.
fn box_mesh() -> MeshIR {
    let mut mesh = IndexedTriangleSet::default();
    for z in [0.0_f32, 1.0] {
        for (x, y) in [(0.0, 0.0), (10.0, 0.0), (10.0, 10.0), (0.0, 10.0)] {
            mesh.vertices.push(Point3 { x, y, z });
        }
    }
    mesh.indices.extend([0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7]);
    for k in 0..4_u32 {
        let a = k;
        let b = (k + 1) % 4;
        mesh.indices.extend([a, b, b + 4, a, b + 4, a + 4]);
    }
    MeshIR {
        objects: vec![ObjectMesh {
            id: OBJECT.to_owned(),
            mesh,
            transform: identity(),
            ..ObjectMesh::default()
        }],
        ..MeshIR::default()
    }
}

fn sliced_box() -> Blackboard {
    let mut bb = Blackboard::new(Arc::new(box_mesh()), 2);
    bb.commit_layer_plan(Arc::new(plan(2))).expect("layer plan");
    bb.commit_region_map(Arc::new(region_map(2)))
        .expect("region map");
    commit_slice_builtin(&mut bb).expect("PrePass::Slice");
    bb
}

#[test]
fn bridge_classification_after_slice_transform() {
    let mut bb = sliced_box();
    // PrePass::Slice alone classifies nothing.
    for slice in bb.slice_ir().expect("slice ir").iter() {
        for region in &slice.regions {
            assert!(
                !region.is_bridge && region.bridge_areas.is_empty(),
                "PrePass::Slice must leave bridges unclassified (layer {})",
                slice.global_layer_index
            );
        }
    }
    assert!(
        (area_mm2(&bb.slice_ir().expect("slice ir")[1].regions[0].polygons) - 100.0).abs() < 1.0e-6,
        "fixture precondition: layer 1 is the full 10 x 10 mm square"
    );

    // Negative control: without the transform the box has no bridge.
    let mut untouched = sliced_box();
    commit_shell_classification_builtin(&mut untouched).expect("PrePass::ShellClassification");
    assert!(
        layer_1_region(&untouched).bridge_areas.is_empty(),
        "an untransformed box has no bridge on layer 1"
    );

    // A SliceTransform module removes x ∈ [6, 10] from under layer 1.
    let layer_0_key = RegionKey {
        global_layer_index: 0,
        object_id: OBJECT.to_owned(),
        region_id: 0,
        variant_chain: Vec::new(),
    };
    apply_slice_mutator_output(
        &mut bb,
        SliceMutatorStage::SliceTransform,
        vec![(layer_0_key, vec![rect_mm(0.0, 0.0, 6.0, 10.0)])],
        Vec::new(),
        Vec::new(),
    )
    .expect("SliceTransform commit");
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");

    // Hand-computed: current [0,10]² − (lower [0,6]×[0,10] ⊕ 1 unit) is
    // x ∈ [6.0001, 10], y ∈ [0, 10] (the safety offset grows the lower set
    // past y ∈ [0, 10], so only the x edge moves). The opening by
    // 0.1 × 0.4 mm = 0.04 mm (miter) leaves a 3.9999 x 10 mm rectangle whole:
    // 39.999 mm².
    let region = layer_1_region(&bb);
    assert!(region.is_bridge, "the transformed gap is a bridge");
    let area = area_mm2(&region.bridge_areas);
    assert!(
        (area - 39.999).abs() < 1.0e-3,
        "bridge area must be 39.999 mm², got {area:.5}"
    );
    let xs: Vec<i64> = region
        .bridge_areas
        .iter()
        .flat_map(|poly| poly.contour.points.iter().map(|p| p.x))
        .collect();
    let ys: Vec<i64> = region
        .bridge_areas
        .iter()
        .flat_map(|poly| poly.contour.points.iter().map(|p| p.y))
        .collect();
    assert_eq!(
        (xs.iter().min().copied(), xs.iter().max().copied()),
        (Some(60_001), Some(100_000)),
        "bridge x extent is [6.0001, 10] mm"
    );
    assert_eq!(
        (ys.iter().min().copied(), ys.iter().max().copied()),
        (Some(0), Some(100_000)),
        "bridge y extent is [0, 10] mm"
    );
}
