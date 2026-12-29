// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Feature/Interlocking/VoxelUtils.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Voxel-grid kernel for interlocking beams, ported from OrcaSlicer
//! `VoxelUtils` (`VoxelUtils.hpp` / `VoxelUtils.cpp`).
//!
//! Coordinates are Pinch 'n Print scaled integers: 1 unit = 100 nm
//! (`slicer_ir::UNITS_PER_MM = 10_000` units per millimetre). Canonical
//! OrcaSlicer constants in nanometres are therefore divided by 100 at the
//! call sites (for example `ignored_gap_ = 100u` nm becomes `1` unit).

use std::ops::Add;

use slicer_ir::{ExPolygon, Point2, Polygon};

/// A 3D voxel-grid coordinate (cell indices), matching canonical `GridPoint3`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct GridPoint3 {
    /// X cell index.
    pub x: i64,
    /// Y cell index.
    pub y: i64,
    /// Z cell index (beam-row index, not a layer index).
    pub z: i64,
}

impl GridPoint3 {
    /// Construct a grid coordinate.
    #[must_use]
    pub const fn new(x: i64, y: i64, z: i64) -> Self {
        Self { x, y, z }
    }

    /// Read one component by axis index (`0 = x`, `1 = y`, `2 = z`).
    #[must_use]
    pub const fn component(self, dim: usize) -> i64 {
        match dim {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    /// Mutate one component by axis index (`0 = x`, `1 = y`, `2 = z`).
    pub fn set_component(&mut self, dim: usize, value: i64) {
        match dim {
            0 => self.x = value,
            1 => self.y = value,
            _ => self.z = value,
        }
    }
}

impl Add for GridPoint3 {
    type Output = Self;

    fn add(self, rhs: Self) -> Self::Output {
        Self {
            x: self.x + rhs.x,
            y: self.y + rhs.y,
            z: self.z + rhs.z,
        }
    }
}

/// A 3D coordinate or vector in Pinch 'n Print scaled units (or layer indices
/// for the Z voxel dimension), matching canonical `Vec3crd`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Vec3Units {
    /// X coordinate.
    pub x: i64,
    /// Y coordinate.
    pub y: i64,
    /// Z coordinate.
    pub z: i64,
}

impl Vec3Units {
    /// Construct a 3D coordinate.
    #[must_use]
    pub const fn new(x: i64, y: i64, z: i64) -> Self {
        Self { x, y, z }
    }

    /// Read one component by axis index (`0 = x`, `1 = y`, `2 = z`).
    #[must_use]
    pub const fn component(self, dim: usize) -> i64 {
        match dim {
            0 => self.x,
            1 => self.y,
            _ => self.z,
        }
    }

    /// Mutate one component by axis index (`0 = x`, `1 = y`, `2 = z`).
    pub fn set_component(&mut self, dim: usize, value: i64) {
        match dim {
            0 => self.x = value,
            1 => self.y = value,
            _ => self.z = value,
        }
    }
}

/// Dilation kernel shape, matching canonical `DilationKernel::Type`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DilationKernelType {
    /// Full axis-aligned cube.
    Cube,
    /// Manhattan-distance diamond in X, Y and Z.
    Diamond,
    /// Manhattan-distance diamond in XY, extruded straight in Z.
    Prism,
}

/// A dilation kernel over relative voxel offsets, matching canonical
/// `DilationKernel`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DilationKernel {
    /// Kernel size in number of voxel cells per axis.
    pub kernel_size: GridPoint3,
    /// Kernel shape.
    pub kind: DilationKernelType,
    /// All relative cell offsets covered by the kernel.
    pub relative_cells: Vec<GridPoint3>,
}

