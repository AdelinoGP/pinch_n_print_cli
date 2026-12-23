// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/TreeSupport3D.cpp / SupportCommon.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Canonical `TreeSupport3D` branch smoothing, 3D circular-loft mesh extrusion,
//! slicing, roof recovery, and interface projection.

use std::f32::consts::{FRAC_PI_2, TAU};
use std::f64::consts::PI;

use slicer_core::{slice_mesh_ex, smooth_outward};
use slicer_ir::polygon_measure::expolygon_area_units2;
use slicer_ir::slice_ir::{ExPolygon, IndexedTriangleSet, Point2, Point3};
use slicer_sdk::coords::{mm_to_units, units_to_mm};

use super::initial_areas::{InterfacePlacer, MoveBounds};
use super::settings::OrganicTreeSettings;
use super::volumes::TreeModelVolumes;
use super::{
    diff_polys, expolygons_area_units2, intersect_polys, offset_polys_miter,
    remove_small_expolygons, simplify_expolygons, tiny_area_threshold_units2, union_polys,
};

const MESH_EXTRUSION_EPS_MM: f32 = 0.015;
const SMOOTH_ITERATIONS: usize = 100;
const COLLISION_EXTRA_GAP_MM: f64 = 0.1;
const MAX_NUDGE_COLLISION_MM: f64 = 0.5;
const MAX_NUDGE_SMOOTHING_MM: f64 = 0.2;
const SMOOTHING_FACTOR: f64 = 0.5;
const SMOOTH_EPS_MM: f64 = 1e-4;
const DEFAULT_MAX_SIMPLIFY_TOL_UNITS: i64 = 300; // 0.03 mm = 300 units

/// One continuous centerline chain from a root/bifurcation to a tip/bifurcation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Branch {
    /// Bottom-to-top node indices `(layer_idx, elem_idx)` into [`MoveBounds`].
    pub path: Vec<(usize, usize)>,
    /// True if `path[0]` originates from a tree root (first branch or bifurcating root).
    pub has_root: bool,
    /// True if `path.last()` terminates at an overhang tip (`parents.is_empty()`).
    pub has_tip: bool,
}

/// Complete connected component rooted at a single buildplate or model contact.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    /// Ordered DFS pre-order branches of this tree.
    pub branches: Vec<Branch>,
}

/// Interface projection parameters consumed by [`organic_draw_branches`].
#[derive(Debug, Clone, PartialEq)]
pub struct OrganicInterfaceParams {
    /// Total top interface layers requested (`support_interface_top_layers`).
    pub num_top_interface_layers: usize,
    /// Multi-material top base interface layers (`num_top_base_interface_layers`).
    pub num_top_base_interface_layers: usize,
    /// Total bottom interface layers requested (`support_interface_bottom_layers`).
    pub num_bottom_interface_layers: usize,
    /// Multi-material bottom base interface layers.
    pub num_bottom_base_interface_layers: usize,
    /// Top interface pattern line spacing in mm.
    pub top_interface_spacing_mm: f32,
    /// Bottom interface pattern line spacing in mm.
    pub bottom_interface_spacing_mm: f32,
    /// Interface nominal flow width/spacing in mm.
    pub interface_line_width_mm: f32,
    /// True when `top_z_distance == 0`.
    pub zero_top_z_gap: bool,
}

impl Default for OrganicInterfaceParams {
    fn default() -> Self {
        Self {
            num_top_interface_layers: 2,
            num_top_base_interface_layers: 0,
            num_bottom_interface_layers: 2,
            num_bottom_base_interface_layers: 0,
            top_interface_spacing_mm: 0.4,
            bottom_interface_spacing_mm: 0.4,
            interface_line_width_mm: 0.4,
            zero_top_z_gap: false,
        }
    }
}

/// Final per-layer regional role outputs produced by [`organic_draw_branches`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct OrganicDrawOutput {
    /// Main structural tree support body polygons per layer.
    pub support_body: Vec<Vec<ExPolygon>>,
    /// Immediate top contact footprint polygons per layer.
    pub top_contacts: Vec<Vec<ExPolygon>>,
    /// Top dense interface polygons per layer.
    pub top_interfaces: Vec<Vec<ExPolygon>>,
    /// Multi-material base-interface polygons per layer.
    pub base_interfaces: Vec<Vec<ExPolygon>>,
    /// Projected bottom dense interface polygons per layer.
    pub bottom_interfaces: Vec<Vec<ExPolygon>>,
    /// Organic bottom contact seed footprints (never extruded directly).
    pub bottom_contacts: Vec<Vec<ExPolygon>>,
}

#[derive(Debug, Clone)]
struct SegEntry {
    ax: f64,
    ay: f64,
    bx: f64,
    by: f64,
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
}

#[derive(Debug, Clone, Default)]
struct LayerCollisionLines {
    rings: Vec<(f64, f64, f64, f64, Vec<SegEntry>)>,
}

impl LayerCollisionLines {
    fn from_expolygons(polys: &[ExPolygon]) -> Self {
        let mut rings = Vec::new();
        for ex in polys {
            for ring in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
                let n = ring.points.len();
                if n < 2 {
                    continue;
                }
                let mut rmin_x = f64::INFINITY;
                let mut rmin_y = f64::INFINITY;
                let mut rmax_x = f64::NEG_INFINITY;
                let mut rmax_y = f64::NEG_INFINITY;
                let mut segs = Vec::with_capacity(n);
                for i in 0..n {
                    let a = ring.points[i];
                    let b = ring.points[(i + 1) % n];
                    let ax = units_to_mm(a.x) as f64;
                    let ay = units_to_mm(a.y) as f64;
                    let bx = units_to_mm(b.x) as f64;
                    let by = units_to_mm(b.y) as f64;
                    let (min_x, max_x) = if ax <= bx { (ax, bx) } else { (bx, ax) };
                    let (min_y, max_y) = if ay <= by { (ay, by) } else { (by, ay) };
                    rmin_x = rmin_x.min(min_x);
                    rmin_y = rmin_y.min(min_y);
                    rmax_x = rmax_x.max(max_x);
                    rmax_y = rmax_y.max(max_y);
                    segs.push(SegEntry {
                        ax,
                        ay,
                        bx,
                        by,
                        min_x,
                        min_y,
                        max_x,
                        max_y,
                    });
                }
                rings.push((rmin_x, rmin_y, rmax_x, rmax_y, segs));
            }
        }
        Self { rings }
    }

    fn nearest_within_sq(&self, px: f64, py: f64, max_sq: f64) -> Option<(f64, f64, f64)> {
        let mut best_sq = max_sq;
        let mut out: Option<(f64, f64, f64)> = None;
        for (rmin_x, rmin_y, rmax_x, rmax_y, segs) in &self.rings {
            let rdx = if px < *rmin_x {
                rmin_x - px
            } else if px > *rmax_x {
                px - rmax_x
            } else {
                0.0
            };
            let rdy = if py < *rmin_y {
                rmin_y - py
            } else if py > *rmax_y {
                py - rmax_y
            } else {
                0.0
            };
            if rdx * rdx + rdy * rdy > best_sq {
                continue;
            }
            for seg in segs {
                let sdx = if px < seg.min_x {
                    seg.min_x - px
                } else if px > seg.max_x {
                    px - seg.max_x
                } else {
                    0.0
                };
                let sdy = if py < seg.min_y {
                    seg.min_y - py
                } else if py > seg.max_y {
                    py - seg.max_y
                } else {
                    0.0
                };
                if sdx * sdx + sdy * sdy > best_sq {
                    continue;
                }
                let vx = seg.bx - seg.ax;
                let vy = seg.by - seg.ay;
                let len2 = vx * vx + vy * vy;
                let (hx, hy) = if len2 <= 1e-18 {
                    (seg.ax, seg.ay)
                } else {
                    let t = (((px - seg.ax) * vx + (py - seg.ay) * vy) / len2).clamp(0.0, 1.0);
                    (seg.ax + vx * t, seg.ay + vy * t)
                };
                let d2 = (px - hx) * (px - hx) + (py - hy) * (py - hy);
                if d2 <= best_sq {
                    best_sq = d2;
                    out = Some((d2, hx, hy));
                }
            }
        }
        out
    }
}

