#![allow(missing_docs)]
//! Packet 63 — `infill-gap-fill` acceptance tests (AC-1 to AC-6, AC-12 to
//! AC-15, AC-N1, AC-N4).
//!
//! Every expected value is hand-derived from canonical `Fill::_create_gap_fill`
//! (`FillBase.cpp`) and `thick_polyline_to_extrusion_paths_2`
//! (`VariableWidth.cpp`); the derivations are in the comments beside them.
//!
//! Shared arithmetic, with `w` the point width and `h` the effective layer
//! height:
//!
//! - spacing `s(w, h) = w - h * (1 - PI/4)` (canonical `Flow::spacing`), and
//!   `1 - PI/4 = 0.214602`;
//! - coverage half-width `c = 0.5 * s`;
//! - band `min = 0.12 * s`, `max = 2 * s`;
//! - emitted width `w_out = w_spine + h * (1 - PI/4)`.

use std::collections::HashMap;

use infill_gap_fill::classify::GapFillTarget;
use infill_gap_fill::emit::{BandLimits, INSET_OVERLAP_TOLERANCE};
use infill_gap_fill::InfillGapFill;
use slicer_core::flow::{flow_to_width, line_width_to_spacing};
use slicer_core::polygon_ops::{self, OffsetJoinType};
use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionPath3D, ExtrusionRole, InfillRegion, Point2,
    Point2WithWidth, Point3WithWidth, Polygon, ThickPolyline,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::error::ModuleError;
use slicer_sdk::test_support::fixtures::PerimeterRegionViewBuilder;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::PerimeterRegionView;

/// `1 - PI/4`, the rounded-cross-section width/spacing offset.
const PI_QUARTER: f32 = 0.21460184;

fn spacing(width: f32, height: f32) -> f32 {
    width - height * PI_QUARTER
}

/// A closed axis-aligned rectangle ExPolygon, counter-clockwise, from
/// millimetre bounds.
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

fn linear_path(role: ExtrusionRole, points: &[(f32, f32)], width: f32) -> ExtrusionPath3D {
    // exhaustive: the fixture pins every path field so the re-emit contract holds
    ExtrusionPath3D {
        points: points
            .iter()
            .map(|&(x, y)| {
                // exhaustive: fixture point carries every Point3WithWidth field
                Point3WithWidth {
                    x,
                    y,
                    z: 0.0,
                    width,
                    flow_factor: 1.0,
                    overhang_quartile: None,
                    dist_to_top_mm: 0.0,
                    overhang_distance_mm: None,
                }
            })
            .collect(),
        role,
        speed_factor: 1.0,
        tool_index: None,
        order_lock: None,
    }
}

/// The module-level config every fixture starts from: all four role widths at
/// `0.4`, `line_width = 0.4`, `infill_overlap` at the canonical default.
fn base_config(target: &str) -> ConfigView {
    ConfigView::from_map(HashMap::from([
        (
            "gap_fill_target".to_string(),
            ConfigValue::String(target.to_string()),
        ),
        ("filter_out_gap_fill".to_string(), ConfigValue::Float(0.5)),
        ("infill_overlap".to_string(), ConfigValue::Float(0.45)),
        ("line_width".to_string(), ConfigValue::Float(0.4)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
        (
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
        (
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.4),
        ),
    ]))
}

fn prior_region(region_id: u64, solid: Vec<ExtrusionPath3D>) -> InfillRegion {
    InfillRegion {
        object_id: "obj-0".to_string(),
        region_id,
        solid_infill: solid,
        ..Default::default()
    }
}

fn run_at(
    layer_index: u32,
    module_config: &ConfigView,
    views: &[PerimeterRegionView],
    prior: &[InfillRegion],
) -> Result<InfillOutputBuilder, ModuleError> {
    let module = <InfillGapFill as LayerModule>::from_config(module_config)?;
    let mut output = InfillOutputBuilder::new();
    module.run_infill_postprocess(layer_index, views, prior, &mut output, module_config)?;
    Ok(output)
}

/// Every fixture runs at layer 1 unless it is about the first-layer width
/// override: `resolve_role_width` short-circuits to `initial_layer_line_width`
/// at layer 0, which would mask the role key each AC names.
fn run_with(
    module_config: &ConfigView,
    views: &[PerimeterRegionView],
    prior: &[InfillRegion],
) -> Result<InfillOutputBuilder, ModuleError> {
    run_at(1, module_config, views, prior)
}

fn gap_paths(output: &InfillOutputBuilder) -> Vec<&ExtrusionPath3D> {
    output
        .solid_paths()
        .iter()
        .filter(|path| path.role == ExtrusionRole::GapFill)
        .collect()
}

/// Count the `GapFill` paths attributed to `region_id` by the output builder.
fn gap_count_for(output: &InfillOutputBuilder, region_id: u64) -> usize {
    output
        .solid_paths()
        .iter()
        .zip(output.solid_path_origins())
        .filter(|(path, _)| path.role == ExtrusionRole::GapFill)
        .filter(|(_, origin)| {
            origin
                .as_ref()
                .is_some_and(|origin| origin.region_id == region_id)
        })
        .count()
}

/// Union of the spacing footprints of the given paths (canonical
/// `polygons_covered_by_spacing`), used by the conservation assertions.
fn path_footprints(paths: &[&ExtrusionPath3D], height: f32) -> Vec<ExPolygon> {
    let mut out = Vec::new();
    for path in paths {
        let polyline: Vec<Point2> = path
            .points
            .iter()
            .map(|point| Point2::from_mm(point.x, point.y))
            .collect();
        let width = path.points[0].width;
        let delta = 0.5 * spacing(width, height);
        out.extend(polygon_ops::offset_open_polylines(
            &[polyline],
            f64::from(delta),
        ));
    }
    polygon_ops::union_ex(&out)
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(polygon_ops::expolygon_area).sum::<f64>() / 1e8
}

/// Length of any part of `paths` that falls inside `clip`, in millimetres.
/// `clip_polylines` is the segment/rectangle intersection test: a medial-axis
/// spine may pass through a region without any vertex inside it.
fn length_inside(paths: &[&ExtrusionPath3D], clip: &ExPolygon) -> f64 {
    let polylines: Vec<Vec<Point2>> = paths
        .iter()
        .map(|path| {
            path.points
                .iter()
                .map(|point| Point2::from_mm(point.x, point.y))
                .collect()
        })
        .collect();
    let pieces = polygon_ops::clip_polylines(&polylines, std::slice::from_ref(clip));
    pieces
        .iter()
        .map(|piece| {
            piece
                .windows(2)
                .map(|pair| {
                    let dx = (pair[1].x - pair[0].x) as f64;
                    let dy = (pair[1].y - pair[0].y) as f64;
                    dx.hypot(dy)
                })
                .sum::<f64>()
        })
        .sum::<f64>()
        / 1e4
}

// ── AC-1 ───────────────────────────────────────────────────────────────────

/// AC-1: the main path on fixture F1.
///
/// F1 is `[0,10] x [-0.5,0.5]`, `h = 0.2`, one `TopSolidInfill` line
/// `(0,0)->(10,0)` of width `0.4`.
///
/// - `s = 0.4 - 0.2 * 0.214602 = 0.357080`, coverage `|y| <= 0.178540`.
/// - Uncovered strips `0.321460` wide, so `min = 0.12 s = 0.042850` and
///   `max = 2 s = 0.714159` both admit them.
/// - Medial axis spine at `|y| = (0.178540 + 0.5)/2 = 0.339270`.
/// - Emitted width `0.321460 + 0.2 * 0.214602 = 0.364380`.
#[test]
fn f1_everywhere_fills_both_strips() {
    let f1 = rect(0.0, -0.5, 10.0, 0.5);
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![f1.clone()])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(1.0)
        .build();
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
    )];
    let config = base_config("everywhere");
    let output = run_with(&config, &[view], &prior).expect("module run");

    let gaps = gap_paths(&output);
    assert_eq!(gaps.len(), 2, "one GapFill path per uncovered strip");
    for path in &gaps {
        assert_eq!(path.speed_factor, 1.0);
        assert_eq!(path.tool_index, None);
        for point in &path.points {
            assert_eq!(point.z, 1.0, "gap paths are stamped at the region z");
            assert!(
                point.y.abs() > 0.178540,
                "gap vertex must lie outside fill coverage: {point:?}"
            );
            assert!(
                point.x >= -1e-3 && point.x <= 10.0 + 1e-3,
                "gap vertex must lie inside F1: {point:?}"
            );
            assert!((point.width - 0.364380).abs() < 0.005, "{point:?}");
        }
        for point in &path.points[1..path.points.len() - 1] {
            assert!(
                (point.y.abs() - 0.339270).abs() < 0.005,
                "interior spine at |y| = 0.339270: {point:?}"
            );
        }
        let length: f32 = path
            .points
            .windows(2)
            .map(|pair| {
                let dx = pair[1].x - pair[0].x;
                let dy = pair[1].y - pair[0].y;
                dx.hypot(dy)
            })
            .sum();
        assert!((9.0..=10.0).contains(&length), "path length {length}");
    }

    // Conservation: the uncovered area of F1 is 2 strips of 0.321460 x 10 =
    // 6.4292 mm^2. The emitted paths' own spacing footprints must reclaim all
    // but 10 % of it.
    let fill = linear_path(
        ExtrusionRole::TopSolidInfill,
        &[(0.0, 0.0), (10.0, 0.0)],
        0.4,
    );
    let mut covered = path_footprints(&[&fill], 0.2);
    covered.extend(path_footprints(&gaps, 0.2));
    let covered = polygon_ops::union_ex(&covered);
    let residual = area_mm2(&polygon_ops::difference_ex(&[f1], &covered));
    assert!(
        residual <= 0.64292,
        "residual uncovered area {residual} must stay within 10 % of 6.4292 mm^2"
    );
}

