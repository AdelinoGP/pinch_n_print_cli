// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/TreeModelVolumes.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Canonical `TreeModelVolumes` collision, holefree-collision, placeable-area,
//! avoidance, and wall-restriction caches for organic tree support.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;

use slicer_ir::slice_ir::ExPolygon;
use slicer_sdk::coords::mm_to_units;
use slicer_sdk::host::{ClipOperation, OffsetJoinType};
use slicer_sdk::host_batch::{ClipRequest, OffsetRequest};

use super::settings::{OrganicMeshGroupSettings, OrganicTreeSettings};
use super::{
    batch_clip_capped, batch_exact_union, batch_offset_capped, diff_polys, round_up_divide_i64,
    simplify_expolygons, union_polys,
};

/// Canonical exponential step factor above `SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS`.
pub const SUPPORT_TREE_EXPONENTIAL_FACTOR: f64 = 1.5;

/// Threshold above which `ceil_radius` switches from linear steps to `1.5x` exponential steps
/// (`1.5 mm = 15_000` PnP units).
pub const SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS: i64 = 15_000;

/// Linear step resolution target below `SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS`
/// (`0.5 mm = 5_000` PnP units).
pub const SUPPORT_TREE_COLLISION_RESOLUTION_UNITS: i64 = 5_000;

/// Smallest substep tail kept as an independent avoidance offset iteration (`0.05 mm = 500` units).
const AVOIDANCE_SUBSTEP_MIN_TAIL_UNITS: f64 = 500.0;

/// Avoidance propagation fidelity mode, matching canonical `TreeModelVolumes::AvoidanceType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum AvoidanceType {
    /// Propagates with slow-angle movement allowance and hole-free inner collisions.
    Slow = 0,
    /// Propagates with regular movement allowance and hole-free inner collisions.
    FastSafe = 1,
    /// Propagates with regular movement allowance and standard collisions.
    Fast = 2,
}

impl AvoidanceType {
    const ALL: [Self; 3] = [Self::Slow, Self::FastSafe, Self::Fast];

    #[inline]
    fn idx(self) -> usize {
        self as usize
    }

    #[inline]
    fn is_slow(self) -> bool {
        self == Self::Slow
    }

    #[inline]
    fn is_holefree(self) -> bool {
        self == Self::FastSafe
    }
}

/// Configuration and geometric inputs required to construct [`TreeModelVolumes`].
#[derive(Debug, Clone)]
pub struct TreeModelVolumesConfig {
    /// Sliced object outlines per global support layer.
    pub outlines: Vec<Vec<ExPolygon>>,
    /// Support blocker polygons per global support layer (`anti_overhang`).
    pub anti_overhang: Vec<Vec<ExPolygon>>,
    /// Foreign-family support territory polygons per global support layer.
    pub foreign_territory: Vec<Vec<ExPolygon>>,
    /// Optional explicit printer build-plate bounds (`None` = unbounded, matching Orca's empty border).
    pub bed_area: Option<Vec<ExPolygon>>,
    /// Base radius `m_radius_0` (typically `tip_diameter / 2` in PnP units).
    pub radius_0_units: i64,
    /// Radius threshold below which `FastSafe`/`Slow` avoidances strip internal holes.
    pub increase_until_radius_units: i64,
    /// Minimum XY clearance `xy_min_distance` in PnP units.
    pub xy_min_distance_units: i64,
    /// Regular XY clearance `xy_distance` in PnP units (`>= xy_min_distance_units`).
    pub xy_distance_units: i64,
    /// Bottom Z gap expressed in whole support layers.
    pub z_distance_bottom_layers: usize,
    /// Top Z gap expressed in whole support layers.
    pub z_distance_top_layers: usize,
    /// Polyline simplification tolerance (`min_resolution`) in PnP units.
    pub min_resolution_units: i64,
    /// True when supports may rest on model surfaces (`!support_buildplate_only`).
    pub support_rests_on_model: bool,
    /// Maximum lateral branch shift per layer at regular branch angle (PnP units).
    pub max_move_units: i64,
    /// Maximum lateral branch shift per layer at slow branch angle (PnP units).
    pub max_move_slow_units: i64,
    /// Optional per-layer move limits (overrides `max_move_units` when non-empty).
    pub max_move_per_layer_units: Vec<i64>,
    /// Optional per-layer slow move limits (overrides `max_move_slow_units` when non-empty).
    pub max_move_slow_per_layer_units: Vec<i64>,
    /// Clearance preserved around foreign-family support territory (PnP units).
    pub territory_clearance_units: i64,
}

impl Default for TreeModelVolumesConfig {
    fn default() -> Self {
        Self {
            outlines: Vec::new(),
            anti_overhang: Vec::new(),
            foreign_territory: Vec::new(),
            bed_area: None,
            radius_0_units: mm_to_units(0.4),
            increase_until_radius_units: mm_to_units(1.0),
            xy_min_distance_units: mm_to_units(0.2),
            xy_distance_units: mm_to_units(0.35),
            z_distance_bottom_layers: 1,
            z_distance_top_layers: 1,
            min_resolution_units: mm_to_units(0.05),
            support_rests_on_model: true,
            max_move_units: mm_to_units(0.2),
            max_move_slow_units: mm_to_units(0.1),
            max_move_per_layer_units: Vec::new(),
            max_move_slow_per_layer_units: Vec::new(),
            territory_clearance_units: mm_to_units(0.35),
        }
    }
}

#[derive(Debug, Default)]
struct RadiusLayerCache {
    layers: Vec<BTreeMap<i64, Rc<Vec<ExPolygon>>>>,
    max_layer: BTreeMap<i64, usize>,
}

impl RadiusLayerCache {
    fn new(layer_count: usize) -> Self {
        Self {
            layers: vec![BTreeMap::new(); layer_count],
            max_layer: BTreeMap::new(),
        }
    }

    fn get(&self, radius: i64, layer_idx: usize) -> Option<Rc<Vec<ExPolygon>>> {
        self.layers
            .get(layer_idx)
            .and_then(|map| map.get(&radius))
            .cloned()
    }

    fn max_calculated_layer(&self, radius: i64) -> Option<usize> {
        self.max_layer.get(&radius).copied()
    }

    fn insert_range(&mut self, radius: i64, start_layer: usize, items: Vec<Vec<ExPolygon>>) {
        if items.is_empty() || self.layers.is_empty() {
            return;
        }
        let end_layer = (start_layer + items.len()).min(self.layers.len());
        for (offset, polys) in items.into_iter().enumerate() {
            let layer_idx = start_layer + offset;
            if layer_idx >= end_layer {
                break;
            }
            self.layers[layer_idx].insert(radius, Rc::new(polys));
        }
        let new_max = end_layer.saturating_sub(1);
        self.max_layer
            .entry(radius)
            .and_modify(|cur| *cur = (*cur).max(new_max))
            .or_insert(new_max);
    }

    fn insert_single(&mut self, radius: i64, layer_idx: usize, polys: Vec<ExPolygon>) {
        if let Some(layer_map) = self.layers.get_mut(layer_idx) {
            layer_map.insert(radius, Rc::new(polys));
        }
    }

    fn clear(&mut self) {
        for layer in &mut self.layers {
            layer.clear();
        }
        self.max_layer.clear();
    }

    fn clear_all_but_radius_zero(&mut self) {
        for layer in &mut self.layers {
            layer.retain(|&r, _| r == 0);
        }
        self.max_layer.retain(|&r, _| r == 0);
    }

