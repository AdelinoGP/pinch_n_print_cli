//! TDD tests for packet 65 (`orca-feature-gaps_65_tree-support-brim`):
//! canonical `TreeSupport::draw_circles`' first-layer bed brim
//! (`Support/TreeSupport.cpp`), driven by `tree_support_auto_brim` /
//! `tree_support_brim_width` (`PrintConfig.cpp`: coBool default 1 / coFloat
//! default 3, min 0, no max).
//!
//! Fixture math (verified against `SupportPlanner::plan_for_object`):
//! - A candidate overhang at layer 21 seeds one contact at layer 20 with
//!   `dist_mm_to_top = 0`, `height = z_distance_top = 0.2` mm (the
//!   `support_top_z_distance` default) and `radius = 0.4` mm (the tiny
//!   overhang's bbox half-diagonal clamps up to `MIN_BRANCH_RADIUS`).
//! - `tree_support_branch_diameter_angle = 0` makes the stored-radius
//!   inheritance add `height * tan(0) = 0` per layer, so every node keeps
//!   radius 0.4 mm; `dist_mm_to_top` accumulates 0.2 mm per layer, so the
//!   layer-0 node carries `dist_mm_to_top = 0.2 + 19 * 0.2 = 4.0` mm.
//! - Canonical's auto formula therefore gives
//!   `max(2.0, min(0.4 + 0.5 * 4.0 / 0.4, 12.0) - 0.4) = 5.0` mm of brim.

use std::collections::HashMap;

use slicer_ir::{ConfigKey, ConfigValue, ConfigView};
use slicer_ir::{ExPolygon, Point2, Polygon, SupportPlanRole};
use slicer_sdk::prepass_builders::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    LayerPlanView, LayerPlanViewEntry, MeshObjectView, RegionSegmentationView,
    RegionSegmentationViewEntry, RegionSourceOrigin, SupportAnalysisCandidate, SupportAnalysisView,
    SupportFamilyAssignment, SupportGeometryView,
};
use slicer_sdk::traits::PrepassModule;
use tree_support_planner::{apply_brim, SupportPlanner};

const OBJECT_ID: &str = "brim-fixture";
const OVERHANG_LAYER: u32 = 21;
const NUM_LAYERS: u32 = 22;
const LAYER_HEIGHT_MM: f32 = 0.2;

/// Bound-view-shaped config: every contract-required key at its manifest
/// default, classic `tree_strong` style, plus the packet-65 fixture pins
/// described in the module doc. `extra` entries override the seeds.
fn brim_config(extra: &[(&str, ConfigValue)]) -> ConfigView {
    let mut values = HashMap::<ConfigKey, ConfigValue>::new();
    values.insert("enable_support".into(), ConfigValue::Bool(true));
    values.insert("support_family".into(), ConfigValue::String("tree".into()));
    values.insert(
        "support_type".into(),
        ConfigValue::String("tree(auto)".into()),
    );
    values.insert(
        "support_style".into(),
        ConfigValue::String("tree_strong".into()),
    );
    values.insert("support_raft_layers".into(), ConfigValue::Int(0));
    values.insert("nozzle_diameter".into(), ConfigValue::Float(0.4));
    values.insert(
        "independent_support_layer_height".into(),
        ConfigValue::Bool(true),
    );
    values.insert("tree_support_auto_brim".into(), ConfigValue::Bool(true));
    values.insert("tree_support_brim_width".into(), ConfigValue::Float(3.0));
    values.insert(
        "tree_support_branch_diameter_angle".into(),
        ConfigValue::Float(0.0),
    );
    values.insert("support_top_z_distance".into(), ConfigValue::Float(0.2));
    for (k, v) in extra {
        values.insert((*k).into(), v.clone());
    }
    ConfigView::from_map(values)
}

fn layer_plan_n(num_layers: u32) -> LayerPlanView {
    LayerPlanView {
        layers: (0..num_layers)
            .map(|i| LayerPlanViewEntry {
                global_layer_index: i,
                z: (i as f32 + 1.0) * LAYER_HEIGHT_MM,
                effective_layer_height: LAYER_HEIGHT_MM,
            })
            .collect(),
    }
}

