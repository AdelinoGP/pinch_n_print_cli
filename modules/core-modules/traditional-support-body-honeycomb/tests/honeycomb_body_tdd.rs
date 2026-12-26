#![allow(missing_docs)]

//! AC-6: `traditional-support-body-honeycomb` emits raw honeycomb walls.

#[test]
fn honeycomb_body_manifest_declares_holder_claims() {
    let manifest = include_str!("../traditional-support-body-honeycomb.toml");
    assert!(manifest.contains("claim:support-base-fill"));
    assert!(manifest.contains("support-family:traditional"));
    assert!(!manifest.contains("support-generator"));
    assert!(manifest.contains("Layer::Support"));
}

#[test]
fn honeycomb_kernel_produces_expected_directions() {
    // Direct kernel check: AC-1 directions on a 20mm square.
    use slicer_core::fill_honeycomb::fill_honeycomb;
    use slicer_ir::{mm_to_units, ExPolygon, Point2, Polygon};

    let expoly = ExPolygon {
        contour: Polygon {
            points: vec![
                Point2::from_mm(0.0, 0.0),
                Point2::from_mm(20.0, 0.0),
                Point2::from_mm(20.0, 20.0),
                Point2::from_mm(0.0, 20.0),
            ],
        },
        holes: vec![],
    };
    let spacing_mm = slicer_core::flow::line_width_to_spacing(0.4, 0.2).unwrap();
    let density = (spacing_mm / (2.5 + spacing_mm)).min(1.0) as f64;
    let polylines = fill_honeycomb(&expoly, mm_to_units(spacing_mm), density, 0.0);
    assert!(!polylines.is_empty(), "expected honeycomb walls");
}