    fn lower_bound(&self, layer_idx: usize, max_radius: i64) -> Option<(i64, Rc<Vec<ExPolygon>>)> {
        self.layers
            .get(layer_idx)?
            .range(..=max_radius)
            .next_back()
            .map(|(&r, polys)| (r, Rc::clone(polys)))
    }
}

/// Inner mutable cache bundle wrapped in `RefCell` so public getters expose
/// `&self` signatures matching OrcaSlicer's `TreeModelVolumes`.
#[derive(Debug)]
struct VolumeCaches {
    collision: RadiusLayerCache,
    collision_holefree: RadiusLayerCache,
    placeable_areas: RadiusLayerCache,
    // Indexed as `[AvoidanceType::idx()][to_model as usize]`
    avoidance: [[RadiusLayerCache; 2]; 3],
    wall_restrictions: RadiusLayerCache,
    wall_restrictions_min: RadiusLayerCache,
    foreign_keepout: Vec<Vec<ExPolygon>>,
}

/// Radius-quantized collision, avoidance, placeable-area, and wall-restriction volumes.
#[derive(Debug)]
pub struct TreeModelVolumes {
    outlines: Vec<Vec<ExPolygon>>,
    anti_overhang: Vec<Vec<ExPolygon>>,
    foreign_territory: Vec<Vec<ExPolygon>>,
    bed_area: Option<Vec<ExPolygon>>,
    radius_0_units: i64,
    increase_until_radius_units: i64,
    xy_min_distance_units: i64,
    current_min_xy_dist_delta_units: i64,
    z_distance_bottom_layers: usize,
    z_distance_top_layers: usize,
    min_resolution_units: i64,
    support_rests_on_model: bool,
    max_move_units: i64,
    max_move_slow_units: i64,
    max_move_per_layer_units: Vec<i64>,
    max_move_slow_per_layer_units: Vec<i64>,
    territory_clearance_units: i64,
    ignorable_radii: Vec<i64>,
    precalculated: bool,
    caches: RefCell<VolumeCaches>,
}

impl TreeModelVolumes {
    /// Construct a new [`TreeModelVolumes`] instance, normalizing input layer outlines and
    /// pre-computing foreign-territory keepouts.
    #[must_use]
    pub fn new(config: TreeModelVolumesConfig) -> Self {
        let layer_count = config
            .outlines
            .len()
            .max(config.anti_overhang.len())
            .max(config.foreign_territory.len());

        let min_res = config.min_resolution_units.max(1);
        let xy_min = config.xy_min_distance_units.max(0);
        let xy_dist = config.xy_distance_units.max(xy_min);
        let delta = (xy_dist - xy_min).max(0);

        let mut outlines_padded = config.outlines;
        outlines_padded.resize_with(layer_count, Vec::new);
        let outlines = normalize_outlines_batched(outlines_padded, min_res);

        let mut anti_overhang = config.anti_overhang;
        anti_overhang.resize_with(layer_count, Vec::new);
        let anti_overhang = normalize_outlines_batched(anti_overhang, min_res);

        let mut foreign_territory = config.foreign_territory;
        foreign_territory.resize_with(layer_count, Vec::new);
        let territory_clearance = config.territory_clearance_units.max(0);
        let foreign_keepout =
            compute_foreign_keepout_batched(&foreign_territory, territory_clearance);

        let empty_avoidance = || {
            [
                RadiusLayerCache::new(layer_count),
                RadiusLayerCache::new(layer_count),
            ]
        };
        let caches = VolumeCaches {
            collision: RadiusLayerCache::new(layer_count),
            collision_holefree: RadiusLayerCache::new(layer_count),
            placeable_areas: RadiusLayerCache::new(layer_count),
            avoidance: [empty_avoidance(), empty_avoidance(), empty_avoidance()],
            wall_restrictions: RadiusLayerCache::new(layer_count),
            wall_restrictions_min: RadiusLayerCache::new(layer_count),
            foreign_keepout,
        };

        Self {
            outlines,
            anti_overhang,
            foreign_territory,
            bed_area: config.bed_area,
            radius_0_units: config.radius_0_units.max(1),
            increase_until_radius_units: config.increase_until_radius_units.max(0),
            xy_min_distance_units: xy_min,
            current_min_xy_dist_delta_units: delta,
            z_distance_bottom_layers: config.z_distance_bottom_layers,
            z_distance_top_layers: config.z_distance_top_layers,
            min_resolution_units: min_res,
            support_rests_on_model: config.support_rests_on_model,
            max_move_units: config.max_move_units.max(0),
            max_move_slow_units: config.max_move_slow_units.max(0),
            max_move_per_layer_units: config.max_move_per_layer_units,
            max_move_slow_per_layer_units: config.max_move_slow_per_layer_units,
            territory_clearance_units: territory_clearance,
            ignorable_radii: Vec::new(),
            precalculated: false,
            caches: RefCell::new(caches),
        }
    }

    /// Construct [`TreeModelVolumes`] directly from canonical organic settings and slice outlines.
    #[must_use]
    pub fn from_settings(
        settings: &OrganicTreeSettings,
        mesh_settings: &OrganicMeshGroupSettings,
        outlines: Vec<Vec<ExPolygon>>,
        anti_overhang: Vec<Vec<ExPolygon>>,
        foreign_territory: Vec<Vec<ExPolygon>>,
        bed_area: Option<Vec<ExPolygon>>,
        layer_heights_mm: &[f32],
        territory_clearance_units: i64,
    ) -> Self {
        let uniform_move = settings.maximum_move_distance;
        let uniform_slow = settings.maximum_move_distance_slow;

        let max_move_per_layer_units: Vec<i64> = layer_heights_mm
            .iter()
            .map(|&h| {
                mm_to_units(h * (libm::tan(mesh_settings.support_tree_angle) as f32))
                    .saturating_sub(2)
                    .max(0)
            })
            .collect();
        let max_move_slow_per_layer_units: Vec<i64> = layer_heights_mm
            .iter()
            .map(|&h| {
                mm_to_units(h * (libm::tan(mesh_settings.support_tree_angle_slow) as f32))
                    .saturating_sub(2)
                    .max(0)
            })
            .collect();

        let z_distance_bottom_layers = settings.z_distance_bottom_layers;
        let z_distance_top_layers = settings.z_distance_top_layers;

        Self::new(TreeModelVolumesConfig {
            outlines,
            anti_overhang,
            foreign_territory,
            bed_area,
            radius_0_units: settings.get_radius(0, 0.0),
            increase_until_radius_units: settings.increase_radius_until_radius,
            xy_min_distance_units: settings.xy_min_distance,
            xy_distance_units: settings.xy_distance,
            z_distance_bottom_layers,
            z_distance_top_layers,
            min_resolution_units: mesh_settings.resolution.max(1),
            support_rests_on_model: !mesh_settings.support_material_buildplate_only,
            max_move_units: uniform_move,
            max_move_slow_units: uniform_slow,
            max_move_per_layer_units,
            max_move_slow_per_layer_units,
            territory_clearance_units,
        })
    }

    /// Number of support layers tracked by this volume table.
    #[must_use]
    pub fn layer_count(&self) -> usize {
        self.outlines.len()
    }

    /// Base minimum radius `m_radius_0` (PnP units).
    #[must_use]
    pub fn radius_0_units(&self) -> i64 {
        self.radius_0_units
    }

