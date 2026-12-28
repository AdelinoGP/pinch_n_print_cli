// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Fill/FillPlanePath.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Plane-path infill kernels (Archimedean chords, Hilbert curve, octagram spiral).
//!
//! Ports `Fill/FillPlanePath.cpp`: the generators `generate_archimedean_chords`,
//! `hilbert_n_to_xy`, `generate_hilbert_curve` and `generate_octagram_spiral`,
//! plus the solid-role portion of `FillPlanePath::_fill_surface_single`.
//! Generation and snapping run at canonical 1 nm scale; the generated source
//! polyline is converted to port units once and clipped there.

use std::f64::consts::{FRAC_PI_2, PI};

use slicer_ir::{ConfigView, ExPolygon, Point2, Polygon};

/// Canonical `SCALED_EPSILON` (100 nm) in canonical nanometres.
const SCALED_EPSILON_NM: f64 = 100.0;
/// Canonical nanometres per millimetre.
const NM_PER_MM: f64 = 1_000_000.0;
/// Canonical nanometres per port unit (1 port unit = 100 nm).
const NM_PER_PORT_UNIT: f64 = NM_PER_MM / slicer_ir::UNITS_PER_MM;

/// Origin mode of the plane-path pattern (`center_of_surface_pattern`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CenterOfSurface {
    /// Centre on each surface's own inset bounding box (canonical default).
    #[default]
    EachSurface,
    /// Centre on the object's rotated bounding box.
    EachModel,
    /// Centre on the object's extended, unrotated bounding box.
    EachAssembly,
}

impl CenterOfSurface {
    /// Parse a `center_of_surface_pattern` string; unknown values fall back to
    /// canonical's default `each_surface` (the manifest declares no hard error).
    #[must_use]
    pub fn from_key(key: &str) -> Self {
        match key {
            "each_model" => Self::EachModel,
            "each_assembly" => Self::EachAssembly,
            "each_surface" => Self::EachSurface,
            _ => Self::EachSurface,
        }
    }

    /// Read `center_of_surface_pattern` from a config view, defaulting to
    /// [`CenterOfSurface::EachSurface`].
    #[must_use]
    pub fn from_config(config: &ConfigView) -> Self {
        config
            .get_string("center_of_surface_pattern")
            .map(Self::from_key)
            .unwrap_or(Self::EachSurface)
    }
}

/// Which plane-path generator to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanePathKind {
    /// Archimedean chords spiral.
    #[default]
    ArchimedeanChords,
    /// Hilbert space-filling curve.
    HilbertCurve,
    /// Octagram spiral.
    OctagramSpiral,
}

/// Inputs to [`fill_plane_path`].
#[derive(Debug, Clone, Copy, Default)]
pub struct PlanePathParams {
    /// Flow spacing in millimetres (`line_width_to_spacing` result).
    pub spacing_mm: f64,
    /// Fill density fraction (`1.0` for every solid role in this packet).
    pub density: f64,
    /// Base infill angle in radians, before the kernel adds its own `+ π/2`.
    pub direction_rad: f64,
    /// `resolution` in millimetres (already clamped to canonical's 0.001 mm floor).
    pub resolution_mm: f64,
    /// Half extents of the object's XY bounding box in canonical nanometres.
    pub object_half_extent_nm: (i64, i64),
    /// Origin selection mode.
    pub center: CenterOfSurface,
}

/// Output fragments of [`fill_plane_path`] in the caller's object-local frame,
/// in port units.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlanePathOutput {
    /// Clipped source fragments.
    pub fragments: Vec<Vec<Point2>>,
}

#[derive(Debug, Clone, Copy)]
struct Bbox {
    min: Point2,
    max: Point2,
}

impl Bbox {
    fn empty() -> Self {
        Self {
            min: Point2 {
                x: i64::MAX,
                y: i64::MAX,
            },
            max: Point2 {
                x: i64::MIN,
                y: i64::MIN,
            },
        }
    }

    fn from_points(points: &[Point2]) -> Self {
        let mut bbox = Self::empty();
        for p in points {
            bbox.merge(*p);
        }
        bbox
    }

    fn merge(&mut self, p: Point2) {
        self.min.x = self.min.x.min(p.x);
        self.min.y = self.min.y.min(p.y);
        self.max.x = self.max.x.max(p.x);
        self.max.y = self.max.y.max(p.y);
    }