impl DilationKernel {
    /// Build a kernel exactly matching canonical `DilationKernel::DilationKernel`.
    ///
    /// The loop is half-open over `[start, end)` where
    /// `start = -(kernel_size / 2)` and `end = kernel_size - (kernel_size / 2)`,
    /// with truncating integer division. `mult = kx * ky * kz`; for a non-cube
    /// kernel a cell's relative distances use
    /// `limit[d] = if c < 0 { start[d] } else { end[d] - 1 }` (with `0` clamped
    /// to `1`) and `rel_dists[d] = (mult * c) / limit[d]`.
    #[must_use]
    pub fn new(kernel_size: GridPoint3, kind: DilationKernelType) -> Self {
        let kx = kernel_size.x;
        let ky = kernel_size.y;
        let kz = kernel_size.z;
        let mult = kx * ky * kz;
        let half_kernel = GridPoint3::new(kx / 2, ky / 2, kz / 2);
        let start = GridPoint3::new(-half_kernel.x, -half_kernel.y, -half_kernel.z);
        let end = GridPoint3::new(kx - half_kernel.x, ky - half_kernel.y, kz - half_kernel.z);
        let mut relative_cells = Vec::new();
        for x in start.x..end.x {
            for y in start.y..end.y {
                for z in start.z..end.z {
                    let current = GridPoint3::new(x, y, z);
                    if kind != DilationKernelType::Cube {
                        let mut limit = GridPoint3::new(
                            if x < 0 { start.x } else { end.x - 1 },
                            if y < 0 { start.y } else { end.y - 1 },
                            if z < 0 { start.z } else { end.z - 1 },
                        );
                        if limit.x == 0 {
                            limit.x = 1;
                        }
                        if limit.y == 0 {
                            limit.y = 1;
                        }
                        if limit.z == 0 {
                            limit.z = 1;
                        }
                        let rel_x = (mult * x) / limit.x;
                        let rel_y = (mult * y) / limit.y;
                        let rel_z = (mult * z) / limit.z;
                        let skip = match kind {
                            DilationKernelType::Cube => false,
                            DilationKernelType::Diamond => rel_x + rel_y + rel_z > mult,
                            DilationKernelType::Prism => rel_x + rel_y > mult,
                        };
                        if skip {
                            continue;
                        }
                    }
                    relative_cells.push(current);
                }
            }
        }
        Self {
            kernel_size,
            kind,
            relative_cells,
        }
    }
}

/// Translate an `ExPolygon` in place by `(dx, dy)` scaled units.
pub fn translate_expolygon(poly: &mut ExPolygon, dx: i64, dy: i64) {
    if dx == 0 && dy == 0 {
        return;
    }
    for point in &mut poly.contour.points {
        point.x += dx;
        point.y += dy;
    }
    for hole in &mut poly.holes {
        for point in &mut hole.points {
            point.x += dx;
            point.y += dy;
        }
    }
}

/// Voxel grid utilities matching canonical `VoxelUtils`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VoxelGrid {
    /// Voxel cell size: XY in scaled units, Z in layers.
    pub cell_size: Vec3Units,
}

impl VoxelGrid {
    /// Construct a grid with the given cell size.
    #[must_use]
    pub const fn new(cell_size: Vec3Units) -> Self {
        Self { cell_size }
    }

    /// Convert a coordinate to its grid cell index.
    ///
    /// Canonical expression: `coord / cell_size_[dim] - (coord < 0)`.
    /// Note the negative-multiple property: with `size = 100`,
    /// `-100 / 100 - 1 == -2` (cells are half-open `[k*size, (k+1)*size)`).
    #[must_use]
    pub fn to_grid_coord(&self, coord: i64, dim: usize) -> i64 {
        let size = self.cell_size.component(dim);
        coord / size - i64::from(coord < 0)
    }

    /// Convert a 3D coordinate to a grid cell coordinate.
    #[must_use]
    pub fn to_grid_point(&self, x: i64, y: i64, z: i64) -> GridPoint3 {
        GridPoint3::new(
            self.to_grid_coord(x, 0),
            self.to_grid_coord(y, 1),
            self.to_grid_coord(z, 2),
        )
    }

    /// Lower coordinate of a grid cell along one axis.
    #[must_use]
    pub fn to_lower_coord(&self, grid_coord: i64, dim: usize) -> i64 {
        grid_coord * self.cell_size.component(dim)
    }

    /// Lower corner of a grid cell in scaled units (Z is a layer coordinate).
    #[must_use]
    pub fn to_lower_corner(&self, location: GridPoint3) -> Vec3Units {
        Vec3Units::new(
            self.to_lower_coord(location.x, 0),
            self.to_lower_coord(location.y, 1),
            self.to_lower_coord(location.z, 2),
        )
    }

    /// Rectangular XY cross-section of a voxel cell as a CCW four-point polygon.
    #[must_use]
    pub fn to_polygon(&self, location: GridPoint3) -> Polygon {
        let c = self.to_lower_corner(location);
        let w = self.cell_size.x;
        let h = self.cell_size.y;
        Polygon {
            points: vec![
                Point2 { x: c.x, y: c.y },
                Point2 { x: c.x + w, y: c.y },
                Point2 {
                    x: c.x + w,
                    y: c.y + h,
                },
                Point2 { x: c.x, y: c.y + h },
            ],
        }
    }