// ── AC-2 ───────────────────────────────────────────────────────────────────

/// AC-2: the `gap_fill_target` scope matrix over seven disjoint F1 clones.
///
/// Region *k* (A = 0 …) is F1 translated by `+20 k` mm in x; the regions are
/// spatially disjoint, so object-wide clipping gives each ExPolygon only its
/// own region's line.
#[test]
fn target_scope_matrix() {
    struct RegionSpec {
        role: ExtrusionRole,
        top: Option<Option<u8>>,
        bottom: Option<Option<u8>>,
        internal: bool,
        has_path: bool,
    }
    let specs = [
        // A: exposed top surface.
        RegionSpec {
            role: ExtrusionRole::TopSolidInfill,
            top: Some(Some(0)),
            bottom: None,
            internal: false,
            has_path: true,
        },
        // B: top bucket at shell depth 2 = canonical stInternalSolid.
        RegionSpec {
            role: ExtrusionRole::InternalSolidInfill,
            top: Some(Some(2)),
            bottom: None,
            internal: false,
            has_path: true,
        },
        // C: the internal-solid bucket.
        RegionSpec {
            role: ExtrusionRole::InternalSolidInfill,
            top: None,
            bottom: None,
            internal: true,
            has_path: true,
        },
        // D: exposed bottom surface.
        RegionSpec {
            role: ExtrusionRole::BottomSolidInfill,
            top: None,
            bottom: Some(Some(0)),
            internal: false,
            has_path: true,
        },
        // E: bridge areas are never gap-filled.
        RegionSpec {
            role: ExtrusionRole::BridgeInfill,
            top: None,
            bottom: None,
            internal: false,
            has_path: true,
        },
        // F: sparse at 20 % is never an stInternalSolid group.
        RegionSpec {
            role: ExtrusionRole::SparseInfill,
            top: None,
            bottom: None,
            internal: false,
            has_path: true,
        },
        // G: a top surface that received no fill lines.
        RegionSpec {
            role: ExtrusionRole::TopSolidInfill,
            top: Some(Some(0)),
            bottom: None,
            internal: false,
            has_path: false,
        },
    ];

    let mut views = Vec::new();
    let mut prior = Vec::new();
    for (index, spec) in specs.iter().enumerate() {
        let offset = 20.0 * index as f32;
        let shape = rect(offset, -0.5, offset + 10.0, 0.5);
        let mut builder = PerimeterRegionViewBuilder::new()
            .region_id(index as u64 + 1)
            .effective_layer_height(0.2)
            .z(0.2);
        if let Some(top) = spec.top {
            builder = builder
                .top_solid_fill(vec![shape.clone()])
                .top_shell_index(top);
        }
        if let Some(bottom) = spec.bottom {
            builder = builder
                .bottom_solid_fill(vec![shape.clone()])
                .bottom_shell_index(bottom);
        }
        if spec.internal {
            builder = builder.internal_solid_fill(vec![shape.clone()]);
        }
        if index == 4 {
            builder = builder.bridge_areas(vec![shape.clone()]);
        }
        if index == 5 {
            builder = builder.sparse_infill_area(vec![shape.clone()]);
        }
        views.push(builder.build());
        prior.push(prior_region(
            index as u64 + 1,
            if spec.has_path {
                vec![linear_path(
                    spec.role.clone(),
                    &[(offset, 0.0), (offset + 10.0, 0.0)],
                    0.4,
                )]
            } else {
                Vec::new()
            },
        ));
    }

    // Expected GapFill counts per region, from the D5 gating table.
    let expectations: [(&str, [usize; 7]); 3] = [
        ("nowhere", [0, 0, 0, 0, 0, 0, 0]),
        ("topbottom", [2, 0, 0, 2, 0, 0, 0]),
        ("everywhere", [2, 2, 2, 2, 0, 0, 0]),
    ];
    for (target, expected) in expectations {
        let config = base_config(target);
        let output = run_with(&config, &views, &prior).expect("module run");
        for (index, want) in expected.iter().enumerate() {
            assert_eq!(
                gap_count_for(&output, index as u64 + 1),
                *want,
                "gap_fill_target = {target}, region {}",
                (b'A' + index as u8) as char
            );
        }
    }
}