    fn offset(&mut self, delta: f64) {
        let d = delta.round() as i64;
        self.min.x -= d;
        self.min.y -= d;
        self.max.x += d;
        self.max.y += d;
    }

    fn translate(&mut self, dx: i64, dy: i64) {
        self.min.x += dx;
        self.min.y += dy;
        self.max.x += dx;
        self.max.y += dy;
    }

    fn center(&self) -> Point2 {
        Point2 {
            x: (self.min.x + self.max.x) / 2,
            y: (self.min.y + self.max.y) / 2,
        }
    }

    fn rotated(&self, angle: f64) -> Self {
        let mut out = Self::empty();
        out.merge(rotate_nm(self.min, angle));
        out.merge(rotate_nm(self.max, angle));
        out.merge(rotate_nm(
            Point2 {
                x: self.min.x,
                y: self.max.y,
            },
            angle,
        ));
        out.merge(rotate_nm(
            Point2 {
                x: self.max.x,
                y: self.min.y,
            },
            angle,
        ));
        out
    }

    fn scaled(&self, factor: f64) -> Self {
        Self {
            min: Point2 {
                x: (self.min.x as f64 * factor).round() as i64,
                y: (self.min.y as f64 * factor).round() as i64,
            },
            max: Point2 {
                x: (self.max.x as f64 * factor).round() as i64,
                y: (self.max.y as f64 * factor).round() as i64,
            },
        }
    }
}

fn rotate_nm(p: Point2, angle: f64) -> Point2 {
    let c = angle.cos();
    let s = angle.sin();
    let x = p.x as f64;
    let y = p.y as f64;
    Point2 {
        x: (c * x - s * y).round() as i64,
        y: (s * x + c * y).round() as i64,
    }
}

fn rotate_polygon(points: &[Point2], angle: f64) -> Vec<Point2> {
    points.iter().map(|p| rotate_nm(*p, angle)).collect()
}

fn to_nm_expolygon(inset: &ExPolygon) -> ExPolygon {
    let scale = (NM_PER_PORT_UNIT as i64).max(1);
    let map_ring = |ring: &Polygon| Polygon {
        points: ring
            .points
            .iter()
            .map(|p| Point2 {
                x: p.x * scale,
                y: p.y * scale,
            })
            .collect(),
    };
    ExPolygon {
        contour: map_ring(&inset.contour),
        holes: inset.holes.iter().map(map_ring).collect(),
    }
}

fn to_port_expolygon(nm: &ExPolygon) -> ExPolygon {
    let map_ring = |ring: &Polygon| Polygon {
        points: ring
            .points
            .iter()
            .map(|p| Point2 {
                x: (p.x as f64 / NM_PER_PORT_UNIT).round() as i64,
                y: (p.y as f64 / NM_PER_PORT_UNIT).round() as i64,
            })
            .collect(),
    };
    ExPolygon {
        contour: map_ring(&nm.contour),
        holes: nm.holes.iter().map(map_ring).collect(),
    }
}

fn translate_ring(points: &[Point2], dx: i64, dy: i64) -> Vec<Point2> {
    points
        .iter()
        .map(|p| Point2 {
            x: p.x - dx,
            y: p.y - dy,
        })
        .collect()
}

fn translate_expolygon_nm(expoly: &ExPolygon, dx: i64, dy: i64) -> ExPolygon {
    ExPolygon {
        contour: Polygon {
            points: translate_ring(&expoly.contour.points, dx, dy),
        },
        holes: expoly
            .holes
            .iter()
            .map(|hole| Polygon {
                points: translate_ring(&hole.points, dx, dy),
            })
            .collect(),
    }
}

fn snap_scaled(x: f64, y: f64, d: f64) -> Point2 {
    Point2 {
        x: (x * d + 0.5).floor() as i64,
        y: (y * d + 0.5).floor() as i64,
    }
}

