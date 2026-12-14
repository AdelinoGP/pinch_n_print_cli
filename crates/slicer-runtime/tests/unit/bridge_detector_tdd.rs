//! Slice-level bridge detection: unsupported spans become `bridge_areas`.
//!
//! The mesh-analysis half of this file (packet 36-rev1's `bridge_regions`
//! clusterer: AC-1…AC-6 and NEG-3) was **retired** with the product in
//! perf-vs-orca ticket 150. `PrePass::MeshAnalysis` no longer emits
//! `BridgeRegion`s — no production reader consumed them — so those tests lost
//! their subject.
//!
//! The classifier tests that remain drive the whole-set
//! `diff(this layer, previous layer)` bridge detection at its live call site.
//! Packet 60 (D3) moved that call from `PrePass::Slice` (which read the raw
//! pre-closing cross-sections out of `PrepassSliceCache`) to the start of
//! `commit_shell_classification_builtin`, which reads the committed slices:
//! the current layer's `region.polygons` against the previous layer's
//! `SliceIR::object_reference_footprint`. Each test below commits a
//! hand-built `Vec<SliceIR>` and runs the real `PrePass::ShellClassification`
//! commit; the assertions are the ones the `PrePass::Slice`-era tests made.

use std::sync::Arc;

use slicer_ir::{
    ActiveRegion, ExPolygon, GlobalLayer, LayerPlanIR, MeshIR, Point2, Polygon, RegionMapIR,
    SliceIR, SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION,
};
use slicer_runtime::{commit_shell_classification_builtin, Blackboard};

// ---------------------------------------------------------------------------
// Coordinate helpers
// ---------------------------------------------------------------------------