    /// Difference `xy_distance - xy_min_distance` (PnP units).
    #[must_use]
    pub fn current_min_xy_dist_delta_units(&self) -> i64 {
        self.current_min_xy_dist_delta_units
    }

    /// `xy_min_distance` (PnP units).
    #[must_use]
    pub fn xy_min_distance_units(&self) -> i64 {
        self.xy_min_distance_units
    }

    /// Threshold `m_increase_until_radius` (PnP units).
    #[must_use]
    pub fn increase_until_radius_units(&self) -> i64 {
        self.increase_until_radius_units
    }

    /// Simplified model outline slice at `layer_idx`.
    #[must_use]
    pub fn layer_outline(&self, layer_idx: usize) -> &[ExPolygon] {
        self.outlines
            .get(layer_idx)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    /// Maximum lateral shift allowed on `layer_idx` for regular or slow traversal.
    #[must_use]
    pub fn max_move_for_layer(&self, layer_idx: usize, slow: bool) -> i64 {
        if slow {
            self.max_move_slow_per_layer_units
                .get(layer_idx)
                .copied()
                .unwrap_or(self.max_move_slow_units)
        } else {
            self.max_move_per_layer_units
                .get(layer_idx)
                .copied()
                .unwrap_or(self.max_move_units)
        }
    }

    /// Clear every cache except `radius == 0` collisions and placeable areas.
    pub fn clear_all_but_object_collision(&self) {
        let mut caches = self.caches.borrow_mut();
        caches.collision_holefree.clear();
        for group in &mut caches.avoidance {
            group[0].clear();
            group[1].clear();
        }
        caches.placeable_areas.clear_all_but_radius_zero();
        caches.wall_restrictions.clear();
        caches.wall_restrictions_min.clear();
    }

    /// Canonical 1-argument `TreeModelVolumes::ceilRadius(radius)`: pre-exponential steps of
    /// `(1.5 mm - radius_0) / ceil((1.5 mm - radius_0) / 1.5 mm)` up to `1.5 mm`, then one more
    /// step and exponential `1.5x` buckets, skipping radii in `ignorable_radii`.
    #[must_use]
    pub fn ceil_radius_1arg(&self, radius: i64) -> i64 {
        if radius <= 0 {
            return 0;
        }
        let mut out = self.radius_0_units;
        if radius > self.radius_0_units {
            let initial_radius_delta =
                SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS - self.radius_0_units;
            if initial_radius_delta > SUPPORT_TREE_COLLISION_RESOLUTION_UNITS {
                // Canonical divides by `SUPPORT_TREE_EXPONENTIAL_THRESHOLD` (not the collision
                // resolution), so `num_steps` is 1 for every `radius_0 <= 1.5 mm`.
                let num_steps = round_up_divide_i64(
                    initial_radius_delta,
                    SUPPORT_TREE_EXPONENTIAL_THRESHOLD_UNITS,
                )
                .max(1);
                let stepsize = (initial_radius_delta / num_steps).max(1);
                out += stepsize;
                for _ in 0..num_steps {
                    if out >= radius && !self.is_ignorable(out) {
                        return out;
                    }
                    out += stepsize;
                }
            } else {
                out += SUPPORT_TREE_COLLISION_RESOLUTION_UNITS;
            }
            while out < radius || self.is_ignorable(out) {
                let next = (out as f64 * SUPPORT_TREE_EXPONENTIAL_FACTOR) as i64;
                out = next.max(out + 1);
            }
        }
        out
    }

    /// Canonical 2-argument `ceilRadius(radius, min_xy_dist)`.
    #[must_use]
    pub fn ceil_radius(&self, radius: i64, min_xy_dist: bool) -> i64 {
        debug_assert!(radius >= 0);
        if min_xy_dist {
            self.ceil_radius_1arg(radius)
        } else if radius > 0 {
            self.ceil_radius_1arg(radius + self.current_min_xy_dist_delta_units)
        } else {
            self.current_min_xy_dist_delta_units
        }
    }

    /// Maximum unquantized radius that still rounds up to `ceil_radius(radius, min_xy_dist)`.
    #[must_use]
    pub fn get_radius_next_ceil(&self, radius: i64, min_xy_dist: bool) -> i64 {
        if radius <= 0 {
            return 0;
        }
        if min_xy_dist {
            self.ceil_radius_1arg(radius)
        } else {
            self.ceil_radius_1arg(radius + self.current_min_xy_dist_delta_units)
                - self.current_min_xy_dist_delta_units
        }
    }

    #[inline]
    fn is_ignorable(&self, r: i64) -> bool {
        self.ignorable_radii.binary_search(&r).is_ok()
    }

    /// Precompute ignorable tip radii and populate collision, hole-free collision,
    /// placeable, avoidance, and wall-restriction caches up to `max_layer` via batched host ops.
    pub fn precalculate(&mut self, settings: &OrganicTreeSettings, max_layer: usize) {
        if self.outlines.is_empty() {
            self.precalculated = true;
            return;
        }
        let max_layer = max_layer.min(self.outlines.len() - 1);
        self.precalculated = true;

        // 1) Identify quantized radii strictly inside the tip interpolation band that are skipped.
        self.ignorable_radii.clear();
        let mut possible_tip_radii = Vec::new();
        for dtt in 0..=settings.tip_layers {
            let r = settings.get_radius(dtt, 0.0);
            possible_tip_radii.push(self.ceil_radius_1arg(r));
            possible_tip_radii
                .push(self.ceil_radius_1arg(r + self.current_min_xy_dist_delta_units));
        }
        possible_tip_radii.sort_unstable();
        possible_tip_radii.dedup();
        let mut radius_eval = self.radius_0_units;
        while radius_eval <= settings.branch_radius {
            if possible_tip_radii.binary_search(&radius_eval).is_err() {
                self.ignorable_radii.push(radius_eval);
            }
            let next = self.ceil_radius_1arg(radius_eval + 1);
            if next <= radius_eval {
                break;
            }
            radius_eval = next;
        }

        // 2) Simulate highest layer reached for each quantized radius from `max_layer` downwards.
        let mut radius_until_layer: BTreeMap<i64, usize> = BTreeMap::new();
        for distance_to_top in 0..=max_layer {
            let current_layer = max_layer - distance_to_top;
            for r in [
                self.ceil_radius_1arg(
                    settings.get_radius(distance_to_top, 0.0)
                        + self.current_min_xy_dist_delta_units,
                ),
                self.ceil_radius_1arg(settings.get_radius(distance_to_top, 0.0)),
                self.ceil_radius_1arg(
                    settings.recommended_min_radius(current_layer as i32)
                        + self.current_min_xy_dist_delta_units,
                ),
            ] {
                radius_until_layer
                    .entry(r)
                    .and_modify(|cur| *cur = (*cur).max(current_layer))
                    .or_insert(current_layer);
            }
        }

        let relevant_avoidance_radii: Vec<(i64, usize)> =
            radius_until_layer.iter().map(|(&r, &l)| (r, l)).collect();

        // Extra radii always needed by holefree reconstruction and draw verification (`r = 0`).
        let ceil_inc = self.ceil_radius_1arg(
            self.increase_until_radius_units + self.current_min_xy_dist_delta_units,
        );
        radius_until_layer
            .entry(ceil_inc)
            .and_modify(|cur| *cur = (*cur).max(max_layer))
            .or_insert(max_layer);
        radius_until_layer
            .entry(0)
            .and_modify(|cur| *cur = (*cur).max(max_layer))
            .or_insert(max_layer);
        if self.current_min_xy_dist_delta_units != 0 {
            radius_until_layer
                .entry(self.current_min_xy_dist_delta_units)
                .and_modify(|cur| *cur = (*cur).max(max_layer))
                .or_insert(max_layer);
        }

        let relevant_collision_radii: Vec<(i64, usize)> =
            radius_until_layer.iter().map(|(&r, &l)| (r, l)).collect();
        self.calculate_collisions_batch(&relevant_collision_radii);

        let hole_threshold =
            self.increase_until_radius_units + self.current_min_xy_dist_delta_units;
        let relevant_hole_radii: Vec<(i64, usize)> = relevant_avoidance_radii
            .iter()
            .copied()
            .filter(|&(r, _)| r < hole_threshold)
            .collect();
        self.calculate_collision_holefree_batch(&relevant_hole_radii);

        if self.support_rests_on_model {
            let placeable_keys: Vec<(i64, usize)> = relevant_avoidance_radii
                .iter()
                .copied()
                .filter(|&(r, _)| r > 0)
                .collect();
            self.calculate_placeables_batch(&placeable_keys);
        }

        self.calculate_avoidance_batch(
            &relevant_avoidance_radii,
            true,
            self.support_rests_on_model,
        );
        self.calculate_wall_restrictions_batch(&relevant_avoidance_radii);
    }

    /// Return the cached collision area for `(orig_radius, layer_idx, min_xy_dist)`, computing lazily if absent.
    #[must_use]
    pub fn get_collision(
        &self,
        orig_radius: i64,
        layer_idx: usize,
        min_xy_dist: bool,
    ) -> Rc<Vec<ExPolygon>> {
        let radius = self.ceil_radius(orig_radius, min_xy_dist);
        self.get_collision_by_key(radius, layer_idx)
    }

    /// Return the cached collision area for an already-quantized `key_radius`.
    fn get_collision_by_key(&self, key_radius: i64, layer_idx: usize) -> Rc<Vec<ExPolygon>> {
        if layer_idx >= self.outlines.len() {
            return Rc::new(Vec::new());
        }
        if let Some(hit) = self.caches.borrow().collision.get(key_radius, layer_idx) {
            return hit;
        }
        self.calculate_collisions_batch(&[(key_radius, layer_idx)]);
        self.caches
            .borrow()
            .collision
            .get(key_radius, layer_idx)
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    /// Return the collision area for the greatest cached radius `<= max_radius` on `layer_id`.
    #[must_use]
    pub fn get_collision_lower_bound_area(
        &self,
        layer_id: usize,
        max_radius: i64,
    ) -> Option<(i64, Rc<Vec<ExPolygon>>)> {
        self.caches
            .borrow()
            .collision
            .lower_bound(layer_id, max_radius)
    }

    fn get_collision_holefree(&self, radius: i64, layer_idx: usize) -> Rc<Vec<ExPolygon>> {
        if layer_idx >= self.outlines.len() {
            return Rc::new(Vec::new());
        }
        if let Some(hit) = self
            .caches
            .borrow()
            .collision_holefree
            .get(radius, layer_idx)
        {
            return hit;
        }
        self.calculate_collision_holefree_batch(&[(radius, layer_idx)]);
        self.caches
            .borrow()
            .collision_holefree
            .get(radius, layer_idx)
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    /// Return the avoidance area for `(orig_radius, layer_idx, avoid_type, to_model, min_xy_dist)`.
    #[must_use]
    pub fn get_avoidance(
        &self,
        orig_radius: i64,
        layer_idx: usize,
        mut avoid_type: AvoidanceType,
        to_model: bool,
        min_xy_dist: bool,
    ) -> Rc<Vec<ExPolygon>> {
        if layer_idx == 0 {
            return self.get_collision(orig_radius, layer_idx, min_xy_dist);
        }
        if layer_idx >= self.outlines.len() {
            return Rc::new(Vec::new());
        }
        let radius = self.ceil_radius(orig_radius, min_xy_dist);
        let hole_threshold =
            self.increase_until_radius_units + self.current_min_xy_dist_delta_units;
        if avoid_type == AvoidanceType::FastSafe && radius >= hole_threshold {
            avoid_type = AvoidanceType::Fast;
        }
        if let Some(hit) = self.caches.borrow().avoidance[avoid_type.idx()][to_model as usize]
            .get(radius, layer_idx)
        {
            return hit;
        }
        self.calculate_avoidance_batch(&[(radius, layer_idx)], !to_model, to_model);
        self.caches.borrow().avoidance[avoid_type.idx()][to_model as usize]
            .get(radius, layer_idx)
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    /// Return model-placeable areas for `(orig_radius, layer_idx)`.
    #[must_use]
    pub fn get_placeable_areas(&self, orig_radius: i64, layer_idx: usize) -> Rc<Vec<ExPolygon>> {
        if layer_idx >= self.outlines.len() {
            return Rc::new(Vec::new());
        }
        let radius = if orig_radius <= 0 {
            0
        } else {
            self.ceil_radius_1arg(orig_radius)
        };
        if let Some(hit) = self.caches.borrow().placeable_areas.get(radius, layer_idx) {
            return hit;
        }
        if orig_radius <= 0 {
            if self.support_rests_on_model {
                self.calculate_collisions_batch(&[(0, layer_idx)]);
                if let Some(hit) = self.caches.borrow().placeable_areas.get(0, layer_idx) {
                    return hit;
                }
            }
            return self.get_collision(0, layer_idx, true);
        }
        self.calculate_placeables_batch(&[(radius, layer_idx)]);
        self.caches
            .borrow()
            .placeable_areas
            .get(radius, layer_idx)
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    /// Return inter-layer wall-restriction areas preventing tunneling at `(orig_radius, layer_idx)`.
    #[must_use]
    pub fn get_wall_restriction(
        &self,
        orig_radius: i64,
        layer_idx: usize,
        min_xy_dist: bool,
    ) -> Rc<Vec<ExPolygon>> {
        if layer_idx == 0 {
            return self.get_collision(orig_radius, layer_idx, min_xy_dist);
        }
        if layer_idx >= self.outlines.len() {
            return Rc::new(Vec::new());
        }
        let min_xy = min_xy_dist && self.current_min_xy_dist_delta_units > 0;
        let radius = self.ceil_radius_1arg(orig_radius);
        {
            let caches = self.caches.borrow();
            let cache = if min_xy {
                &caches.wall_restrictions_min
            } else {
                &caches.wall_restrictions
            };
            if let Some(hit) = cache.get(radius, layer_idx) {
                return hit;
            }
        }
        self.calculate_wall_restrictions_batch(&[(radius, layer_idx)]);
        let caches = self.caches.borrow();
        let cache = if min_xy {
            &caches.wall_restrictions_min
        } else {
            &caches.wall_restrictions
        };
        cache
            .get(radius, layer_idx)
            .unwrap_or_else(|| Rc::new(Vec::new()))
    }

    /// Foreign support territory inflated by `territory_clearance` on `layer_idx`.
    #[must_use]
    pub fn foreign_keepout_at(&self, layer_idx: usize) -> Vec<ExPolygon> {
        self.caches
            .borrow()
            .foreign_keepout
            .get(layer_idx)
            .cloned()
            .unwrap_or_default()
    }

    /// Compute and cache collision (and `radius == 0` placeables) for each `(radius, max_layer)` key.
    fn calculate_collisions_batch(&self, keys: &[(i64, usize)]) {
        let num_layers = self.outlines.len();
        if num_layers == 0 || keys.is_empty() {
            return;
        }
        for &(radius, raw_max) in keys {
            let max_layer_idx = raw_max.min(num_layers - 1);
            let start_layer = self
                .caches
                .borrow()
                .collision
                .max_calculated_layer(radius)
                .map_or(0, |m| m + 1);
            if start_layer > max_layer_idx {
                continue;
            }
            let z_bot = self.z_distance_bottom_layers;
            let z_top = self.z_distance_top_layers;
            let xy_distance = self.xy_min_distance_units;

            // 1) Batch flat-XY offset for `[start_layer - z_bot ..= max_layer_idx + z_top]`.
            let off_begin = start_layer.saturating_sub(z_bot);
            let off_end = (max_layer_idx + 1 + z_top).min(num_layers);
            let delta_full_units = radius + xy_distance;
            let offset_layers: Vec<usize> = (off_begin..off_end).collect();
            let offsetted_map =
                self.offset_outlines_for_layers(&offset_layers, delta_full_units, 1.2);

            // 2) Batch tapered Z-top window offsets `(j, i)` where `i in 1..=z_top`.
            let mut tapered_reqs: Vec<OffsetRequest> = Vec::new();
            let mut tapered_keys: Vec<(usize, usize)> = Vec::new();
            let mut tapered_seen: BTreeSet<(usize, usize)> = BTreeSet::new();
            for layer_idx in start_layer..=max_layer_idx {
                for i in 1..=z_top {
                    let j = layer_idx + i;
                    if j < num_layers && tapered_seen.insert((j, i)) && !self.outlines[j].is_empty()
                    {
                        let required_range_x = xy_distance
                            - ((i as f64 - if z_top == 1 { 0.5 } else { 0.0 }) * xy_distance as f64
                                / z_top as f64) as i64;
                        let delta_mm =
                            slicer_sdk::coords::units_to_mm(radius + required_range_x.max(0));
                        tapered_reqs.push(OffsetRequest {
                            polygons: self.outlines[j].clone(),
                            delta_mm,
                            join: OffsetJoinType::Miter,
                            arc_tolerance_mm: 0.0,
                            miter_limit: Some(1.2),
                        });
                        tapered_keys.push((j, i));
                    }
                }
            }
            let tapered_results = if tapered_reqs.is_empty() {
                Vec::new()
            } else {
                batch_offset_capped(&tapered_reqs)
            };
            let mut tapered_map: BTreeMap<(usize, usize), Vec<ExPolygon>> = BTreeMap::new();
            for (key, res) in tapered_keys.into_iter().zip(tapered_results) {
                tapered_map.insert(key, res);
            }

            // 3) Batch anti_overhang (`radius`, Miter 1.2, layer-only) and foreign_territory (`radius + territory_clearance`, Miter 3.0).
            let active_layers: Vec<usize> = (start_layer..=max_layer_idx).collect();
            let anti_map =
                self.offset_layer_slice_map(&self.anti_overhang, &active_layers, radius, 1.2);
            let foreign_map = self.offset_layer_slice_map(
                &self.foreign_territory,
                &active_layers,
                radius + self.territory_clearance_units,
                3.0,
            );

            // 4) Union all contributing collision components per layer, then simplify.
            let mut union_jobs: Vec<(Vec<ExPolygon>, Vec<ExPolygon>)> =
                Vec::with_capacity(active_layers.len());
            for &layer_idx in &active_layers {
                let mut parts: Vec<ExPolygon> = Vec::new();
                for offset_i in -(z_bot as isize)..=0 {
                    let j_signed = layer_idx as isize + offset_i;
                    if j_signed >= 0 {
                        let j = j_signed as usize;
                        if let Some(polys) = offsetted_map.get(&j) {
                            parts.extend(polys.iter().cloned());
                        }
                    }
                }
                for i in 1..=z_top {
                    if let Some(polys) = tapered_map.get(&(layer_idx + i, i)) {
                        parts.extend(polys.iter().cloned());
                    }
                }
                if let Some(anti) = anti_map.get(&layer_idx) {
                    parts.extend(anti.iter().cloned());
                }
                if let Some(foreign) = foreign_map.get(&layer_idx) {
                    parts.extend(foreign.iter().cloned());
                }
                if parts.is_empty() {
                    union_jobs.push((Vec::new(), Vec::new()));
                } else {
                    let tail = parts.split_off(1);
                    union_jobs.push((parts, tail));
                }
            }

            let union_results = batch_exact_union(union_jobs);
            let mut layer_collisions: Vec<Vec<ExPolygon>> = Vec::with_capacity(active_layers.len());
            for raw in union_results {
                layer_collisions.push(simplify_expolygons(&raw, self.min_resolution_units as f64));
            }
            self.caches
                .borrow_mut()
                .collision
                .insert_range(radius, start_layer, layer_collisions);

            // 5) Optional `radius == 0` placeable areas when support may rest on model.
            if self.support_rests_on_model && radius == 0 {
                let mut placeable_layers: Vec<Vec<ExPolygon>> =
                    vec![Vec::new(); active_layers.len()];
                let placeable_begin = start_layer.max(z_bot + 1);
                if placeable_begin <= max_layer_idx {
                    let below_layers: Vec<usize> = (placeable_begin..=max_layer_idx)
                        .map(|l| l - z_bot - 1)
                        .collect();
                    let below_expanded = self.offset_outlines_for_layers(
                        &below_layers,
                        self.xy_min_distance_units,
                        2.0,
                    );
                    let mut diff_reqs: Vec<ClipRequest> = Vec::new();
                    let mut diff_slots: Vec<usize> = Vec::new();
                    for layer_idx in placeable_begin..=max_layer_idx {
                        let layer_below = layer_idx - z_bot - 1;
                        let Some(subject) = below_expanded.get(&layer_below).cloned() else {
                            continue;
                        };
                        if subject.is_empty() {
                            continue;
                        }
                        let mut clip: Vec<ExPolygon> =
                            offsetted_map.get(&layer_idx).cloned().unwrap_or_default();
                        if let Some(anti_below) = self.anti_overhang.get(layer_below) {
                            clip.extend(anti_below.iter().cloned());
                        }
                        if let Some(foreign_cur) =
                            self.caches.borrow().foreign_keepout.get(layer_idx)
                        {
                            clip.extend(foreign_cur.iter().cloned());
                        }
                        diff_slots.push(layer_idx - start_layer);
                        diff_reqs.push(ClipRequest {
                            subject,
                            clip,
                            op: ClipOperation::Difference,
                        });
                    }
                    if !diff_reqs.is_empty() {
                        let diff_results = batch_clip_capped(&diff_reqs);
                        for (slot, raw) in diff_slots.into_iter().zip(diff_results) {
                            placeable_layers[slot] =
                                simplify_expolygons(&raw, self.min_resolution_units as f64);
                        }
                    }
                }
                self.caches.borrow_mut().placeable_areas.insert_range(
                    0,
                    start_layer,
                    placeable_layers,
                );
            }
        }
    }

    fn offset_outlines_for_layers(
        &self,
        layers: &[usize],
        delta_units: i64,
        miter_limit: f32,
    ) -> BTreeMap<usize, Vec<ExPolygon>> {
        self.offset_layer_slice_map(&self.outlines, layers, delta_units, miter_limit)
    }

    fn offset_layer_slice_map(
        &self,
        source: &[Vec<ExPolygon>],
        layers: &[usize],
        delta_units: i64,
        miter_limit: f32,
    ) -> BTreeMap<usize, Vec<ExPolygon>> {
        let mut result: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
        if layers.is_empty() {
            return result;
        }
        if delta_units == 0 {
            for &l in layers {
                if let Some(polys) = source.get(l) {
                    if !polys.is_empty() {
                        result.insert(l, polys.clone());
                    }
                }
            }
            return result;
        }
        let delta_mm = slicer_sdk::coords::units_to_mm(delta_units);
        let mut req_layers: Vec<usize> = Vec::new();
        let mut reqs: Vec<OffsetRequest> = Vec::new();
        for &l in layers {
            if let Some(polys) = source.get(l) {
                if !polys.is_empty() {
                    req_layers.push(l);
                    reqs.push(OffsetRequest {
                        polygons: polys.clone(),
                        delta_mm,
                        join: OffsetJoinType::Miter,
                        arc_tolerance_mm: 0.0,
                        miter_limit: Some(miter_limit),
                    });
                }
            }
        }
        if !reqs.is_empty() {
            let responses = batch_offset_capped(&reqs);
            for (l, polys) in req_layers.into_iter().zip(responses) {
                result.insert(l, polys);
            }
        }
        result
    }

    /// Compute and cache hole-free collision volumes for radii `< increase_until_radius + delta`.
    fn calculate_collision_holefree_batch(&self, keys: &[(i64, usize)]) {
        let num_layers = self.outlines.len();
        if num_layers == 0 || keys.is_empty() {
            return;
        }
        let ceil_inc = self.ceil_radius(self.increase_until_radius_units, false);
        let arc_tol_mm = (self.min_resolution_units as f64 / 10_000.0).max(0.0) as f32;

        // Ensure underlying large-radius regular collision is cached up to max requested layer.
        let overall_max = keys
            .iter()
            .map(|&(_, l)| l.min(num_layers - 1))
            .max()
            .unwrap_or(0);
        let inc_key = self.ceil_radius(self.increase_until_radius_units, false);
        self.calculate_collisions_batch(&[(inc_key, overall_max)]);

        let mut reqs: Vec<OffsetRequest> = Vec::new();
        let mut slots: Vec<(i64, usize)> = Vec::new();
        for &(radius, raw_max) in keys {
            if radius >= self.increase_until_radius_units + self.current_min_xy_dist_delta_units {
                continue;
            }
            let max_layer = raw_max.min(num_layers - 1);
            let shrink_units = (ceil_inc - radius - 1).max(0);
            let delta_mm = -slicer_sdk::coords::units_to_mm(shrink_units);
            for layer_idx in 0..=max_layer {
                if self
                    .caches
                    .borrow()
                    .collision_holefree
                    .get(radius, layer_idx)
                    .is_some()
                {
                    continue;
                }
                let src = self.get_collision(self.increase_until_radius_units, layer_idx, false);
                if src.is_empty() {
                    self.caches.borrow_mut().collision_holefree.insert_single(
                        radius,
                        layer_idx,
                        Vec::new(),
                    );
                    continue;
                }
                if shrink_units == 0 {
                    let simplified = simplify_expolygons(&src, self.min_resolution_units as f64);
                    self.caches
                        .borrow_mut()
                        .collision_holefree
                        .insert_single(radius, layer_idx, simplified);
                    continue;
                }
                slots.push((radius, layer_idx));
                reqs.push(OffsetRequest {
                    polygons: (*src).clone(),
                    delta_mm,
                    join: OffsetJoinType::Round,
                    arc_tolerance_mm: arc_tol_mm,
                    miter_limit: None,
                });
            }
        }
        if !reqs.is_empty() {
            let results = batch_offset_capped(&reqs);
            let mut caches = self.caches.borrow_mut();
            for ((radius, layer_idx), raw) in slots.into_iter().zip(results) {
                let simplified = simplify_expolygons(&raw, self.min_resolution_units as f64);
                caches
                    .collision_holefree
                    .insert_single(radius, layer_idx, simplified);
            }
        }
        // Update max_calculated_layer bounds cleanly after batch insertion.
        let mut caches = self.caches.borrow_mut();
        for &(radius, raw_max) in keys {
            if radius < self.increase_until_radius_units + self.current_min_xy_dist_delta_units {
                let max_layer = raw_max.min(num_layers - 1);
                caches
                    .collision_holefree
                    .max_layer
                    .entry(radius)
                    .and_modify(|cur| *cur = (*cur).max(max_layer))
                    .or_insert(max_layer);
            }
        }
    }

    /// Compute and cache eroded model-placeable areas for `radius > 0`.
    fn calculate_placeables_batch(&self, keys: &[(i64, usize)]) {
        let num_layers = self.outlines.len();
        if num_layers == 0 || keys.is_empty() {
            return;
        }
        let max_req_layer = keys
            .iter()
            .map(|&(_, l)| l.min(num_layers - 1))
            .max()
            .unwrap_or(0);
        // Ensure radius-0 placeables are populated first.
        if self.support_rests_on_model {
            self.calculate_collisions_batch(&[(0, max_req_layer)]);
        }

        let mut offset_reqs: Vec<OffsetRequest> = Vec::new();
        let mut offset_slots: Vec<(i64, usize, usize)> = Vec::new();
        let mut radius_ranges: Vec<(i64, usize, usize, Vec<Vec<ExPolygon>>)> = Vec::new();

        for (slot_idx, &(radius, raw_max)) in keys.iter().enumerate() {
            if radius == 0 {
                continue;
            }
            let max_layer = raw_max.min(num_layers - 1);
            let start_layer = self
                .caches
                .borrow()
                .placeable_areas
                .max_calculated_layer(radius)
                .map_or(0, |m| m + 1);
            if start_layer > max_layer {
                continue;
            }
            let mut data = vec![Vec::new(); max_layer + 1 - start_layer];
            if start_layer == 0 {
                if let Some(bed) = &self.bed_area {
                    let c0 = self.get_collision(radius, 0, true);
                    data[0] = diff_polys(bed, &c0);
                }
            }
            let erode_delta = -slicer_sdk::coords::units_to_mm(
                radius + self.xy_min_distance_units + self.current_min_xy_dist_delta_units,
            );
            for layer_idx in start_layer.max(1)..=max_layer {
                let p0 = self.get_placeable_areas(0, layer_idx);
                if p0.is_empty() {
                    continue;
                }
                offset_slots.push((radius, layer_idx - start_layer, radius_ranges.len()));
                offset_reqs.push(OffsetRequest {
                    polygons: (*p0).clone(),
                    delta_mm: erode_delta,
                    join: OffsetJoinType::Miter,
                    arc_tolerance_mm: 0.0,
                    miter_limit: Some(1.2),
                });
            }
            let _ = slot_idx;
            radius_ranges.push((radius, start_layer, max_layer, data));
        }

        if !offset_reqs.is_empty() {
            let offset_results = batch_offset_capped(&offset_reqs);
            for ((_radius, local_layer, range_idx), eroded) in
                offset_slots.into_iter().zip(offset_results)
            {
                let start_layer = radius_ranges[range_idx].1;
                let layer_idx = start_layer + local_layer;
                let foreign = self.foreign_keepout_at(layer_idx);
                let final_polys = if foreign.is_empty() || eroded.is_empty() {
                    eroded
                } else {
                    diff_polys(&eroded, &foreign)
                };
                radius_ranges[range_idx].3[local_layer] = final_polys;
            }
        }

        let mut caches = self.caches.borrow_mut();
        for (radius, start_layer, _max_layer, data) in radius_ranges {
            caches
                .placeable_areas
                .insert_range(radius, start_layer, data);
        }
    }

    /// Propagate avoidance volumes upwards from layer `0` through `max_required_layer`.
    fn calculate_avoidance_batch(
        &self,
        keys: &[(i64, usize)],
        to_build_plate: bool,
        to_model: bool,
    ) {
        let num_layers = self.outlines.len();
        if num_layers == 0 || keys.is_empty() {
            return;
        }
        let hole_threshold =
            self.increase_until_radius_units + self.current_min_xy_dist_delta_units;

        struct AvoidanceTask {
            avoid_type: AvoidanceType,
            radius: i64,
            max_required_layer: usize,
            to_model: bool,
            start_layer: usize,
            collision_holefree: bool,
            latest_avoidance: Vec<ExPolygon>,
            results: Vec<Vec<ExPolygon>>,
        }

        let mut tasks: Vec<AvoidanceTask> = Vec::new();
        for &(radius, raw_max) in keys {
            let max_required_layer = raw_max.min(num_layers - 1);
            for &avoid_type in &AvoidanceType::ALL {
                for &target_model in &[false, true] {
                    if target_model && !to_model {
                        continue;
                    }
                    if !target_model && !to_build_plate {
                        continue;
                    }
                    if avoid_type.is_holefree() && radius >= hole_threshold {
                        continue;
                    }
                    let start_layer = {
                        let caches = self.caches.borrow();
                        caches.avoidance[avoid_type.idx()][target_model as usize]
                            .max_calculated_layer(radius)
                            .map_or(1, |m| (m + 1).max(1))
                    };
                    if start_layer > max_required_layer {
                        continue;
                    }
                    if target_model {
                        let _ = self.get_placeable_areas(radius, max_required_layer);
                    }
                    let latest = if start_layer == 1 {
                        (*self.get_collision_by_key(radius, 0)).clone()
                    } else {
                        self.caches.borrow().avoidance[avoid_type.idx()][target_model as usize]
                            .get(radius, start_layer - 1)
                            .map(|rc| (*rc).clone())
                            .unwrap_or_default()
                    };
                    tasks.push(AvoidanceTask {
                        avoid_type,
                        radius,
                        max_required_layer,
                        to_model: target_model,
                        start_layer,
                        collision_holefree: (avoid_type.is_slow() || avoid_type.is_holefree())
                            && radius < hole_threshold,
                        latest_avoidance: latest,
                        results: Vec::with_capacity(max_required_layer + 1 - start_layer),
                    });
                }
            }
        }
        if tasks.is_empty() {
            return;
        }

        let arc_tol_mm = (self.min_resolution_units as f64 / 10_000.0).max(0.0) as f32;
        let max_end_layer = tasks
            .iter()
            .map(|t| t.max_required_layer)
            .max()
            .unwrap_or(0);
        let min_start_layer = tasks.iter().map(|t| t.start_layer).min().unwrap_or(1);

        // Precompute substep schedules per `(task, layer_idx)` and advance layer-by-layer so
        // independent tasks on the same layer share one batched host offset + union + diff wave.
        for layer_idx in min_start_layer..=max_end_layer {
            let active_indices: Vec<usize> = (0..tasks.len())
                .filter(|&i| {
                    layer_idx >= tasks[i].start_layer && layer_idx <= tasks[i].max_required_layer
                })
                .collect();
            if active_indices.is_empty() {
                continue;
            }

            // Compute substep schedule per active task for this layer.
            struct StepSpec {
                move_steps: usize,
                move_step: f64,
                last_move_step: f64,
                layer_coll: Rc<Vec<ExPolygon>>,
            }
            let mut specs: Vec<Option<StepSpec>> = Vec::with_capacity(tasks.len());
            specs.resize_with(tasks.len(), || None);
            let mut max_steps_this_layer = 0usize;

            for &tid in &active_indices {
                let task = &tasks[tid];
                let mut move_step = (1.9 * task.radius.max(self.xy_min_distance_units) as f64)
                    .max(self.min_resolution_units as f64)
                    .max(1.0);
                let max_move = self.max_move_for_layer(layer_idx, task.avoid_type.is_slow()) as f64;
                let mut move_steps = if max_move <= 0.0 {
                    1
                } else {
                    (max_move / move_step).ceil().max(1.0) as usize
                };
                let mut last_move_step = max_move - ((move_steps - 1) as f64) * move_step;
                if last_move_step < AVOIDANCE_SUBSTEP_MIN_TAIL_UNITS && move_steps > 1 {
                    move_steps -= 1;
                    move_step = max_move / move_steps as f64;
                    last_move_step = move_step;
                }
                let layer_coll = if task.collision_holefree {
                    self.get_collision_holefree(task.radius, layer_idx)
                } else {
                    self.get_collision_by_key(task.radius, layer_idx)
                };
                max_steps_this_layer = max_steps_this_layer.max(move_steps);
                specs[tid] = Some(StepSpec {
                    move_steps,
                    move_step,
                    last_move_step,
                    layer_coll,
                });
            }

            for istep in 0..max_steps_this_layer {
                let mut off_slots: Vec<usize> = Vec::new();
                let mut off_reqs: Vec<OffsetRequest> = Vec::new();
                let mut union_slots: Vec<usize> = Vec::new();
                let mut union_jobs: Vec<(Vec<ExPolygon>, Vec<ExPolygon>)> = Vec::new();

                for &tid in &active_indices {
                    let Some(spec) = &specs[tid] else {
                        continue;
                    };
                    if istep >= spec.move_steps {
                        continue;
                    }
                    let step_units = if istep + 1 == spec.move_steps {
                        spec.last_move_step
                    } else {
                        spec.move_step
                    };
                    if tasks[tid].latest_avoidance.is_empty() || step_units <= 0.0 {
                        let shrunk = if step_units <= 0.0 {
                            tasks[tid].latest_avoidance.clone()
                        } else {
                            Vec::new()
                        };
                        if !spec.layer_coll.is_empty() || !shrunk.is_empty() {
                            union_slots.push(tid);
                            union_jobs.push(((*spec.layer_coll).clone(), shrunk));
                        }
                    } else {
                        off_slots.push(tid);
                        off_reqs.push(OffsetRequest {
                            polygons: std::mem::take(&mut tasks[tid].latest_avoidance),
                            delta_mm: -((step_units / 10_000.0) as f32),
                            join: OffsetJoinType::Round,
                            arc_tolerance_mm: arc_tol_mm,
                            miter_limit: None,
                        });
                    }
                }

                if !off_reqs.is_empty() {
                    let off_results = batch_offset_capped(&off_reqs);
                    for (tid, shrunk) in off_slots.into_iter().zip(off_results) {
                        let spec = specs[tid].as_ref().expect("active task has spec");
                        if shrunk.is_empty() && spec.layer_coll.is_empty() {
                            tasks[tid].latest_avoidance = Vec::new();
                        } else {
                            union_slots.push(tid);
                            union_jobs.push(((*spec.layer_coll).clone(), shrunk));
                        }
                    }
                }

                if !union_jobs.is_empty() {
                    let union_results = batch_exact_union(union_jobs);
                    for (tid, merged) in union_slots.into_iter().zip(union_results) {
                        tasks[tid].latest_avoidance = merged;
                    }
                }
            }

            // Apply `to_model` placeable subtraction in one batch for all to-model tasks on this layer.
            let mut diff_slots: Vec<usize> = Vec::new();
            let mut diff_reqs: Vec<ClipRequest> = Vec::new();
            for &tid in &active_indices {
                if tasks[tid].to_model && !tasks[tid].latest_avoidance.is_empty() {
                    let placeable = self.get_placeable_areas(tasks[tid].radius, layer_idx);
                    if !placeable.is_empty() {
                        diff_slots.push(tid);
                        diff_reqs.push(ClipRequest {
                            subject: std::mem::take(&mut tasks[tid].latest_avoidance),
                            clip: (*placeable).clone(),
                            op: ClipOperation::Difference,
                        });
                    }
                }
            }
            if !diff_reqs.is_empty() {
                let diff_results = batch_clip_capped(&diff_reqs);
                for (tid, diffed) in diff_slots.into_iter().zip(diff_results) {
                    tasks[tid].latest_avoidance = diffed;
                }
            }

            for &tid in &active_indices {
                tasks[tid].latest_avoidance = simplify_expolygons(
                    &tasks[tid].latest_avoidance,
                    self.min_resolution_units as f64,
                );
                let snapshot = tasks[tid].latest_avoidance.clone();
                tasks[tid].results.push(snapshot);
            }
        }

        let mut caches = self.caches.borrow_mut();
        for task in tasks {
            if !task.results.is_empty() {
                caches.avoidance[task.avoid_type.idx()][task.to_model as usize].insert_range(
                    task.radius,
                    task.start_layer,
                    task.results,
                );
            }
        }
    }

    /// Compute and cache inter-layer wall restrictions for `layer_idx >= 1`.
    fn calculate_wall_restrictions_batch(&self, keys: &[(i64, usize)]) {
        let num_layers = self.outlines.len();
        if num_layers <= 1 || keys.is_empty() {
            return;
        }
        let calc_min = self.current_min_xy_dist_delta_units > 0;
        let mut main_reqs: Vec<ClipRequest> = Vec::new();
        let mut main_slots: Vec<(usize, usize)> = Vec::new();
        let mut min_reqs: Vec<ClipRequest> = Vec::new();
        let mut min_slots: Vec<(usize, usize)> = Vec::new();

        let mut ranges: Vec<(i64, usize, Vec<Vec<ExPolygon>>, Vec<Vec<ExPolygon>>)> = Vec::new();

        for &(radius, raw_max) in keys {
            let max_layer = raw_max.min(num_layers - 1);
            let min_layer_bottom = {
                let caches = self.caches.borrow();
                caches
                    .wall_restrictions
                    .max_calculated_layer(radius)
                    .map_or(1, |m| (m + 1).max(1))
            };
            if min_layer_bottom > max_layer {
                continue;
            }
            let buf_len = max_layer + 1 - min_layer_bottom;
            let data = vec![Vec::new(); buf_len];
            let data_min = if calc_min {
                vec![Vec::new(); buf_len]
            } else {
                Vec::new()
            };
            let range_idx = ranges.len();
            for layer_idx in min_layer_bottom..=max_layer {
                let lower = self.get_collision_by_key(radius, layer_idx - 1);
                if lower.is_empty() {
                    continue;
                }
                let upper_full = self.get_collision(0, layer_idx, false);
                if !upper_full.is_empty() {
                    main_slots.push((range_idx, layer_idx - min_layer_bottom));
                    main_reqs.push(ClipRequest {
                        subject: (*upper_full).clone(),
                        clip: (*lower).clone(),
                        op: ClipOperation::Intersection,
                    });
                }
                if calc_min {
                    let upper_min = self.get_collision(0, layer_idx, true);
                    if !upper_min.is_empty() {
                        min_slots.push((range_idx, layer_idx - min_layer_bottom));
                        min_reqs.push(ClipRequest {
                            subject: (*upper_min).clone(),
                            clip: (*lower).clone(),
                            op: ClipOperation::Intersection,
                        });
                    }
                }
            }
            ranges.push((radius, min_layer_bottom, data, data_min));
        }

        if !main_reqs.is_empty() {
            let res = batch_clip_capped(&main_reqs);
            for ((range_idx, local_layer), inter) in main_slots.into_iter().zip(res) {
                ranges[range_idx].2[local_layer] =
                    simplify_expolygons(&inter, self.min_resolution_units as f64);
            }
        }
        if !min_reqs.is_empty() {
            let res = batch_clip_capped(&min_reqs);
            for ((range_idx, local_layer), inter) in min_slots.into_iter().zip(res) {
                ranges[range_idx].3[local_layer] =
                    simplify_expolygons(&inter, self.min_resolution_units as f64);
            }
        }

        let mut caches = self.caches.borrow_mut();
        for (radius, min_layer_bottom, data, data_min) in ranges {
            caches
                .wall_restrictions
                .insert_range(radius, min_layer_bottom, data);
            if calc_min {
                caches
                    .wall_restrictions_min
                    .insert_range(radius, min_layer_bottom, data_min);
            }
        }
    }
}

fn normalize_outlines_batched(layers: Vec<Vec<ExPolygon>>, min_res: i64) -> Vec<Vec<ExPolygon>> {
    let mut non_empty_slots: Vec<usize> = Vec::new();
    let mut union_jobs: Vec<(Vec<ExPolygon>, Vec<ExPolygon>)> = Vec::new();
    let mut out = vec![Vec::new(); layers.len()];
    for (idx, mut polys) in layers.into_iter().enumerate() {
        polys.retain(|p| p.contour.points.len() >= 3);
        if polys.is_empty() {
            continue;
        }
        let tail = polys.split_off(1);
        non_empty_slots.push(idx);
        union_jobs.push((polys, tail));
    }
    if !union_jobs.is_empty() {
        let unioned = batch_exact_union(union_jobs);
        for (slot, raw) in non_empty_slots.into_iter().zip(unioned) {
            out[slot] = simplify_expolygons(&raw, min_res as f64);
        }
    }
    out
}

fn compute_foreign_keepout_batched(
    foreign_territory: &[Vec<ExPolygon>],
    clearance_units: i64,
) -> Vec<Vec<ExPolygon>> {
    let mut out = vec![Vec::new(); foreign_territory.len()];
    if clearance_units <= 0 {
        for (idx, polys) in foreign_territory.iter().enumerate() {
            if !polys.is_empty() {
                out[idx] = union_polys(polys, &[]);
            }
        }
        return out;
    }
    let delta_mm = slicer_sdk::coords::units_to_mm(clearance_units);
    let mut slots: Vec<usize> = Vec::new();
    let mut reqs: Vec<OffsetRequest> = Vec::new();
    for (idx, polys) in foreign_territory.iter().enumerate() {
        if !polys.is_empty() {
            slots.push(idx);
            reqs.push(OffsetRequest {
                polygons: polys.clone(),
                delta_mm,
                join: OffsetJoinType::Miter,
                arc_tolerance_mm: 0.0,
                miter_limit: Some(3.0),
            });
        }
    }
    if !reqs.is_empty() {
        let inflated = batch_offset_capped(&reqs);
        for (slot, polys) in slots.into_iter().zip(inflated) {
            out[slot] = if polys.is_empty() {
                union_polys(&foreign_territory[slot], &[])
            } else {
                polys
            };
        }
    }
    out
}
