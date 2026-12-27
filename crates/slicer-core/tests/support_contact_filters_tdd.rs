#![allow(missing_docs)]
//! Packet `orca-feature-gaps_17_support-support-keys` AC-1 / AC-2: the two
//! contact-set filters in `detect_support_contacts`.
//!
//! Canonical ground:
//! * `Support/TreeSupport.cpp` `TreeSupport::detect_overhangs` — when
//!   `support_critical_regions_only` is set in an auto mode it clears the
//!   angle-detected overhangs and appends the cantilevers and sharp-tail
//!   overhangs (`layer->loverhangs.clear(); append(...cantilevers); ...`).
//! * `Support/SupportMaterial.cpp` `PrintObjectSupportMaterial::
//!   top_contact_layers` — the `OverhangCluster` small-overhang filter dilates
//!   each overhang by one `line_width` (`offset_ex(*overhang_new, fw_scaled)`),
//!   erodes the cluster by the same width (`offset_ex(merged, -1.0 *
//!   fw_scaled)`), exempts cantilevers and sharp tails, and drops clusters
//!   whose eroded extent is narrower than `2 * fw_scaled`.
//!
//! All geometry is hand-derived in millimetres; no golden files.

use slicer_core::algos::overhang_annotation::{detect_support_contacts, SupportContactParams};
use slicer_core::polygon_ops::intersection_ex;
use slicer_ir::{ExPolygon, Point2, Polygon};

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> ExPolygon {
    let p = |x: f32, y: f32| Point2::from_mm(x, y);
    ExPolygon {
        contour: Polygon {
            points: vec![
                p(min_x, min_y),
                p(max_x, min_y),
                p(max_x, max_y),
                p(min_x, max_y),
            ],
        },
        holes: Vec::new(),
    }
}

fn area_mm2(polys: &[ExPolygon]) -> f32 {
    polys
        .iter()
        .map(|poly| {
            let pts = &poly.contour.points;
            let mut acc = 0.0_f64;
            for i in 0..pts.len() {
                let a = pts[i];
                let b = pts[(i + 1) % pts.len()];
                let (ax, ay) = (
                    slicer_ir::units_to_mm(a.x) as f64,
                    slicer_ir::units_to_mm(a.y) as f64,
                );
                let (bx, by) = (
                    slicer_ir::units_to_mm(b.x) as f64,
                    slicer_ir::units_to_mm(b.y) as f64,
                );
                acc += ax * by - bx * ay;
            }
            (acc / 2.0).abs() as f32
        })
        .sum()
}

fn base_params() -> SupportContactParams {
    // Angle 30 deg on a 0.2 mm lower layer gives
    // lower_layer_offset = 0.2 / tan(31 deg) ~= 0.333 mm, small enough that
    // the expand-back restores each overhang's full ledge.
    SupportContactParams {
        lower_layer_height_mm: 0.2,
        external_perimeter_width_mm: 0.45,
        // Isolate the filters under test from the default-ON small-overhang
        // stage unless a test sets it explicitly.
        remove_small_overhang: false,
        layer_id: 1,
        ..SupportContactParams::default()
    }
}

/// AC-1: one ordinary 30-degree ledge on each side of a 4x4 pillar (two
/// 1mm x 4mm wings = 8 mm^2) plus a disjoint 4mm x 4mm island at x = 8..12
/// (16 mm^2). The island lies wholly beyond `offset(pillar, 3 mm Square)`
/// (x <= 7), so it is the sole cantilever surface; the wings lie inside that
/// offset and are ordinary contacts.
///
/// `critical_regions_only = false` returns both (8 + 16 = 24 mm^2); `true`
/// returns only the cantilever island (16 mm^2) and nothing inside either
/// wing.
#[test]
fn critical_regions_only_keeps_cantilevers() {
    let lower = vec![rect(0.0, 0.0, 4.0, 4.0)];
    let upper = vec![rect(-1.0, 0.0, 5.0, 4.0), rect(8.0, 0.0, 12.0, 4.0)];

    let both = detect_support_contacts(
        &upper,
        &lower,
        &[],
        &SupportContactParams {
            critical_regions_only: false,
            ..base_params()
        },
    );
    assert!(
        (area_mm2(&both) - 24.0).abs() < 0.05,
        "ordinary wings (2 x 1 x 4 = 8 mm^2) plus cantilever island (4 x 4 = 16 mm^2) must total 24 mm^2, got {}",
        area_mm2(&both)
    );

    let critical = detect_support_contacts(
        &upper,
        &lower,
        &[],
        &SupportContactParams {
            critical_regions_only: true,
            ..base_params()
        },
    );
    assert!(
        (area_mm2(&critical) - 16.0).abs() < 0.05,
        "critical-only must keep the 4x4 cantilever island and drop both wings: expected 16 mm^2, got {}",
        area_mm2(&critical)
    );
    let left_wing = [rect(-1.0, 0.0, 0.0, 4.0)];
    let right_wing = [rect(4.0, 0.0, 5.0, 4.0)];
    let island = [rect(8.0, 0.0, 12.0, 4.0)];
    assert!(
        intersection_ex(&critical, &left_wing).is_empty(),
        "critical-only must drop the ordinary left wing"
    );
    assert!(
        intersection_ex(&critical, &right_wing).is_empty(),
        "critical-only must drop the ordinary right wing"
    );
    assert!(
        (area_mm2(&intersection_ex(&critical, &island)) - 16.0).abs() < 0.05,
        "critical-only must cover the whole cantilever island"
    );
}