// ── AC-3 ───────────────────────────────────────────────────────────────────

/// AC-3: `filter_out_gap_fill` drops chains shorter than its value.
///
/// F1 plus a second top ExPolygon `[20,21.5] x [-0.5,0.5]` with its own line:
/// its two strips are 1.5 mm long, so `3.0` keeps only F1's two 10 mm chains.
#[test]
fn length_filter_drops_short_chains() {
    let small = rect(20.0, -0.5, 21.5, 0.5);
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![rect(0.0, -0.5, 10.0, 0.5), small])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let prior = vec![prior_region(
        1,
        vec![
            linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(0.0, 0.0), (10.0, 0.0)],
                0.4,
            ),
            linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(20.0, 0.0), (21.5, 0.0)],
                0.4,
            ),
        ],
    )];
    for (filter, expected) in [(0.0, 4), (0.5, 4), (3.0, 2)] {
        let mut fields = HashMap::new();
        fields.insert(
            "filter_out_gap_fill".to_string(),
            ConfigValue::Float(filter),
        );
        for (key, value) in [
            ("gap_fill_target", ConfigValue::String("everywhere".into())),
            ("infill_overlap", ConfigValue::Float(0.45)),
            ("line_width", ConfigValue::Float(0.4)),
            ("initial_layer_line_width", ConfigValue::Float(0.4)),
            ("top_surface_line_width", ConfigValue::Float(0.4)),
            ("internal_solid_infill_line_width", ConfigValue::Float(0.4)),
        ] {
            fields.insert(key.to_string(), value);
        }
        let config = ConfigView::from_map(fields);
        let output = run_with(&config, std::slice::from_ref(&view), &prior).expect("module run");
        let gaps = gap_paths(&output);
        assert_eq!(
            gaps.len(),
            expected,
            "filter_out_gap_fill = {filter} path count"
        );
        if filter == 3.0 {
            for path in &gaps {
                let length: f32 = path
                    .points
                    .windows(2)
                    .map(|pair| (pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y))
                    .sum();
                assert!(length > 9.0, "survivors are the F1 chains: {length}");
            }
        }
    }
}

// ── AC-4 ───────────────────────────────────────────────────────────────────

/// AC-4 (height half): the same fixture at `h = 0.3`.
///
/// `s = 0.4 - 0.3 * 0.214602 = 0.335619`, coverage `|y| <= 0.167810`, strip
/// `0.332190`, emitted width `0.332190 + 0.064381 = 0.396571` — distinct from
/// AC-1's `0.364380`, which is what catches a missing `h * (1 - PI/4)` term.
#[test]
fn width_conversion_follows_layer_height() {
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![rect(0.0, -0.5, 10.0, 0.5)])
        .top_shell_index(Some(0))
        .effective_layer_height(0.3)
        .z(0.6)
        .build();
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
    )];
    let config = base_config("everywhere");
    let output = run_with(&config, &[view], &prior).expect("module run");
    let gaps = gap_paths(&output);
    assert_eq!(gaps.len(), 2);
    for path in &gaps {
        for point in &path.points {
            assert_eq!(point.z, 0.6);
            assert!(
                (point.width - 0.396571).abs() < 0.005,
                "width at h=0.3: {point:?}"
            );
        }
    }
}

/// AC-4 (grouping half): canonical `thick_polyline_to_extrusion_paths_2` on a
/// ramped polyline `(0,0,w 0.10) -> (10,0,w 0.32)` at `h = 0.2`.
///
/// The tolerance is 0.05 mm, so the 0.22 mm ramp splits into
/// `ceil(0.22/0.05) = 5` sub-lines; every resulting group is constant-width,
/// widths strictly increase, each equals its length-weighted mean thickness
/// `+ 0.2 * 0.214602 = +0.042920`, and the summed length is 10.0 mm.
#[test]
fn width_conversion_groups_a_ramp() {
    let thick = ThickPolyline {
        points: vec![
            Point2WithWidth {
                x: 0.0,
                y: 0.0,
                width: 0.10,
            },
            Point2WithWidth {
                x: 10.0,
                y: 0.0,
                width: 0.32,
            },
        ],
    };
    let groups =
        slicer_core::variable_width::thick_polyline_to_extrusion_paths_2(&thick, 0.05, 0.2);
    assert!(
        groups.len() >= 3,
        "a 0.22 mm ramp must split into >= 3 groups, got {}",
        groups.len()
    );
    let mut previous = f32::NEG_INFINITY;
    let mut total_length = 0.0_f64;
    for group in &groups {
        assert!(group.len() >= 2, "a group needs two points");
        let width = group[0].width;
        for point in group {
            assert_eq!(point.width, width, "each group has constant width");
        }
        assert!(width > previous, "widths must strictly increase");
        previous = width;

        // Length-weighted mean of the group's own segment thicknesses.
        let mut length = 0.0_f64;
        let mut weighted = 0.0_f64;
        for pair in group.windows(2) {
            let segment = f64::from((pair[1].x - pair[0].x).hypot(pair[1].y - pair[0].y));
            let mean =
                (f64::from(pair[0].width - 0.042920) + f64::from(pair[1].width - 0.042920)) / 2.0;
            length += segment;
            weighted += segment * mean;
        }
        total_length += length;
        // The group carries `mean + h(1 - PI/4)`: recompute the thickness back
        // from the emitted width and compare with the group mean.
        let mean = weighted / length;
        let expected = flow_to_width(mean as f32, 0.2);
        assert!(
            (width - expected).abs() < 1e-4,
            "group width {width} must equal mean thickness {mean} + 0.042920 = {expected}"
        );
    }
    assert!(
        (total_length - 10.0).abs() < 1e-4,
        "grouped path length {total_length} must be 10.0 mm"
    );
}

// ── AC-5 ───────────────────────────────────────────────────────────────────