fn regions_n(object_id: &str, num_layers: u32) -> RegionSegmentationView {
    RegionSegmentationView {
        entries: (0..num_layers)
            .map(|layer_index| RegionSegmentationViewEntry {
                object_id: object_id.into(),
                layer_index,
                region_origins: vec![RegionSourceOrigin {
                    region_id: "0".into(),
                    variant_chain: Vec::new(),
                }],
            })
            .collect(),
        region_support_configs: Vec::new(),
    }
}

/// A 0.5 mm square placed fully inside one 2.5 mm contact-sampling cell
/// (cell 20 spans 50.002-52.502 mm), so the corner/arc sample streams dedup
/// to exactly one contact. Its bbox half-diagonal (0.354 mm) clamps up to
/// `MIN_BRANCH_RADIUS = 0.4`, and its area (0.25 mm^2) is below
/// `minimum_roof_area()` (1 mm^2), so the contact carries no roof counter.
fn tiny_overhang_square(x_mm: f32, y_mm: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(x_mm, y_mm),
                Point2::from_mm(x_mm + 0.5, y_mm),
                Point2::from_mm(x_mm + 0.5, y_mm + 0.5),
                Point2::from_mm(x_mm, y_mm + 0.5),
            ],
        },
        holes: vec![],
    }
}

/// A 0.5 mm square placed by sampling-cell index: the sampler's dedup cell is
/// `mm_to_units(base_radius = 2.5) + 1 = 25001` units, and the square sits
/// 1 mm into the cell, so every corner/arc sample lands in the same cell and
/// dedups to exactly one contact per square. Distinct cells never share a
/// sample, which is what makes the coarse-fixture contact count exact.
fn cell_aligned_square(cell_x: i64, cell_y: i64) -> ExPolygon {
    const CELL: i64 = 25_001;
    let x = cell_x * CELL + 10_000;
    let y = cell_y * CELL + 10_000;
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x, y },
                Point2 { x: x + 5_000, y },
                Point2 {
                    x: x + 5_000,
                    y: y + 5_000,
                },
                Point2 { x, y: y + 5_000 },
            ],
        },
        holes: vec![],
    }
}

/// A box mesh (12 triangles per box) for the organic-engine gate case, which
/// plans from mesh overhangs rather than analysis candidates.
fn box_mesh_object(object_id: &str, boxes: &[[f32; 6]]) -> MeshObjectView {
    let mut vertices = Vec::new();
    let mut triangles = Vec::new();
    for &[x0, y0, z0, x1, y1, z1] in boxes {
        let base = vertices.len() as u32;
        vertices.extend_from_slice(&[
            [x0, y0, z0],
            [x1, y0, z0],
            [x1, y1, z0],
            [x0, y1, z0],
            [x0, y0, z1],
            [x1, y0, z1],
            [x1, y1, z1],
            [x0, y1, z1],
        ]);
        let cube_tris = [
            [0, 2, 1],
            [0, 3, 2],
            [4, 5, 6],
            [4, 6, 7],
            [0, 1, 5],
            [0, 5, 4],
            [1, 2, 6],
            [1, 6, 5],
            [2, 3, 7],
            [2, 7, 6],
            [3, 0, 4],
            [3, 4, 7],
        ];
        for [a, b, c] in cube_tris {
            triangles.push([base + a, base + b, base + c]);
        }
    }
    MeshObjectView {
        object_id: object_id.into(),
        vertices,
        triangles,
        paint_layers: Vec::new(),
    }
}

/// Runs the classic-engine fixture: one candidate whose geometry is `geometry`
/// at `overhang_layer`, over an empty mesh (so only the candidate path seeds
/// contacts) with an empty support-geometry view (so no collision volume
/// swallows anything).
fn run_candidate_plan_at(
    extra: &[(&str, ConfigValue)],
    geometry: Vec<ExPolygon>,
    overhang_layer: u32,
) -> SupportGeometryOutput {
    run_plan(
        extra,
        MeshObjectView {
            object_id: OBJECT_ID.into(),
            vertices: vec![],
            triangles: vec![],
            paint_layers: vec![],
        },
        SupportAnalysisView {
            candidates: vec![SupportAnalysisCandidate {
                id: 1,
                geometry,
                object_id: OBJECT_ID.into(),
                region_id: "0".into(),
                global_layer_index: overhang_layer,
                z_units: slicer_ir::mm_to_units((overhang_layer as f32 + 1.0) * LAYER_HEIGHT_MM),
                ..Default::default()
            }],
            family_assignments: vec![SupportFamilyAssignment {
                object_id: OBJECT_ID.into(),
                region_id: "0".into(),
                variant_chain: Vec::new(),
                family_id: "tree".into(),
            }],
            ..Default::default()
        },
    )
}