#[derive(Debug, Clone)]
struct CollisionSphere {
    layer_idx: usize,
    elem_idx: usize,
    child_elem_idx: Option<usize>,
    parents: Vec<usize>,
    locked: bool,
    radius_mm: f32,
    radius_units: f64,
    pos: [f64; 3],
    prev_xy: [f64; 2],
    min_z: f32,
    max_z: f32,
    layer_begin: usize,
    layer_end: usize,
}

fn layer_idx_ceil(layer_zs_mm: &[f32], z: f32) -> usize {
    layer_zs_mm
        .iter()
        .position(|&lz| lz >= z - 1e-4)
        .unwrap_or(layer_zs_mm.len())
}

fn layer_idx_floor(layer_zs_mm: &[f32], z: f32) -> usize {
    layer_zs_mm
        .iter()
        .rposition(|&lz| lz <= z + 1e-4)
        .unwrap_or(0)
}

fn constrain_to_anchor(
    candidate: [f64; 2],
    current_pos: [f64; 2],
    anchor: [f64; 2],
    allowed_shift: f64,
) -> [f64; 2] {
    let dx = candidate[0] - anchor[0];
    let dy = candidate[1] - anchor[1];
    let cand_dist = libm::hypot(dx, dy);
    let cur_dist = libm::hypot(current_pos[0] - anchor[0], current_pos[1] - anchor[1]);
    let limit = allowed_shift.max(cur_dist);
    if cand_dist > limit && cand_dist > SMOOTH_EPS_MM {
        let s = limit / cand_dist;
        [anchor[0] + dx * s, anchor[1] + dy * s]
    } else {
        candidate
    }
}

