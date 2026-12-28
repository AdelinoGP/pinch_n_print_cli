// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/Fill.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Packet 64 AC-1..AC-3: the `split_solid_surface` kernel
//! (`crates/slicer-core/src/narrow_solid.rs`).
//!
//! Fixtures are world millimetres and use miter joins, matching canonical
//! `DefaultMiterLimit`. `s = 0.40708` is canonical `fill.params.spacing` for
//! `internal_solid_infill_line_width = 0.45` at `layer_height = 0.2`
//! (`Flow::rounded_rectangle_extrusion_spacing`: `0.45 − 0.2·(1 − π/4)`).

use slicer_core::narrow_solid::{raw_emitter_clip_domain, split_solid_surface, SplitBranch};
use slicer_core::polygon_ops::{
    difference_ex, expolygon_area, intersection_ex, offset_with_miter_limit, union_ex,
    OffsetJoinType,
};
use slicer_ir::{ExPolygon, Point2, Polygon, UNITS_PER_MM};

/// Canonical spacing for `w = 0.45`, `h = 0.2`.
const SPACING_MM: f64 = 0.40708;
/// Canonical `DefaultMiterLimit`; every morph call here passes it explicitly.
const MITER_LIMIT: f32 = 3.0;

fn rect(min_x: f64, min_y: f64, max_x: f64, max_y: f64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(min_x as f32, min_y as f32),
                Point2::from_mm(max_x as f32, min_y as f32),
                Point2::from_mm(max_x as f32, max_y as f32),
                Point2::from_mm(min_x as f32, max_y as f32),
            ],
        },
        holes: Vec::new(),
    }
}

/// Total area in mm². `expolygon_area` is in squared scaled units
/// (1 mm² = `UNITS_PER_MM²` square units).
fn area(polygons: &[ExPolygon]) -> f64 {
    let units = polygons.iter().map(expolygon_area).sum::<f64>();
    units / (UNITS_PER_MM * UNITS_PER_MM)
}

fn offset(polygons: &[ExPolygon], delta_mm: f64) -> Vec<ExPolygon> {
    offset_with_miter_limit(
        polygons,
        delta_mm as f32,
        OffsetJoinType::Miter,
        MITER_LIMIT,
        0.0,
    )
}

/// The AC fixture square `[0,20]²`.
fn square() -> ExPolygon {
    rect(0.0, 0.0, 20.0, 20.0)
}

/// The AC fixture rib `[20,30] × [9.15, 10.85]` with `height` replacing 1.7 mm,
/// centred on `y = 10`.
fn rib(height: f64) -> ExPolygon {
    rect(20.0, 10.0 - height / 2.0, 30.0, 10.0 + height / 2.0)
}

/// The base fixture `T`: the square plus a rib, unioned.
fn t_fixture(height: f64) -> Vec<ExPolygon> {
    union_ex(&[square(), rib(height)])
}

fn overlap(a: &[ExPolygon], b: &[ExPolygon]) -> f64 {
    area(&intersection_ex(a, b))
}

/// `area(A ∖ B)`.
fn minus(a: &[ExPolygon], b: &[ExPolygon]) -> f64 {
    area(&difference_ex(a, b))
}

fn contains(outer: &[ExPolygon], inner: &[ExPolygon], tolerance: f64) -> bool {
    minus(inner, outer) <= tolerance
}

fn split(expolygons: &[ExPolygon], branch: SplitBranch) -> (Vec<ExPolygon>, Vec<ExPolygon>) {
    let split = split_solid_surface(expolygons, SPACING_MM, branch);
    (split.normal, split.narrow)
}

// ── AC-1 geometric core branch ─────────────────────────────────────────────

/// Canonical `split_solid_surface` non-line branch, rib 0.80 mm < `2·s`
/// (0.81416): `opening(E, s, s)` erodes the rib away, so the rib is narrow.
#[test]
fn core_branch_rib_below_two_spacing_is_narrow() {
    let input = t_fixture(0.80);
    let (normal, narrow) = split(&input, SplitBranch::GeometricCore);
    let rib_area = area(&intersection_ex(&narrow, &[rib(0.80)]));
    assert!(
        (rib_area - 8.0).abs() <= 0.01,
        "narrow must cover the 0.80 mm rib (8.0 mm²), measured {rib_area}"
    );
    let normal_outside_square = minus(&normal, &[square()]);
    assert!(
        normal_outside_square <= 0.01,
        "core branch must leave nothing normal outside the square, measured {normal_outside_square}"
    );
}

