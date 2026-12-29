// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Feature/Interlocking/InterlockingGenerator.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Interlocking beam generation, ported from OrcaSlicer
//! `InterlockingGenerator` (`InterlockingGenerator.hpp` /
//! `InterlockingGenerator.cpp`).
//!
//! All geometric coordinates are Pinch 'n Print scaled units (1 unit = 100 nm).
//! Canonical OrcaSlicer nanometre constants are divided by 100:
//! * `ignored_gap_ = 100u` nm -> [`IGNORED_GAP_UNITS`] = 1 unit.
//! * `rounding_errors = 5` nm -> [`ROUNDING_ERRORS_UNITS`] = 1 unit where a
//!   non-zero morphological radius is required (a 5 nm radius is sub-unit in
//!   the 100 nm coordinate system; see `docs/DEVIATION_LOG.md`).

use std::collections::BTreeSet;

use slicer_core::polygon_ops::{
    closing_ex, difference_ex, intersection_ex, offset_with_miter_limit, opening_ex, union_ex, xor,
    OffsetJoinType, ORCA_DEFAULT_MITER_LIMIT,
};
use slicer_ir::{ExPolygon, Point2, Polygon};

use crate::voxel::{
    translate_expolygon, DilationKernel, DilationKernelType, GridPoint3, Vec3Units, VoxelGrid,
};

/// `InterlockingGenerator::ignored_gap_` = 100 nm expressed in Pinch 'n Print
/// units (1 unit = 100 nm).
pub const IGNORED_GAP_UNITS: i64 = 1;

/// Canonical `rounding_errors = 5` nm expressed as the smallest non-zero
/// Pinch 'n Print morphological radius (1 unit = 100 nm).
pub const ROUNDING_ERRORS_UNITS: i64 = 1;

/// Canonical `libslic3r.h` `EPSILON = 1e-4` (millimetres), used by the
/// enabling gate `interlocking_beam_width < EPSILON`.
pub const EPSILON_MM: f64 = 1e-4;

/// Inputs for one interlocking-beam pass, resolved from module config.
#[derive(Debug, Clone, PartialEq)]
pub struct InterlockingParams {
    /// Canonical `interlocking_beam` enable flag.
    pub interlocking_beam: bool,
    /// Canonical `interlocking_beam_width` in millimetres.
    pub beam_width_mm: f64,
    /// Canonical `interlocking_beam_layer_count` in layers.
    pub beam_layer_count: i64,
    /// Canonical `interlocking_depth` in beam cells.
    pub depth: i64,
    /// Canonical `interlocking_orientation` in degrees.
    pub orientation_deg: f64,
    /// Canonical `interlocking_boundary_avoidance` in beam cells.
    pub boundary_avoidance: i64,
    /// Resolved outer-wall extrusion width in Pinch 'n Print units
    /// (`slicer_core::flow::resolve_role_width` + `mm_to_units`).
    pub flow_width_units: i64,
}

impl Default for InterlockingParams {
    fn default() -> Self {
        Self {
            interlocking_beam: true,
            beam_width_mm: 0.8,
            beam_layer_count: 2,
            depth: 2,
            orientation_deg: 22.5,
            boundary_avoidance: 2,
            flow_width_units: 4_000,
        }
    }
}

impl InterlockingParams {
    /// Canonical enabling gate
    /// (`InterlockingGenerator::generate_interlocking_structure`):
    /// return with zero updates when `!beam || beam_layer_count < 1 ||
    /// depth < 1 || beam_width_mm < EPSILON`.
    #[must_use]
    pub fn is_enabled(&self) -> bool {
        self.interlocking_beam
            && self.beam_layer_count >= 1
            && self.depth >= 1
            && self.beam_width_mm >= EPSILON_MM
    }

    /// Scaled beam width in Pinch 'n Print units (`mm_to_units`).
    #[must_use]
    pub fn beam_width_units(&self) -> i64 {
        slicer_ir::mm_to_units(self.beam_width_mm as f32)
    }