fn run_candidate_plan(
    extra: &[(&str, ConfigValue)],
    geometry: Vec<ExPolygon>,
) -> SupportGeometryOutput {
    run_candidate_plan_at(extra, geometry, OVERHANG_LAYER)
}

fn run_plan(
    extra: &[(&str, ConfigValue)],
    obj: MeshObjectView,
    analysis: SupportAnalysisView,
) -> SupportGeometryOutput {
    run_plan_n(extra, obj, analysis, NUM_LAYERS)
}

fn run_plan_n(
    extra: &[(&str, ConfigValue)],
    obj: MeshObjectView,
    analysis: SupportAnalysisView,
    num_layers: u32,
) -> SupportGeometryOutput {
    let config = brim_config(extra);
    let planner = SupportPlanner::from_config(&config).expect("from_config");
    let object_id = obj.object_id.clone();
    let mut output = SupportGeometryOutput::new();
    planner
        .run_support_geometry_with_analysis(
            &[obj],
            &layer_plan_n(num_layers),
            &regions_n(&object_id, num_layers),
            &analysis,
            &SupportGeometryView::default(),
            &mut output,
            &config,
        )
        .expect("run_support_geometry_with_analysis");
    output
}

/// All `SupportBody` regions emitted at one global layer, with a loud
/// non-empty assertion so a silent fixture never green-lights a comparison.
fn body_regions_at_layer(output: &SupportGeometryOutput, layer: i32) -> Vec<ExPolygon> {
    let regions: Vec<ExPolygon> = output
        .entries()
        .iter()
        .filter(|e| e.global_layer_index == layer)
        .flat_map(|e| e.roles.iter())
        .filter(|r| r.role == SupportPlanRole::SupportBody)
        .flat_map(|r| r.regions.iter().cloned())
        .collect();
    assert!(
        !regions.is_empty(),
        "no SupportBody regions at layer {layer}: fixture produced no body geometry"
    );
    regions
}

/// Bounding box `(min_x, max_x, min_y, max_y)` in mm over every region point.
fn regions_bbox_mm(regions: &[ExPolygon]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut count = 0usize;
    for region in regions {
        for ring in std::iter::once(&region.contour).chain(region.holes.iter()) {
            for p in &ring.points {
                let x = p.x as f64 / slicer_ir::UNITS_PER_MM;
                let y = p.y as f64 / slicer_ir::UNITS_PER_MM;
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                count += 1;
            }
        }
    }
    assert!(count > 0, "bbox over an empty region set is vacuous");
    (min_x, max_x, min_y, max_y)
}

fn bbox_width_mm(bbox: (f64, f64, f64, f64)) -> f64 {
    bbox.1 - bbox.0
}

fn bbox_height_mm(bbox: (f64, f64, f64, f64)) -> f64 {
    bbox.3 - bbox.2
}

fn entries_above_layer_zero(
    output: &SupportGeometryOutput,
) -> Vec<slicer_sdk::prepass_types::SupportPlanEntry> {
    output
        .entries()
        .iter()
        .filter(|e| e.global_layer_index > 0)
        .cloned()
        .collect()
}

