//! Shared polygon area arithmetic in scaled integer units.
//!
//! All functions return square scaled units (units²), not square
//! millimetres. ExpPolygon holes subtract from the contour; a degenerate
//! expolygon whose holes exceed its contour therefore has negative area.

use crate::slice_ir::{ExPolygon, Point2, Polygon};

/// Return twice the signed shoelace area of `ring`, positive for CCW input.
pub fn signed_area_units2(ring: &[Point2]) -> f64 {
    if ring.len() < 3 {
        return 0.0;
    }
    let mut sum = 0_i128;
    for index in 0..ring.len() {
        let a = ring[index];
        let b = ring[(index + 1) % ring.len()];
        sum += a.x as i128 * b.y as i128 - b.x as i128 * a.y as i128;
    }
    sum as f64
}

/// Return the unsigned area of a single polygon ring in units².
pub fn ring_area_units2(ring: &Polygon) -> f64 {
    signed_area_units2(&ring.points).abs() / 2.0
}

/// Return contour area minus hole areas in units², without clamping.
pub fn expolygon_area_units2(poly: &ExPolygon) -> f64 {
    ring_area_units2(&poly.contour) - poly.holes.iter().map(ring_area_units2).sum::<f64>()
}

/// Return the signed sum of expolygon areas in units², without clamping.
pub fn expolygons_area_units2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area_units2).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(points: &[(i64, i64)]) -> Polygon {
        Polygon {
            points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
        }
    }

    fn rectangle(width: i64, height: i64) -> Polygon {
        ring(&[(0, 0), (width, 0), (width, height), (0, height)])
    }

    #[test]
    fn signed_area_units2_preserves_orientation_and_ring_area_halves_it() {
        let ccw = rectangle(10, 10);
        let mut cw_points = ccw.points.clone();
        cw_points.reverse();
        let cw = Polygon { points: cw_points };

        assert_eq!(signed_area_units2(&ccw.points), 200.0);
        assert_eq!(signed_area_units2(&cw.points), -200.0);
        assert_eq!(ring_area_units2(&ccw), 100.0);
        assert_eq!(ring_area_units2(&cw), 100.0);
    }

    #[test]
    fn expolygon_area_subtracts_holes_without_clamping() {
        let donut = ExPolygon {
            contour: rectangle(10, 10),
            holes: vec![rectangle(4, 4)],
        };
        assert_eq!(expolygon_area_units2(&donut), 84.0);

        let inverted = ExPolygon {
            contour: rectangle(2, 2),
            holes: vec![rectangle(5, 5)],
        };
        assert_eq!(expolygon_area_units2(&inverted), -21.0);
    }

    #[test]
    fn expolygons_area_units2_sums_signed_values() {
        let polys = vec![
            ExPolygon {
                contour: rectangle(10, 10),
                holes: vec![rectangle(4, 4)],
            },
            ExPolygon {
                contour: rectangle(2, 2),
                holes: vec![rectangle(5, 5)],
            },
        ];
        assert_eq!(expolygons_area_units2(&polys), 63.0);
    }

    #[test]
    fn degenerate_rings_have_zero_area() {
        let empty = ring(&[]);
        let line = ring(&[(0, 0), (10, 10)]);
        assert_eq!(signed_area_units2(&empty.points), 0.0);
        assert_eq!(signed_area_units2(&line.points), 0.0);
        assert_eq!(ring_area_units2(&line), 0.0);
    }
}