    /// Rotation angle in radians.
    #[must_use]
    pub fn rotation_rad(&self) -> f64 {
        self.orientation_deg.to_radians()
    }

    /// Voxel cell size: XY = `2 * beam_width`, Z = `2 * beam_layer_count`.
    #[must_use]
    pub fn cell_size(&self) -> Vec3Units {
        let beam_width = self.beam_width_units();
        let cell_width = beam_width + beam_width;
        Vec3Units::new(cell_width, cell_width, 2 * self.beam_layer_count)
    }
}

fn units_to_mm(units: i64) -> f64 {
    units as f64 / slicer_ir::UNITS_PER_MM
}

fn offset_units(polygons: &[ExPolygon], delta_units: i64) -> Vec<ExPolygon> {
    if polygons.is_empty() {
        return Vec::new();
    }
    if delta_units == 0 {
        return union_ex(polygons);
    }
    offset_with_miter_limit(
        polygons,
        units_to_mm(delta_units) as f32,
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT as f32,
        0.0,
    )
}

fn opening_units(polygons: &[ExPolygon], delta_units: i64) -> Vec<ExPolygon> {
    if polygons.is_empty() {
        return Vec::new();
    }
    if delta_units <= 0 {
        return union_ex(polygons);
    }
    opening_ex(
        polygons,
        units_to_mm(delta_units),
        OffsetJoinType::Miter,
        ORCA_DEFAULT_MITER_LIMIT,
    )
}

fn closing_units(polygons: &[ExPolygon], delta_units: i64) -> Vec<ExPolygon> {
    if polygons.is_empty() {
        return Vec::new();
    }
    if delta_units <= 0 {
        return union_ex(polygons);
    }
    closing_ex(polygons, units_to_mm(delta_units), OffsetJoinType::Miter)
}

/// Rotate every contour and hole of each `ExPolygon` about the origin by
/// `angle` radians (canonical `Point::rotate`: `f64` `sin`/`cos`, rounded to
/// integer units).
pub fn expolygons_rotate(polygons: &mut [ExPolygon], angle: f64) {
    let cos_angle = angle.cos();
    let sin_angle = angle.sin();
    for expoly in polygons {
        rotate_polygon(&mut expoly.contour, cos_angle, sin_angle);
        for hole in &mut expoly.holes {
            rotate_polygon(hole, cos_angle, sin_angle);
        }
    }
}

/// Rotate every `Polygon` about the origin by `angle` radians.
pub fn polygons_rotate(polygons: &mut [Polygon], angle: f64) {
    let cos_angle = angle.cos();
    let sin_angle = angle.sin();
    for poly in polygons {
        rotate_polygon(poly, cos_angle, sin_angle);
    }
}

fn rotate_polygon(poly: &mut Polygon, cos_angle: f64, sin_angle: f64) {
    for point in &mut poly.points {
        let cur_x = point.x as f64;
        let cur_y = point.y as f64;
        point.x = (cos_angle * cur_x - sin_angle * cur_y).round() as i64;
        point.y = (sin_angle * cur_x + cos_angle * cur_y).round() as i64;
    }
}

fn signed_area2(poly: &Polygon) -> i128 {
    let points = &poly.points;
    let mut twice = 0_i128;
    for index in 0..points.len() {
        let a = points[index];
        let b = points[(index + 1) % points.len()];
        twice += i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y);
    }
    twice
}