/// AC-5: a per-region `gap_fill_target` overrides the module value.
///
/// Global `everywhere`; region A's view says `nowhere`, region B's says
/// nothing. Expected: A 0, B 2.
#[test]
fn region_config_overrides_target() {
    let shape_a = rect(0.0, -0.5, 10.0, 0.5);
    let shape_b = rect(20.0, -0.5, 30.0, 0.5);
    let view_a = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![shape_a])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .config(ConfigView::from_map(HashMap::from([(
            "gap_fill_target".to_string(),
            ConfigValue::String("nowhere".to_string()),
        )])))
        .build();
    let view_b = PerimeterRegionViewBuilder::new()
        .region_id(2)
        .top_solid_fill(vec![shape_b])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let prior = vec![
        prior_region(
            1,
            vec![linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(0.0, 0.0), (10.0, 0.0)],
                0.4,
            )],
        ),
        prior_region(
            2,
            vec![linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(20.0, 0.0), (30.0, 0.0)],
                0.4,
            )],
        ),
    ];
    let config = base_config("everywhere");
    let output = run_with(&config, &[view_a, view_b], &prior).expect("module run");
    assert_eq!(gap_count_for(&output, 1), 0, "region A says nowhere");
    assert_eq!(gap_count_for(&output, 2), 2, "region B inherits everywhere");
}

// ── AC-6 ───────────────────────────────────────────────────────────────────

/// AC-6: the module re-emits `prior_infill` verbatim and only appends
/// `GapFill` under `everywhere`.
///
/// The prior region carries sparse (one with a global, bit-63 order lock),
/// solid and ironing paths plus a non-empty `variant_chain`.
#[test]
fn reemits_prior_verbatim() {
    let chain = vec![("material".to_string(), slicer_ir::PaintValue::ToolIndex(1))];
    let mut sparse = linear_path(ExtrusionRole::SparseInfill, &[(-0.0, 0.1), (5.0, 0.1)], 0.4);
    sparse.order_lock = Some(1 << 63);
    // exhaustive: the re-emit fixture pins every bucket on purpose.
    let prior = vec![InfillRegion {
        object_id: "obj-0".to_string(),
        region_id: 3,
        variant_chain: chain.clone(),
        sparse_infill: vec![sparse.clone()],
        solid_infill: vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
        ironing: vec![linear_path(
            ExtrusionRole::Ironing,
            &[(0.0, -0.2), (10.0, -0.2)],
            0.4,
        )],
        internal_bridge_infill: Vec::new(),
        narrow_internal_solid_fill: Vec::new(),
    }];
    let view = || {
        PerimeterRegionViewBuilder::new()
            .region_id(3)
            .variant_chain(chain.clone())
            .top_solid_fill(vec![rect(0.0, -0.5, 10.0, 0.5)])
            .top_shell_index(Some(0))
            .effective_layer_height(0.2)
            .z(0.2)
            .build()
    };

    let nowhere = base_config("nowhere");
    let output = run_with(&nowhere, &[view()], &prior).expect("module run");
    assert!(gap_paths(&output).is_empty(), "nowhere emits no GapFill");
    assert_eq!(output.sparse_paths(), prior[0].sparse_infill.as_slice());
    assert_eq!(
        output.solid_paths(),
        prior[0].solid_infill.as_slice(),
        "solid bucket must equal the prior, path for path"
    );
    assert_eq!(output.ironing_paths(), prior[0].ironing.as_slice());
    let origin = output.solid_path_origins()[0]
        .as_ref()
        .expect("solid paths carry the region origin");
    assert_eq!(origin.object_id, "obj-0");
    assert_eq!(origin.region_id, 3);
    assert_eq!(origin.variant_chain, chain);

    let everywhere = base_config("everywhere");
    let output = run_with(&everywhere, &[view()], &prior).expect("module run");
    let solid = output.solid_paths();
    assert_eq!(
        &solid[..prior[0].solid_infill.len()],
        prior[0].solid_infill.as_slice(),
        "the prior solid paths come first, unchanged"
    );
    let appended = &solid[prior[0].solid_infill.len()..];
    assert!(!appended.is_empty(), "everywhere appends GapFill paths");
    assert!(appended
        .iter()
        .all(|path| path.role == ExtrusionRole::GapFill));
    assert_eq!(output.sparse_paths(), prior[0].sparse_infill.as_slice());
    assert_eq!(output.ironing_paths(), prior[0].ironing.as_slice());
}

// ── AC-12 ──────────────────────────────────────────────────────────────────

/// Fixture `B(W, w)`: a top bucket `[0,10] x [-0.17, c + W]` whose lower edge
/// lies inside coverage, so the only uncovered strip is the upper one, of width
/// exactly `W`.
fn band_fixture(w: f32, strip_width: f32) -> (PerimeterRegionView, Vec<InfillRegion>) {
    let c = 0.5 * spacing(w, 0.2);
    let shape = rect(0.0, -0.17, 10.0, c + strip_width);
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![shape])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            w,
        )],
    )];
    (view, prior)
}

fn count_for_config(
    config: &ConfigView,
    view: &PerimeterRegionView,
    prior: &[InfillRegion],
) -> usize {
    let output = run_with(config, std::slice::from_ref(view), prior).expect("module run");
    gap_paths(&output).len()
}