/// AC-1: the manifest declares both keys with canonical's defaults, and
/// `SupportPlanner::from_config` treats them as contract-required reads.
#[test]
fn brim_keys_are_declared_and_required() {
    // Behavioral half: each key is required. Rebuild the bound-view-shaped
    // map without one key at a time; from_config must refuse it.
    for absent in ["tree_support_auto_brim", "tree_support_brim_width"] {
        let config = brim_config(&[]);
        let mut values: HashMap<ConfigKey, ConfigValue> = config
            .iter_entries()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        values.remove(absent);
        assert!(
            SupportPlanner::from_config(&ConfigView::from_map(values)).is_err(),
            "from_config must reject a bound view missing {absent}"
        );
    }
    // The keys are read, not merely present: the literal width drives the
    // formula output when auto brim is off, and the auto formula applies when
    // it is on (hand-derived value, see module doc).
    let literal = SupportPlanner::from_config(&brim_config(&[
        ("tree_support_auto_brim", ConfigValue::Bool(false)),
        ("tree_support_brim_width", ConfigValue::Float(1.5)),
    ]))
    .expect("from_config with both keys");
    assert!(
        (literal.first_layer_brim_mm(0.4, 4.0) - 1.5).abs() < 1e-6,
        "literal width must be used verbatim when auto brim is off"
    );
    let automatic = SupportPlanner::from_config(&brim_config(&[])).expect("from_config");
    assert!(
        (automatic.first_layer_brim_mm(0.4, 4.0) - 5.0).abs() < 1e-4,
        "auto formula must apply when auto brim is on"
    );

    // Declaration half: the module manifest carries both keys with
    // canonical's defaults (bool default true; float default 3.0, min 0.0,
    // no max). // test-quality: manifest-declaration pin — the manifest is a
    // data contract the host parses, not code under test; the behavioral half
    // above proves the keys are required and consumed, and
    // `cargo xtask gen-config-docs --check` independently gates that the
    // declaration feeds the generated config reference.
    let manifest = std::fs::read_to_string(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tree-support-planner.toml"
    ))
    .expect("module manifest readable");
    let section = |key: &str| -> String {
        let header = format!("[config.schema.{key}]");
        let start = manifest
            .find(&header)
            .unwrap_or_else(|| panic!("manifest missing {header}"));
        let rest = &manifest[start + header.len()..];
        let end = rest.find("[config.schema.").unwrap_or(rest.len());
        rest[..end].to_string()
    };
    let auto = section("tree_support_auto_brim");
    assert!(
        auto.contains("type    = \"bool\""),
        "auto brim type: {auto}"
    );
    assert!(auto.contains("default = true"), "auto brim default: {auto}");
    let width = section("tree_support_brim_width");
    assert!(
        width.contains("type    = \"float\""),
        "brim width type: {width}"
    );
    assert!(
        width.contains("default = 3.0"),
        "brim width default: {width}"
    );
    assert!(width.contains("min     = 0.0"), "brim width min: {width}");
    assert!(
        !width.contains("max"),
        "canonical declares no max for tree_support_brim_width: {width}"
    );
}

/// AC-2: `first_layer_brim_mm` matches hand-derived canonical values.
#[test]
fn first_layer_brim_formula() {
    let auto = SupportPlanner::from_config(&brim_config(&[])).expect("from_config");
    // brim = max(2.0, min(radius + 0.5 * dist / radius, 12.0) - radius).
    // (0.4, 4.0): 0.4 + 5.0 = 5.4 -> min 12 -> 5.4 - 0.4 = 5.0 -> floor 2 = 5.0.
    assert!((auto.first_layer_brim_mm(0.4, 4.0) - 5.0).abs() < 1e-4);
    // (0.4, 40.0): 0.4 + 50.0 = 50.4 -> clamped to 12 -> 12 - 0.4 = 11.6.
    assert!((auto.first_layer_brim_mm(0.4, 40.0) - 11.6).abs() < 1e-4);
    // (2.0, 0.0): 2.0 + 0 = 2.0 -> 2.0 - 2.0 = 0 -> floored at MIN 2.0.
    assert!((auto.first_layer_brim_mm(2.0, 0.0) - 2.0).abs() < 1e-6);
    // Zero-radius guard: canonical divides by `scale * branch_radius ==
    // radius` and would divide by zero; the port returns the literal width
    // (manifest default 3.0 here). Unreachable from the emit pass.
    assert!((auto.first_layer_brim_mm(0.0, 4.0) - 3.0).abs() < 1e-6);

    // Literal mode: the width is used verbatim and unclamped — canonical
    // applies no floor to it, so 0.0 stays 0.0 (AC-N2's no-op precondition).
    let literal = SupportPlanner::from_config(&brim_config(&[
        ("tree_support_auto_brim", ConfigValue::Bool(false)),
        ("tree_support_brim_width", ConfigValue::Float(1.5)),
    ]))
    .expect("from_config");
    assert!((literal.first_layer_brim_mm(0.4, 4.0) - 1.5).abs() < 1e-6);
    assert!((literal.first_layer_brim_mm(2.0, 0.0) - 1.5).abs() < 1e-6);
    let zero = SupportPlanner::from_config(&brim_config(&[
        ("tree_support_auto_brim", ConfigValue::Bool(false)),
        ("tree_support_brim_width", ConfigValue::Float(0.0)),
    ]))
    .expect("from_config");
    assert_eq!(zero.first_layer_brim_mm(0.4, 4.0), 0.0);
}