/// Generate the per-phase, per-mesh cell microstructure polygons matching
/// canonical `InterlockingGenerator::generateMicrostructure`.
///
/// Phase 0 splits a cell into mesh 0 `[0..middle] × [0..cell_size.y]` and
/// mesh 1 `[middle..cell_size.x] × [0..cell_size.y]`; phase 1 swaps `(x, y)`
/// on every vertex and reverses the vertex order to restore CCW winding so
/// downstream clipping treats both phases as positive outer contours.
#[must_use]
pub fn generate_microstructure(beam_width: i64, cell_size: Vec3Units) -> [[Vec<ExPolygon>; 2]; 2] {
    let beam_w_sum = beam_width + beam_width;
    let middle = if beam_w_sum == 0 {
        0
    } else {
        cell_size.x * beam_width / beam_w_sum
    };
    let width = [middle, cell_size.x - middle];
    let mut phase0: [Vec<ExPolygon>; 2] = [Vec::new(), Vec::new()];
    for (mesh_idx, mesh_polygons) in phase0.iter_mut().enumerate() {
        let offset_x = if mesh_idx == 1 { middle } else { 0 };
        let area_width = width[mesh_idx];
        mesh_polygons.push(ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: offset_x, y: 0 },
                    Point2 {
                        x: offset_x + area_width,
                        y: 0,
                    },
                    Point2 {
                        x: offset_x + area_width,
                        y: cell_size.y,
                    },
                    Point2 {
                        x: offset_x,
                        y: cell_size.y,
                    },
                ],
            },
            holes: Vec::new(),
        });
    }
    let mut phase1 = phase0.clone();
    for mesh_polygons in &mut phase1 {
        for expoly in mesh_polygons.iter_mut() {
            for point in &mut expoly.contour.points {
                std::mem::swap(&mut point.x, &mut point.y);
            }
            if signed_area2(&expoly.contour) < 0 {
                expoly.contour.points.reverse();
            }
            for hole in &mut expoly.holes {
                for point in &mut hole.points {
                    std::mem::swap(&mut point.x, &mut point.y);
                }
                if signed_area2(hole) > 0 {
                    hole.points.reverse();
                }
            }
        }
    }
    [phase0, phase1]
}

/// Compute the voxels overlapping the shell of both models, matching canonical
/// `InterlockingGenerator::getShellVoxels`.
///
/// Each layer's polygons are rotated by `rotation` before boundary walking;
/// both meshes' shell voxel sets are returned separately.
#[must_use]
pub fn get_shell_voxels(
    layers_a: &[Vec<ExPolygon>],
    layers_b: &[Vec<ExPolygon>],
    rotation: f64,
    cell_size: Vec3Units,
    kernel: &DilationKernel,
) -> [BTreeSet<GridPoint3>; 2] {
    let mut voxels = [BTreeSet::new(), BTreeSet::new()];
    for (idx, layers) in [layers_a, layers_b].into_iter().enumerate() {
        let rotated: Vec<Vec<ExPolygon>> = layers
            .iter()
            .map(|layer| {
                let mut rotated = layer.clone();
                expolygons_rotate(&mut rotated, rotation);
                rotated
            })
            .collect();
        add_boundary_cells(&rotated, kernel, cell_size, &mut voxels[idx]);
    }
    voxels
}

/// Mark boundary cells and top/bottom skin area cells of `layers`, dilated by
/// `kernel`, matching canonical `InterlockingGenerator::addBoundaryCells`.
pub fn add_boundary_cells(
    layers: &[Vec<ExPolygon>],
    kernel: &DilationKernel,
    cell_size: Vec3Units,
    cells: &mut BTreeSet<GridPoint3>,
) {
    let vu = VoxelGrid::new(cell_size);
    for (layer_nr, layer) in layers.iter().enumerate() {
        let z = layer_nr as i64;
        {
            let mut emplace = |p: GridPoint3| -> bool {
                if p.z >= 0 {
                    cells.insert(p);
                }
                true
            };
            for poly in layer {
                if !vu.walk_dilated_polygons(poly, z, kernel, &mut emplace) {
                    break;
                }
            }
        }
        let mut skin = if layer_nr > 0 {
            xor(layer, &layers[layer_nr - 1])
        } else {
            layer.clone()
        };
        if !skin.is_empty() {
            skin = opening_units(&skin, cell_size.x / 2);
        }
        let mut emplace = |p: GridPoint3| -> bool {
            if p.z >= 0 {
                cells.insert(p);
            }
            true
        };
        for poly in &skin {
            if !vu.walk_dilated_areas(poly, z, kernel, &mut emplace) {
                break;
            }
        }
    }
}