/// AC-12: band edges at `w = 0.4`, and the `max` edge moved by each width key.
///
/// At `w = 0.4`, `s = 0.357080`, `min = 0.042850`, `max = 0.714159`:
/// `W = 0.050` -> 1, `W = 0.036` -> 0, `W = 0.700` -> 1, `W = 0.730` -> 0.
#[test]
fn band_boundaries_and_width_keys() {
    let config = base_config("everywhere");
    for (strip, expected) in [(0.050_f32, 1), (0.036, 0), (0.700, 1), (0.730, 0)] {
        let (view, prior) = band_fixture(0.4, strip);
        assert_eq!(
            count_for_config(&config, &view, &prior),
            expected,
            "strip W = {strip} at w = 0.4"
        );
    }

    // Each key moved from 0.4 to 0.45 on its own flips the 0.730 strip back on.
    let with = |key: &str, value: f64| {
        let mut fields = HashMap::new();
        for (name, entry) in [
            ("gap_fill_target", ConfigValue::String("everywhere".into())),
            ("filter_out_gap_fill", ConfigValue::Float(0.5)),
            ("infill_overlap", ConfigValue::Float(0.45)),
            ("line_width", ConfigValue::Float(0.4)),
            ("initial_layer_line_width", ConfigValue::Float(0.4)),
            ("top_surface_line_width", ConfigValue::Float(0.4)),
            ("internal_solid_infill_line_width", ConfigValue::Float(0.4)),
        ] {
            fields.insert(name.to_string(), entry);
        }
        fields.insert(key.to_string(), ConfigValue::Float(value));
        ConfigView::from_map(fields)
    };

    // The max edge at w = 0.45: s = 0.45 - 0.042920 = 0.407080 and
    // max = 0.814159, so a 0.730 strip now fits (it does not at w = 0.4).
    let (view, prior) = band_fixture(0.45, 0.730);
    assert_eq!(
        count_for_config(&with("top_surface_line_width", 0.45), &view, &prior),
        1,
        "a 0.730 strip fits under max = 0.814159 at w = 0.45"
    );

    // top_surface_line_width on the exposed top group.
    let (view, prior) = band_fixture(0.4, 0.730);
    assert_eq!(
        count_for_config(&with("top_surface_line_width", 0.45), &view, &prior),
        1
    );

    // internal_solid_infill_line_width on a shell-depth-2 top bucket, with
    // top_surface_line_width left at 0.4: the role reads its own key.
    let shape = {
        let c = 0.5 * spacing(0.4, 0.2);
        rect(0.0, -0.17, 10.0, c + 0.730)
    };
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::InternalSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
    )];
    let internal_view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![shape])
        .top_shell_index(Some(2))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    assert_eq!(
        count_for_config(
            &with("internal_solid_infill_line_width", 0.45),
            &internal_view,
            &prior
        ),
        1,
        "the internal-solid role reads internal_solid_infill_line_width"
    );
    assert_eq!(
        count_for_config(
            &with("top_surface_line_width", 0.45),
            &internal_view,
            &prior
        ),
        0,
        "top_surface_line_width must not size the internal-solid role"
    );

    // initial_layer_line_width applies at layer_index 0 only.
    let module =
        <InfillGapFill as LayerModule>::from_config(&with("initial_layer_line_width", 0.45))
            .expect("module");
    let mut layer0 = InfillOutputBuilder::new();
    let (view0, prior0) = band_fixture(0.4, 0.730);
    module
        .run_infill_postprocess(
            0,
            &[view0],
            &prior0,
            &mut layer0,
            &with("initial_layer_line_width", 0.45),
        )
        .expect("layer 0 run");
    assert_eq!(gap_paths(&layer0).len(), 1, "first layer uses 0.45");
    let mut layer1 = InfillOutputBuilder::new();
    let (view1, prior1) = band_fixture(0.4, 0.730);
    module
        .run_infill_postprocess(
            1,
            &[view1],
            &prior1,
            &mut layer1,
            &with("initial_layer_line_width", 0.45),
        )
        .expect("layer 1 run");
    assert_eq!(
        gap_paths(&layer1).len(),
        0,
        "layer 1 falls through to line_width = 0.4"
    );

    // line_width with every role width at the 0.0 auto sentinel.
    let mut auto = HashMap::from([
        (
            "gap_fill_target".to_string(),
            ConfigValue::String("everywhere".into()),
        ),
        ("filter_out_gap_fill".to_string(), ConfigValue::Float(0.5)),
        ("infill_overlap".to_string(), ConfigValue::Float(0.45)),
        ("line_width".to_string(), ConfigValue::Float(0.45)),
        (
            "initial_layer_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "top_surface_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
        (
            "internal_solid_infill_line_width".to_string(),
            ConfigValue::Float(0.0),
        ),
    ]);
    let auto_config = ConfigView::from_map(std::mem::take(&mut auto));
    let (view, prior) = band_fixture(0.45, 0.730);
    assert_eq!(
        count_for_config(&auto_config, &view, &prior),
        1,
        "every role width at 0.0 falls through to line_width = 0.45"
    );
}

// ── AC-13 ──────────────────────────────────────────────────────────────────

/// AC-13: `infill_overlap` sizes the clip band `b`.
///
/// `E1 = [0,10] x [-0.5, 0.05]` with `(0,0)->(10,0)`; `E2 = [0,10] x
/// [0.1,0.55]` with `(0,0.42)->(10,0.42)`; both width 0.4, `c = 0.178540`.
///
/// - `infill_overlap = 0.45`: `b = 0`, so `E2`'s coverage is only its own line
///   `[0.241460, 0.598540]`. The strip `[0.1, 0.241460]` is `0.141460` wide,
///   spine `y = 0.170730`, width `0.184380`.
/// - `infill_overlap = 1.0`: `b = 0.2`, `E2 (+) 0.2` contains `E1`'s line, so
///   `E2`'s coverage gains `|y| <= 0.178540`. The strip is
///   `[0.178540, 0.241460]` = `0.062920` wide, spine `y = 0.210000`, width
///   `0.105840`.
#[test]
fn infill_overlap_sizes_clip_band() {
    let e1 = rect(0.0, -0.5, 10.0, 0.05);
    let e2 = rect(0.0, 0.1, 10.0, 0.55);
    let view = || {
        PerimeterRegionViewBuilder::new()
            .region_id(1)
            .top_solid_fill(vec![e1.clone(), e2.clone()])
            .top_shell_index(Some(0))
            .effective_layer_height(0.2)
            .z(0.2)
            .build()
    };
    let prior = || {
        vec![prior_region(
            1,
            vec![
                linear_path(
                    ExtrusionRole::TopSolidInfill,
                    &[(0.0, 0.0), (10.0, 0.0)],
                    0.4,
                ),
                linear_path(
                    ExtrusionRole::TopSolidInfill,
                    &[(0.0, 0.42), (10.0, 0.42)],
                    0.4,
                ),
            ],
        )]
    };

    let with_overlap = |overlap: f64| {
        let mut fields = HashMap::new();
        for (name, entry) in [
            ("gap_fill_target", ConfigValue::String("everywhere".into())),
            ("filter_out_gap_fill", ConfigValue::Float(0.5)),
            ("line_width", ConfigValue::Float(0.4)),
            ("initial_layer_line_width", ConfigValue::Float(0.4)),
            ("top_surface_line_width", ConfigValue::Float(0.4)),
            ("internal_solid_infill_line_width", ConfigValue::Float(0.4)),
        ] {
            fields.insert(name.to_string(), entry);
        }
        fields.insert("infill_overlap".to_string(), ConfigValue::Float(overlap));
        ConfigView::from_map(fields)
    };

    // Two paths total: E1's lower strip (below its line) plus the E2 strip
    // this AC is about. Select the E2 one by `y > 0.05`.
    let e2_path = |gaps: &[&ExtrusionPath3D]| -> ExtrusionPath3D {
        gaps.iter()
            .find(|path| path.points[0].y > 0.05)
            .map(|path| (*path).clone())
            .expect("an E2 gap path")
    };

    let config = with_overlap(0.45);
    let output = run_with(&config, &[view()], &prior()).expect("module run");
    let gaps = gap_paths(&output);
    assert_eq!(gaps.len(), 2, "one strip in E1, one in E2 at b = 0");
    let path = e2_path(&gaps);
    for point in &path.points {
        assert!((point.width - 0.184380).abs() < 0.005, "{point:?}");
    }
    for point in &path.points[1..path.points.len() - 1] {
        assert!(
            (point.y - 0.170730).abs() < 0.005,
            "spine at y = 0.170730: {point:?}"
        );
    }

    let config = with_overlap(1.0);
    let output = run_with(&config, &[view()], &prior()).expect("module run");
    let gaps = gap_paths(&output);
    assert_eq!(
        gaps.len(),
        2,
        "one E1 strip, one narrower E2 strip at b = 0.2"
    );
    let path = e2_path(&gaps);
    for point in &path.points {
        assert!((point.width - 0.105840).abs() < 0.005, "{point:?}");
    }
    for point in &path.points[1..path.points.len() - 1] {
        assert!(
            (point.y - 0.210000).abs() < 0.005,
            "spine at y = 0.210000: {point:?}"
        );
    }
}