/// AC-2: a 0.7 mm wide contact fin. Canonical's dilate-then-erode pair
/// `offset(offset(fin, lw), -lw)` with miter joins restores the fin's own
/// extent, so the measured bbox width is 0.7 mm and the small test is
/// `0.7 < 2 * lw`:
/// * `line_width_mm = 0.4` -> `0.7 < 0.8` drops the fin;
/// * `line_width_mm = 0.3` -> `0.7 > 0.6` keeps the fin.
///
/// `external_perimeter_width_mm` is held at 0.45 in every run: measuring with
/// the outer-wall width would give `0.7 < 0.9` and wrongly drop the fin at
/// `line_width_mm = 0.3`.
///
/// A 0.7 mm wide cantilever island of identical narrow size is exempt and
/// survives at every value.
#[test]
fn remove_small_overhang_erodes_and_measures() {
    let lower = vec![rect(0.0, 0.0, 4.0, 4.0)];
    // Left fin 0.7 mm x 4 mm on the pillar (ordinary: x in -0.7..0 lies
    // inside `offset(pillar, 3 mm Square)`); island 0.7 mm x 4 mm at x = 8..8.7
    // (wholly beyond x = 7, so a cantilever surface).
    let upper = vec![rect(-0.7, 0.0, 4.0, 4.0), rect(8.0, 0.0, 8.7, 4.0)];
    let fin = [rect(-0.7, 0.0, 0.0, 4.0)];
    let island = [rect(8.0, 0.0, 8.7, 4.0)];

    let run = |remove_small_overhang: bool, line_width_mm: f32| {
        detect_support_contacts(
            &upper,
            &lower,
            &[],
            &SupportContactParams {
                external_perimeter_width_mm: 0.45,
                remove_small_overhang,
                line_width_mm,
                ..base_params()
            },
        )
    };

    let off = run(false, 0.4);
    assert!(
        (area_mm2(&off) - 5.6).abs() < 0.05,
        "filter off: fin (0.7 x 4 = 2.8) + island (0.7 x 4 = 2.8) = 5.6 mm^2, got {}",
        area_mm2(&off)
    );

    let lw_04 = run(true, 0.4);
    assert!(
        area_mm2(&lw_04) < area_mm2(&off) - 0.5,
        "lw = 0.4: 0.7 < 2 * 0.4 = 0.8 must drop the ordinary fin (off = {}, filtered = {})",
        area_mm2(&off),
        area_mm2(&lw_04)
    );
    assert!(
        intersection_ex(&lw_04, &fin).is_empty(),
        "lw = 0.4: the ordinary 0.7 mm fin must be dropped"
    );
    assert!(
        (area_mm2(&intersection_ex(&lw_04, &island)) - 2.8).abs() < 0.05,
        "lw = 0.4: the narrow cantilever island is exempt and must survive"
    );

    let lw_03 = run(true, 0.3);
    assert!(
        (area_mm2(&lw_03) - area_mm2(&off)).abs() < 0.05,
        "lw = 0.3: 0.7 > 2 * 0.3 = 0.6 must keep the ordinary fin (filtered = {}, off = {})",
        area_mm2(&lw_03),
        area_mm2(&off)
    );
    assert!(
        (area_mm2(&intersection_ex(&lw_03, &fin)) - 2.8).abs() < 0.05,
        "lw = 0.3: the ordinary 0.7 mm fin must survive"
    );

    for width in [0.3_f32, 0.4, 0.8] {
        let filtered = run(true, width);
        assert!(
            (area_mm2(&intersection_ex(&filtered, &island)) - 2.8).abs() < 0.05,
            "the narrow cantilever island must survive at line_width_mm = {width}"
        );
    }
    let lw_08 = run(true, 0.8);
    assert!(
        area_mm2(&lw_08) < area_mm2(&off) - 0.5,
        "lw = 0.8: the ordinary fin must still be dropped while the cantilever survives"
    );
}

/// A tiny contact component whose eroded bounding box is below `2 * lw` (and
/// whose dilated set yields a component that cannot survive the measure) is
/// dropped wholesale; the detector returns an empty contact set rather than a
/// stub. `external_perimeter_width_mm = 0.0` disables the earlier tiny-spot
/// filter so this exercises the small-overhang component drop itself.
#[test]
fn tiny_contact_component_erodes_below_the_two_width_bound() {
    let lower = vec![rect(0.0, 0.0, 4.0, 4.0)];
    // 0.4 mm ordinary ledge: survives the tiny-spot filter with fw = 0, but
    // after dilate-by-lw/erode-by-lw its bbox is 0.4 mm < 2 * 0.4 = 0.8 mm.
    let upper = vec![rect(-0.4, 0.0, 4.0, 4.0)];
    let kept = detect_support_contacts(
        &upper,
        &lower,
        &[],
        &SupportContactParams {
            external_perimeter_width_mm: 0.0,
            remove_small_overhang: false,
            line_width_mm: 0.4,
            ..base_params()
        },
    );
    assert!(
        (area_mm2(&kept) - 1.6).abs() < 0.05,
        "control: the 0.4 x 4 mm ledge is 1.6 mm^2 with the filter off"
    );
    let dropped = detect_support_contacts(
        &upper,
        &lower,
        &[],
        &SupportContactParams {
            external_perimeter_width_mm: 0.0,
            remove_small_overhang: true,
            line_width_mm: 0.4,
            ..base_params()
        },
    );
    assert!(
        dropped.is_empty(),
        "a 0.4 mm component erodes to a 0.4 mm bbox, narrower than 2 * 0.4 = 0.8 mm, and must be dropped"
    );
}