/// Canonical `organic_smooth_branches_avoid_collisions` with fixes for upstream's
/// signed-`dz` underflow and `nudge_dist^2` typo.
pub fn organic_smooth_branches_avoid_collisions(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_zs_mm: &[f32],
    move_bounds: &mut MoveBounds,
) {
    let num_layers = move_bounds.len().min(layer_zs_mm.len());
    if num_layers == 0 {
        return;
    }

    let mut child_of: Vec<Vec<Option<usize>>> =
        move_bounds.iter().map(|l| vec![None; l.len()]).collect();
    for layer_idx in 0..num_layers.saturating_sub(1) {
        for (elem_idx, el) in move_bounds[layer_idx].iter().enumerate() {
            for &p_idx in &el.parents {
                if let Some(slot) = child_of[layer_idx + 1].get_mut(p_idx) {
                    if move_bounds[layer_idx + 1][p_idx]
                        .state
                        .result_on_layer
                        .is_some()
                    {
                        *slot = Some(elem_idx);
                    }
                }
            }
        }
    }

    let mut linear_offsets = Vec::with_capacity(num_layers + 1);
    linear_offsets.push(0usize);
    let mut spheres: Vec<CollisionSphere> = Vec::new();
    for layer_idx in 0..num_layers {
        for (elem_idx, el) in move_bounds[layer_idx].iter().enumerate() {
            let child_idx = if layer_idx > 0 {
                child_of[layer_idx][elem_idx]
            } else {
                None
            };
            let pt = el.state.result_on_layer.unwrap_or(el.state.next_position);
            let r_units = el.state.element_radius(settings);
            let r_mm = units_to_mm(r_units);
            let z_mm = layer_zs_mm[layer_idx];
            let min_z = if let (Some(c_idx), true) = (child_idx, layer_idx > 0) {
                spheres[linear_offsets[layer_idx - 1] + c_idx].min_z
            } else {
                z_mm
            };
            let locked = el.parents.is_empty() || (child_idx.is_none() && layer_idx > 0);
            spheres.push(CollisionSphere {
                layer_idx,
                elem_idx,
                child_elem_idx: child_idx,
                parents: el.parents.clone(),
                locked,
                radius_mm: r_mm,
                radius_units: r_units as f64,
                pos: [
                    units_to_mm(pt.x) as f64,
                    units_to_mm(pt.y) as f64,
                    z_mm as f64,
                ],
                prev_xy: [units_to_mm(pt.x) as f64, units_to_mm(pt.y) as f64],
                min_z,
                max_z: f32::MAX,
                layer_begin: layer_idx,
                layer_end: layer_idx + 1,
            });
        }
        linear_offsets.push(spheres.len());
    }
    if spheres.is_empty() {
        return;
    }

    // Build per-layer collision line segment cache (`radius <= 0` lower bound).
    let mut coll_cache: Vec<LayerCollisionLines> = Vec::with_capacity(num_layers);
    for layer_idx in 0..num_layers {
        let lines = volumes
            .get_collision_lower_bound_area(layer_idx, 0)
            .map(|(_, polys)| LayerCollisionLines::from_expolygons(&polys))
            .unwrap_or_default();
        coll_cache.push(lines);
    }

    // Top-down `max_z` propagation and layer search span initialization.
    for layer_idx in (0..num_layers).rev() {
        let start = linear_offsets[layer_idx];
        let end = linear_offsets[layer_idx + 1];
        for id in start..end {
            if spheres[id].parents.is_empty() || layer_idx + 1 >= num_layers {
                spheres[id].max_z = spheres[id].pos[2] as f32;
            } else {
                let mut m_z = f32::MAX;
                let parent_base = linear_offsets[layer_idx + 1];
                for &p in &spheres[id].parents {
                    m_z = m_z.min(spheres[parent_base + p].max_z);
                }
                spheres[id].max_z = m_z;
            }
            let r = spheres[id].radius_mm;
            let z = spheres[id].pos[2] as f32;
            let min_z = spheres[id].min_z.max(z - r);
            let max_z = spheres[id].max_z.min(z + r);
            spheres[id].layer_begin = spheres[id]
                .layer_idx
                .min(layer_idx_ceil(layer_zs_mm, min_z));
            spheres[id].layer_end = (coll_cache.len()).min(
                spheres[id]
                    .layer_idx
                    .max(layer_idx_floor(layer_zs_mm, max_z))
                    + 1,
            );
        }
    }

    let limit_candidate_to_linked_layers = |spheres: &[CollisionSphere],
                                            id: usize,
                                            mut candidate: [f64; 2]|
     -> [f64; 2] {
        let s = &spheres[id];
        let cur = [s.pos[0], s.pos[1]];
        let max_slow_units = volumes.max_move_for_layer(s.layer_idx, true) as f64;
        if let (Some(c_idx), true) = (s.child_elem_idx, s.layer_idx > 0) {
            let lower = &spheres[linear_offsets[s.layer_idx - 1] + c_idx];
            let allowed_units = (lower.radius_units - s.radius_units).max(0.0) + max_slow_units;
            candidate =
                constrain_to_anchor(candidate, cur, lower.prev_xy, allowed_units / 10_000.0);
        }
        if !s.parents.is_empty() && s.layer_idx + 1 < num_layers {
            let parent_base = linear_offsets[s.layer_idx + 1];
            for &p_idx in &s.parents {
                let upper = &spheres[parent_base + p_idx];
                let allowed_units = (s.radius_units - upper.radius_units).max(0.0) + max_slow_units;
                candidate =
                    constrain_to_anchor(candidate, cur, upper.prev_xy, allowed_units / 10_000.0);
            }
        }
        candidate
    };

    for _iter in 0..SMOOTH_ITERATIONS {
        for s in &mut spheres {
            s.prev_xy = [s.pos[0], s.pos[1]];
        }
        let mut num_moved = 0usize;
        let mut next_positions: Vec<[f64; 2]> =
            spheres.iter().map(|s| [s.pos[0], s.pos[1]]).collect();

        for id in 0..spheres.len() {
            if spheres[id].locked {
                continue;
            }
            let r_f64 = spheres[id].radius_mm as f64;
            let px = spheres[id].pos[0];
            let py = spheres[id].pos[1];
            let pz = spheres[id].pos[2];

            // (a) Multi-layer collision scan (signed `dz` across both lower & upper layers).
            let mut last_depth = f64::NEG_INFINITY;
            let mut last_hit = [0.0_f64; 2];
            for layer_id in spheres[id].layer_begin..spheres[id].layer_end {
                let dz = layer_zs_mm[layer_id] as f64 - pz;
                let r2 = r_f64 * r_f64 - dz * dz;
                if r2 > 0.0 {
                    if let Some((sq_d, hx, hy)) = coll_cache[layer_id].nearest_within_sq(px, py, r2)
                    {
                        let depth = r2.sqrt() - sq_d.sqrt();
                        if depth > last_depth {
                            last_depth = depth;
                            last_hit = [hx, hy];
                        }
                    }
                }
            }

            // (b) Linear collision pushback (fixed: no `nudge_dist^2`).
            if last_depth > 0.0 {
                if last_depth > SMOOTH_EPS_MM {
                    num_moved += 1;
                }
                let nudge_dist =
                    (last_depth + COLLISION_EXTRA_GAP_MM).clamp(0.0, MAX_NUDGE_COLLISION_MM);
                let dx = spheres[id].pos[0] - last_hit[0];
                let dy = spheres[id].pos[1] - last_hit[1];
                let norm = libm::hypot(dx, dy);
                if norm > SMOOTH_EPS_MM {
                    let cand = [
                        spheres[id].pos[0] + (dx / norm) * nudge_dist,
                        spheres[id].pos[1] + (dy / norm) * nudge_dist,
                    ];
                    let clamped = limit_candidate_to_linked_layers(&spheres, id, cand);
                    next_positions[id] = clamped;
                    spheres[id].pos[0] = clamped[0];
                    spheres[id].pos[1] = clamped[1];
                }
            }

            // (c) Constrained Laplacian smoothing against `prev_xy`.
            let s = &spheres[id];
            let mut avg_x = 0.0_f64;
            let mut avg_y = 0.0_f64;
            let mut weight = 0.0_f64;
            if !s.parents.is_empty() && s.layer_idx + 1 < num_layers {
                let parent_base = linear_offsets[s.layer_idx + 1];
                let w = s.radius_mm as f64;
                for &iparent in &s.parents {
                    let upper = &spheres[parent_base + iparent];
                    avg_x += w * upper.prev_xy[0];
                    avg_y += w * upper.prev_xy[1];
                    weight += w;
                }
            }
            if let (Some(c_idx), true) = (s.child_elem_idx, s.layer_idx > 0) {
                let lower = &spheres[linear_offsets[s.layer_idx - 1] + c_idx];
                let w = weight;
                avg_x += w * lower.prev_xy[0];
                avg_y += w * lower.prev_xy[1];
                weight += w;
            }
            if weight > 0.0 {
                avg_x /= weight;
                avg_y /= weight;
                let old = next_positions[id];
                let new_x = (1.0 - SMOOTHING_FACTOR) * old[0] + SMOOTHING_FACTOR * avg_x;
                let new_y = (1.0 - SMOOTHING_FACTOR) * old[1] + SMOOTHING_FACTOR * avg_y;
                let sx = new_x - old[0];
                let sy = new_y - old[1];
                let shift_len = libm::hypot(sx, sy);
                let nudge = shift_len.clamp(0.0, MAX_NUDGE_SMOOTHING_MM);
                if nudge > 0.0 && shift_len > 1e-12 {
                    let factor = nudge / shift_len;
                    let cand = [old[0] + sx * factor, old[1] + sy * factor];
                    let clamped = limit_candidate_to_linked_layers(&spheres, id, cand);
                    next_positions[id] = clamped;
                }
            }
        }

        for (id, xy) in next_positions.into_iter().enumerate() {
            spheres[id].pos[0] = xy[0];
            spheres[id].pos[1] = xy[1];
        }
        if num_moved == 0 {
            break;
        }
    }

    for s in spheres {
        move_bounds[s.layer_idx][s.elem_idx].state.result_on_layer =
            Some(Point2::from_mm(s.pos[0] as f32, s.pos[1] as f32));
    }
}