// ── AC-14 ──────────────────────────────────────────────────────────────────

/// AC-14 case 1: coverage is per ExPolygon, not per region.
///
/// `E1 = [0,10] x [-0.5,0.15]` with the only line; `E2 = [0,10] x [0.16,0.6]`
/// lies `0.16` mm away, beyond the coverage band (`c = 0.178540` reaches into
/// `E2` but the clip to `E2 (+) 0` is empty). So `E2` is skipped and only
/// `E1`'s lower strip is filled.
#[test]
fn coverage_is_per_expolygon() {
    let e1 = rect(0.0, -0.5, 10.0, 0.15);
    let e2 = rect(0.0, 0.16, 10.0, 0.6);
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![e1, e2])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
    )];
    let config = base_config("everywhere");
    let output = run_with(&config, &[view], &prior).expect("module run");
    let gaps = gap_paths(&output);
    assert_eq!(gaps.len(), 1, "E2 has no piece inside it, so it is skipped");
    for path in &gaps {
        for point in &path.points {
            assert!(
                point.y <= 0.155,
                "no gap vertex may reach into E2: {point:?}"
            );
            assert!(
                (point.y + 0.339270).abs() < 0.005,
                "the one path is E1's lower strip: {point:?}"
            );
        }
    }
}

/// AC-14 case 2: a neighbour reaching into an ExPolygon that has its own path.
///
/// `E2 = [0,10] x [0.16,0.95]` with `(0,0.75)->(10,0.75)`. Per-`E` coverage of
/// `E2` is `[0.571460, 0.928540]`; the lower strip `[0.16,0.571460]` is
/// `0.411460` wide (one path, spine `y = 0.365730`, width `0.454380`), and the
/// upper sliver `[0.928540, 0.95]` is `0.021460` wide — below `min`.
#[test]
fn coverage_is_per_expolygon_with_neighbour_piece() {
    let e1 = rect(0.0, -0.5, 10.0, 0.15);
    let e2 = rect(0.0, 0.16, 10.0, 0.95);
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![e1, e2])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let prior = vec![prior_region(
        1,
        vec![
            linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(0.0, 0.0), (10.0, 0.0)],
                0.4,
            ),
            linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(0.0, 0.75), (10.0, 0.75)],
                0.4,
            ),
        ],
    )];
    let config = base_config("everywhere");
    let output = run_with(&config, &[view], &prior).expect("module run");
    let gaps = gap_paths(&output);
    // E1's own lower strip plus E2's lower strip; this AC is about E2.
    assert_eq!(gaps.len(), 2, "one path in E1, one in E2");
    let e2 = gaps
        .iter()
        .find(|path| path.points[0].y > 0.16)
        .expect("an E2 gap path");
    for point in &e2.points {
        assert!(
            (point.width - 0.454380).abs() < 0.005,
            "region-wide coverage would give 0.435840: {point:?}"
        );
    }
    for point in &e2.points[1..e2.points.len() - 1] {
        assert!(
            (point.y - 0.365730).abs() < 0.005,
            "spine at y = 0.365730: {point:?}"
        );
    }
}

// ── AC-15 ──────────────────────────────────────────────────────────────────

/// Build region A (region_id 1, owns walls) and B (region_id 2, borrows A's).
fn wall_sharing_pair(
    a_fill: Vec<ExPolygon>,
    b_fill: Vec<ExPolygon>,
) -> (PerimeterRegionView, PerimeterRegionView) {
    let a = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(a_fill)
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .build();
    let b = PerimeterRegionViewBuilder::new()
        .region_id(2)
        .top_solid_fill(b_fill)
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .wall_source_region_id(Some(1))
        .build();
    (a, b)
}

/// AC-15 case 1: a linker-merged line crossing both siblings with no vertex on
/// the boundary.
///
/// A's bucket holds `(0,0)->(10,0)` (midpoint (5,0) in `E_B`); B's holds
/// `(4,0.42)->(10,0.42)`. Clipping gives `E_A` `(0,0)->(4,0)` and `E_B`
/// `(4,0)->(10,0)`.
///
/// - `E_A`: 2 paths at `|y| = 0.339270`, width `0.364380`.
/// - `E_B`: strips `[0.178540,0.241460]` (spine 0.21, width 0.105840) and
///   `[0.598540,0.75]` (spine 0.674270, width 0.194380); the lower sliver
///   `[-0.2,-0.178540]` is below `min`.
#[test]
fn linker_merged_lines_cover_every_crossed_expolygon() {
    let (a, b) = wall_sharing_pair(
        vec![rect(0.0, -0.5, 4.0, 0.5)],
        vec![rect(4.0, -0.2, 10.0, 0.75)],
    );
    let prior = vec![
        prior_region(
            1,
            vec![linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(0.0, 0.0), (10.0, 0.0)],
                0.4,
            )],
        ),
        prior_region(
            2,
            vec![linear_path(
                ExtrusionRole::TopSolidInfill,
                &[(4.0, 0.42), (10.0, 0.42)],
                0.4,
            )],
        ),
    ];
    let config = base_config("everywhere");
    let output = run_with(&config, &[a, b], &prior).expect("module run");
    assert_eq!(gap_count_for(&output, 1), 2, "E_A fills both strips");
    assert_eq!(gap_count_for(&output, 2), 2, "E_B fills both band strips");

    let gaps: Vec<&ExtrusionPath3D> = gap_paths(&output).into_iter().collect();
    assert!(!gaps.is_empty(), "population assertion before any loop");
    // No gap path of either region may print over A's line.
    let c = 0.5 * spacing(0.4, 0.2);
    let over_line = rect(0.0, -(c - 0.005), 10.0, c - 0.005);
    assert!(
        length_inside(&gaps, &over_line) < 1e-3,
        "no GapFill segment may pass within |y| < 0.173540"
    );

    // E_B's two spines and widths.
    let mut b_spines: Vec<f32> = Vec::new();
    for (path, origin) in output.solid_paths().iter().zip(output.solid_path_origins()) {
        if path.role != ExtrusionRole::GapFill {
            continue;
        }
        if origin.as_ref().is_some_and(|origin| origin.region_id == 2) {
            let spine = path.points[path.points.len() / 2].y;
            b_spines.push(spine);
            let expected_width = if (spine - 0.210000).abs() < 0.005 {
                0.105840
            } else {
                0.194380
            };
            for point in &path.points {
                assert!(
                    (point.width - expected_width).abs() < 0.005,
                    "spine {spine} width {} vs {expected_width}",
                    point.width
                );
            }
        }
    }
    b_spines.sort_by(|a, b| a.partial_cmp(b).expect("finite"));
    assert_eq!(b_spines.len(), 2);
    assert!((b_spines[0] - 0.210000).abs() < 0.005, "{b_spines:?}");
    assert!((b_spines[1] - 0.674270).abs() < 0.005, "{b_spines:?}");
}

