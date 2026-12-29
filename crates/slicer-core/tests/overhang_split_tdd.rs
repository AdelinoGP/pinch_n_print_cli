//! Canonical overhang-wall geometric split (`erOverhangPerimeter`) and
//! overhang-flow tests for issue 189.
//!
//! Expected values are derived from canonical `PerimeterGenerator.cpp`
//! (`traverse_loops` / `traverse_extrusions` split against the lower footprint
//! grown by `nozzle_diameter / 2`), `LayerRegion::bridging_flow`, and
//! `Flow.cpp` (`with_flow_ratio`, `mm3_per_mm`).

use std::f64::consts::{FRAC_PI_4, PI};

use slicer_core::flow::{overhang_flow_point, resolve_overhang_flow, CanonicalFlow};
use slicer_core::perimeter_utils::{split_wall_loop_overhang, LowerFootprint, OverhangWallSpec};
use slicer_ir::{
    ExPolygon, ExtrusionPath3D, ExtrusionRole, LoopType, Point2, Point3WithWidth, Polygon,
    WallBoundaryType, WallFeatureFlags, WallLoop, WidthProfile,
};

fn rect(min_x: f32, min_y: f32, max_x: f32, max_y: f32) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(min_x, min_y),
                Point2::from_mm(max_x, min_y),
                Point2::from_mm(max_x, max_y),
                Point2::from_mm(min_x, max_y),
            ],
        },
        holes: Vec::new(),
    }
}

fn closed_rect_wall(
    min_x: f32,
    min_y: f32,
    max_x: f32,
    max_y: f32,
    width: f32,
    flags: &[WallFeatureFlags],
) -> WallLoop {
    let corners = [
        (min_x, min_y),
        (max_x, min_y),
        (max_x, max_y),
        (min_x, max_y),
        (min_x, min_y),
    ];
    let points: Vec<Point3WithWidth> = corners
        .iter()
        .map(|&(x, y)| Point3WithWidth {
            x,
            y,
            z: 0.2,
            width,
            flow_factor: 1.0,
            ..Default::default()
        })
        .collect();
    let feature_flags = flags.to_vec();
    // exhaustive: test fixture constructs a complete WallLoop.
    WallLoop {
        perimeter_index: 0,
        loop_type: LoopType::Outer,
        // exhaustive: test fixture pins every ExtrusionPath3D field.
        path: ExtrusionPath3D {
            points,
            role: ExtrusionRole::OuterWall,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        },
        width_profile: WidthProfile {
            widths: vec![width; corners.len()],
        },
        feature_flags,
        boundary_type: WallBoundaryType::ExteriorSurface,
    }
}

fn default_flags(count: usize) -> Vec<WallFeatureFlags> {
    vec![WallFeatureFlags::default(); count]
}

fn polyline_length(points: &[Point3WithWidth]) -> f64 {
    points
        .windows(2)
        .map(|pair| {
            let dx = f64::from(pair[1].x) - f64::from(pair[0].x);
            let dy = f64::from(pair[1].y) - f64::from(pair[0].y);
            (dx * dx + dy * dy).sqrt()
        })
        .sum()
}