fn visit_recursive(
    move_bounds: &MoveBounds,
    visited: &mut [Vec<bool>],
    layer_idx: usize,
    elem_idx: usize,
    out_tree: &mut Tree,
) {
    visited[layer_idx][elem_idx] = true;
    let is_root = out_tree.branches.is_empty();
    let parents = move_bounds[layer_idx][elem_idx].parents.clone();

    for first_parent_idx in parents {
        let mut branch_path = vec![(layer_idx, elem_idx), (layer_idx + 1, first_parent_idx)];
        let mut cur_layer = layer_idx + 1;
        let mut cur_idx = first_parent_idx;
        let mut next_branch: Option<(usize, usize)> = None;

        let first_p_count = move_bounds[cur_layer][cur_idx].parents.len();
        if first_p_count < 2 {
            visited[cur_layer][cur_idx] = true;
        }
        if first_p_count == 1 {
            loop {
                let next_idx = move_bounds[cur_layer][cur_idx].parents[0];
                cur_layer += 1;
                cur_idx = next_idx;
                branch_path.push((cur_layer, cur_idx));
                let p_count = move_bounds[cur_layer][cur_idx].parents.len();
                if p_count > 1 {
                    next_branch = Some((cur_layer, cur_idx));
                    break;
                }
                visited[cur_layer][cur_idx] = true;
                if p_count == 0 {
                    break;
                }
            }
        } else if first_p_count > 1 {
            next_branch = Some((cur_layer, cur_idx));
        }

        out_tree.branches.push(Branch {
            path: branch_path,
            has_root: is_root,
            has_tip: next_branch.is_none(),
        });
        if let Some((b_layer, b_idx)) = next_branch {
            visit_recursive(move_bounds, visited, b_layer, b_idx, out_tree);
        }
    }
}

/// Extract connected DFS pre-order [`Tree`]s / [`Branch`] chains from resolved [`MoveBounds`].
///
/// A read of the resolved tree: the DFS visit state lives in a local
/// `visited` grid, never on the elements.
pub fn extract_trees(move_bounds: &MoveBounds) -> Vec<Tree> {
    let mut visited: Vec<Vec<bool>> = move_bounds
        .iter()
        .map(|layer| vec![false; layer.len()])
        .collect();
    let mut trees = Vec::new();
    for layer_idx in 0..move_bounds.len().saturating_sub(1) {
        let len = move_bounds[layer_idx].len();
        for elem_idx in 0..len {
            let unvisited_with_parent = !visited[layer_idx][elem_idx]
                && !move_bounds[layer_idx][elem_idx].parents.is_empty();
            if unvisited_with_parent {
                let mut tree = Tree::default();
                visit_recursive(move_bounds, &mut visited, layer_idx, elem_idx, &mut tree);
                if !tree.branches.is_empty() {
                    trees.push(tree);
                }
            }
        }
    }
    trees
}

#[inline]
fn normalize_v3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-12 {
        [0.0, 0.0, 1.0]
    } else {
        [v[0] / len, v[1] / len, v[2] / len]
    }
}

#[inline]
fn sub_v3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn cross_v3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn triangulate_fan(
    its: &mut IndexedTriangleSet,
    ifan: u32,
    ibegin: u32,
    iend: u32,
    flip_normals: bool,
) {
    debug_assert!(ibegin + 3 <= iend);
    for i in ibegin..iend {
        let u = if i == ibegin { iend - 1 } else { i - 1 };
        let v = i;
        if flip_normals {
            its.indices.extend_from_slice(&[ifan, u, v]);
        } else {
            its.indices.extend_from_slice(&[ifan, v, u]);
        }
    }
}

#[inline]
fn dist_sq_v3(a: Point3, b: Point3) -> f32 {
    let dx = a.x - b.x;
    let dy = a.y - b.y;
    let dz = a.z - b.z;
    dx * dx + dy * dy + dz * dz
}

fn triangulate_strip(
    its: &mut IndexedTriangleSet,
    ibegin1: u32,
    iend1: u32,
    ibegin2: u32,
    iend2: u32,
) {
    let mut n1 = iend1 - ibegin1;
    let mut n2 = iend2 - ibegin2;
    let mut istart2 = ibegin2;
    let mut best_sq = f32::INFINITY;
    let ref_v = its.vertices[ibegin1 as usize];
    for idx in ibegin2..iend2 {
        let d2 = dist_sq_v3(its.vertices[idx as usize], ref_v);
        if d2 < best_sq {
            best_sq = d2;
            istart2 = idx;
        }
    }
    let mut u = ibegin1;
    let mut v = istart2;
    while n1 > 0 || n2 > 0 {
        let u2 = if u + 1 == iend1 { ibegin1 } else { u + 1 };
        let v2 = if v + 1 == iend2 { ibegin2 } else { v + 1 };
        let take_first = if n1 == 0 {
            false
        } else if n2 == 0 {
            true
        } else {
            dist_sq_v3(its.vertices[u2 as usize], its.vertices[v as usize])
                < dist_sq_v3(its.vertices[v2 as usize], its.vertices[u as usize])
        };
        if take_first {
            its.indices.extend_from_slice(&[u, u2, v]);
            n1 -= 1;
            u = u2;
        } else {
            its.indices.extend_from_slice(&[u, v2, v]);
            n2 -= 1;
            v = v2;
        }
    }
}

fn discretize_circle(
    center: [f32; 3],
    normal: [f32; 3],
    radius: f32,
    eps: f32,
    pts: &mut Vec<Point3>,
) -> (u32, u32) {
    let r = radius.max(1e-4);
    let cos_arg = (1.0 - eps / r).clamp(-1.0, 1.0 - 1e-6);
    let angle_step_raw = 2.0 * libm::acosf(cos_arg);
    let nsteps = ((TAU / angle_step_raw).ceil() as usize).max(3);
    let angle_step = TAU / nsteps as f32;

    let x = normalize_v3(cross_v3(normal, [0.0, -1.0, 0.0]));
    let y = normalize_v3(cross_v3(normal, x));
    let xr = [x[0] * r, x[1] * r, x[2] * r];
    let yr = [y[0] * r, y[1] * r, y[2] * r];

    let ibegin = pts.len() as u32;
    for i in 0..nsteps {
        let a = i as f32 * angle_step;
        let (sa, ca) = (libm::sinf(a), libm::cosf(a));
        pts.push(Point3 {
            x: center[0] + xr[0] * ca + yr[0] * sa,
            y: center[1] + xr[1] * ca + yr[1] * sa,
            z: center[2] + xr[2] * ca + yr[2] * sa,
        });
    }
    let iend = pts.len() as u32;
    (ibegin, iend)
}