    /// Walk the cells crossed by a 3D line segment in canonical DDA order.
    ///
    /// Returns `false` when the callback returned `false`, otherwise `true`.
    pub fn walk_line<F>(&self, start: Vec3Units, end: Vec3Units, mut process: F) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        let diff = Vec3Units::new(end.x - start.x, end.y - start.y, end.z - start.z);
        let start_cell = self.to_grid_point(start.x, start.y, start.z);
        let end_cell = self.to_grid_point(end.x, end.y, end.z);
        if start_cell == end_cell {
            return process(start_cell);
        }
        let mut current = start_cell;
        loop {
            if !process(current) {
                return false;
            }
            let mut stepping_dim: Option<usize> = None;
            let mut percentage_along_line = f64::MAX;
            for dim in 0..3 {
                let d = diff.component(dim);
                if d == 0 {
                    continue;
                }
                let cell = self.cell_size.component(dim);
                let crossing_boundary =
                    self.to_lower_coord(current.component(dim), dim) + if d > 0 { cell } else { 0 };
                let percentage_here = (crossing_boundary - start.component(dim)) as f64 / d as f64;
                if percentage_here < percentage_along_line {
                    percentage_along_line = percentage_here;
                    stepping_dim = Some(dim);
                }
            }
            let Some(dim) = stepping_dim else {
                return true;
            };
            if percentage_along_line > 1.0 {
                return true;
            }
            let step = if diff.component(dim) > 0 { 1 } else { -1 };
            current.set_component(dim, current.component(dim) + step);
        }
    }

    /// Walk the cells crossed by every ring (contour and holes) of `polys` at
    /// height `z`.
    pub fn walk_polygons<F>(&self, polys: &ExPolygon, z: i64, mut process: F) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        let rings = std::iter::once(&polys.contour).chain(polys.holes.iter());
        for poly in rings {
            let Some(last) = poly.points.last() else {
                continue;
            };
            let mut last = *last;
            for point in &poly.points {
                if !self.walk_line(
                    Vec3Units::new(last.x, last.y, z),
                    Vec3Units::new(point.x, point.y, z),
                    &mut process,
                ) {
                    return false;
                }
                last = *point;
            }
        }
        true
    }

    /// Wrap a cell callback so each visited cell is dilated by `kernel`.
    pub fn dilate<'a, F>(
        &self,
        kernel: &'a DilationKernel,
        mut process: F,
    ) -> impl FnMut(GridPoint3) -> bool + 'a
    where
        F: FnMut(GridPoint3) -> bool + 'a,
    {
        move |location: GridPoint3| {
            for relative in &kernel.relative_cells {
                if !process(location + *relative) {
                    return false;
                }
            }
            true
        }
    }

    /// Walk the cells near every ring of `polys` at height `z`, dilating by
    /// `kernel`.
    pub fn walk_dilated_polygons<F>(
        &self,
        polys: &ExPolygon,
        z: i64,
        kernel: &DilationKernel,
        mut process: F,
    ) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        let mut translated = polys.clone();
        let k = GridPoint3::new(
            kernel.kernel_size.x % 2,
            kernel.kernel_size.y % 2,
            kernel.kernel_size.z % 2,
        );
        let translation = Vec3Units::new(
            (1 - k.x) * self.cell_size.x / 2,
            (1 - k.y) * self.cell_size.y / 2,
            (1 - k.z) * self.cell_size.z / 2,
        );
        if translation.x != 0 && translation.y != 0 {
            translate_expolygon(&mut translated, translation.x, translation.y);
        }
        let mut dilated = self.dilate(kernel, &mut process);
        self.walk_polygons(&translated, z + translation.z, &mut dilated)
    }

    /// Walk every cell whose interior lattice sample lies inside `polys` at
    /// height `z`.
    pub fn walk_areas<F>(&self, polys: &ExPolygon, z: i64, process: F) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        let mut translated = polys.clone();
        let translation = Vec3Units::new(
            -self.cell_size.x / 2,
            -self.cell_size.y / 2,
            -self.cell_size.z / 2,
        );
        if translation.x != 0 && translation.y != 0 {
            translate_expolygon(&mut translated, translation.x, translation.y);
        }
        self.walk_areas_inner(&translated, z, process)
    }

    /// Walk every cell in the area of `polys` at height `z`, dilating by
    /// `kernel`.
    pub fn walk_dilated_areas<F>(
        &self,
        polys: &ExPolygon,
        z: i64,
        kernel: &DilationKernel,
        mut process: F,
    ) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        let mut translated = polys.clone();
        let k = GridPoint3::new(
            kernel.kernel_size.x % 2,
            kernel.kernel_size.y % 2,
            kernel.kernel_size.z % 2,
        );
        let translation = Vec3Units::new(
            (1 - k.x) * self.cell_size.x / 2 - self.cell_size.x / 2,
            (1 - k.y) * self.cell_size.y / 2 - self.cell_size.y / 2,
            (1 - k.z) * self.cell_size.z / 2 - self.cell_size.z / 2,
        );
        if translation.x != 0 && translation.y != 0 {
            translate_expolygon(&mut translated, translation.x, translation.y);
        }
        let mut dilated = self.dilate(kernel, &mut process);
        self.walk_areas_inner(&translated, z + translation.z, &mut dilated)
    }

    fn walk_areas_inner<F>(&self, polys: &ExPolygon, z: i64, mut process: F) -> bool
    where
        F: FnMut(GridPoint3) -> bool,
    {
        for (x, y) in spread_dots_area(polys, self.cell_size) {
            let cell = self.to_grid_point(x + self.cell_size.x / 2, y + self.cell_size.y / 2, z);
            if !process(cell) {
                return false;
            }
        }
        true
    }
}