/// Canonical `hilbert_n_to_xy` (`FillPlanePath.cpp`).
fn hilbert_n_to_xy(n: usize) -> (i64, i64) {
    const NEXT_STATE: [usize; 16] = [4, 0, 0, 12, 0, 4, 4, 8, 12, 8, 8, 4, 8, 12, 12, 0];
    const DIGIT_TO_X: [i64; 16] = [0, 1, 1, 0, 0, 0, 1, 1, 1, 0, 0, 1, 1, 1, 0, 0];
    const DIGIT_TO_Y: [i64; 16] = [0, 0, 1, 1, 0, 1, 1, 0, 1, 1, 0, 0, 1, 0, 0, 1];
    let mut ndigits = 0usize;
    let mut nc = n;
    while nc > 0 {
        nc >>= 2;
        ndigits += 1;
    }
    let mut state = if ndigits & 1 == 1 { 4 } else { 0 };
    let mut x = 0i64;
    let mut y = 0i64;
    for i in (0..ndigits).rev() {
        let digit = (n >> (i * 2)) & 3;
        state += digit;
        x |= DIGIT_TO_X[state] << i;
        y |= DIGIT_TO_Y[state] << i;
        state = NEXT_STATE[state];
    }
    (x, y)
}

fn generate_hilbert_curve(min_x: i64, min_y: i64, max_x: i64, max_y: i64, d: f64) -> Vec<Point2> {
    let mut sz = 2usize;
    let sz0 = (max_x + 1 - min_x).max(max_y + 1 - min_y).max(0) as usize;
    while sz < sz0 {
        sz <<= 1;
    }
    let sz2 = sz * sz;
    let mut out = Vec::with_capacity(sz2);
    for i in 0..sz2 {
        let (x, y) = hilbert_n_to_xy(i);
        out.push(snap_scaled((x + min_x) as f64, (y + min_y) as f64, d));
    }
    out
}

/// Canonical `generate_archimedean_chords` lattice points before the `* d` scale.
fn generate_archimedean_chords(max_x: i64, max_y: i64, resolution: f64) -> Vec<(f64, f64)> {
    let rmax = ((max_x as f64) * (max_x as f64) + (max_y as f64) * (max_y as f64)).sqrt()
        * 2.0_f64.sqrt()
        + 1.5;
    let a = 1.0;
    let b = 1.0 / (2.0 * PI);
    let mut theta = 0.0;
    let mut r = 1.0;
    let mut out = Vec::new();
    out.push((0.0, 0.0));
    out.push((1.0, 0.0));
    let mut guard = 0usize;
    while r < rmax && guard < 10_000_000 {
        guard += 1;
        let arg = (1.0 - resolution / r).clamp(-1.0, 1.0);
        theta += 2.0 * arg.acos();
        r = a + b * theta;
        out.push((r * theta.cos(), r * theta.sin()));
    }
    out
}

/// Canonical `generate_octagram_spiral` lattice points before the `* d` scale.
fn generate_octagram_spiral(max_x: i64, max_y: i64) -> Vec<(f64, f64)> {
    let rmax = ((max_x as f64) * (max_x as f64) + (max_y as f64) * (max_y as f64)).sqrt()
        * 2.0_f64.sqrt()
        + 1.5;
    let mut r = 0.0;
    let r_inc = 2.0_f64.sqrt();
    let sqrt2 = 2.0_f64.sqrt();
    let mut out = Vec::new();
    out.push((0.0, 0.0));
    let mut guard = 0usize;
    while r < rmax && guard < 10_000_000 {
        guard += 1;
        r += r_inc;
        let rx = r / sqrt2;
        let r2 = r + rx;
        out.push((r, 0.0));
        out.push((r2, rx));
        out.push((rx, rx));
        out.push((rx, r2));
        out.push((0.0, r));
        out.push((-rx, r2));
        out.push((-rx, rx));
        out.push((-r2, rx));
        out.push((-r, 0.0));
        out.push((-r2, -rx));
        out.push((-rx, -rx));
        out.push((-rx, -r2));
        out.push((0.0, -r));
        out.push((rx, -r2));
        out.push((rx, -rx));
        out.push((r2 + r_inc, -rx));
    }
    out
}