/// AC-15 case 2: modifier B nested inside A (a ring).
///
/// `E_A` = `[2,8] x [4,6]` with hole `[3,7] x [4.2,5.8]`, `E_B` = the hole.
/// A's bucket holds `(2,5)->(8,5)` (midpoint in `E_B`) and `(2.5,4)->(2.5,6)`;
/// B's bucket is empty. `E_A` gets `(2,5)->(3,5)`, `(7,5)->(8,5)` and the
/// vertical segment; `E_B` gets `(3,5)->(7,5)`.
#[test]
fn linker_merged_lines_cover_nested_modifier() {
    let mut ring = rect(2.0, 4.0, 8.0, 6.0);
    let mut hole = rect(3.0, 4.2, 7.0, 5.8);
    hole.contour.points.reverse();
    ring.holes = vec![hole.contour.clone()];
    let (a, b) = wall_sharing_pair(vec![ring], vec![rect(3.0, 4.2, 7.0, 5.8)]);
    let prior = vec![
        prior_region(
            1,
            vec![
                linear_path(
                    ExtrusionRole::TopSolidInfill,
                    &[(2.0, 5.0), (8.0, 5.0)],
                    0.4,
                ),
                linear_path(
                    ExtrusionRole::TopSolidInfill,
                    &[(2.5, 4.0), (2.5, 6.0)],
                    0.4,
                ),
            ],
        ),
        prior_region(2, Vec::new()),
    ];
    let config = base_config("everywhere");
    let output = run_with(&config, &[a.clone(), b], &prior).expect("module run");

    let a_gaps: Vec<&ExtrusionPath3D> = output
        .solid_paths()
        .iter()
        .zip(output.solid_path_origins())
        .filter(|(path, origin)| {
            path.role == ExtrusionRole::GapFill
                && origin.as_ref().is_some_and(|origin| origin.region_id == 1)
        })
        .map(|(path, _)| path)
        .collect();
    let b_gaps: Vec<&ExtrusionPath3D> = output
        .solid_paths()
        .iter()
        .zip(output.solid_path_origins())
        .filter(|(path, origin)| {
            path.role == ExtrusionRole::GapFill
                && origin.as_ref().is_some_and(|origin| origin.region_id == 2)
        })
        .map(|(path, _)| path)
        .collect();

    assert!(
        !a_gaps.is_empty(),
        "E_A must emit at least one GapFill path"
    );
    assert_eq!(b_gaps.len(), 2, "E_B fills its two 0.621460 strips");
    for point in b_gaps.iter().flat_map(|path| path.points.iter()) {
        assert!(
            (point.width - 0.621460 - 0.042920).abs() < 0.005,
            "E_B strip width: {point:?}"
        );
    }

    // Neither region may print over A's merged line, shrunk by 0.005 mm.
    // `c = 0.5 * spacing(0.4, 0.2)` is A's coverage half-width, so the
    // forbidden band is 5 +- (c - 0.005).
    let c = 0.5 * spacing(0.4, 0.2);
    let line_band = rect(2.0, 5.0 - (c - 0.005), 8.0, 5.0 + (c - 0.005));
    assert!(
        length_inside(&a_gaps, &line_band) < 1e-3,
        "no E_A GapFill segment may cross A's line coverage"
    );
    assert!(
        length_inside(&b_gaps, &line_band) < 1e-3,
        "no E_B GapFill segment may cross A's line coverage"
    );
    let _ = a;
}

// ── AC-N1 / AC-N4 ──────────────────────────────────────────────────────────

/// AC-N1: an unknown `gap_fill_target` is fatal, names the value and the three
/// accepted values, and nothing is pushed.
#[test]
fn rejects_unknown_target() {
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![rect(0.0, -0.5, 10.0, 0.5)])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .config(ConfigView::from_map(HashMap::from([(
            "gap_fill_target".to_string(),
            ConfigValue::String("sometimes".to_string()),
        )])))
        .build();
    let prior = vec![prior_region(
        1,
        vec![linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, 0.0), (10.0, 0.0)],
            0.4,
        )],
    )];
    let config = base_config("everywhere");
    let module = <InfillGapFill as LayerModule>::from_config(&config).expect("module");
    let mut output = InfillOutputBuilder::new();
    let error = module
        .run_infill_postprocess(0, &[view], &prior, &mut output, &config)
        .expect_err("an unknown target is fatal");
    assert!(error.fatal, "the error must be fatal");
    for needle in ["sometimes", "everywhere", "topbottom", "nowhere"] {
        assert!(
            error.message.contains(needle),
            "message must name {needle}: {}",
            error.message
        );
    }
    assert!(output.solid_paths().is_empty(), "nothing may be pushed");
    assert!(output.sparse_paths().is_empty());
}