/// Compute the unioned volume of the two regions per layer (with a ghost top
/// layer) and rotate every layer by `rotation`, matching canonical
/// `InterlockingGenerator::computeUnionedVolumeRegions`.
#[must_use]
pub fn compute_unioned_volume_regions(
    layers_a: &[Vec<ExPolygon>],
    layers_b: &[Vec<ExPolygon>],
    rotation: f64,
) -> Vec<Vec<ExPolygon>> {
    let layer_count = layers_a.len().max(layers_b.len());
    let mut layer_regions = vec![Vec::new(); layer_count + 1];
    for layer_nr in 0..layer_count {
        let mut layer_region = Vec::new();
        if let Some(layer) = layers_a.get(layer_nr) {
            layer_region.extend(layer.iter().cloned());
        }
        if let Some(layer) = layers_b.get(layer_nr) {
            layer_region.extend(layer.iter().cloned());
        }
        let mut closed = closing_units(&layer_region, IGNORED_GAP_UNITS);
        expolygons_rotate(&mut closed, rotation);
        layer_regions[layer_nr] = closed;
    }
    layer_regions
}

/// Given two polygons, return the parts of each that border on air, grown
/// perpendicular up to `detect` distance, matching canonical
/// `InterlockingGenerator::growBorderAreasPerpendicular`.
#[must_use]
pub fn grow_border_areas_perpendicular(
    a: &[ExPolygon],
    b: &[ExPolygon],
    detect: i64,
    min_line: i64,
) -> (Vec<ExPolygon>, Vec<ExPolygon>) {
    if min_line <= 0 {
        return (a.to_vec(), b.to_vec());
    }
    let mut expanded = offset_units(a, min_line);
    expanded.extend(offset_units(b, min_line));
    let total_shrunk = offset_units(&union_ex(&expanded), -(2 * min_line));
    let mut from_border_a = difference_ex(a, &total_shrunk);
    let mut from_border_b = difference_ex(b, &total_shrunk);
    let steps = (detect / min_line + 2).max(0);
    for _ in 0..steps {
        let temp_a = offset_units(&from_border_a, min_line);
        let temp_b = offset_units(&from_border_b, min_line);
        from_border_a = difference_ex(&temp_a, &temp_b);
        from_border_b = difference_ex(&temp_b, &temp_a);
    }
    (from_border_a, from_border_b)
}