/// AC-3: with auto brim on, the layer-0 SupportBody cross-section widens by
/// exactly `2 * 5.0 mm` per axis against the un-brimmed run, and every layer
/// above 0 is byte-identical.
#[test]
fn auto_brim_widens_layer_zero_only() {
    let square = || vec![tiny_overhang_square(50.1, 50.1)];
    let brimmed = run_candidate_plan(&[], square());
    let plain = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        square(),
    );

    let plain_regions = body_regions_at_layer(&plain, 0);
    // Fine-resolution witness: avg_node_per_layer = 1 <= 200, so the drawn
    // cross-section is the 100-gon ellipse. The emitted region is that ellipse
    // unioned with the lone-node degenerate disc segment (a 16-gon of the same
    // radius, emitted because a single node has no MST edge), which is why the
    // contour carries more than 100 points; a coarse fixture would union a
    // 4-point quad with the disc and produce far fewer.
    let counts: Vec<usize> = plain_regions
        .iter()
        .map(|r| r.contour.points.len())
        .collect();
    assert!(
        counts.iter().all(|&n| n >= 100),
        "fine fixture must draw 100-gon cross-sections, got contour sizes {counts:?}"
    );
    let plain_bbox = regions_bbox_mm(&plain_regions);
    assert!(
        (bbox_width_mm(plain_bbox) - 0.8).abs() <= 0.02,
        "un-brimmed layer-0 width must be the bare 0.8 mm disc: {plain_bbox:?}"
    );

    let brimmed_bbox = regions_bbox_mm(&body_regions_at_layer(&brimmed, 0));
    // Hand-derived expectation: brim = 5.0 mm (module doc), so each axis grows
    // by 2 * 5.0 = 10.0 mm; the 0.02 tolerance covers the 100-gon miter
    // excess w / cos(pi/100) (~+0.005 mm at w = 5) and integer-unit rounding.
    let width_delta = bbox_width_mm(brimmed_bbox) - bbox_width_mm(plain_bbox);
    let height_delta = bbox_height_mm(brimmed_bbox) - bbox_height_mm(plain_bbox);
    assert!(
        (width_delta - 10.0).abs() <= 0.02,
        "layer-0 width delta must be 2 * brim = 10.0 mm, got {width_delta}"
    );
    assert!(
        (height_delta - 10.0).abs() <= 0.02,
        "layer-0 height delta must be 2 * brim = 10.0 mm, got {height_delta}"
    );

    // The brim touches object layer 0 only.
    assert_eq!(
        entries_above_layer_zero(&brimmed),
        entries_above_layer_zero(&plain),
        "every layer above 0 must be byte-identical between brimmed and un-brimmed runs"
    );
}

/// AC-4: with auto brim off, the literal width is used instead of the formula.
#[test]
fn literal_brim_width() {
    let square = || vec![tiny_overhang_square(50.1, 50.1)];
    let brimmed = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(1.0)),
        ],
        square(),
    );
    let plain = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        square(),
    );
    let plain_bbox = regions_bbox_mm(&body_regions_at_layer(&plain, 0));
    let brimmed_bbox = regions_bbox_mm(&body_regions_at_layer(&brimmed, 0));
    let width_delta = bbox_width_mm(brimmed_bbox) - bbox_width_mm(plain_bbox);
    let height_delta = bbox_height_mm(brimmed_bbox) - bbox_height_mm(plain_bbox);
    assert!(
        (width_delta - 2.0).abs() <= 0.02,
        "literal 1.0 mm brim must widen each axis by 2.0 mm, got {width_delta}"
    );
    assert!(
        (height_delta - 2.0).abs() <= 0.02,
        "literal 1.0 mm brim must widen each axis by 2.0 mm, got {height_delta}"
    );
}