/// Canonical `extrude_branch`: builds a closed 3D circular-loft mesh (vertices in **mm**)
/// returning `(mesh, (zmin_mm, zmax_mm))`.
pub fn extrude_branch(
    path: &[(usize, usize)],
    move_bounds: &MoveBounds,
    settings: &OrganicTreeSettings,
    layer_zs_mm: &[f32],
    has_root: bool,
) -> (IndexedTriangleSet, (f32, f32)) {
    let mut its = IndexedTriangleSet::default();
    if path.len() < 2 {
        return (its, (0.0, 0.0));
    }

    let node_pos = |layer_idx: usize, elem_idx: usize| -> [f32; 3] {
        let st = &move_bounds[layer_idx][elem_idx].state;
        let pt = st.result_on_layer.unwrap_or(st.next_position);
        [units_to_mm(pt.x), units_to_mm(pt.y), layer_zs_mm[layer_idx]]
    };
    let node_radius = |layer_idx: usize, elem_idx: usize| -> f32 {
        units_to_mm(
            move_bounds[layer_idx][elem_idx]
                .state
                .element_radius(settings),
        )
        .max(1e-3)
    };

    let eps = MESH_EXTRUSION_EPS_MM;
    let mut zmin = 0.0_f32;
    let mut zmax = 0.0_f32;
    let mut prev_strip = (0u32, 0u32);

    for ipath in 1..path.len() {
        let (l_prev, i_prev) = path[ipath - 1];
        let (l_cur, i_cur) = path[ipath];
        let p1 = node_pos(l_prev, i_prev);
        let p2 = node_pos(l_cur, i_cur);
        let v1 = normalize_v3(sub_v3(p2, p1));

        if ipath == 1 {
            let radius = node_radius(l_prev, i_prev);
            if has_root && l_prev == 0 {
                let normal = [0.0_f32, 0.0, 1.0];
                let bottom_center = [p1[0], p1[1], 0.0];
                let ifan = its.vertices.len() as u32;
                its.vertices.push(Point3 {
                    x: bottom_center[0],
                    y: bottom_center[1],
                    z: 0.0,
                });
                let bottom_strip =
                    discretize_circle(bottom_center, normal, radius, eps, &mut its.vertices);
                triangulate_fan(&mut its, ifan, bottom_strip.0, bottom_strip.1, false);
                prev_strip = discretize_circle(p1, normal, radius, eps, &mut its.vertices);
                triangulate_strip(
                    &mut its,
                    bottom_strip.0,
                    bottom_strip.1,
                    prev_strip.0,
                    prev_strip.1,
                );
                zmin = 0.0;
            } else {
                let nprev = v1;
                let cos_arg = (1.0 - eps / radius).clamp(-1.0, 1.0 - 1e-6);
                let raw_step = 2.0 * libm::acosf(cos_arg);
                let nsteps = ((FRAC_PI_2 / raw_step).ceil() as usize).max(2);
                let angle_step = FRAC_PI_2 / nsteps as f32;

                let pole = [
                    p1[0] - nprev[0] * radius,
                    p1[1] - nprev[1] * radius,
                    p1[2] - nprev[2] * radius,
                ];
                let ifan = its.vertices.len() as u32;
                its.vertices.push(Point3 {
                    x: pole[0],
                    y: pole[1],
                    z: pole[2],
                });
                zmin = pole[2];
                for i in 1..nsteps {
                    let angle = i as f32 * angle_step;
                    let (sa, ca) = (libm::sinf(angle), libm::cosf(angle));
                    let c = [
                        p1[0] - nprev[0] * (radius * ca),
                        p1[1] - nprev[1] * (radius * ca),
                        p1[2] - nprev[2] * (radius * ca),
                    ];
                    let strip = discretize_circle(c, nprev, radius * sa, eps, &mut its.vertices);
                    if i == 1 {
                        triangulate_fan(&mut its, ifan, strip.0, strip.1, false);
                    } else {
                        triangulate_strip(&mut its, prev_strip.0, prev_strip.1, strip.0, strip.1);
                    }
                    prev_strip = strip;
                }
            }
        }

        if ipath + 1 < path.len() {
            let (l_next, i_next) = path[ipath + 1];
            let p3 = node_pos(l_next, i_next);
            let v2 = normalize_v3(sub_v3(p3, p2));
            let ncurrent = normalize_v3([v1[0] + v2[0], v1[1] + v2[1], v1[2] + v2[2]]);
            let radius = node_radius(l_cur, i_cur);
            let strip = discretize_circle(p2, ncurrent, radius, eps, &mut its.vertices);
            triangulate_strip(&mut its, prev_strip.0, prev_strip.1, strip.0, strip.1);
            prev_strip = strip;
        } else {
            let ncurrent = v1;
            let radius = node_radius(l_cur, i_cur);
            let cos_arg = (1.0 - eps / radius).clamp(-1.0, 1.0 - 1e-6);
            let raw_step = 2.0 * libm::acosf(cos_arg);
            let nsteps = ((FRAC_PI_2 / raw_step).ceil() as usize).max(1);
            let angle_step = FRAC_PI_2 / nsteps as f32;
            for i in 0..nsteps {
                let angle = FRAC_PI_2 - i as f32 * angle_step;
                let (sa, ca) = (libm::sinf(angle), libm::cosf(angle));
                let c = [
                    p2[0] + ncurrent[0] * (radius * ca),
                    p2[1] + ncurrent[1] * (radius * ca),
                    p2[2] + ncurrent[2] * (radius * ca),
                ];
                let strip = discretize_circle(c, ncurrent, radius * sa, eps, &mut its.vertices);
                triangulate_strip(&mut its, prev_strip.0, prev_strip.1, strip.0, strip.1);
                prev_strip = strip;
            }
            let pole = [
                p2[0] + ncurrent[0] * radius,
                p2[1] + ncurrent[1] * radius,
                p2[2] + ncurrent[2] * radius,
            ];
            let ifan = its.vertices.len() as u32;
            its.vertices.push(Point3 {
                x: pole[0],
                y: pole[1],
                z: pole[2],
            });
            zmax = pole[2];
            triangulate_fan(&mut its, ifan, prev_strip.0, prev_strip.1, true);
        }
    }

    (its, (zmin, zmax))
}