fn div_floor(numerator: i64, denominator: i64) -> i64 {
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder < 0 {
        quotient - 1
    } else {
        quotient
    }
}

fn ceil_div_i128(numerator: i128, denominator: i128) -> i128 {
    debug_assert!(denominator > 0);
    let quotient = numerator / denominator;
    let remainder = numerator % denominator;
    if remainder > 0 {
        quotient + 1
    } else {
        quotient
    }
}

/// Direct vertical-scanline replacement for canonical `spreadDotsArea`
/// (`VoxelUtils.cpp`).
///
/// Canonical fills the `ExPolygon` with `ipAlignedRectilinear` at 90 degrees
/// with spacing `cell_size.x`, then samples each vertical fill line at
/// `cell_size.y` stride. This implementation intersects vertical lines at
/// X positions `k * cell_size.x` with every contour/hole edge (even-odd rule)
/// and emits lattice points `(k * cell_size.x, m * cell_size.y)` inside the
/// half-open Y intervals, honoring holes.
fn spread_dots_area(poly: &ExPolygon, cell: Vec3Units) -> Vec<(i64, i64)> {
    if cell.x <= 0 || cell.y <= 0 {
        return Vec::new();
    }
    let mut min_x = i64::MAX;
    let mut max_x = i64::MIN;
    let mut has_points = false;
    for point in &poly.contour.points {
        min_x = min_x.min(point.x);
        max_x = max_x.max(point.x);
        has_points = true;
    }
    if !has_points {
        return Vec::new();
    }
    let k_min = div_floor(min_x, cell.x);
    let k_max = div_floor(max_x, cell.x);
    let rings = std::iter::once(&poly.contour).chain(poly.holes.iter());
    let mut dots = Vec::new();
    for k in k_min..=k_max {
        let x = k * cell.x;
        let mut hits: Vec<(i128, i128)> = Vec::new();
        for ring in rings.clone() {
            let n = ring.points.len();
            if n < 2 {
                continue;
            }
            for index in 0..n {
                let p1 = ring.points[(index + n - 1) % n];
                let p2 = ring.points[index];
                if p1.x == p2.x {
                    continue;
                }
                let crosses = if p1.x < p2.x {
                    x >= p1.x && x < p2.x
                } else {
                    x >= p2.x && x < p1.x
                };
                if !crosses {
                    continue;
                }
                let den_raw = i128::from(p2.x - p1.x);
                let mut num =
                    i128::from(p1.y) * den_raw + i128::from(p2.y - p1.y) * i128::from(x - p1.x);
                let den = if den_raw < 0 {
                    num = -num;
                    -den_raw
                } else {
                    den_raw
                };
                hits.push((num, den));
            }
        }
        if hits.len() < 2 {
            continue;
        }
        hits.sort_by(|left, right| (left.0 * right.1).cmp(&(right.0 * left.1)));
        for pair in hits.chunks_exact(2) {
            let (lo_num, lo_den) = pair[0];
            let (hi_num, hi_den) = pair[1];
            if lo_num * hi_den >= hi_num * lo_den {
                continue;
            }
            let lo_scale = lo_den * i128::from(cell.y);
            let hi_scale = hi_den * i128::from(cell.y);
            let m_start = ceil_div_i128(lo_num, lo_scale);
            let m_end_exclusive = ceil_div_i128(hi_num, hi_scale);
            for m in m_start..m_end_exclusive {
                let y_scaled = m * i128::from(cell.y);
                if let Ok(y) = i64::try_from(y_scaled) {
                    dots.push((x, y));
                }
            }
        }
    }
    dots.sort_unstable();
    dots.dedup();
    dots
}
