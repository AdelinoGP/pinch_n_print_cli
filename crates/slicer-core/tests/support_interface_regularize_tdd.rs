#![allow(missing_docs)]

use slicer_core::support_regularize::{regularize_entry_roles, support_pitches_mm};
use slicer_ir::{mm_to_units, ExPolygon, Point2, Polygon, SupportPlanRole, SupportPlanRoleRegion};

fn square(min_mm: f32, max_mm: f32) -> ExPolygon {
    let lo = mm_to_units(min_mm);
    let hi = mm_to_units(max_mm);
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: lo, y: lo },
                Point2 { x: hi, y: lo },
                Point2 { x: hi, y: hi },
                Point2 { x: lo, y: hi },
            ],
        },
        holes: Vec::new(),
    }
}

fn ring_area(pts: &[Point2]) -> f64 {
    let mut acc = 0.0_f64;
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        acc += (a.x as f64) * (b.y as f64) - (b.x as f64) * (a.y as f64);
    }
    acc / 2.0
}

fn area_mm2(polys: &[ExPolygon]) -> f64 {
    polys
        .iter()
        .map(|e| {
            let mut a = ring_area(&e.contour.points).abs();
            for h in &e.holes {
                a -= ring_area(&h.points).abs();
            }
            a
        })
        .sum::<f64>()
        / (slicer_ir::UNITS_PER_MM * slicer_ir::UNITS_PER_MM)
}

fn role_region(role: SupportPlanRole, regions: Vec<ExPolygon>) -> SupportPlanRoleRegion {
    SupportPlanRoleRegion { role, regions }
}

#[test]
fn regularized_interface_never_exceeds_layer_area() {
    let src = vec![role_region(
        SupportPlanRole::TopInterface,
        vec![square(0.0, 10.0)],
    )];
    let out = regularize_entry_roles(&src, 0.35, 0.75, 0.75, true).expect("regularized");
    let iface: Vec<ExPolygon> = out
        .iter()
        .filter(|(r, _)| *r == SupportPlanRole::TopInterface)
        .flat_map(|(_, p)| p.iter().cloned())
        .collect();
    assert!(!iface.is_empty(), "roof must survive regularization");
    assert!(area_mm2(&iface) <= 100.0 + 1e-3);
}

#[test]
fn small_feature_interface_never_loses_coverage() {
    let src = vec![role_region(
        SupportPlanRole::TopInterface,
        vec![square(0.0, 0.15)],
    )];
    let out = regularize_entry_roles(&src, 0.35, 0.75, 0.75, true).expect("regularized");
    assert!(!out.is_empty());
    let covered: Vec<ExPolygon> = out.iter().flat_map(|(_, p)| p.iter().cloned()).collect();
    assert!((area_mm2(&covered) - 0.0225).abs() < 1e-4);
}

#[test]
fn grid_style_does_not_smooth() {
    let src = vec![role_region(
        SupportPlanRole::TopInterface,
        vec![square(0.0, 0.15)],
    )];
    let out = regularize_entry_roles(&src, 0.35, 0.75, 0.75, false).expect("regularized");
    let iface: Vec<ExPolygon> = out
        .iter()
        .filter(|(r, _)| *r == SupportPlanRole::TopInterface)
        .flat_map(|(_, p)| p.iter().cloned())
        .collect();
    assert!((area_mm2(&iface) - 0.0225).abs() < 1e-4);
}

#[test]
fn body_only_entry_is_untouched() {
    let src = vec![role_region(
        SupportPlanRole::SupportBody,
        vec![square(0.0, 10.0)],
    )];
    assert!(regularize_entry_roles(&src, 0.35, 0.75, 0.75, true).is_none());
}

#[test]
fn roof_and_floor_do_not_overlap() {
    let src = vec![
        role_region(SupportPlanRole::TopInterface, vec![square(0.0, 10.0)]),
        role_region(SupportPlanRole::BottomInterface, vec![square(0.0, 10.0)]),
    ];
    let out = regularize_entry_roles(&src, 0.35, 0.75, 0.75, true).expect("regularized");
    let total: f64 = out.iter().map(|(_, p)| area_mm2(p)).sum();
    assert!(total <= 100.0 + 1e-3);
}

fn independent_pitches(
    line_width: f32,
    interface_flow_percent: f32,
    base_pattern_spacing: f32,
    top_gap: f32,
    bottom_gap: f32,
    layer_height: f32,
) -> (f32, f32, f32, f32, f32) {
    let layer_height = layer_height.max(0.0);
    let resolved_percent = if interface_flow_percent <= 0.0 {
        100.0
    } else {
        interface_flow_percent
    };
    let interface_width = line_width * (resolved_percent / 100.0);
    let body_flow = slicer_core::flow::line_width_to_spacing(line_width, layer_height).unwrap();
    let interface_flow =
        slicer_core::flow::line_width_to_spacing(interface_width, layer_height).unwrap();
    let density = |flow: f32, configured_gap: f32| (flow / (configured_gap + flow)).min(1.0);
    let body_density = density(body_flow, base_pattern_spacing);
    let top_density = density(interface_flow, top_gap.max(0.0));
    let bottom_density = density(interface_flow, bottom_gap.max(0.0));
    let interface_pitch =
        |density: f32| (interface_flow / density.max(f32::EPSILON)).max(interface_width);
    (
        interface_width,
        interface_flow,
        (body_flow / body_density.max(f32::EPSILON)).max(line_width),
        interface_pitch(top_density),
        interface_pitch(bottom_density),
    )
}

#[test]
fn support_pitches_match_independent_values_and_shared_layer_clamp() {
    for percent in [0.0, 125.0] {
        for layer_height in [0.2, 0.0, -0.3, f32::NAN] {
            let actual = support_pitches_mm(0.4, percent, 2.5, 0.6, 0.5, layer_height)
                .expect("valid support pitches");
            let actual = (
                actual.interface_width_mm,
                actual.interface_flow_spacing_mm,
                actual.body_pitch_mm,
                actual.top_pitch_mm,
                actual.bottom_pitch_mm,
            );
            assert_eq!(
                actual,
                independent_pitches(0.4, percent, 2.5, 0.6, 0.5, layer_height),
                "percent={percent}, layer_height={layer_height:?}"
            );
        }
    }

    let zero = support_pitches_mm(0.4, 100.0, 2.5, 0.6, 0.5, 0.0).unwrap();
    let negative = support_pitches_mm(0.4, 100.0, 2.5, 0.6, 0.5, -1.0).unwrap();
    let nan = support_pitches_mm(0.4, 100.0, 2.5, 0.6, 0.5, f32::NAN).unwrap();
    assert_eq!(negative, zero);
    assert_eq!(nan, zero);
}