/// AC-5: shape independence — with avg_node_per_layer forced over
/// `COARSE_CIRCLE_NODE_THRESHOLD` (201 contacts on one layer), the cross-section
/// is the rotated coarse quad and it is still brimmed. A brim suppressed on
/// the coarse path (e.g. by a `circle_resolution` guard) fails the
/// strictly-larger assertion.
#[test]
fn coarse_quad_cross_section_is_brimmed() {
    // 201 cell-aligned squares on one candidate layer -> 201 contacts on one
    // layer -> avg_node_per_layer = 201 > 200 -> CIRCLE_RESOLUTION_COARSE.
    let squares: Vec<ExPolygon> = (0..15i64)
        .flat_map(|i| (0..14i64).map(move |j| (i, j)))
        .take(201)
        .map(|(i, j)| cell_aligned_square(20 + 2 * i, 20 + 2 * j))
        .collect();
    assert_eq!(squares.len(), 201);

    let brimmed = run_candidate_plan(&[], squares.clone());
    let plain = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        squares,
    );

    let plain_regions = body_regions_at_layer(&plain, 0);
    // Coarseness witness: the un-brimmed cross-sections are the rotated
    // 4-point quads, not the fine fixture's 100-gons — otherwise this test
    // would not be exercising the coarse path at all.
    let counts: Vec<usize> = plain_regions
        .iter()
        .map(|r| r.contour.points.len())
        .collect();
    assert!(
        counts.iter().all(|&n| n == 4),
        "coarse fixture must draw 4-point quads, got contour sizes {counts:?}"
    );

    let plain_bbox = regions_bbox_mm(&plain_regions);
    let brimmed_bbox = regions_bbox_mm(&body_regions_at_layer(&brimmed, 0));
    let width_delta = bbox_width_mm(brimmed_bbox) - bbox_width_mm(plain_bbox);
    let height_delta = bbox_height_mm(brimmed_bbox) - bbox_height_mm(plain_bbox);
    // Hand-derived w = 5.0 mm (same layer-0 node parameters as the fine
    // fixture). A miter offset of the rotated quad moves each vertex out by
    // w / cos(pi/4) = w * sqrt(2) along its bisector, so the per-axis bbox
    // increase is bounded by 2 * w * sqrt(2); the fine 100-gon's increase
    // (~2 * w) sits well inside that bound, which is why the strictly-positive
    // assertion is the one that fails when the coarse path is not brimmed.
    let w = 5.0f64;
    let bound = 2.0 * w * 2.0f64.sqrt() + 0.02;
    assert!(
        width_delta > 0.0,
        "coarse quad must be brimmed (width delta {width_delta})"
    );
    assert!(
        height_delta > 0.0,
        "coarse quad must be brimmed (height delta {height_delta})"
    );
    assert!(
        width_delta <= bound,
        "width delta {width_delta} exceeds the quad miter bound {bound}"
    );
    assert!(
        height_delta <= bound,
        "height delta {height_delta} exceeds the quad miter bound {bound}"
    );
}