/// AC-N4: the absolute-width contract.
///
/// A percent form can only mean the host expansion was bypassed, so it is fatal
/// and names the key. The same key as `FloatOrPercent { value: 0.45,
/// is_percent: false }` is accepted and gives AC-12's `0.45` result.
#[test]
fn unexpanded_percent_width_is_fatal() {
    // Only the prior region is needed here; each iteration builds its own view.
    let (_, prior) = band_fixture(0.4, 0.730);
    for key in [
        "top_surface_line_width",
        "internal_solid_infill_line_width",
        "initial_layer_line_width",
    ] {
        let region_config = ConfigView::from_map(HashMap::from([(
            key.to_string(),
            ConfigValue::FloatOrPercent {
                value: 112.5,
                is_percent: true,
            },
        )]));
        let view = PerimeterRegionViewBuilder::new()
            .region_id(1)
            .top_solid_fill(vec![rect(0.0, -0.5, 10.0, 0.5)])
            .top_shell_index(Some(0))
            .effective_layer_height(0.2)
            .z(0.2)
            .config(region_config)
            .build();
        let config = base_config("everywhere");
        let module = <InfillGapFill as LayerModule>::from_config(&config).expect("module");
        let mut output = InfillOutputBuilder::new();
        let error = module
            .run_infill_postprocess(0, std::slice::from_ref(&view), &prior, &mut output, &config)
            .expect_err("an unexpanded percent width is fatal");
        assert!(
            error.message.contains(key),
            "message must name {key}: {}",
            error.message
        );
        assert!(output.solid_paths().is_empty(), "nothing may be pushed");
    }

    // The same key as an absolute float-or-percent is accepted and drives the
    // 0.45 band result (W = 0.730 now fits under max = 0.814159).
    let region_config = ConfigView::from_map(HashMap::from([(
        "top_surface_line_width".to_string(),
        ConfigValue::FloatOrPercent {
            value: 0.45,
            is_percent: false,
        },
    )]));
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![{
            let c = 0.5 * spacing(0.4, 0.2);
            rect(0.0, -0.17, 10.0, c + 0.730)
        }])
        .top_shell_index(Some(0))
        .effective_layer_height(0.2)
        .z(0.2)
        .config(region_config)
        .build();
    let config = base_config("everywhere");
    let output = run_with(&config, std::slice::from_ref(&view), &prior).expect("module run");
    assert_eq!(gap_paths(&output).len(), 1);
}

/// Regression for the Packet 63 visual-parity defect: canonical solid-fill
/// geometry (row spacing converted to the rounded-cross-section flow width,
/// `width = spacing + h * (1 - PI/4)`) tiles its region with no inter-line
/// sliver, so a fully covered solid block produces zero GapFill paths, while a
/// genuinely uncovered narrow pocket in the same group still receives GapFill
/// under `everywhere` and `topbottom` (and none under `nowhere`).
#[test]
fn canonical_solid_fill_has_no_inter_line_sliver_gap_fill_but_pockets_still_fill() {
    let layer_height = 0.2_f32;
    // 0.4 mm role width -> 0.357080 mm flow spacing -> 3571 integer units
    // (0.3571 mm). The emitted path width is the flow width of that spacing:
    // 0.3571 + 0.042920 = 0.400020 mm, so the 0.5*spacing footprint offset on
    // each side meets the next row exactly.
    let row_spacing = slicer_ir::units_to_mm(slicer_ir::mm_to_units(spacing(0.4, layer_height)));
    assert!(
        (row_spacing - 0.3571).abs() < 1e-6,
        "row spacing {row_spacing}"
    );
    let emitted_width = flow_to_width(row_spacing, layer_height);
    assert!(
        (emitted_width - 0.400020).abs() < 1e-5,
        "emitted width {emitted_width}"
    );
    assert!(
        (spacing(emitted_width, layer_height) - row_spacing).abs() < 1e-5,
        "flow spacing of the emitted width must equal the row spacing"
    );

    // Fully covered 20 mm square: 57 rows at the canonical adjusted spacing.
    let covered = rect(0.0, 0.0, 20.0, 20.0);
    let mut solid = Vec::new();
    for row in 0..=56 {
        let y = row as f32 * row_spacing;
        solid.push(linear_path(
            ExtrusionRole::TopSolidInfill,
            &[(0.0, y), (20.0, y)],
            emitted_width,
        ));
    }
    // Genuine unfilled pocket: [30, 30.6] x [0, 10] with one line at x = 30.05.
    // Its coverage reaches x = 30.05 + 0.17855 = 30.22855, leaving an
    // uncovered 0.37145 mm strip (inside the [0.042850, 0.714159] band).
    let pocket = rect(30.0, 0.0, 30.6, 10.0);
    solid.push(linear_path(
        ExtrusionRole::TopSolidInfill,
        &[(30.05, 0.0), (30.05, 10.0)],
        emitted_width,
    ));
    let view = PerimeterRegionViewBuilder::new()
        .region_id(1)
        .top_solid_fill(vec![covered.clone(), pocket.clone()])
        .top_shell_index(Some(0))
        .effective_layer_height(layer_height)
        .z(0.2)
        .build();
    let prior = vec![prior_region(1, solid)];

    let output = run_with(
        &base_config("everywhere"),
        std::slice::from_ref(&view),
        &prior,
    )
    .expect("module run");
    let gaps = gap_paths(&output);
    assert!(!gaps.is_empty(), "population guard: the pocket must fill");
    let covered_gap_length = length_inside(&gaps, &covered);
    assert!(
        covered_gap_length < 1e-3,
        "canonical solid fill leaves no sliver to gap-fill; got {covered_gap_length} mm of \
         GapFill inside the covered block"
    );
    let pocket_gap_length = length_inside(&gaps, &pocket);
    assert!(
        pocket_gap_length > 1.0,
        "the genuine unfilled pocket must still receive GapFill; got {pocket_gap_length} mm"
    );

    for target in ["topbottom", "nowhere"] {
        let gated =
            run_with(&base_config(target), std::slice::from_ref(&view), &prior).expect("run");
        let gated_gaps = gap_paths(&gated);
        if target == "nowhere" {
            assert!(
                gated_gaps.is_empty(),
                "nowhere must emit no GapFill, got {}",
                gated_gaps.len()
            );
        } else {
            assert!(
                length_inside(&gated_gaps, &covered) < 1e-3,
                "topbottom must not create sliver gap fill in the covered block"
            );
            assert!(
                length_inside(&gated_gaps, &pocket) > 1.0,
                "topbottom must still fill the exposed top pocket"
            );
        }
    }
}

/// The module's band constants agree with the canonical derivation, and the
/// two `INSET_OVERLAP_TOLERANCE` re-exports name the same value.
#[test]
fn band_constants_match_canonical() {
    assert_eq!(INSET_OVERLAP_TOLERANCE, 0.4);
    let limits = BandLimits::from_role_width(0.4, 0.2).expect("band");
    assert!((limits.min - 0.12 * line_width_to_spacing(0.4, 0.2).expect("spacing")).abs() < 1e-6);
    let _ = OffsetJoinType::Miter;
    let _ = GapFillTarget::Everywhere;
}