/// Move pending roof slices out of `slices` into `interface_placer` walking tip-downward.
pub fn recover_pending_branch_roofs(
    interface_placer: &mut InterfacePlacer,
    branch_path: &[(usize, usize)],
    move_bounds: &MoveBounds,
    layer_begin: usize,
    slices: &mut [Vec<ExPolygon>],
) {
    for &(l_idx, e_idx) in branch_path.iter().rev() {
        let st = &move_bounds[l_idx][e_idx].state;
        let Some(roof_depth) = st.roof_recovery.depth() else {
            break;
        };
        if l_idx < layer_begin {
            continue;
        }
        let slice_idx = l_idx - layer_begin;
        if slice_idx >= slices.len()
            || slices[slice_idx].is_empty()
            || roof_depth > interface_placer.num_top_interface_layers
        {
            continue;
        }
        let recovered = std::mem::take(&mut slices[slice_idx]);
        interface_placer.add_roof(recovered, l_idx, roof_depth);
    }
}

fn regularize_interface(
    polys: &[ExPolygon],
    closing_dist_units: i64,
    min_island_radius_units: i64,
) -> Vec<ExPolygon> {
    if polys.is_empty() {
        return Vec::new();
    }
    let normalized = union_polys(polys, &[]);
    if normalized.is_empty() {
        return Vec::new();
    }
    let expand = closing_dist_units + min_island_radius_units;
    let grown = if expand > 0 {
        offset_polys_miter(&normalized, expand, 2.0)
    } else {
        normalized
    };
    let closed = if closing_dist_units > 0 {
        offset_polys_miter(&grown, -closing_dist_units, 2.0)
    } else {
        grown
    };
    if closed.is_empty() || closing_dist_units <= 0 {
        closed
    } else {
        smooth_outward(&closed, closing_dist_units)
    }
}