/// AC-N1: the brim is gated — no brim with raft layers, none on an
/// area-from-overhang (`ePolygon`) node, and none under the organic engine.
/// Each gate case carries a positive control proving the fixture responds to
/// the brim keys when the gate is open.
#[test]
fn brim_is_gated() {
    let square = || vec![tiny_overhang_square(50.1, 50.1)];
    let no_brim = [
        ("tree_support_auto_brim", ConfigValue::Bool(false)),
        ("tree_support_brim_width", ConfigValue::Float(0.0)),
    ];

    // (a) Raft gate: canonical's `m_raft_layers == 0` condition. With
    // `support_raft_layers = 1` the auto-brim run must be byte-identical to
    // the zero-width run; the same pair at raft = 0 must differ (control).
    let raft_auto = run_candidate_plan(&[("support_raft_layers", ConfigValue::Int(1))], square());
    let raft_plain = run_candidate_plan(
        &[
            ("support_raft_layers", ConfigValue::Int(1)),
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        square(),
    );
    assert!(
        raft_auto.raft_plan().is_some(),
        "raft fixture must emit a raft plan"
    );
    assert_eq!(
        raft_auto.entries(),
        raft_plain.entries(),
        "raft layers > 0 must suppress the brim entirely"
    );
    let open_auto = run_candidate_plan(&[], square());
    let open_plain = run_candidate_plan(&no_brim, square());
    assert_ne!(
        open_auto.entries(),
        open_plain.entries(),
        "control: without raft layers the same key pair must change the plan"
    );

    // (b) ePolygon gate: canonical's brim block lives in the `else` of
    // `if (node.type == ePolygon || ...)`, so a Hybrid contact whose area
    // comes from the overhang (area > 1 mm^2) takes no brim. The contact sits
    // at layer 0 (overhang at layer 1, `support_top_z_distance = 0` so the
    // gap-layer count is 0 and the contact is drawn, not virtual). This port
    // draws ePolygon nodes through the same circle path as circle nodes
    // (canonical's overhang draw branch is not ported), so the type exclusion
    // is what the gate asserts here.
    let layer_one_base = [("support_top_z_distance", ConfigValue::Float(0.0))];
    let large_overhang = || {
        vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(50.0, 50.0),
                    Point2::from_mm(54.0, 50.0),
                    Point2::from_mm(54.0, 54.0),
                    Point2::from_mm(50.0, 54.0),
                ],
            },
            holes: vec![],
        }]
    };
    // Polygon-typed contact (16 mm^2 overhang, hybrid style): gated. The auto
    // run uses the brim_config seeds (auto = true, width = 3.0).
    let mut poly_auto_extra: Vec<(&str, ConfigValue)> = layer_one_base.to_vec();
    poly_auto_extra.push(("support_style", ConfigValue::String("tree_hybrid".into())));
    let poly_auto = run_candidate_plan_at(&poly_auto_extra, large_overhang(), 1);
    let mut poly_plain_extra = poly_auto_extra.clone();
    poly_plain_extra.extend_from_slice(&no_brim);
    let poly_plain = run_candidate_plan_at(&poly_plain_extra, large_overhang(), 1);
    assert!(
        !poly_auto.entries().is_empty(),
        "ePolygon fixture must emit entries or the gate comparison is vacuous"
    );
    assert_eq!(
        poly_auto.entries(),
        poly_plain.entries(),
        "ePolygon (area-from-overhang) nodes must not be brimmed"
    );
    // Control: the same layer-1 placement with a tiny (<= 1 mm^2) circle
    // contact under tree_strong IS brimmed — the gate is the node type, not
    // the fixture.
    let mut circle_auto_extra: Vec<(&str, ConfigValue)> = layer_one_base.to_vec();
    circle_auto_extra.push(("support_style", ConfigValue::String("tree_strong".into())));
    let circle_auto = run_candidate_plan_at(
        &circle_auto_extra,
        vec![tiny_overhang_square(50.1, 50.1)],
        1,
    );
    let mut circle_plain_extra = circle_auto_extra.clone();
    circle_plain_extra.extend_from_slice(&no_brim);
    let circle_plain = run_candidate_plan_at(
        &circle_plain_extra,
        vec![tiny_overhang_square(50.1, 50.1)],
        1,
    );
    assert_ne!(
        circle_auto.entries(),
        circle_plain.entries(),
        "control: a circle-typed layer-0 contact must be brimmed"
    );

    // (c) Organic gate: the organic engine never reads either key, so plans
    // at both key values are identical. The mesh fixture must actually emit
    // entries, or the equality would be vacuous. Fixture mirrors
    // `organic_tree_engine_tdd`'s ramp case: a bed pillar plus a floating tip
    // whose underside is a genuine overhang.
    let organic_obj = || {
        box_mesh_object(
            "brim-organic",
            &[
                [2.0, 12.0, 0.0, 6.0, 16.0, 9.4],
                [12.0, 12.0, 9.0, 12.8, 12.8, 9.4],
            ],
        )
    };
    let organic_analysis = || SupportAnalysisView {
        family_assignments: vec![SupportFamilyAssignment {
            object_id: "brim-organic".into(),
            region_id: "0".into(),
            variant_chain: Vec::new(),
            family_id: "tree".into(),
        }],
        ..Default::default()
    };
    let organic_style = [
        ("support_style", ConfigValue::String("organic".into())),
        ("support_interface_top_layers", ConfigValue::Int(0)),
        ("support_interface_bottom_layers", ConfigValue::Int(0)),
    ];
    const ORGANIC_LAYERS: u32 = 47;
    let organic_auto = run_plan_n(
        &organic_style,
        organic_obj(),
        organic_analysis(),
        ORGANIC_LAYERS,
    );
    let mut organic_plain_extra: Vec<(&str, ConfigValue)> = organic_style.to_vec();
    organic_plain_extra.extend_from_slice(&no_brim);
    let organic_plain = run_plan_n(
        &organic_plain_extra,
        organic_obj(),
        organic_analysis(),
        ORGANIC_LAYERS,
    );
    assert!(
        !organic_auto.entries().is_empty(),
        "organic fixture must emit entries or the gate comparison is vacuous"
    );
    assert_eq!(
        organic_auto.entries(),
        organic_plain.entries(),
        "the organic engine must not read either brim key"
    );
}