/// Rib 0.83 mm > `2·s`: the opening survives, so the rib is normal.
#[test]
fn core_branch_rib_above_two_spacing_is_normal() {
    let input = t_fixture(0.83);
    let (_, narrow) = split(&input, SplitBranch::GeometricCore);
    assert!(
        area(&narrow) <= 0.01,
        "a 0.83 mm rib must not be narrow, measured {}",
        area(&narrow)
    );
}

/// The all-narrow arm: a rib alone (no square) has an empty normal part
/// (canonical `group_fills` then switches the whole fill to
/// `ipConcentricInternal`).
#[test]
fn core_branch_rib_alone_is_all_narrow() {
    let input = vec![rib(0.6)];
    let (normal, narrow) = split(&input, SplitBranch::GeometricCore);
    assert!(
        normal.is_empty(),
        "the whole fill must be narrow, normal area {}",
        area(&normal)
    );
    let narrow_area = area(&narrow);
    assert!(
        (narrow_area - 6.0).abs() <= 0.001,
        "narrow must equal the 6.0 mm² input, measured {narrow_area}"
    );
}

// ── AC-2 line-based branch ─────────────────────────────────────────────────

/// Lines parallel to the rib (`φ = 0`): every rib-crossing section runs the
/// rib's full 10 mm, far past `MAX_LINE_LENGTH_TO_FILTER = 4 mm`, so
/// `can_line_note_be_removed` never marks a line short and the run depth stays
/// below `MIN_DEPTH_FOR_LINE_REMOVING`. The `x ≥ 23` end of the rib therefore
/// stays normal.
#[test]
fn line_branch_parallel_lines_keep_the_rib_end_normal() {
    let input = t_fixture(1.7);
    let (_, narrow) = split(
        &input,
        SplitBranch::LineBased {
            line_direction_rad: 0.0,
        },
    );
    let far_rib = rect(23.0, 9.15, 30.0, 10.85);
    let narrow_far = overlap(&narrow, &[far_rib]);
    assert!(
        narrow_far <= 0.05 * 11.9,
        "at most 5% of the rib past x = 23 may be narrow, measured {narrow_far}"
    );
}

/// Lines across the rib (`φ = π/2`): the sections are 1.7 mm, below the 4 mm
/// filter threshold, and the square's long lines make more than five short
/// predecessors, so `filter_vibrating_extrusions` removes them and the rib end
/// becomes narrow.
#[test]
fn line_branch_crossing_lines_make_the_rib_end_narrow() {
    let input = t_fixture(1.7);
    let (_, narrow) = split(
        &input,
        SplitBranch::LineBased {
            line_direction_rad: std::f64::consts::FRAC_PI_2,
        },
    );
    let far_rib = rect(23.0, 9.15, 30.0, 10.85);
    assert!(
        contains(&narrow, std::slice::from_ref(&far_rib), 0.01),
        "narrow must cover the rib past x = 23, missing {}",
        minus(&narrow, std::slice::from_ref(&far_rib))
    );
}

/// Rib 1.2 mm is below `4·s`, so `opening(E, 2s, 3s)` deletes it: only a stub
/// from the square's edge survives, and the rib past `x = 22` is narrow for
/// either line direction.
#[test]
fn line_branch_thin_rib_is_narrow_for_any_direction() {
    let input = t_fixture(1.2);
    let far_rib = rect(22.0, 9.4, 30.0, 10.6);
    for direction in [0.0, std::f64::consts::FRAC_PI_2] {
        let (_, narrow) = split(
            &input,
            SplitBranch::LineBased {
                line_direction_rad: direction,
            },
        );
        assert!(
            contains(&narrow, std::slice::from_ref(&far_rib), 0.01),
            "direction {direction}: narrow must cover the 1.2 mm rib past x = 22, missing {}",
            minus(&narrow, std::slice::from_ref(&far_rib))
        );
    }
}

/// The discriminator between the branches: the same 1.2 mm rib is wholly
/// normal on the geometric core branch (`opening(E, s, s)` survives at 1.2 mm).
#[test]
fn core_branch_keeps_the_1_2_mm_rib_normal() {
    let input = t_fixture(1.2);
    let (_, narrow) = split(&input, SplitBranch::GeometricCore);
    assert!(
        area(&narrow) <= 0.01,
        "the core branch must not call a 1.2 mm rib narrow, measured {}",
        area(&narrow)
    );
}

// ── AC-3 conservation ──────────────────────────────────────────────────────

struct Case {
    label: &'static str,
    input: Vec<ExPolygon>,
    branch: SplitBranch,
}