/// Canonical `organic_draw_branches` + `SupportCommon::generate_interface_layers` projection.
#[allow(clippy::too_many_arguments)]
pub fn organic_draw_branches(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_zs_mm: &[f32],
    bottom_zs_mm: &[f32],
    bed_area: Option<&[ExPolygon]>,
    interface_params: &OrganicInterfaceParams,
    interface_placer: &mut InterfacePlacer,
    move_bounds: &mut MoveBounds,
) -> OrganicDrawOutput {
    let num_layers = move_bounds
        .len()
        .min(layer_zs_mm.len())
        .min(bottom_zs_mm.len());
    let mut out = OrganicDrawOutput {
        support_body: vec![Vec::new(); num_layers],
        top_contacts: vec![Vec::new(); num_layers],
        top_interfaces: vec![Vec::new(); num_layers],
        base_interfaces: vec![Vec::new(); num_layers],
        bottom_interfaces: vec![Vec::new(); num_layers],
        bottom_contacts: vec![Vec::new(); num_layers],
    };
    if num_layers == 0 {
        return out;
    }

    let trees = extract_trees(move_bounds);
    let tiny = tiny_area_threshold_units2();

    let mut global_base = vec![Vec::new(); num_layers];
    let mut global_bottom_contacts = vec![Vec::new(); num_layers];

    for tree in trees {
        for branch in tree.branches {
            let Some(&(first_l, first_e)) = branch.path.first() else {
                continue;
            };
            let Some(&(last_l, _)) = branch.path.last() else {
                continue;
            };
            let (mesh, (zmin, zmax)) = extrude_branch(
                &branch.path,
                move_bounds,
                settings,
                layer_zs_mm,
                branch.has_root,
            );
            if mesh.indices.is_empty() {
                continue;
            }
            let mut layer_begin = if branch.has_root {
                first_l
            } else {
                first_l.min(layer_idx_ceil(layer_zs_mm, zmin))
            };
            let raw_end = if branch.has_tip {
                last_l
            } else {
                last_l.max(layer_idx_floor(layer_zs_mm, zmax))
            };
            let layer_end = (raw_end + 1).min(num_layers);
            if layer_begin >= layer_end {
                continue;
            }

            let slice_zs: Vec<f32> = (layer_begin..layer_end)
                .map(|l| 0.5 * (bottom_zs_mm[l] + layer_zs_mm[l]))
                .collect();
            let mut slices = slice_mesh_ex(&mesh, &slice_zs);
            if slices.is_empty() {
                continue;
            }

            for (i, slice_polys) in slices.iter_mut().enumerate() {
                let l_idx = layer_begin + i;
                let col0 = volumes.get_collision(0, l_idx, true);
                let col_safe = if col0.is_empty() {
                    Vec::new()
                } else {
                    offset_polys_miter(&col0, 1, 1.2)
                };
                if !col_safe.is_empty() {
                    *slice_polys = diff_polys(slice_polys, &col_safe);
                }
                if let Some(bed) = bed_area {
                    *slice_polys = intersect_polys(slice_polys, bed);
                }
                remove_small_expolygons(slice_polys, tiny);
            }

            let first_non_empty = slices.iter().position(|s| !s.is_empty());
            let Some(leading_empty) = first_non_empty else {
                continue;
            };
            if leading_empty > 0 {
                slices.drain(0..leading_empty);
                layer_begin += leading_empty;
            }
            let slice_front_contact = slices[0].clone();
            let mut branch_bottom_contact: Vec<ExPolygon> = Vec::new();
            let mut bottom_extra_slices: Vec<Vec<ExPolygon>> = Vec::new();
            let orig_layer_begin = layer_begin;

            if branch.has_root {
                let first_state = &move_bounds[first_l][first_e].state;
                let support_floor_layers = settings.settings.support_floor_layers;
                if first_state.to_model_gracious {
                    if support_floor_layers > 0 {
                        let mut contacts = if settings.support_rests_on_model
                            && settings.z_distance_bottom_layers > 0
                            && layer_begin > 0
                        {
                            slice_front_contact.clone()
                        } else {
                            let placeable = volumes.get_placeable_areas(0, layer_begin);
                            intersect_polys(&slice_front_contact, &placeable)
                        };
                        remove_small_expolygons(&mut contacts, tiny);
                        if contacts.is_empty()
                            && settings.support_rests_on_model
                            && layer_begin > 0
                            && !slice_front_contact.is_empty()
                        {
                            contacts = slice_front_contact.clone();
                        }
                        branch_bottom_contact = contacts;
                    }
                } else if layer_begin > 0 {
                    let bottom_radius = first_state.element_radius(settings);
                    let layers_prop_max =
                        ((5 * bottom_radius) / settings.layer_height.max(1)).max(0) as usize;
                    let layer_bottommost = if first_state.propagation.is_lost() {
                        0
                    } else {
                        layer_begin.saturating_sub(layers_prop_max)
                    };
                    let min_r_area =
                        PI * (settings.branch_radius as f64) * (settings.branch_radius as f64);
                    let support_area_stop =
                        (0.2 * PI * (bottom_radius as f64) * (bottom_radius as f64))
                            .max(0.5 * min_r_area);
                    let mut rest_support = Vec::new();
                    for l_prop in (layer_bottommost..layer_begin).rev() {
                        let col_layer = if l_prop + 1 == layer_begin {
                            layer_begin
                        } else {
                            l_prop
                        };
                        let col = volumes.get_collision(0, col_layer, false);
                        let seed = if rest_support.is_empty() {
                            &slice_front_contact
                        } else {
                            &rest_support
                        };
                        rest_support = diff_polys(seed, &col);
                        remove_small_expolygons(&mut rest_support, tiny);
                        if expolygons_area_units2(&rest_support) < support_area_stop {
                            break;
                        }
                        bottom_extra_slices.push(rest_support.clone());
                    }

                    if support_floor_layers > 0 {
                        let mut contacts = if let Some(lowest) = bottom_extra_slices.last() {
                            if settings.support_rests_on_model
                                && settings.z_distance_bottom_layers > 0
                                && orig_layer_begin > 0
                            {
                                match bed_area {
                                    Some(bed) => intersect_polys(lowest, bed),
                                    None => lowest.clone(),
                                }
                            } else {
                                let placeable = volumes.get_placeable_areas(0, orig_layer_begin);
                                intersect_polys(lowest, &placeable)
                            }
                        } else if settings.support_rests_on_model
                            && settings.z_distance_bottom_layers > 0
                            && orig_layer_begin > 0
                        {
                            slice_front_contact.clone()
                        } else {
                            let placeable = volumes.get_placeable_areas(0, orig_layer_begin);
                            intersect_polys(&slice_front_contact, &placeable)
                        };
                        remove_small_expolygons(&mut contacts, tiny);
                        if contacts.is_empty()
                            && settings.support_rests_on_model
                            && orig_layer_begin > 0
                            && !slice_front_contact.is_empty()
                        {
                            contacts = slice_front_contact.clone();
                        }
                        branch_bottom_contact = contacts;
                    }

                    if !bottom_extra_slices.is_empty() {
                        layer_begin -= bottom_extra_slices.len();
                        let mut prepended: Vec<Vec<ExPolygon>> =
                            bottom_extra_slices.into_iter().rev().collect();
                        prepended.extend(slices);
                        slices = prepended;
                    }
                }

                if branch_bottom_contact.is_empty()
                    && settings.support_rests_on_model
                    && first_l > 0
                    && settings.settings.support_floor_layers > 0
                    && settings.z_distance_bottom_layers > 0
                    && !slice_front_contact.is_empty()
                {
                    branch_bottom_contact = slice_front_contact;
                }
            }

            recover_pending_branch_roofs(
                interface_placer,
                &branch.path,
                move_bounds,
                layer_begin,
                &mut slices,
            );
            while slices.last().is_some_and(Vec::is_empty) {
                slices.pop();
            }

            if !branch_bottom_contact.is_empty() && layer_begin < num_layers {
                global_bottom_contacts[layer_begin].extend(branch_bottom_contact);
            }
            for (idx, polys) in slices.into_iter().enumerate() {
                if !polys.is_empty() && layer_begin + idx < num_layers {
                    global_base[layer_begin + idx].extend(polys);
                }
            }
        }
    }

    // Per-layer union + smooth_outward + simplify + top/bottom contact subtraction.
    let simplify_tol = DEFAULT_MAX_SIMPLIFY_TOL_UNITS
        .min(settings.resolution)
        .max(1) as f64;
    for l_idx in 0..num_layers {
        let mut base = if global_base[l_idx].is_empty() {
            Vec::new()
        } else {
            let merged = union_polys(&global_base[l_idx], &[]);
            let smoothed = smooth_outward(&merged, settings.support_line_width);
            simplify_expolygons(&smoothed, simplify_tol)
        };
        let mut bot = if global_bottom_contacts[l_idx].is_empty() {
            Vec::new()
        } else {
            union_polys(&global_bottom_contacts[l_idx], &[])
        };
        let top_c = if interface_placer.top_contacts[l_idx].is_empty() {
            Vec::new()
        } else {
            union_polys(&interface_placer.top_contacts[l_idx], &[])
        };
        if !top_c.is_empty() && !base.is_empty() {
            base = diff_polys(&base, &top_c);
            if !bot.is_empty() {
                bot = diff_polys(&bot, &top_c);
            }
        }
        if !bot.is_empty() {
            base = diff_polys(&base, &bot);
            out.bottom_contacts[l_idx] = bot;
        }
        out.top_contacts[l_idx] = top_c;
        out.support_body[l_idx] = if base.is_empty() {
            Vec::new()
        } else {
            union_polys(&base, &[])
        };
    }

    // Canonical `SupportCommon::generate_interface_layers` projection for organic tree supports.
    project_interfaces(
        &mut out,
        interface_placer,
        interface_params,
        layer_zs_mm,
        bottom_zs_mm,
    );

    if interface_params.num_top_interface_layers == 0 {
        for l_idx in 0..num_layers {
            if !out.top_contacts[l_idx].is_empty() {
                let contacts = std::mem::take(&mut out.top_contacts[l_idx]);
                out.support_body[l_idx] = union_polys(&out.support_body[l_idx], &contacts);
            }
        }
    }

    // Clip all non-empty emitted layers to explicit `bed_area` if provided.
    if let Some(bed) = bed_area {
        for l_idx in 0..num_layers {
            for role_polys in [
                &mut out.support_body[l_idx],
                &mut out.top_contacts[l_idx],
                &mut out.top_interfaces[l_idx],
                &mut out.base_interfaces[l_idx],
                &mut out.bottom_interfaces[l_idx],
            ] {
                if !role_polys.is_empty() {
                    *role_polys = intersect_polys(role_polys, bed);
                }
            }
        }
    }

    out
}