/// AC-N2: with auto brim off and width 0.0 the offset is a true no-op — the
/// emitted polygons equal the gate-closed run exactly, with no empty polygon
/// and no degenerate contour.
#[test]
fn zero_brim_is_a_noop() {
    // Unit level: apply_brim returns its input unchanged for any
    // non-positive width (byte-identical, no clipper round-trip).
    let poly = tiny_overhang_square(0.0, 0.0);
    assert_eq!(
        apply_brim(poly.clone(), 0.0),
        poly,
        "zero width must be identity"
    );
    assert_eq!(
        apply_brim(poly.clone(), -1.0),
        poly,
        "negative width must be identity"
    );
    let widened = apply_brim(poly.clone(), 2.0);
    assert_ne!(widened, poly, "positive width must widen");
    let (w_min_x, w_max_x, _, _) = regions_bbox_mm(&[widened]);
    let (p_min_x, p_max_x, _, _) = regions_bbox_mm(&[poly]);
    assert!(
        (w_max_x - w_min_x) > (p_max_x - p_min_x),
        "positive brim must grow the bbox"
    );

    // Pipeline level: gate open (raft = 0) with width 0.0 must equal the
    // gate-closed run (raft = 1) entry-for-entry; a non-no-op zero width
    // (clipper round-trip drift, or an empty offset result replacing the
    // ellipse) would break the equality or empty the layer-0 body.
    let square = || vec![tiny_overhang_square(50.1, 50.1)];
    let zero_open = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        square(),
    );
    let zero_closed = run_candidate_plan(
        &[
            ("support_raft_layers", ConfigValue::Int(1)),
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(0.0)),
        ],
        square(),
    );
    assert_eq!(
        zero_open.entries(),
        zero_closed.entries(),
        "zero brim width must be a byte-identical no-op"
    );
    let regions = body_regions_at_layer(&zero_open, 0);
    for region in &regions {
        assert!(
            region.contour.points.len() >= 3,
            "no degenerate contour under zero brim"
        );
        for window in region.contour.points.windows(2) {
            assert!(
                window[0] != window[1],
                "no zero-length contour edge under zero brim"
            );
        }
    }
    // Control: a non-zero literal width on the same fixture does change the
    // plan, so the equality above is not vacuous.
    let one_mm = run_candidate_plan(
        &[
            ("tree_support_auto_brim", ConfigValue::Bool(false)),
            ("tree_support_brim_width", ConfigValue::Float(1.0)),
        ],
        square(),
    );
    assert_ne!(
        zero_open.entries(),
        one_mm.entries(),
        "control: a 1.0 mm literal brim must change the layer-0 plan"
    );
}