/// Build an ExPolygon rectangle in mm (axis-aligned).
fn rect_expoly_mm(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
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

/// Compute signed area of a polygon ring in mm^2 from 100 nm units.
fn ring_area_mm2(poly: &Polygon) -> f64 {
    let pts = &poly.points;
    let n = pts.len();
    if n < 3 {
        return 0.0;
    }
    let mut area = 0.0_f64;
    let scale = 1.0 / 10_000.0_f64;
    for i in 0..n {
        let j = (i + 1) % n;
        let xi = pts[i].x as f64 * scale;
        let yi = pts[i].y as f64 * scale;
        let xj = pts[j].x as f64 * scale;
        let yj = pts[j].y as f64 * scale;
        area += xi * yj - xj * yi;
    }
    area * 0.5
}

fn expoly_area_mm2(ep: &ExPolygon) -> f64 {
    let outer = ring_area_mm2(&ep.contour).abs();
    let holes: f64 = ep.holes.iter().map(|h| ring_area_mm2(h).abs()).sum();
    outer - holes
}

// ---------------------------------------------------------------------------
// Fixture: committed slices -> PrePass::ShellClassification
// ---------------------------------------------------------------------------

/// Commit one `SliceIR` per entry of `layers` (plan order, global layer `i` at
/// `0.2 × (i + 1)` mm, one region of `object_id` whose `polygons` and
/// `infill_areas` are that entry) and run the real
/// `commit_shell_classification_builtin`. The region map carries no entries,
/// so every width resolves to the 0.4 mm default (bridge opening 0.04 mm).
fn classify_layers(object_id: &str, layers: &[Vec<ExPolygon>]) -> Vec<SliceIR> {
    let plan = LayerPlanIR {
        global_layers: (0..layers.len() as u32)
            .map(|index| GlobalLayer {
                index,
                z: 0.2 * (index + 1) as f32,
                active_regions: vec![ActiveRegion {
                    object_id: object_id.to_string(),
                    effective_layer_height: 0.2,
                    ..ActiveRegion::default()
                }],
                ..GlobalLayer::default()
            })
            .collect(),
        ..Default::default()
    };
    let slices: Vec<SliceIR> = layers
        .iter()
        .enumerate()
        .map(|(index, polygons)| SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index as u32,
            z: 0.2 * (index + 1) as f32,
            regions: vec![SlicedRegion {
                object_id: object_id.to_string(),
                region_id: 0,
                polygons: polygons.clone(),
                infill_areas: polygons.clone(),
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            }],
        })
        .collect();
    let mut bb = Blackboard::new(Arc::new(MeshIR::default()), layers.len());
    bb.commit_layer_plan(Arc::new(plan))
        .expect("commit_layer_plan");
    bb.commit_region_map(Arc::new(RegionMapIR::default()))
        .expect("commit_region_map");
    bb.commit_slice_ir(Arc::new(slices))
        .expect("commit_slice_ir");
    commit_shell_classification_builtin(&mut bb).expect("PrePass::ShellClassification");
    bb.slice_ir().expect("classified slice_ir").as_ref().clone()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

/// A region whose cross-section is fully supported has empty bridge_areas
/// under the whole-set rule: `diff(current, previous)` is empty.
#[test]
fn non_bridge_region_has_empty_bridge_areas() {
    let footprint = vec![rect_expoly_mm(0.0, 0.0, 10.0, 10.0)];
    let slices = classify_layers("solid-block", &[footprint.clone(), footprint]);

    let region = slices[1].regions.first().expect("region must be sliced");
    assert!(
        !region.polygons.is_empty(),
        "fixture precondition: the box layer must have a cross-section"
    );
    assert!(
        region.bridge_areas.is_empty(),
        "a fully supported region must have empty bridge_areas"
    );
    assert!(!region.is_bridge);
}

/// A bridge candidate still needs unsupported area on the current layer. The
/// whole-set classifier compares the current slice against the previous
/// layer's footprint before assigning bridge flow; a fully supported candidate
/// must remain ordinary fill.
#[test]
fn supported_bridge_candidate_does_not_emit_bridge_fill() {
    let area = rect_expoly_mm(0.0, 0.0, 5.0, 20.0);
    let slices = classify_layers("bridge-obj", &[vec![area.clone()], vec![area]]);
    let region = slices[1].regions.first().expect("region must be sliced");

    assert!(
        !region.polygons.is_empty(),
        "fixture precondition: the current cross-section must be non-empty"
    );
    assert!(
        !region.is_bridge,
        "supported area must not be marked as bridge"
    );
    assert!(
        region.bridge_areas.is_empty(),
        "supported area must not receive bridge fill"
    );
}

/// WHOLE-SET POSITIVE: a perfectly horizontal unsupported span — a flat beam
/// over a gap — is a bridge, exactly like a sloped-free-edge bottom.
///
/// The classifier does not look at facet classes: it derives the unsupported
/// region as `diff(this-layer slice, safety_offset(previous-layer footprint))`
/// — the port of `PrintObject::detect_surfaces_type`'s
/// `diff_ex(..., ApplySafetyOffset::Yes)`. Here the beam's full 30×10 slice
/// sits over a previous layer of two end pillars ([0,5] and [25,30]), so the
/// diff is the 20×10 middle gap, which canonical's opening
/// (`0.1 × external_perimeter_width` = 0.04 mm at the default width) keeps in
/// full.
#[test]
fn flat_bridge_span_over_gap_flagged_via_layer_diff() {
    let current = vec![rect_expoly_mm(0.0, 0.0, 30.0, 10.0)];
    let previous = vec![
        rect_expoly_mm(0.0, 0.0, 5.0, 10.0),
        rect_expoly_mm(25.0, 0.0, 30.0, 10.0),
    ];
    let slices = classify_layers("slab-obj", &[previous, current]);
    let region = slices[1]
        .regions
        .iter()
        .find(|r| r.object_id == "slab-obj")
        .expect("slab region present");

    assert!(
        !region.bridge_areas.is_empty(),
        "flat unsupported span must produce non-empty bridge_areas"
    );
    assert!(
        region.is_bridge,
        "flat unsupported span must set is_bridge = true"
    );

    // The bridge area must be ≈ the gap span (20×10 = 200 mm²), i.e. the
    // unsupported region ∩ the region, NOT the whole beam (300 mm²).
    let total: f64 = region.bridge_areas.iter().map(expoly_area_mm2).sum();
    assert!(
        (total - 200.0).abs() / 200.0 <= 0.05,
        "bridge_areas total ({:.2} mm²) must be within 5% of the 200 mm² gap span",
        total
    );
}

/// WHOLE-SET NEGATIVE (packet 109 regression guard): a solid box on the build
/// plate must NOT be flagged as a bridge on its first layer or any bottom layer.
///
/// A constant-cross-section box never grows, so `diff(current, previous)` is
/// empty at every interior layer (the lower set is inflated by `SCALED_EPSILON`
/// before the difference, so a coincident boundary cannot leak a hairline ring).
/// The very first layer has **no** previous layer at all, and canonical
/// `detect_surfaces_type` demotes a bottom with `lower_layer == nullptr` to
/// `stBottom`, never a bridge. Both cases must produce no bridge.
#[test]
fn solid_box_bottom_layers_not_flagged_as_bridge() {
    let footprint = vec![rect_expoly_mm(0.0, 0.0, 10.0, 10.0)];
    let slices = classify_layers("box-obj", &vec![footprint; 11]);
    // Layer 0 has no predecessor; layer 10 sits on an identical layer 9.
    for index in [0_usize, 10] {
        for region in &slices[index].regions {
            assert!(
                !region.polygons.is_empty(),
                "fixture precondition: layer {index} has a cross-section"
            );
            assert!(
                region.bridge_areas.is_empty(),
                "solid box layer {index} must have empty bridge_areas \
                 (first-layer / plate-bottom guard)"
            );
            assert!(
                !region.is_bridge,
                "solid box layer {index} must not be flagged is_bridge"
            );
        }
    }
}