#[test]
fn split_mixed_ring_conserves_length_and_separates_inside_outside() {
    let wall = closed_rect_wall(-5.0, -5.0, 5.0, 5.0, 0.45, &default_flags(5));
    // Left-half lower footprint grown by 0.2 mm (nozzle 0.4 / 2); grown max x
    // is 0.2 mm, so the right-side wall spans are unsupported.
    let lower = LowerFootprint::new(&[rect(-5.0, -5.0, 0.0, 5.0)], true, 0.4);
    let spec = OverhangWallSpec::Constant {
        width_mm: 0.4,
        flow_factor: 0.9,
    };

    let pieces = split_wall_loop_overhang(&wall, &lower.grown_half_nozzle, &spec);
    assert!(
        pieces.len() >= 3,
        "a square ring split by the half-nozzle-grown footprint must yield supported and overhang spans, got {}",
        pieces.len()
    );

    let supported: Vec<_> = pieces
        .iter()
        .filter(|piece| piece.path.role == ExtrusionRole::OuterWall)
        .collect();
    let overhang: Vec<_> = pieces
        .iter()
        .filter(|piece| piece.path.role == ExtrusionRole::OverhangPerimeter)
        .collect();
    assert!(
        !supported.is_empty() && !overhang.is_empty(),
        "both supported and overhang spans must be emitted: supported={}, overhang={}",
        supported.len(),
        overhang.len()
    );

    // Conservation: the split spans cover the original centreline length.
    let coverage: f64 = pieces
        .iter()
        .map(|piece| polyline_length(&piece.path.points))
        .sum();
    let original = polyline_length(&wall.path.points);
    assert!(
        (coverage - original).abs() < 0.02,
        "split coverage must conserve the original centreline length: original={original}, split={coverage}"
    );

    // Every emitted span carries parallel arrays and the overhang flow.
    for piece in &pieces {
        assert_eq!(
            piece.path.points.len(),
            piece.width_profile.widths.len(),
            "width_profile must stay parallel with path.points"
        );
        assert_eq!(
            piece.path.points.len(),
            piece.feature_flags.len(),
            "feature_flags must stay parallel with path.points"
        );
        if piece.path.role == ExtrusionRole::OverhangPerimeter {
            for point in &piece.path.points {
                assert!(
                    (point.width - 0.4).abs() < 1e-6
                        && (point.flow_factor - 0.9).abs() < 1e-6,
                    "overhang point must take the canonical overhang flow width/factor, got width={} flow={}",
                    point.width,
                    point.flow_factor
                );
            }
        } else {
            for point in &piece.path.points {
                assert!(
                    (point.width - 0.45).abs() < 1e-6 && (point.flow_factor - 1.0).abs() < 1e-6,
                    "supported point must retain the wall flow width/factor, got width={} flow={}",
                    point.width,
                    point.flow_factor
                );
            }
        }
        // Mixed-ring spans are open pieces (first != last); no synthetic chord.
        assert!(
            !piece.path.is_closed(),
            "a mixed-ring split span must stay open"
        );
    }

    // Each span's segment midpoints lie on the correct side of the grown
    // lower footprint boundary (x = 0.2): overhang strictly right, supported
    // left/on it.
    for piece in &overhang {
        for pair in piece.path.points.windows(2) {
            let mid_x = (pair[0].x + pair[1].x) * 0.5;
            assert!(
                mid_x >= 0.2 - 1e-3,
                "overhang span midpoint must lie outside the grown lower footprint, got x={mid_x}"
            );
        }
    }
    for piece in &supported {
        for pair in piece.path.points.windows(2) {
            let mid_x = (pair[0].x + pair[1].x) * 0.5;
            assert!(
                mid_x <= 0.2 + 1e-3,
                "supported span midpoint must lie inside the grown lower footprint, got x={mid_x}"
            );
        }
    }
}