fn project_interfaces(
    out: &mut OrganicDrawOutput,
    interface_placer: &InterfacePlacer,
    params: &OrganicInterfaceParams,
    layer_zs_mm: &[f32],
    bottom_zs_mm: &[f32],
) {
    let num_layers = out.support_body.len();
    let num_top_if = params.num_top_interface_layers.saturating_sub(1);
    let num_bottom_if = params.num_bottom_interface_layers; // Organic does NOT decrement by 1.
    let num_top_base = params.num_top_base_interface_layers.min(num_top_if);
    let num_bottom_base = params.num_bottom_base_interface_layers.min(num_bottom_if);
    let num_top_if_only = num_top_if - num_top_base;
    let num_bottom_if_only = num_bottom_if - num_bottom_base;

    let lw_mm = params.interface_line_width_mm.max(0.05);
    let spacing_units = mm_to_units(lw_mm).max(1);
    let closing_dist = ((spacing_units as f64) * 1.5) as i64;

    let top_density = (lw_mm / (lw_mm + params.top_interface_spacing_mm.max(0.0))).clamp(0.01, 1.0);
    let bottom_density =
        (lw_mm / (lw_mm + params.bottom_interface_spacing_mm.max(0.0))).clamp(0.01, 1.0);
    let min_island_top = ((spacing_units as f64) / top_density as f64).round() as i64;
    let min_island_bottom = ((spacing_units as f64) / bottom_density as f64).round() as i64;

    for l_idx in 0..num_layers {
        let mut proj_top_if = Vec::new();
        let mut proj_top_base = Vec::new();
        let mut proj_bot_if = Vec::new();
        let mut proj_bot_base = Vec::new();

        if num_top_if > 0 && !out.support_body[l_idx].is_empty() {
            let top_z_end = layer_zs_mm[(l_idx + num_top_if - 1).min(num_layers - 1)];
            let top_if_z = if num_top_if_only == 0 {
                f32::NEG_INFINITY
            } else if num_top_base > 0 {
                layer_zs_mm[(l_idx + num_top_if_only - 1).min(num_layers - 1)]
            } else {
                f32::INFINITY
            };
            for t in l_idx..num_layers {
                if bottom_zs_mm[t] - 1e-4 > top_z_end {
                    break;
                }
                if !out.top_contacts[t].is_empty() && layer_zs_mm[t] >= layer_zs_mm[l_idx] - 1e-4 {
                    if bottom_zs_mm[t] - 1e-4 > top_if_z {
                        proj_top_base.extend(out.top_contacts[t].iter().cloned());
                    } else {
                        proj_top_if.extend(out.top_contacts[t].iter().cloned());
                    }
                }
            }
        }

        if num_bottom_if > 0 && !out.support_body[l_idx].is_empty() {
            let bot_z_start = bottom_zs_mm[l_idx.saturating_sub(num_bottom_if - 1)];
            let bot_if_z = if num_bottom_base == 0 {
                f32::NEG_INFINITY
            } else if num_bottom_if_only == 0 {
                f32::INFINITY
            } else {
                bottom_zs_mm[l_idx.saturating_sub(num_bottom_if_only)]
            };
            for b in 0..l_idx {
                if out.bottom_contacts[b].is_empty() {
                    continue;
                }
                if layer_zs_mm[b] < bot_z_start - 1e-4 {
                    continue;
                }
                if layer_zs_mm[b] - 1e-4 > bottom_zs_mm[l_idx] {
                    break;
                }
                if layer_zs_mm[b] - 1e-4 > bot_if_z {
                    proj_bot_if.extend(out.bottom_contacts[b].iter().cloned());
                } else {
                    proj_bot_base.extend(out.bottom_contacts[b].iter().cloned());
                }
            }
        }

        let pre_top_if = &interface_placer.top_interfaces[l_idx];
        let pre_top_base = &interface_placer.top_base_interfaces[l_idx];

        let mut produced_top_if = Vec::new();
        let mut produced_bot_if = Vec::new();

        if !proj_top_if.is_empty() || !pre_top_if.is_empty() {
            let reg_top = regularize_interface(&proj_top_if, closing_dist, min_island_top);
            let clipped = intersect_polys(&reg_top, &out.support_body[l_idx]);
            produced_top_if = if !pre_top_if.is_empty() {
                union_polys(pre_top_if, &clipped)
            } else {
                clipped
            };
            if !produced_top_if.is_empty() {
                out.support_body[l_idx] = diff_polys(&out.support_body[l_idx], &produced_top_if);
            }
        }

        if !proj_bot_if.is_empty() {
            let reg_bot = regularize_interface(&proj_bot_if, closing_dist, min_island_bottom);
            let clipped = intersect_polys(&reg_bot, &out.support_body[l_idx]);
            let merged_bot = if produced_top_if.is_empty() {
                clipped
            } else {
                diff_polys(&clipped, &produced_top_if)
            };
            if !merged_bot.is_empty() {
                out.support_body[l_idx] = diff_polys(&out.support_body[l_idx], &merged_bot);
                produced_bot_if = merged_bot;
            }
        }

        if !proj_top_base.is_empty() || !proj_bot_base.is_empty() || !pre_top_base.is_empty() {
            let reg_t_b = regularize_interface(&proj_top_base, closing_dist, min_island_top);
            let reg_b_b = regularize_interface(&proj_bot_base, closing_dist, min_island_bottom);
            let combined = union_polys(&reg_t_b, &reg_b_b);
            let clipped = intersect_polys(&combined, &out.support_body[l_idx]);
            let mut base_if = if !pre_top_base.is_empty() {
                union_polys(pre_top_base, &clipped)
            } else {
                clipped
            };
            if !base_if.is_empty() {
                out.support_body[l_idx] = diff_polys(&out.support_body[l_idx], &base_if);
                if !produced_top_if.is_empty() {
                    base_if = diff_polys(&base_if, &produced_top_if);
                }
                if !produced_bot_if.is_empty() {
                    base_if = diff_polys(&base_if, &produced_bot_if);
                }
                out.base_interfaces[l_idx] = base_if;
            }
        }

        out.top_interfaces[l_idx] = produced_top_if;
        out.bottom_interfaces[l_idx] = produced_bot_if;
    }
}

/// Evaluate whether `expoly` on layer `print_z_mm` needs an extra perimeter wall on top of
/// the `max(1, tree_support_wall_count)` walls `TreeSupport` already renders.
///
/// Mirrors canonical `SupportParameters::SupportParameters`'s
/// `tree_branch_diameter_double_wall_area_scaled` derivation (`> 1` -> double walls everywhere,
/// `== 1` -> never, `== 0` -> 5.0 mm circle area threshold) plus
/// `SupportCommon.cpp::generate_support_toolpaths`'s organic branch, which forces the double
/// wall for every wall count once `print_z > 100.0` mm (excluding the first-layer flange).
/// `wall_count >= 2` already renders two walls, so it never needs an extra one.
#[must_use]
pub fn region_needs_extra_wall(
    expoly: &ExPolygon,
    tree_support_wall_count: u32,
    print_z_mm: f32,
    bottom_z_mm: f32,
) -> bool {
    if tree_support_wall_count >= 2 {
        return false;
    }
    if print_z_mm > 100.0 && bottom_z_mm >= 1e-4 {
        return true;
    }
    if tree_support_wall_count == 1 {
        return false;
    }
    expolygon_area_units2(expoly) > OrganicTreeSettings::double_wall_area_threshold_units2(0)
}
