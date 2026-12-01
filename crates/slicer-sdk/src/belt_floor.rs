//! Belt-printer floor geometry helpers for guest modules.
//!
//! Wraps [`slicer_ir::belt::BeltFloorContext`] for guest modules that only see
//! a [`ConfigView`] and clip geometry through [`crate::host::clip_polygons`].
//!
//! When `belt_printer` is `false` (or the rotation does not tilt the belt),
//! [`BeltFloor::from_config`] returns `Ok(None)` so Cartesian slicing pays zero
//! overhead.

use slicer_ir::belt::{BeltFloorContext, FloorHalfPlane};
use slicer_ir::resolved_config::ResolvedConfig;
use slicer_ir::{ConfigView, ExPolygon, Point2, Point3WithWidth, Polygon};

use crate::coords::{mm_to_units, units_to_mm};
use crate::error::ModuleError;
use crate::host::{self, ClipOperation};

/// Pad (mm) added to the unconstrained axes of the half-plane clip rectangle so
/// polygon edges on the bounding box are never touched by the side walls.
const CLIP_PAD_MM: f64 = 10.0;

/// Guest-side wrapper around [`BeltFloorContext`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeltFloor {
    ctx: BeltFloorContext,
}

impl BeltFloor {
    /// Build from a module's [`ConfigView`].
    ///
    /// Returns `Ok(None)` when belt mode is disabled or the rotation does not
    /// tilt the belt. Missing belt keys fall back to their registry defaults
    /// (`belt_printer = false`), so modules whose unit tests construct a
    /// minimal `ConfigView` without belt keys work unchanged.
    pub fn from_config(config: &ConfigView) -> Result<Option<Self>, ModuleError> {
        let belt = ResolvedConfig::belt_config_from_lookup(&|key| config.get(key))
            .map_err(|err| ModuleError::fatal(1, err.to_string()))?;
        Ok(BeltFloorContext::from_config(&belt).map(|ctx| Self { ctx }))
    }

    /// Construct directly from a [`BeltFloorContext`] (primarily for tests).
    #[must_use]
    pub const fn new(ctx: BeltFloorContext) -> Self {
        Self { ctx }
    }

    /// Underlying [`BeltFloorContext`].
    #[must_use]
    pub const fn context(&self) -> BeltFloorContext {
        self.ctx
    }

    /// Slicing-frame belt floor height (mm) at `(x_mm, y_mm)`.
    #[must_use]
    pub fn z_floor_at(&self, x_mm: f32, y_mm: f32) -> f32 {
        self.ctx.z_floor_at_xy(f64::from(x_mm), f64::from(y_mm)) as f32
    }

    /// Whether slicing-frame point `(x_mm, y_mm, z_mm)` lies on or above the
    /// belt floor.
    #[must_use]
    pub fn is_above_floor(&self, x_mm: f32, y_mm: f32, z_mm: f32) -> bool {
        self.ctx
            .is_above_floor(f64::from(x_mm), f64::from(y_mm), f64::from(z_mm))
    }

    /// Coordinate along `from_axis` (`0 = X`, `1 = Y`) where the belt plane
    /// intersects slicing plane `z_mm`.
    #[must_use]
    pub fn u_floor_at_z(&self, z_mm: f32) -> f32 {
        self.ctx.u_floor_at_z(f64::from(z_mm)) as f32
    }

    /// Clip `polygons` at slicing plane `z_mm` to the half-plane on or above
    /// the belt floor.
    ///
    /// Fast-paths when the polygon bounding box lies completely above or
    /// completely below the floor without invoking the host clipper.
    #[must_use]
    pub fn clip_polygons_above_floor(&self, polygons: &[ExPolygon], z_mm: f32) -> Vec<ExPolygon> {
        let Some((min_x, max_x, min_y, max_y)) = polygons_bbox_mm(polygons) else {
            return Vec::new();
        };
        let (span_min, span_max) = if self.ctx.floor.from_axis == 0 {
            (min_x, max_x)
        } else {
            (min_y, max_y)
        };
        match self
            .ctx
            .half_plane_span(f64::from(z_mm), span_min, span_max, CLIP_PAD_MM)
        {
            FloorHalfPlane::AllAbove => polygons.to_vec(),
            FloorHalfPlane::AllBelow => Vec::new(),
            FloorHalfPlane::Clipped(u_lo, u_hi) => {
                let rect = if self.ctx.floor.from_axis == 0 {
                    rect_expolygon_mm(u_lo, u_hi, min_y - CLIP_PAD_MM, max_y + CLIP_PAD_MM)
                } else {
                    rect_expolygon_mm(min_x - CLIP_PAD_MM, max_x + CLIP_PAD_MM, u_lo, u_hi)
                };
                host::clip_polygons(polygons, &[rect], ClipOperation::Intersection)
            }
        }
    }