#[test]
fn whole_overhang_and_whole_supported_preserve_closing_repeat() {
    let wall = closed_rect_wall(-5.0, -5.0, 5.0, 5.0, 0.45, &default_flags(5));
    let spec = OverhangWallSpec::Constant {
        width_mm: 0.4,
        flow_factor: 0.9,
    };

    // Fully unsupported: one closed OverhangPerimeter loop keeps its closing
    // repeat and takes the overhang flow.
    let far_lower = LowerFootprint::new(&[rect(20.0, 20.0, 30.0, 30.0)], true, 0.4);
    let pieces = split_wall_loop_overhang(&wall, &far_lower.grown_half_nozzle, &spec);
    assert_eq!(pieces.len(), 1, "fully unsupported ring stays one loop");
    let whole = &pieces[0];
    assert_eq!(whole.path.role, ExtrusionRole::OverhangPerimeter);
    assert_eq!(
        whole.path.points.first(),
        whole.path.points.last(),
        "whole-overhang loop must preserve its closing repeat"
    );
    assert!(whole
        .path
        .points
        .iter()
        .all(|point| (point.width - 0.4).abs() < 1e-6));

    // Empty grown footprint (no support below) also makes the whole loop
    // overhang.
    let empty_pieces = split_wall_loop_overhang(&wall, &[], &spec);
    assert_eq!(empty_pieces.len(), 1);
    assert_eq!(empty_pieces[0].path.role, ExtrusionRole::OverhangPerimeter);
    assert_eq!(
        empty_pieces[0].path.points.first(),
        empty_pieces[0].path.points.last()
    );

    // Fully supported: split is a byte-for-byte identity (no coordinate
    // quantization, no flow/role change).
    let near_lower = LowerFootprint::new(&[rect(-6.0, -6.0, 6.0, 6.0)], true, 0.4);
    let supported_pieces = split_wall_loop_overhang(&wall, &near_lower.grown_half_nozzle, &spec);
    assert_eq!(supported_pieces.len(), 1);
    assert_eq!(supported_pieces[0].path.role, ExtrusionRole::OuterWall);
    assert_eq!(supported_pieces[0].path.points, wall.path.points);
    assert_eq!(supported_pieces[0].width_profile, wall.width_profile);
}

#[test]
fn lower_footprint_grows_by_half_nozzle_diameter() {
    let lower = LowerFootprint::new(&[rect(0.0, 0.0, 10.0, 10.0)], true, 0.4);
    let max_x = lower
        .grown_half_nozzle
        .iter()
        .flat_map(|ep| ep.contour.points.iter())
        .map(|point| point.x)
        .max()
        .expect("grown footprint has points");
    assert!(
        (slicer_ir::units_to_mm(max_x) - 10.2).abs() < 1e-3,
        "grown footprint must offset by nozzle_diameter / 2 = 0.2 mm, got max x={} mm",
        slicer_ir::units_to_mm(max_x)
    );
}

#[test]
fn reversal_composes_with_split_and_follows_loop_direction() {
    let wall = closed_rect_wall(-5.0, -5.0, 5.0, 5.0, 0.45, &default_flags(5));
    let lower = LowerFootprint::new(&[rect(-5.0, -5.0, 0.0, 5.0)], true, 0.4);
    let spec = OverhangWallSpec::Constant {
        width_mm: 0.4,
        flow_factor: 0.9,
    };
    let forward = split_wall_loop_overhang(&wall, &lower.grown_half_nozzle, &spec);

    let mut reversed_wall = wall.clone();
    reversed_wall.path.points.reverse();
    reversed_wall.width_profile.widths.reverse();
    reversed_wall.feature_flags.reverse();
    let reversed = split_wall_loop_overhang(&reversed_wall, &lower.grown_half_nozzle, &spec);

    assert_eq!(
        reversed.len(),
        forward.len(),
        "reversing the closed loop before the split must yield the same number of spans"
    );
    for (index, (forward_piece, reversed_piece)) in
        forward.iter().zip(reversed.iter().rev()).enumerate()
    {
        let mut expected = forward_piece.clone();
        expected.path.points.reverse();
        expected.width_profile.widths.reverse();
        expected.feature_flags.reverse();
        assert_eq!(
            reversed_piece.path.role, expected.path.role,
            "reversed span {index} role must match the reversed forward span"
        );
        assert_eq!(
            reversed_piece.path.points, expected.path.points,
            "reversed span {index} must follow the loop's reversed direction"
        );
        assert_eq!(
            reversed_piece.width_profile.widths, expected.width_profile.widths,
            "reversed span {index} widths must stay parallel with points"
        );
    }
}