/// Special handling for thin strips of material, matching canonical
/// `InterlockingGenerator::handleThinAreas`.
///
/// `flow_width_units` is the resolved `ExtrusionRole::OuterWall` width in
/// Pinch 'n Print units (`min(w_a, w_b)` under the module's global config);
/// canonical divides it by four for the final `closing_ex` gap-fill radius.
pub fn handle_thin_areas(
    has_all_meshes: &BTreeSet<GridPoint3>,
    layers_a: &mut [Vec<ExPolygon>],
    layers_b: &mut [Vec<ExPolygon>],
    beam_width: i64,
    boundary_avoidance: i64,
    rotation: f64,
    cell_size: Vec3Units,
    flow_width_units: i64,
) {
    if boundary_avoidance <= 0 || beam_width <= 0 {
        return;
    }
    let number_of_beams_detect = boundary_avoidance;
    let number_of_beams_expand = boundary_avoidance - 1;
    let rounding_errors = ROUNDING_ERRORS_UNITS;
    let max_beam_width = beam_width;
    let detect = max_beam_width * number_of_beams_detect + rounding_errors;
    let expand = max_beam_width * number_of_beams_expand + rounding_errors;
    let min_line = flow_width_units.max(1);
    let close_gaps = min_line / 4;
    let layer_count = layers_a.len().min(layers_b.len());
    let mut near_interlock_per_layer: Vec<Vec<ExPolygon>> = vec![Vec::new(); layer_count];
    let vu = VoxelGrid::new(cell_size);
    for cell in has_all_meshes {
        let bottom_corner = vu.to_lower_corner(*cell);
        for layer_nr in bottom_corner.z..bottom_corner.z + cell_size.z {
            if layer_nr < 0 {
                continue;
            }
            let idx = layer_nr as usize;
            if idx >= layer_count {
                break;
            }
            near_interlock_per_layer[idx].push(ExPolygon {
                contour: vu.to_polygon(*cell),
                holes: Vec::new(),
            });
        }
    }
    for near_interlock in &mut near_interlock_per_layer {
        if near_interlock.is_empty() {
            continue;
        }
        let closed = closing_units(near_interlock, rounding_errors);
        let unioned = union_ex(&closed);
        let mut expanded = offset_units(&unioned, detect);
        expolygons_rotate(&mut expanded, rotation);
        *near_interlock = expanded;
    }
    for layer_nr in 0..layer_count {
        let polys_a = layers_a[layer_nr].clone();
        let polys_b = layers_b[layer_nr].clone();
        let (from_border_a, from_border_b) =
            grow_border_areas_perpendicular(&polys_a, &polys_b, detect, min_line);
        let large_a = opening_units(&polys_a, detect);
        let large_b = opening_units(&polys_b, detect);

        let diff_a = difference_ex(&polys_a, &large_a);
        let expanded_a = offset_units(&diff_a, expand);
        let mut step = intersection_ex(&large_b, &expanded_a);
        step = intersection_ex(&step, &near_interlock_per_layer[layer_nr]);
        step = intersection_ex(&step, &from_border_a);
        let thin_expansion_a = offset_units(&step, rounding_errors);

        let diff_b = difference_ex(&polys_b, &large_b);
        let expanded_b = offset_units(&diff_b, expand);
        let mut step = intersection_ex(&large_a, &expanded_b);
        step = intersection_ex(&step, &near_interlock_per_layer[layer_nr]);
        step = intersection_ex(&step, &from_border_b);
        let thin_expansion_b = offset_units(&step, rounding_errors);

        let mut union_a = polys_a;
        union_a.extend(thin_expansion_a.iter().cloned());
        let new_a = closing_units(
            &difference_ex(&union_ex(&union_a), &thin_expansion_b),
            close_gaps,
        );
        let mut union_b = polys_b;
        union_b.extend(thin_expansion_b.iter().cloned());
        let new_b = closing_units(
            &difference_ex(&union_ex(&union_b), &thin_expansion_a),
            close_gaps,
        );
        layers_a[layer_nr] = new_a;
        layers_b[layer_nr] = new_b;
    }
}