    /// Clip `polygons` at slicing plane `z_mm` to the belt-contact band of
    /// vertical thickness `dz_mm` (`z_mm - dz_mm <= z_floor(u) <= z_mm`).
    #[must_use]
    pub fn clip_polygons_to_contact_band(
        &self,
        polygons: &[ExPolygon],
        z_mm: f32,
        dz_mm: f32,
    ) -> Vec<ExPolygon> {
        let Some((min_x, max_x, min_y, max_y)) = polygons_bbox_mm(polygons) else {
            return Vec::new();
        };
        let (u_lo, u_hi) = self.ctx.contact_band_u(f64::from(z_mm), f64::from(dz_mm));
        let (span_min, span_max) = if self.ctx.floor.from_axis == 0 {
            (min_x, max_x)
        } else {
            (min_y, max_y)
        };
        if span_max < u_lo - 1e-6 || span_min > u_hi + 1e-6 {
            return Vec::new();
        }
        let rect = if self.ctx.floor.from_axis == 0 {
            rect_expolygon_mm(u_lo, u_hi, min_y - CLIP_PAD_MM, max_y + CLIP_PAD_MM)
        } else {
            rect_expolygon_mm(min_x - CLIP_PAD_MM, max_x + CLIP_PAD_MM, u_lo, u_hi)
        };
        host::clip_polygons(polygons, &[rect], ClipOperation::Intersection)
    }

    /// Clip a 2D polyline at slicing plane `z_mm` to the half-plane on or above
    /// the belt floor, splitting into sub-polylines where segments cross the
    /// belt plane.
    #[must_use]
    pub fn clip_polyline_above_floor(
        &self,
        points: &[Point3WithWidth],
        z_mm: f32,
    ) -> Vec<Vec<Point3WithWidth>> {
        if points.len() < 2 {
            return Vec::new();
        }
        let signed_margin = |p: &Point3WithWidth| -> f64 {
            f64::from(z_mm) - self.ctx.z_floor_at_xy(f64::from(p.x), f64::from(p.y))
        };
        let mut out: Vec<Vec<Point3WithWidth>> = Vec::new();
        let mut current: Vec<Point3WithWidth> = Vec::new();
        for pair in points.windows(2) {
            let (a, b) = (&pair[0], &pair[1]);
            let da = signed_margin(a);
            let db = signed_margin(b);
            let a_in = da >= -1e-6;
            let b_in = db >= -1e-6;
            match (a_in, b_in) {
                (true, true) => {
                    if current.is_empty() {
                        current.push(*a);
                    }
                    current.push(*b);
                }
                (true, false) => {
                    if current.is_empty() {
                        current.push(*a);
                    }
                    let t = (da / (da - db)).clamp(0.0, 1.0) as f32;
                    current.push(lerp_point(a, b, t));
                    if current.len() >= 2 {
                        out.push(std::mem::take(&mut current));
                    } else {
                        current.clear();
                    }
                }
                (false, true) => {
                    let t = (da / (da - db)).clamp(0.0, 1.0) as f32;
                    current.push(lerp_point(a, b, t));
                    current.push(*b);
                }
                (false, false) => {}
            }
        }
        if current.len() >= 2 {
            out.push(current);
        }
        out
    }
}

fn lerp_point(a: &Point3WithWidth, b: &Point3WithWidth, t: f32) -> Point3WithWidth {
    let mut out = *a;
    out.x = a.x + (b.x - a.x) * t;
    out.y = a.y + (b.y - a.y) * t;
    out.z = a.z + (b.z - a.z) * t;
    out.width = a.width + (b.width - a.width) * t;
    out
}

fn polygons_bbox_mm(polygons: &[ExPolygon]) -> Option<(f64, f64, f64, f64)> {
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    for poly in polygons {
        for pt in &poly.contour.points {
            let x = f64::from(units_to_mm(pt.x));
            let y = f64::from(units_to_mm(pt.y));
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            any = true;
        }
    }
    any.then_some((min_x, max_x, min_y, max_y))
}

fn rect_expolygon_mm(x0: f64, x1: f64, y0: f64, y1: f64) -> ExPolygon {
    let ix0 = mm_to_units(x0 as f32);
    let ix1 = mm_to_units(x1 as f32);
    let iy0 = mm_to_units(y0 as f32);
    let iy1 = mm_to_units(y1 as f32);
    ExPolygon {
        contour: Polygon {
            points: vec![
                Point2 { x: ix0, y: iy0 },
                Point2 { x: ix1, y: iy0 },
                Point2 { x: ix1, y: iy1 },
                Point2 { x: ix0, y: iy1 },
            ],
        },
        holes: Vec::new(),
    }
}