#[test]
fn canonical_overhang_flow_matches_flow_cpp_arithmetic() {
    let layer_height = 0.2_f64;
    let base_width = 0.45_f64;
    let area = layer_height * (base_width - layer_height * (1.0 - FRAC_PI_4));

    // Non-thick bridge: bridge_flow=1 keeps the base width, mm3_per_mm is the
    // rounded-rectangle cross-section.
    let flow = resolve_overhang_flow(1.0, false, 0.4, 0.0, 0.45, 0.2);
    assert!((f64::from(flow.width_mm) - 0.45).abs() < 1e-6);
    assert!((f64::from(flow.height_mm) - 0.2).abs() < 1e-6);
    assert!(!flow.bridge);
    assert!(
        (flow.mm3_per_mm() - area).abs() < 1e-6,
        "expected area {area}, got {}",
        flow.mm3_per_mm()
    );

    // Classic point representation: width*height*flow_factor == mm3_per_mm.
    let (classic_width, classic_factor) = overhang_flow_point(&flow, 0.45, 0.2, false);
    assert!((classic_width - 0.45).abs() < 1e-6);
    let classic_volume = f64::from(classic_width) * layer_height * f64::from(classic_factor);
    assert!(
        (classic_volume - area).abs() < 1e-6,
        "classic overhang point must reproduce canonical mm3_per_mm: expected {area}, got {classic_volume}"
    );

    // Arachne non-thick point: per-vertex source width is preserved through
    // overhang_flow.with_width(...) and the volume matches canonical area.
    let (arachne_width, arachne_factor) = overhang_flow_point(&flow, 0.45, 0.2, true);
    assert!((arachne_width - 0.45).abs() < 1e-6);
    let arachne_volume = f64::from(arachne_width) * layer_height * f64::from(arachne_factor);
    assert!(
        (arachne_volume - area).abs() < 1e-6,
        "arachne overhang point must reproduce canonical mm3_per_mm: expected {area}, got {arachne_volume}"
    );

    // bridge_line_width override replaces the base flow width.
    let wide = resolve_overhang_flow(1.0, false, 0.4, 0.6, 0.45, 0.2);
    assert!((f64::from(wide.width_mm) - 0.6).abs() < 1e-6);

    // bridge_flow=0.5 halves the cross-section through with_flow_ratio:
    // width_new = width - (area - area_new) / height when width_new > height.
    let half = resolve_overhang_flow(0.5, false, 0.4, 0.0, 0.45, 0.2);
    assert!(
        (half.mm3_per_mm() - area * 0.5).abs() < 1e-5,
        "with_flow_ratio(0.5) must halve the cross-section: expected {}, got {}",
        area * 0.5,
        half.mm3_per_mm()
    );
    let expected_half_width = base_width - (area - area * 0.5) / layer_height;
    assert!(
        (f64::from(half.width_mm) - expected_half_width).abs() < 1e-4,
        "expected widened/shrunk Flow width {expected_half_width}, got {}",
        half.width_mm
    );
    assert!((f64::from(half.height_mm) - 0.2).abs() < 1e-6);

    // Thick bridges: Flow::bridging_flow(dmr, nozzle) with
    // dmr = nozzle * sqrt(bridge_flow_ratio) = 0.4 * 0.8 = 0.32 mm.
    let thick = resolve_overhang_flow(0.64, true, 0.4, 0.0, 0.45, 0.2);
    assert!(thick.bridge);
    assert!((f64::from(thick.width_mm) - 0.32).abs() < 1e-6);
    assert!((f64::from(thick.height_mm) - 0.32).abs() < 1e-6);
    let thick_area = PI * 0.32_f64 * 0.32 / 4.0;
    assert!((thick.mm3_per_mm() - thick_area).abs() < 1e-6);
    // Thick-bridge overhang overrides arachne per-vertex width with the dmr.
    let (thick_width, thick_factor) = overhang_flow_point(&thick, 0.45, 0.2, true);
    assert!((thick_width - 0.32).abs() < 1e-6);
    let thick_volume = f64::from(thick_width) * 0.2 * f64::from(thick_factor);
    assert!((thick_volume - thick_area).abs() < 1e-6);

    // Independent flow value check: a directly constructed CanonicalFlow
    // agrees with the resolver.
    let direct = CanonicalFlow {
        width_mm: 0.45,
        height_mm: 0.2,
        bridge: false,
    };
    assert!((direct.mm3_per_mm() - area).abs() < 1e-6);
}