fn ac_cases() -> Vec<Case> {
    let mut cases = Vec::new();
    for height in [0.80, 0.83] {
        cases.push(Case {
            label: "core",
            input: t_fixture(height),
            branch: SplitBranch::GeometricCore,
        });
    }
    cases.push(Case {
        label: "core",
        input: vec![rib(0.6)],
        branch: SplitBranch::GeometricCore,
    });
    cases.push(Case {
        label: "core",
        input: t_fixture(1.2),
        branch: SplitBranch::GeometricCore,
    });
    for height in [1.2, 1.7] {
        for direction in [0.0, std::f64::consts::FRAC_PI_2] {
            cases.push(Case {
                label: "line",
                input: t_fixture(height),
                branch: SplitBranch::LineBased {
                    line_direction_rad: direction,
                },
            });
        }
    }
    cases
}

/// Every part of the input is claimed by exactly one side, on both branches.
#[test]
fn conservation_covers_the_whole_input() {
    for case in ac_cases() {
        let domain_area = area(&case.input);
        let (normal, narrow) = split(&case.input, case.branch);
        let mut union = normal.clone();
        union.extend(narrow.clone());
        let union_area = area(&union_ex(&union));
        assert!(
            (union_area - domain_area).abs() <= 1e-4 * domain_area,
            "{}: normal ∪ narrow {} must equal the domain {domain_area}",
            case.label,
            union_area
        );
    }
}

/// The core branch is an exact partition; the line-based branch overlaps only
/// inside narrow's `0.5·s` rim (canonical's "expand the normal infills to avoid
/// gaps").
#[test]
fn conservation_bounds_the_overlap_per_branch() {
    for case in ac_cases() {
        let domain_area = area(&case.input);
        let (normal, narrow) = split(&case.input, case.branch);
        let overlap_area = overlap(&normal, &narrow);
        match case.branch {
            SplitBranch::GeometricCore => assert!(
                overlap_area <= 1e-4 * domain_area,
                "{}: the core branch must not overlap, measured {overlap_area}",
                case.label
            ),
            SplitBranch::LineBased { .. } => {
                let shrunken = offset(&narrow, -(0.5 * SPACING_MM + 0.0001));
                let rim = difference_ex(&narrow, &shrunken);
                // Overlap that falls outside narrow's rim.
                let excess = area(&intersection_ex(&normal, &rim));
                let inside_rim = excess;
                let total_overlap = overlap_area;
                let excess = total_overlap - inside_rim;
                assert!(
                    excess <= 1e-3 * domain_area,
                    "{}: the overlap must lie inside narrow's 0.5s rim, found {excess}",
                    case.label
                );
            }
        }
    }
}

/// The raw-emitter clip domain never leaves the normal part, and it stops at
/// the narrow boundary the canonical normal-line centreline ends on.
#[test]
fn conservation_clips_raw_emitters_to_the_normal_part() {
    for case in ac_cases() {
        let domain_area = area(&case.input);
        let split = split_solid_surface(&case.input, SPACING_MM, case.branch);
        let clip = raw_emitter_clip_domain(&split, SPACING_MM);
        assert!(
            contains(&split.normal, &clip, 1e-4 * domain_area),
            "{}: raw-emitter clip domain must stay inside normal, excess {}",
            case.label,
            minus(&clip, &split.normal)
        );
        match case.branch {
            SplitBranch::GeometricCore => {
                if split.narrow.is_empty() {
                    continue;
                }
                let near_narrow = offset(&split.narrow, 0.5 * SPACING_MM - 0.0001);
                let excess = overlap(&clip, &near_narrow);
                assert!(
                    excess <= 1e-4 * domain_area,
                    "{}: clip domain must stop 0.5s short of narrow, found {excess}",
                    case.label
                );
            }
            SplitBranch::LineBased { .. } => {
                let excess = overlap(&clip, &split.narrow);
                assert!(
                    excess <= 1e-3 * domain_area,
                    "{}: clip domain must stop at the narrow boundary, found {excess}",
                    case.label
                );
            }
        }
    }
}

/// With no narrow area (an all-normal square) both branches' split is a no-op:
/// the normal part is the input union and nothing moves to the concentric fill.
#[test]
fn no_narrow_area_returns_the_input_union() {
    let input = vec![square()];
    for branch in [
        SplitBranch::GeometricCore,
        SplitBranch::LineBased {
            line_direction_rad: 0.0,
        },
    ] {
        let split = split_solid_surface(&input, SPACING_MM, branch);
        assert!(split.narrow.is_empty(), "a 20 mm square has no narrow part");
        assert!(
            (area(&split.normal) - 400.0).abs() <= 0.001,
            "normal must be the whole square, measured {}",
            area(&split.normal)
        );
    }
}