/// Apply the microstructure to the outlines of both regions, matching
/// canonical `InterlockingGenerator::applyMicrostructureToOutlines`.
#[allow(clippy::too_many_arguments)]
pub fn apply_microstructure_to_outlines(
    cells: &BTreeSet<GridPoint3>,
    layer_regions: &[Vec<ExPolygon>],
    layers_a: &mut [Vec<ExPolygon>],
    layers_b: &mut [Vec<ExPolygon>],
    beam_width: i64,
    beam_layer_count: i64,
    rotation: f64,
    cell_size: Vec3Units,
) {
    if beam_layer_count < 1 {
        return;
    }
    let max_layer_count = layers_a.len().max(layers_b.len());
    if max_layer_count == 0 {
        return;
    }
    let microstructure = generate_microstructure(beam_width, cell_size);
    let unapply_rotation = -rotation;
    let vu = VoxelGrid::new(cell_size);
    let num_interlocking_layers =
        (max_layer_count as i64 + beam_layer_count - 1) / beam_layer_count;
    let mut structure_per_layer: [Vec<Vec<ExPolygon>>; 2] = [
        vec![Vec::new(); num_interlocking_layers as usize],
        vec![Vec::new(); num_interlocking_layers as usize],
    ];
    for grid_loc in cells {
        let bottom_corner = vu.to_lower_corner(*grid_loc);
        for (mesh_idx, structure) in structure_per_layer.iter_mut().enumerate() {
            let mut layer_nr = bottom_corner.z;
            while layer_nr < bottom_corner.z + cell_size.z && layer_nr < max_layer_count as i64 {
                let group = (layer_nr / beam_layer_count) as usize;
                if group >= structure.len() {
                    break;
                }
                let phase = ((layer_nr / beam_layer_count) % 2) as usize;
                let mut areas_here = microstructure[phase][mesh_idx].clone();
                for here in &mut areas_here {
                    translate_expolygon(here, bottom_corner.x, bottom_corner.y);
                }
                structure[group].extend(areas_here);
                layer_nr += beam_layer_count;
            }
        }
    }
    for mesh in &mut structure_per_layer {
        for layer_structure in mesh {
            let mut united = union_ex(layer_structure);
            expolygons_rotate(&mut united, unapply_rotation);
            *layer_structure = united;
        }
    }
    for region_idx in 0..2 {
        let layers = if region_idx == 0 {
            &mut *layers_a
        } else {
            &mut *layers_b
        };
        for layer_nr in 0..max_layer_count.min(layers.len()) {
            let Some(layer_outline_raw) = layer_regions.get(layer_nr) else {
                continue;
            };
            let mut layer_outlines = layer_outline_raw.clone();
            expolygons_rotate(&mut layer_outlines, unapply_rotation);
            let group = (layer_nr as i64 / beam_layer_count) as usize;
            if group >= structure_per_layer[region_idx].len() {
                continue;
            }
            let areas_here =
                intersection_ex(&structure_per_layer[region_idx][group], &layer_outlines);
            let areas_other = &structure_per_layer[1 - region_idx][group];
            let mut combined = difference_ex(&layers[layer_nr], areas_other);
            combined.extend(areas_here);
            layers[layer_nr] = union_ex(&combined);
        }
    }
}

/// Generate the interlocking structure for one pair of regions, matching
/// canonical `InterlockingGenerator::generateInterlockingStructure` and
/// mutating both regions' per-layer polygons in place.
pub fn generate_interlocking_structure(
    layers_a: &mut Vec<Vec<ExPolygon>>,
    layers_b: &mut Vec<Vec<ExPolygon>>,
    params: &InterlockingParams,
) {
    if !params.is_enabled() {
        return;
    }
    let rotation = params.rotation_rad();
    let beam_layer_count = params.beam_layer_count;
    let boundary_avoidance = params.boundary_avoidance;
    let beam_width = params.beam_width_units();
    let interface_depth = params.depth;
    let cell_size = params.cell_size();
    let interface_dilation = DilationKernel::new(
        GridPoint3::new(interface_depth, interface_depth, interface_depth),
        DilationKernelType::Prism,
    );
    let air_filtering = boundary_avoidance > 0;
    let air_dilation = DilationKernel::new(
        GridPoint3::new(boundary_avoidance, boundary_avoidance, boundary_avoidance),
        DilationKernelType::Prism,
    );
    let shells = get_shell_voxels(layers_a, layers_b, rotation, cell_size, &interface_dilation);
    let mut has_all_meshes = BTreeSet::new();
    for cell in &shells[0] {
        if shells[1].contains(cell) {
            has_all_meshes.insert(*cell);
        }
    }
    if has_all_meshes.is_empty() {
        return;
    }
    let layer_regions = compute_unioned_volume_regions(layers_a, layers_b, rotation);
    if air_filtering {
        let mut air_cells = BTreeSet::new();
        add_boundary_cells(&layer_regions, &air_dilation, cell_size, &mut air_cells);
        has_all_meshes.retain(|cell| !air_cells.contains(cell));
        handle_thin_areas(
            &has_all_meshes,
            layers_a,
            layers_b,
            beam_width,
            boundary_avoidance,
            rotation,
            cell_size,
            params.flow_width_units,
        );
    }
    apply_microstructure_to_outlines(
        &has_all_meshes,
        &layer_regions,
        layers_a,
        layers_b,
        beam_width,
        beam_layer_count,
        rotation,
        cell_size,
    );
}