/// Generate and clip a plane-path fill for one inset expolygon.
///
/// `inset` is in the object-local frame (origin at the object's XY bbox
/// centre), in port units. The returned fragments are in the same frame and
/// units. `params.direction_rad` is the base fill angle; the kernel adds its
/// own `+ π/2` as canonical `FillBase::_infill_direction` does.
#[must_use]
pub fn fill_plane_path(
    kind: PlanePathKind,
    inset: &ExPolygon,
    params: &PlanePathParams,
) -> PlanePathOutput {
    if params.spacing_mm <= 0.0 || params.density <= 0.0 {
        return PlanePathOutput::default();
    }
    let direction = params.direction_rad + FRAC_PI_2;
    let nm_expoly = to_nm_expolygon(inset);
    if nm_expoly.contour.points.is_empty() {
        return PlanePathOutput::default();
    }
    let rotated_contour = rotate_polygon(&nm_expoly.contour.points, -direction);
    let rotated_holes: Vec<Polygon> = nm_expoly
        .holes
        .iter()
        .map(|hole| Polygon {
            points: rotate_polygon(&hole.points, -direction),
        })
        .collect();
    let rotated = ExPolygon {
        contour: Polygon {
            points: rotated_contour,
        },
        holes: rotated_holes,
    };

    let mut snug = Bbox::from_points(&rotated.contour.points);
    for hole in &rotated.holes {
        for p in &hole.points {
            snug.merge(*p);
        }
    }
    if snug.min.x > snug.max.x {
        return PlanePathOutput::default();
    }
    // Canonical scale_(spacing) at the port's 100 nm grid; quantizing the flow
    // spacing to whole port units keeps the snapped lattice aligned with
    // `mm_to_units(spacing)`.
    let spacing_port_units = (params.spacing_mm * slicer_ir::UNITS_PER_MM).round() as i64;
    if spacing_port_units <= 0 || params.density <= 0.0 {
        return PlanePathOutput::default();
    }
    let spacing_nm = spacing_port_units as f64 * NM_PER_PORT_UNIT;
    snug.offset(SCALED_EPSILON_NM);
    let d = spacing_nm / params.density;
    snug.offset(spacing_nm);

    let (hx, hy) = params.object_half_extent_nm;
    let object_bbox = Bbox {
        min: Point2 { x: -hx, y: -hy },
        max: Point2 { x: hx, y: hy },
    };
    let mut bounding_box = match params.center {
        CenterOfSurface::EachSurface => snug,
        CenterOfSurface::EachModel => object_bbox.rotated(-direction),
        CenterOfSurface::EachAssembly => {
            let mut extended = object_bbox;
            extended.merge(Point2 {
                x: object_bbox.min.y,
                y: object_bbox.min.x,
            });
            extended.merge(Point2 {
                x: object_bbox.max.y,
                y: object_bbox.max.x,
            });
            extended.scaled(2.0_f64.sqrt())
        }
    };
    let centered = matches!(
        kind,
        PlanePathKind::ArchimedeanChords | PlanePathKind::OctagramSpiral
    );
    let shift = if centered {
        bounding_box.center()
    } else {
        bounding_box.min
    };
    let shifted_expoly = translate_expolygon_nm(&rotated, shift.x, shift.y);
    bounding_box.translate(-shift.x, -shift.y);

    let min_x = (bounding_box.min.x as f64 / d).ceil() as i64;
    let min_y = (bounding_box.min.y as f64 / d).ceil() as i64;
    let max_x = (bounding_box.max.x as f64 / d).ceil() as i64;
    let max_y = (bounding_box.max.y as f64 / d).ceil() as i64;
    let resolution = params.resolution_mm * NM_PER_MM / d;

    let source_nm: Vec<Point2> = match kind {
        PlanePathKind::ArchimedeanChords => generate_archimedean_chords(max_x, max_y, resolution)
            .into_iter()
            .map(|(x, y)| snap_scaled(x, y, d))
            .collect(),
        PlanePathKind::HilbertCurve => generate_hilbert_curve(min_x, min_y, max_x, max_y, d),
        PlanePathKind::OctagramSpiral => generate_octagram_spiral(max_x, max_y)
            .into_iter()
            .map(|(x, y)| snap_scaled(x, y, d))
            .collect(),
    };
    if source_nm.len() < 2 {
        return PlanePathOutput::default();
    }
    let source_port: Vec<Point2> = source_nm
        .iter()
        .map(|p| Point2 {
            x: (p.x as f64 / NM_PER_PORT_UNIT).round() as i64,
            y: (p.y as f64 / NM_PER_PORT_UNIT).round() as i64,
        })
        .collect();
    let clip_port = to_port_expolygon(&shifted_expoly);
    let clipped =
        crate::polygon_ops::clip_polylines(&[source_port], std::slice::from_ref(&clip_port));

    let shift_port_x = (shift.x as f64 / NM_PER_PORT_UNIT).round() as i64;
    let shift_port_y = (shift.y as f64 / NM_PER_PORT_UNIT).round() as i64;
    let cos_a = direction.cos();
    let sin_a = direction.sin();
    let mut fragments = Vec::with_capacity(clipped.len());
    for fragment in clipped {
        if fragment.len() < 2 {
            continue;
        }
        let out: Vec<Point2> = fragment
            .into_iter()
            .map(|p| {
                let x = (p.x + shift_port_x) as f64;
                let y = (p.y + shift_port_y) as f64;
                Point2 {
                    x: (cos_a * x - sin_a * y).round() as i64,
                    y: (sin_a * x + cos_a * y).round() as i64,
                }
            })
            .collect();
        fragments.push(out);
    }
    PlanePathOutput { fragments }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square_mm(cx: f32, cy: f32, side: f32) -> ExPolygon {
        let h = side / 2.0;
        let pt = |x: f32, y: f32| Point2::from_mm(x, y);
        ExPolygon {
            contour: Polygon {
                points: vec![
                    pt(cx - h, cy - h),
                    pt(cx + h, cy - h),
                    pt(cx + h, cy + h),
                    pt(cx - h, cy + h),
                ],
            },
            holes: Vec::new(),
        }
    }

    fn manhattan(a: (i64, i64), b: (i64, i64)) -> i64 {
        (a.0 - b.0).abs() + (a.1 - b.1).abs()
    }

    /// Canonical `hilbert_n_to_xy` / `generate_hilbert_curve` visits a 4x4 and
    /// an 8x8 lattice exactly once with unit Manhattan steps.
    #[test]
    fn ac3_hilbert_visits_lattice_once_with_unit_steps() {
        for (count, side) in [(16usize, 4usize), (64, 8)] {
            let mut seen = std::collections::BTreeSet::new();
            for n in 0..count {
                let point = hilbert_n_to_xy(n);
                assert!(seen.insert(point), "duplicate point {point:?}");
                assert!(point.0 >= 0 && point.0 < side as i64);
                assert!(point.1 >= 0 && point.1 < side as i64);
                if n > 0 {
                    assert_eq!(
                        manhattan(hilbert_n_to_xy(n - 1), point),
                        1,
                        "consecutive Hilbert points must be neighbours"
                    );
                }
            }
            assert_eq!(seen.len(), side * side);
        }
    }

    /// Canonical `generate_archimedean_chords`: starts `(0,0)`, `(1,0)` and then
    /// walks `r = 1 + theta/(2*pi)` with strictly increasing theta.
    #[test]
    fn ac3_archimedean_starts_and_follows_spiral_equation() {
        let pts = generate_archimedean_chords(50, 50, 0.02);
        assert_eq!(pts[0], (0.0, 0.0));
        assert_eq!(pts[1], (1.0, 0.0));
        let mut prev_theta: f64 = 0.0;
        for &(x, y) in &pts[2..] {
            let r = (x * x + y * y).sqrt();
            let mut theta = y.atan2(x).rem_euclid(2.0 * PI);
            while theta <= prev_theta {
                theta += 2.0 * PI;
            }
            let predicted = 1.0 + theta / (2.0 * PI);
            assert!(
                (r - predicted).abs() < 1e-9,
                "point ({x},{y}) r={r} != 1+theta/(2pi)={predicted}"
            );
            assert!(theta > prev_theta, "theta must strictly increase");
            prev_theta = theta;
        }
    }

    /// Canonical `generate_octagram_spiral`: 16 points per ring, ring radius
    /// steps by sqrt(2); the first 15 vertices lie on the 22.5-degree grid and
    /// the sixteenth is the ring-closing jump `(r2 + sqrt2, -rx)`.
    #[test]
    fn ac3_octagram_rings_and_directions() {
        let pts = generate_octagram_spiral(50, 50);
        assert_eq!(pts[0], (0.0, 0.0));
        let ring_len = 16usize;
        let mut ring_index = 0usize;
        let mut prev_r = 0.0_f64;
        while 1 + ring_index * ring_len < pts.len() {
            let start = 1 + ring_index * ring_len;
            let end = (start + ring_len).min(pts.len());
            if end - start < ring_len {
                break;
            }
            let ring = &pts[start..end];
            let k = ring_index as f64 + 1.0;
            let expected_r = k * 2.0_f64.sqrt();
            let r = ring[0].0;
            assert!((r - expected_r).abs() < 1e-9);
            assert!(r > prev_r);
            prev_r = r;
            let rx = r / 2.0_f64.sqrt();
            let r2 = r + rx;
            let center = [0.0, 0.0];
            // First 15 vertices: 0, 22.5, ... 315 degrees.
            for i in 0..15 {
                let dx = ring[i].0 - center[0];
                let dy = ring[i].1 - center[1];
                let angle = dy.atan2(dx).to_degrees().rem_euclid(360.0);
                assert!(
                    (angle - 22.5 * i as f64).abs() < 1e-9,
                    "ring {k} vertex {i} angle {angle} != {}",
                    22.5 * i as f64
                );
            }
            let last = ring[15];
            let expected_last = (r2 + 2.0_f64.sqrt(), -rx);
            assert!((last.0 - expected_last.0).abs() < 1e-9);
            assert!((last.1 - expected_last.1).abs() < 1e-9);
            ring_index += 1;
        }
        assert!(ring_index > 0);
    }

    /// AC-3: `fill_plane_path(HilbertCurve, ...)` on a 20x20 mm square at
    /// `direction = π/2` (solid_infill_direction = 0) with `EachSurface`.
    /// The square is centred on the object origin so the snug bbox is
    /// `[-10mm, 10mm]` rotated by -π/2 (still `[-10mm, 10mm]`), inflated by
    /// `SCALED_EPSILON` (1 port unit) and offset by one flow spacing
    /// `d = mm_to_units(s) = 4071` units:
    /// `shift = (-100000 - 1 - 4071, same) = (-104072, -104072)` in the rotated
    /// frame. After the kernel's back-transform (`+shift`, then `rotate(+π/2)`),
    /// the lattice anchor is `R90(shift) = (104072, -104072)` and the lattice
    /// basis is `(0, d)` / `(-d, 0)`: every emitted vertex has
    /// `x ≡ 104072 (mod d)` and `y ≡ -104072 (mod d)` within 1 port unit.
    /// Every vertex lies inside the input inset (+1 unit).
    #[test]
    fn ac3_hilbert_vertices_on_lattice_and_inside_inset() {
        let inset = square_mm(0.0, 0.0, 20.0);
        let s_mm = crate::flow::line_width_to_spacing(0.45, 0.2).unwrap();
        let d_port = slicer_ir::mm_to_units(s_mm);
        let shift_port = -(100_000 + 1 + d_port);
        let anchor_x = -shift_port;
        let anchor_y = shift_port;
        let params = PlanePathParams {
            spacing_mm: f64::from(s_mm),
            density: 1.0,
            resolution_mm: 0.01,
            object_half_extent_nm: (
                slicer_ir::mm_to_units(10.0) * 100,
                slicer_ir::mm_to_units(10.0) * 100,
            ),
            center: CenterOfSurface::EachSurface,
            ..PlanePathParams::default()
        };
        let out = fill_plane_path(PlanePathKind::HilbertCurve, &inset, &params);
        let mut vertices = 0usize;
        let mut off_lattice = 0usize;
        for fragment in &out.fragments {
            for (index, p) in fragment.iter().enumerate() {
                vertices += 1;
                let inner = slicer_ir::mm_to_units(10.0) + 1;
                assert!(
                    p.x.abs() <= inner && p.y.abs() <= inner,
                    "vertex {p:?} outside inset"
                );
                // AC-3 exempts the clip endpoints; every interior vertex must
                // be an exact copied source vertex on the lattice.
                if index == 0 || index + 1 == fragment.len() {
                    continue;
                }
                let lx = (p.x - anchor_x) as f64;
                let ly = (p.y - anchor_y) as f64;
                let rx = lx.rem_euclid(d_port as f64);
                let ry = ly.rem_euclid(d_port as f64);
                let dist = |r: f64| r.min(d_port as f64 - r);
                if dist(rx) > 1.0 || dist(ry) > 1.0 {
                    off_lattice += 1;
                }
            }
        }
        assert!(vertices > 0, "population guard: Hilbert fragments exist");
        assert_eq!(
            off_lattice, 0,
            "{off_lattice} vertices off the hand-derived lattice"
        );
    }
}
