// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Support/TreeSupport3D.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Canonical `TreeSupport3D` initial overhang sampling, `InterfacePlacer`, and
//! tip influence-area seeding.

use std::collections::BTreeSet;
use std::f64::consts::PI;
use std::num::NonZeroUsize;

use slicer_core::polygon_ops::hatch_areas;
use slicer_ir::slice_ir::{ExPolygon, Point2, Polygon};
use slicer_sdk::coords::{mm_to_units, units_to_mm};

use super::settings::OrganicTreeSettings;
use super::volumes::{AvoidanceType, TreeModelVolumes};
use super::{
    diff_polys, diff_polys_clipped, dist_sq_i64, distance_f64, expolygons_area_units2,
    expolygons_bbox, intersect_polys, make_circle_polygon, offset_polys_miter, offset_polys_round,
    point_in_expolygons_units, remove_small_expolygons, simplify_expolygons,
    tiny_area_threshold_units2, union_polys,
};

/// Base influence circle radius before propagation (`0.01 mm = 100` PnP units).
pub const BASE_CIRCLE_RADIUS_UNITS: i64 = 100;

/// Polygonized vertex count reproducing `Polygon::make_circle(scaled(0.01), 25)` in OrcaSlicer.
pub const BASE_CIRCLE_SEGMENTS: usize = 45;

const SHORT_SEGMENT_EPS_UNITS: f64 = 100.0;
const MIN_SAMPLE_STEP_UNITS: f64 = 1_000.0;
const SAFE_UNION_FALLBACK_OFFSET_UNITS: i64 = 20;
const SAFE_OFFSET_ARC_TOL_UNITS: f64 = 100.0;
const SAFE_OFFSET_SIMPLIFY_TOL_UNITS: f64 = 150.0;
const FORBIDDEN_SAFETY_OFFSET_UNITS: i64 = 50;
const L2_INTERSECTION_EPS_UNITS2: f64 = -0.01;

/// Movement, radius-growth, and collision-tier settings used to propagate an element.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AreaIncreaseSettings {
    /// Avoidance fidelity tier (`Slow`, `FastSafe`, or `Fast`).
    pub avoid_type: AvoidanceType,
    /// Lateral expansion step allowance in PnP units.
    pub increase_speed: i64,
    /// Whether `effective_radius_height` increments by `1`.
    pub increase_radius: bool,
    /// False only on the emergency recovery fallback tier.
    pub no_error: bool,
    /// Whether reduced XY clearance (`xy_min_distance`) is used for this step.
    pub use_min_distance: bool,
    /// Whether the element offsets its influence area laterally on this layer.
    pub move_area: bool,
}

impl Default for AreaIncreaseSettings {
    fn default() -> Self {
        Self {
            avoid_type: AvoidanceType::Fast,
            increase_speed: 0,
            increase_radius: false,
            no_error: false,
            use_min_distance: false,
            move_area: false,
        }
    }
}

/// Pending downward roof-slice recovery carried by one element.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RoofRecovery {
    /// No recovery pending; no depth is retained.
    #[default]
    Inactive,
    /// `remaining_layers` tip layers still move pending slices into the placer;
    /// `roof_depth` is the interface depth passed to `InterfacePlacer::add_roof`.
    Pending {
        /// Tip layers still moving pending slices into the placer.
        remaining_layers: NonZeroUsize,
        /// Interface depth passed to `InterfacePlacer::add_roof`.
        roof_depth: usize,
    },
}

impl RoofRecovery {
    /// Arm a pending recovery; `0` pending layers maps to [`RoofRecovery::Inactive`].
    #[must_use]
    pub fn pending(pending_layers: usize, recovery_depth: usize) -> Self {
        match NonZeroUsize::new(pending_layers) {
            Some(remaining_layers) => Self::Pending {
                remaining_layers,
                roof_depth: recovery_depth,
            },
            None => Self::Inactive,
        }
    }

    /// One `propagate_down` step: the last pending layer retires the depth with it.
    #[must_use]
    pub fn tick(self) -> Self {
        match self {
            Self::Inactive => Self::Inactive,
            Self::Pending {
                remaining_layers,
                roof_depth,
            } => {
                if remaining_layers.get() == 1 {
                    Self::Inactive
                } else {
                    Self::Pending {
                        remaining_layers: NonZeroUsize::new(remaining_layers.get() - 1)
                            .expect("remaining_layers > 1"),
                        roof_depth: roof_depth + 1,
                    }
                }
            }
        }
    }

    /// The interface depth, present exactly while a recovery is pending.
    #[must_use]
    pub fn depth(self) -> Option<usize> {
        match self {
            Self::Inactive => None,
            Self::Pending { roof_depth, .. } => Some(roof_depth),
        }
    }

    /// Pending tip-layer count (`0` when inactive).
    #[must_use]
    pub fn remaining(self) -> usize {
        match self {
            Self::Inactive => 0,
            Self::Pending {
                remaining_layers, ..
            } => remaining_layers.get(),
        }
    }

    /// Merge two recoveries: max per component when both are pending, the armed
    /// one when only one is. A ticked-out (`Inactive`) element contributes no
    /// stale depth.
    #[must_use]
    pub fn merge_of(first: Self, second: Self) -> Self {
        match (first, second) {
            (
                Self::Pending {
                    remaining_layers: a_remaining,
                    roof_depth: a_depth,
                },
                Self::Pending {
                    remaining_layers: b_remaining,
                    roof_depth: b_depth,
                },
            ) => Self::Pending {
                remaining_layers: NonZeroUsize::new(a_remaining.get().max(b_remaining.get()))
                    .expect("both pending"),
                roof_depth: a_depth.max(b_depth),
            },
            (Self::Pending { .. }, Self::Inactive) => first,
            (Self::Inactive, Self::Pending { .. }) => second,
            (Self::Inactive, Self::Inactive) => Self::Inactive,
        }
    }
}

/// How this element's influence area grew on the layer it was created for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PropagationOutcome {
    /// Grew on a normal avoidance tier.
    #[default]
    Regular,
    /// Grew only through the emergency thickened-area fallback (`no_error == false`).
    Recovered,
    /// Every propagation tier failed; no element grows below this one.
    Lost,
}

impl PropagationOutcome {
    /// True when every propagation tier failed on this element.
    #[must_use]
    pub fn is_lost(self) -> bool {
        matches!(self, Self::Lost)
    }

    /// True when growth needed the emergency thickened-area fallback.
    #[must_use]
    pub fn is_recovered(self) -> bool {
        matches!(self, Self::Recovered)
    }
}

/// Bottom-up placement progress of one element inside `create_nodes_from_area`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlacementState {
    /// Not reached from the layer below; still eligible for placement.
    #[default]
    Unreached,
    /// Reached from the layer below by `set_points_on_areas`.
    Reached,
    /// Tombstoned for `remove_deleted_elements`; terminal for this sweep.
    Deleted,
}

impl PlacementState {
    /// True when this element is tombstoned for `remove_deleted_elements`.
    #[must_use]
    pub fn is_deleted(self) -> bool {
        matches!(self, Self::Deleted)
    }

    /// True when this element was reached from the layer below.
    #[must_use]
    pub fn is_reached(self) -> bool {
        matches!(self, Self::Reached)
    }

    /// Reset a `Reached` element to `Unreached`; a no-op on `Deleted`, so a
    /// per-layer reset cannot resurrect a tombstone.
    pub fn clear_reached(&mut self) {
        if *self == Self::Reached {
            *self = Self::Unreached;
        }
    }
}

/// Per-node state carried top-down during area propagation and bottom-up during node placement.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct SupportElementState {
    /// Layer index of the original overhang tip target.
    pub target_height: usize,
    /// XY coordinate of the original overhang tip target (PnP units).
    pub target_position: Point2,
    /// Suggested next XY center inside the element's influence area (PnP units).
    pub next_position: Point2,
    /// Layer index where this element resides.
    pub layer_idx: usize,
    /// Effective distance-to-top governing radius growth (frozen when radius growth stalls).
    pub effective_radius_height: usize,
    /// True layer distance below the tip (`0` at tip).
    pub distance_to_top: usize,
    /// Final resolved branch centerline XY on this layer (`None` until placed).
    pub result_on_layer: Option<Point2>,
    /// Accumulated extra radius absorbed when a buildplate branch merged with a model branch.
    pub increased_to_model_radius: i64,
    /// Fractional buildplate elephant-foot widening counter.
    pub elephant_foot_increases: f64,
    /// Element avoids moving laterally while `distance_to_top < dont_move_until`.
    pub dont_move_until: usize,
    /// Tier settings used to create this state from its parent.
    pub last_area_increase: AreaIncreaseSettings,
    /// Pending downward roof-slice recovery (`Inactive` when none).
    pub roof_recovery: RoofRecovery,
    /// True when the branch can reach the build plate.
    pub to_buildplate: bool,
    /// True when the branch may land gracefully on a flat buildplate or model area.
    pub to_model_gracious: bool,
    /// True when `xy_min_distance` remains permitted for this element.
    pub use_min_xy_dist: bool,
    /// True when this element or any ancestor above supports a top interface roof.
    pub supports_roof: bool,
    /// True when the branch can rely on hole-free avoidance without tunneling through narrow gaps.
    pub can_use_safe_radius: bool,
    /// True when ovalisation smoothing toward parent/child should be skipped.
    pub skip_ovalisation: bool,
    /// How this element's influence area grew on the layer it was created for.
    pub propagation: PropagationOutcome,
    /// Bottom-up placement progress inside `create_nodes_from_area`.
    pub placement: PlacementState,
}

impl SupportElementState {
    /// Canonical `SupportElementState::propagate_down`.
    #[must_use]
    pub fn propagate_down(&self) -> Self {
        let mut dst = self.clone();
        dst.distance_to_top += 1;
        dst.layer_idx = dst.layer_idx.saturating_sub(1);
        dst.roof_recovery = dst.roof_recovery.tick();
        dst.result_on_layer = None;
        dst.skip_ovalisation = false;
        dst
    }

    /// True while lateral movement is locked below an interface tip.
    #[must_use]
    pub fn locked(&self) -> bool {
        self.distance_to_top < self.dont_move_until
    }

    /// Canonical `support_element_radius(settings, state)` in PnP units.
    #[must_use]
    pub fn element_radius(&self, settings: &OrganicTreeSettings) -> i64 {
        settings.support_element_radius(
            self.effective_radius_height,
            self.distance_to_top,
            self.elephant_foot_increases,
        )
    }

    /// Canonical `support_element_collision_radius(settings, state)` in PnP units.
    #[must_use]
    pub fn collision_radius(&self, settings: &OrganicTreeSettings) -> i64 {
        settings.support_element_collision_radius(
            self.effective_radius_height,
            self.elephant_foot_increases,
        )
    }
}

/// One node in the per-layer tree support graph (`MoveBounds[layer_idx]`).
#[derive(Debug, Clone, Default)]
pub struct SupportElement {
    /// Propagated state of this node.
    pub state: SupportElementState,
    /// Indices of supported parent elements in `move_bounds[layer_idx + 1]`.
    pub parents: Vec<usize>,
    /// Feasible XY influence region on `state.layer_idx`.
    pub influence_area: Vec<ExPolygon>,
    /// Demand identifiers traced from the originating overhangs.
    pub demand_ids: Vec<String>,
}

/// Layered tree-node storage indexed by `[layer_idx][element_idx]`.
pub type MoveBounds = Vec<Vec<SupportElement>>;

/// Reachability classification for a sampled overhang point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineStatus {
    /// Unreachable on current layer.
    Invalid,
    /// Collides with avoidance; must fall back to non-gracious model landing.
    ToModel,
    /// Can reach a placeable model area without hole-free avoidance.
    ToModelGracious,
    /// Can reach a placeable model area using hole-free `FastSafe` avoidance.
    ToModelGraciousSafe,
    /// Can reach the build plate without hole-free avoidance.
    ToBp,
    /// Can reach the build plate using hole-free `FastSafe` avoidance.
    ToBpSafe,
}

type LineInformation = Vec<(Point2, LineStatus)>;
type LineInformations = Vec<LineInformation>;

/// Per-layer collector for organic top contacts and precomputed roof interfaces.
#[derive(Debug, Clone, Default)]
pub struct InterfacePlacer {
    /// Immediate top contact polygons per support layer (`dtt == 0`).
    pub top_contacts: Vec<Vec<ExPolygon>>,
    /// Standard top interface polygons per support layer (`1 <= dtt <= interface_threshold`).
    pub top_interfaces: Vec<Vec<ExPolygon>>,
    /// Base-material top interface polygons per support layer (`dtt > interface_threshold`).
    pub top_base_interfaces: Vec<Vec<ExPolygon>>,
    /// Configured `support_interface_top_layers` count.
    pub num_top_interface_layers: usize,
    /// Configured base-material top interface layers count.
    pub num_top_base_interface_layers: usize,
    /// True when `top_z_distance == 0`.
    pub zero_gap_interface_top: bool,
}

impl InterfacePlacer {
    /// Allocate an empty `InterfacePlacer` spanning `layer_count` support layers.
    #[must_use]
    pub fn new(
        layer_count: usize,
        num_top_interface_layers: usize,
        num_top_base_interface_layers: usize,
        zero_gap_interface_top: bool,
    ) -> Self {
        Self {
            top_contacts: vec![Vec::new(); layer_count],
            top_interfaces: vec![Vec::new(); layer_count],
            top_base_interfaces: vec![Vec::new(); layer_count],
            num_top_interface_layers,
            num_top_base_interface_layers: num_top_base_interface_layers
                .min(num_top_interface_layers),
            zero_gap_interface_top,
        }
    }

    /// Store a downward stack of roof layers starting at `insert_layer_idx`.
    pub fn add_roofs(&mut self, new_roofs: Vec<Vec<ExPolygon>>, insert_layer_idx: usize) {
        for (idx, polys) in new_roofs.into_iter().enumerate() {
            if !polys.is_empty() && insert_layer_idx >= idx {
                self.add_roof_unguarded(polys, insert_layer_idx - idx, idx);
            }
        }
    }

    /// Store a single roof or contact region at `insert_layer_idx` for depth `dtt_tip`.
    pub fn add_roof(&mut self, new_roof: Vec<ExPolygon>, insert_layer_idx: usize, dtt_tip: usize) {
        if !new_roof.is_empty() {
            self.add_roof_unguarded(new_roof, insert_layer_idx, dtt_tip);
        }
    }

    /// Store an overhang whose roof stack reached layer `0` (build plate).
    pub fn add_roof_build_plate(&mut self, overhang_areas: Vec<ExPolygon>, dtt_roof: usize) {
        if !overhang_areas.is_empty() {
            self.add_roof_unguarded(
                overhang_areas,
                0,
                dtt_roof.min(self.num_top_interface_layers),
            );
        }
    }

    fn add_roof_unguarded(
        &mut self,
        new_roofs: Vec<ExPolygon>,
        insert_layer_idx: usize,
        dtt_roof: usize,
    ) {
        if new_roofs.is_empty()
            || insert_layer_idx >= self.top_contacts.len()
            || dtt_roof > self.num_top_interface_layers
        {
            return;
        }
        let mut interface_threshold = self
            .num_top_interface_layers
            .saturating_sub(self.num_top_base_interface_layers);
        if interface_threshold > 0 && self.num_top_base_interface_layers > 0 {
            interface_threshold -= 1;
        }
        let bucket = if dtt_roof == 0 {
            &mut self.top_contacts[insert_layer_idx]
        } else if dtt_roof <= interface_threshold {
            &mut self.top_interfaces[insert_layer_idx]
        } else {
            &mut self.top_base_interfaces[insert_layer_idx]
        };
        bucket.extend(new_roofs);
    }
}

/// Wrapper around [`InterfacePlacer`] that converts sampled overhang points into
/// deduplicated initial [`SupportElement`]s and tip roof disks.
pub struct RichInterfacePlacer<'a> {
    placer: &'a mut InterfacePlacer,
    volumes: &'a TreeModelVolumes,
    settings: &'a OrganicTreeSettings,
    move_bounds: &'a mut MoveBounds,
    force_tip_to_roof: bool,
    min_xy_dist: bool,
    base_circle: Polygon,
    already_inserted: Vec<BTreeSet<(i64, i64)>>,
}

impl<'a> RichInterfacePlacer<'a> {
    /// Construct a `RichInterfacePlacer` bound to `volumes`, `settings`, `placer`, and `move_bounds`.
    pub fn new(
        placer: &'a mut InterfacePlacer,
        volumes: &'a TreeModelVolumes,
        settings: &'a OrganicTreeSettings,
        move_bounds: &'a mut MoveBounds,
        force_tip_to_roof: bool,
        num_support_layers: usize,
    ) -> Self {
        Self {
            placer,
            volumes,
            settings,
            move_bounds,
            force_tip_to_roof,
            min_xy_dist: settings.xy_distance > settings.xy_min_distance,
            base_circle: make_circle_polygon(
                Point2 { x: 0, y: 0 },
                BASE_CIRCLE_RADIUS_UNITS,
                BASE_CIRCLE_SEGMENTS,
            ),
            already_inserted: vec![BTreeSet::new(); num_support_layers],
        }
    }

    /// Canonical `RichInterfacePlacer::add_points_along_lines`: cascades points down through
    /// `roof_tip_layers` while still valid, seeding remaining invalid points immediately as tips.
    pub fn add_points_along_lines(
        &mut self,
        mut lines: LineInformations,
        insert_layer_idx: usize,
        roof_tip_layers: usize,
        supports_roof_layers: usize,
        dont_move_until: usize,
        demand_ids: &[String],
    ) {
        let mut dtt_roof_tip = 0usize;
        while dtt_roof_tip < roof_tip_layers && insert_layer_idx > dtt_roof_tip {
            let this_layer_idx = insert_layer_idx - dtt_roof_tip;
            let roof_recovery_depth = dtt_roof_tip + supports_roof_layers;
            let (kept, split_free) = split_lines(lines, |pt, status| {
                evaluate_point_for_next_layer(
                    self.volumes,
                    self.settings,
                    this_layer_idx,
                    pt,
                    status,
                )
            });
            lines = kept;
            for line in split_free {
                for (pt, status) in line {
                    self.add_point_as_influence_area(
                        pt,
                        status,
                        this_layer_idx,
                        roof_tip_layers - dtt_roof_tip,
                        roof_recovery_depth > 0,
                        roof_recovery_depth,
                        false,
                        demand_ids,
                    );
                }
            }
            let scale_factor = (self.settings.min_radius / BASE_CIRCLE_RADIUS_UNITS).max(1);
            let mut new_roofs: Vec<ExPolygon> = Vec::new();
            if self.settings.min_radius > 0 {
                for line in &lines {
                    for &(pt, _) in line {
                        let contour = Polygon {
                            points: self
                                .base_circle
                                .points
                                .iter()
                                .map(|p| Point2 {
                                    x: p.x * scale_factor + pt.x,
                                    y: p.y * scale_factor + pt.y,
                                })
                                .collect(),
                        };
                        new_roofs.push(ExPolygon {
                            contour,
                            holes: Vec::new(),
                        });
                    }
                }
            }
            self.placer
                .add_roof(new_roofs, this_layer_idx, roof_recovery_depth);
            dtt_roof_tip += 1;
        }

        let roof_recovery_depth = dtt_roof_tip + supports_roof_layers;
        let target_layer = insert_layer_idx.saturating_sub(dtt_roof_tip);
        let rem_dont_move = dont_move_until.saturating_sub(dtt_roof_tip);
        for line in lines {
            let disable_ovalisation = self.settings.min_radius
                < 3 * self.settings.support_line_width
                && roof_tip_layers == 0
                && dtt_roof_tip == 0
                && line.len() > 5;
            for (pt, status) in line {
                self.add_point_as_influence_area(
                    pt,
                    status,
                    target_layer,
                    rem_dont_move,
                    roof_recovery_depth > 0,
                    roof_recovery_depth,
                    disable_ovalisation,
                    demand_ids,
                );
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn add_point_as_influence_area(
        &mut self,
        pt: Point2,
        status: LineStatus,
        insert_layer: usize,
        dont_move_until: usize,
        roof: bool,
        roof_recovery_dtt: usize,
        skip_ovalisation: bool,
        demand_ids: &[String],
    ) {
        if insert_layer >= self.move_bounds.len() || insert_layer >= self.already_inserted.len() {
            return;
        }
        let to_bp = matches!(status, LineStatus::ToBp | LineStatus::ToBpSafe);
        let gracious = to_bp
            || matches!(
                status,
                LineStatus::ToModelGracious | LineStatus::ToModelGraciousSafe
            );
        let safe_radius = matches!(
            status,
            LineStatus::ToBpSafe | LineStatus::ToModelGraciousSafe
        );
        if !self.settings.support_rests_on_model && !to_bp {
            return;
        }
        let cell = (self.settings.min_radius / 10).max(1);
        let hash_pos = (pt.x / cell, pt.y / cell);
        if !self.already_inserted[insert_layer].insert(hash_pos) {
            return;
        }
        let circle = ExPolygon {
            contour: Polygon {
                points: self
                    .base_circle
                    .points
                    .iter()
                    .map(|p| Point2 {
                        x: p.x + pt.x,
                        y: p.y + pt.y,
                    })
                    .collect(),
            },
            holes: Vec::new(),
        };
        let mut state = SupportElementState {
            target_height: insert_layer,
            target_position: pt,
            next_position: pt,
            layer_idx: insert_layer,
            effective_radius_height: 0,
            distance_to_top: 0,
            result_on_layer: Some(pt),
            increased_to_model_radius: 0,
            elephant_foot_increases: 0.0,
            dont_move_until,
            to_buildplate: to_bp,
            to_model_gracious: gracious,
            use_min_xy_dist: self.min_xy_dist,
            supports_roof: roof,
            can_use_safe_radius: safe_radius,
            skip_ovalisation,
            ..SupportElementState::default()
        };
        if self.force_tip_to_roof {
            state.roof_recovery = RoofRecovery::pending(dont_move_until, roof_recovery_dtt);
        }
        self.move_bounds[insert_layer].push(SupportElement {
            state,
            parents: Vec::new(),
            influence_area: vec![circle],
            demand_ids: demand_ids.to_vec(),
        });
    }
}

/// Union `a` and `b`, falling back to tiny contour inflation when degenerate slivers vanish.
#[must_use]
pub(crate) fn safe_union(a: &[ExPolygon], b: &[ExPolygon]) -> Vec<ExPolygon> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    let res = union_polys(a, b);
    if !res.is_empty() {
        return res;
    }
    let widened_a = widen_rings_fallback(a);
    let widened_b = widen_rings_fallback(b);
    union_polys(&widened_a, &widened_b)
}

fn widen_rings_fallback(polys: &[ExPolygon]) -> Vec<ExPolygon> {
    let mut ring_polys = Vec::new();
    for ex in polys {
        if ex.contour.points.len() >= 3 {
            ring_polys.push(ExPolygon {
                contour: ex.contour.clone(),
                holes: Vec::new(),
            });
        }
        for hole in &ex.holes {
            if hole.points.len() >= 3 {
                ring_polys.push(ExPolygon {
                    contour: hole.clone(),
                    holes: Vec::new(),
                });
            }
        }
    }
    if ring_polys.is_empty() {
        Vec::new()
    } else {
        offset_polys_miter(&ring_polys, SAFE_UNION_FALLBACK_OFFSET_UNITS, 1.2)
    }
}

/// Canonical `safe_offset_inc`: iterative rounded expansion subtracted against `collision`
/// so influence areas cannot tunnel through walls.
#[must_use]
pub fn safe_offset_inc(
    me: &[ExPolygon],
    distance: i64,
    collision: &[ExPolygon],
    safe_step_size: i64,
    last_step_offset_without_check: i64,
    min_amount_offset: usize,
) -> Vec<ExPolygon> {
    let mut do_final_difference = last_step_offset_without_check == 0;
    let mut ret = safe_union(me, &[]);
    if ret.is_empty() {
        return ret;
    }

    let collision_trimmed = || -> Vec<ExPolygon> {
        let Some((bmin, bmax)) = expolygons_bbox(&ret) else {
            return Vec::new();
        };
        let pad = distance.max(0) + 1;
        let bbox = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: bmin.x - pad,
                        y: bmin.y - pad,
                    },
                    Point2 {
                        x: bmax.x + pad,
                        y: bmin.y - pad,
                    },
                    Point2 {
                        x: bmax.x + pad,
                        y: bmax.y + pad,
                    },
                    Point2 {
                        x: bmin.x - pad,
                        y: bmax.y + pad,
                    },
                ],
            },
            holes: Vec::new(),
        };
        intersect_polys(collision, &[bbox])
    };

    if distance <= 0 || safe_step_size <= 0 || last_step_offset_without_check < 0 {
        return if do_final_difference {
            let trimmed = collision_trimmed();
            diff_polys(&ret, &trimmed)
        } else {
            union_polys(&ret, &[])
        };
    }

    let mut step_size = safe_step_size;
    let mut steps = if distance > last_step_offset_without_check {
        ((distance - last_step_offset_without_check) / step_size) as usize
    } else {
        0
    };
    if distance - (steps as i64) * step_size > last_step_offset_without_check {
        if ((steps as i64) + 1) * step_size <= distance {
            steps += 1;
        } else {
            do_final_difference = true;
        }
    }
    let has_remainder = distance < last_step_offset_without_check || (distance % step_size) != 0;
    if steps + usize::from(has_remainder) < min_amount_offset && min_amount_offset > 1 {
        let div_step = (distance / min_amount_offset as i64).max(1);
        if div_step >= safe_step_size {
            step_size = safe_step_size;
            steps = min_amount_offset;
        } else {
            step_size = div_step;
            steps = (distance / step_size) as usize;
        }
    }

    let trimmed = if steps > 0 || do_final_difference {
        collision_trimmed()
    } else {
        Vec::new()
    };

    for i in 0..steps {
        let grown = offset_polys_round(&ret, step_size, SAFE_OFFSET_ARC_TOL_UNITS);
        ret = diff_polys(&grown, &trimmed);
        if i % 10 == 7 {
            ret = simplify_expolygons(&ret, SAFE_OFFSET_SIMPLIFY_TOL_UNITS);
        }
        if ret.is_empty() {
            return ret;
        }
    }

    let last_offset = distance - (steps as i64) * step_size;
    if last_offset > 1 {
        ret = offset_polys_round(&ret, last_offset, SAFE_OFFSET_ARC_TOL_UNITS);
    }
    ret = simplify_expolygons(&ret, SAFE_OFFSET_SIMPLIFY_TOL_UNITS);
    if do_final_difference && !trimmed.is_empty() {
        ret = diff_polys(&ret, &trimmed);
    }
    union_polys(&ret, &[])
}

/// Canonical `polyline_sample_next_point_at_distance` in PnP units.
#[must_use]
pub fn polyline_sample_next_point_at_distance(
    polyline: &[Point2],
    start_pt: Point2,
    start_idx: usize,
    dist: f64,
) -> Option<(Point2, usize)> {
    let dist2 = dist * dist;
    let eps2 = SHORT_SEGMENT_EPS_UNITS * SHORT_SEGMENT_EPS_UNITS;

    for i in (start_idx + 1)..polyline.len() {
        let p1 = polyline[i];
        let d_end_sq = dist_sq_i64(p1, start_pt);
        if d_end_sq < dist2.floor() {
            continue;
        }
        let p0 = polyline[i - 1];
        let vx = (p1.x - p0.x) as f64;
        let vy = (p1.y - p0.y) as f64;
        let l2v = vx * vx + vy * vy;
        if l2v < eps2 {
            let cx = p0.x + (p1.x - p0.x) / 2;
            let cy = p0.y + (p1.y - p0.y) / 2;
            let c = Point2 { x: cx, y: cy };
            if (distance_f64(start_pt, c) - dist).abs() < SHORT_SEGMENT_EPS_UNITS {
                return Some((c, i - 1));
            }
            continue;
        }
        let p0fx = (start_pt.x - p0.x) as f64;
        let p0fy = (start_pt.y - p0.y) as f64;
        let t = (p0fx * vx + p0fy * vy) / l2v;
        let foot_x = vx * t;
        let foot_y = vy * t;
        let xfx = p0fx - foot_x;
        let xfy = p0fy - foot_y;
        let l2_from_line = xfx * xfx + xfy * xfy;
        let mut l2_intersection = dist2 - l2_from_line;
        if l2_intersection > L2_INTERSECTION_EPS_UNITS2 {
            l2_intersection = l2_intersection.max(0.0);
            let rem_x = vx - foot_x;
            let rem_y = vy - foot_y;
            if rem_x * rem_x + rem_y * rem_y >= l2_intersection {
                let scale = (l2_intersection / l2v).sqrt();
                let dx = foot_x + vx * scale;
                let dy = foot_y + vy * scale;
                return Some((
                    Point2 {
                        x: p0.x + dx as i64,
                        y: p0.y + dy as i64,
                    },
                    i - 1,
                ));
            }
        }
    }
    None
}

fn polyline_length_units(pts: &[Point2]) -> f64 {
    pts.windows(2).map(|w| distance_f64(w[0], w[1])).sum()
}

fn clip_polyline_midpoint(pts: &[Point2]) -> Option<Point2> {
    if pts.is_empty() {
        return None;
    }
    if pts.len() == 1 {
        return Some(pts[0]);
    }
    let total = polyline_length_units(pts);
    let mut target = total * 0.5;
    for w in pts.windows(2) {
        let seg = distance_f64(w[0], w[1]);
        if target <= seg && seg > 0.0 {
            let frac = target / seg;
            return Some(Point2 {
                x: w[0].x + (((w[1].x - w[0].x) as f64) * frac) as i64,
                y: w[0].y + (((w[1].y - w[0].y) as f64) * frac) as i64,
            });
        }
        target -= seg;
    }
    pts.last().copied()
}

/// Canonical `ensure_maximum_distance_polyline`: sample points spaced <= `distance`
/// along open or closed polylines, shrinking step down by `0.9x` until `min_points` fit.
#[must_use]
pub fn ensure_maximum_distance_polyline(
    input: Vec<Vec<Point2>>,
    distance: f64,
    min_points: usize,
) -> Vec<Vec<Point2>> {
    let mut result = Vec::new();
    for mut part in input {
        if part.is_empty() {
            continue;
        }
        let len = polyline_length_units(&part);
        let mut current_distance = distance.max(MIN_SAMPLE_STEP_UNITS);
        if len < 2.0 * distance && min_points <= 1 {
            if let Some(mid) = clip_polyline_midpoint(&part) {
                result.push(vec![mid]);
            }
            continue;
        }

        let mut optimal_end_index = part.len() - 1;
        if part.len() > 2 && part[0] == part[part.len() - 1] {
            let ring_len = part.len() - 1;
            let mut best_sq = -1.0_f64;
            let mut best_start = 0usize;
            let mut best_end = 0usize;
            for idx in 0..ring_len {
                for inner in 0..ring_len {
                    let d2 = dist_sq_i64(part[idx], part[inner]);
                    if d2 > best_sq {
                        best_sq = d2;
                        best_start = idx;
                        best_end = inner;
                    }
                }
            }
            part[..ring_len].rotate_left(best_start);
            part[ring_len] = part[0];
            optimal_end_index = (part.len() + best_end - best_start - 1) % ring_len;
        }

        let mut line: Vec<Point2> = Vec::new();
        while line.len() < min_points && current_distance >= MIN_SAMPLE_STEP_UNITS {
            line.clear();
            let mut current_point = part[0];
            line.push(part[0]);
            if min_points > 1 || distance_f64(part[0], part[optimal_end_index]) > current_distance {
                line.push(part[optimal_end_index]);
            }
            let mut current_index = 0usize;
            let mut next_distance = current_distance;
            while let Some((next_pt, next_idx)) = polyline_sample_next_point_at_distance(
                &part,
                current_point,
                current_index,
                next_distance,
            ) {
                let min_dist = line
                    .iter()
                    .map(|&p| distance_f64(p, next_pt))
                    .fold(f64::INFINITY, f64::min);
                if min_dist >= current_distance {
                    line.push(next_pt);
                    current_point = next_pt;
                    current_index = next_idx;
                    next_distance = current_distance;
                } else if current_point == next_pt {
                    if next_distance > 2.0 * current_distance {
                        break;
                    }
                    next_distance += current_distance;
                } else {
                    next_distance = (current_distance - min_dist).max(MIN_SAMPLE_STEP_UNITS);
                    current_point = next_pt;
                    current_index = next_idx;
                }
            }
            current_distance *= 0.9;
        }
        if !line.is_empty() {
            result.push(line);
        }
    }
    result
}

/// Generate rectilinear support/roof infill polylines across `polys`.
#[must_use]
fn generate_support_infill_lines(
    polys: &[ExPolygon],
    settings: &OrganicTreeSettings,
    roof: bool,
    layer_idx: usize,
    infill_spacing_units: i64,
) -> Vec<Vec<Point2>> {
    if polys.is_empty() {
        return Vec::new();
    }
    let normalized = union_polys(polys, &[]);
    let spacing_units = if roof {
        settings.support_roof_line_distance
    } else {
        settings.support_line_width + infill_spacing_units
    };
    let spacing_mm = units_to_mm(spacing_units.max(mm_to_units(0.05))).max(0.05);
    let angle_deg = if roof {
        if (layer_idx & 1) != 0 {
            45.0
        } else {
            135.0
        }
    } else {
        0.0
    };
    hatch_areas(&normalized, spacing_mm, angle_deg)
        .into_iter()
        .map(|seg| vec![seg.start, seg.end])
        .collect()
}

/// Classify sampled overhang points against collision & avoidance volumes on `layer_idx`.
#[must_use]
pub fn convert_lines_to_internal(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    polylines: &[Vec<Point2>],
    layer_idx: usize,
) -> LineInformations {
    let min_xy_dist = settings.xy_distance > settings.xy_min_distance;
    let r0 = settings.get_radius(0, 0.0);
    let avo_bp_safe =
        volumes.get_avoidance(r0, layer_idx, AvoidanceType::FastSafe, false, min_xy_dist);
    let avo_bp_fast = volumes.get_avoidance(r0, layer_idx, AvoidanceType::Fast, false, min_xy_dist);
    let avo_tm_safe = if settings.support_rests_on_model {
        Some(volumes.get_avoidance(r0, layer_idx, AvoidanceType::FastSafe, true, min_xy_dist))
    } else {
        None
    };
    let avo_tm_fast = if settings.support_rests_on_model {
        Some(volumes.get_avoidance(r0, layer_idx, AvoidanceType::Fast, true, min_xy_dist))
    } else {
        None
    };
    let coll_tm = if settings.support_rests_on_model {
        Some(volumes.get_collision(r0, layer_idx, min_xy_dist))
    } else {
        None
    };

    let mut result = Vec::new();
    for line in polylines {
        let mut run = Vec::new();
        for &p in line {
            let status = if !point_in_expolygons_units(&avo_bp_safe, p) {
                Some(LineStatus::ToBpSafe)
            } else if !point_in_expolygons_units(&avo_bp_fast, p) {
                Some(LineStatus::ToBp)
            } else if let Some(tm_safe) = avo_tm_safe
                .as_ref()
                .filter(|v| !point_in_expolygons_units(v, p))
            {
                let _ = tm_safe;
                Some(LineStatus::ToModelGraciousSafe)
            } else if let Some(tm_fast) = avo_tm_fast
                .as_ref()
                .filter(|v| !point_in_expolygons_units(v, p))
            {
                let _ = tm_fast;
                Some(LineStatus::ToModelGracious)
            } else if coll_tm
                .as_ref()
                .is_some_and(|v| !point_in_expolygons_units(v, p))
            {
                Some(LineStatus::ToModel)
            } else {
                None
            };
            if let Some(st) = status {
                run.push((p, st));
            } else if !run.is_empty() {
                result.push(std::mem::take(&mut run));
            }
        }
        if !run.is_empty() {
            result.push(run);
        }
    }
    result
}

fn evaluate_point_for_next_layer(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    current_layer: usize,
    pt: Point2,
    status: LineStatus,
) -> bool {
    if current_layer == 0 {
        return false;
    }
    let next_layer = current_layer - 1;
    let min_xy_dist = settings.xy_distance > settings.xy_min_distance;
    let r0 = settings.get_radius(0, 0.0);

    let bp_type = if status == LineStatus::ToBpSafe {
        AvoidanceType::FastSafe
    } else {
        AvoidanceType::Fast
    };
    if !point_in_expolygons_units(
        &volumes.get_avoidance(r0, next_layer, bp_type, false, min_xy_dist),
        pt,
    ) {
        return true;
    }
    if settings.support_rests_on_model && !matches!(status, LineStatus::ToBp | LineStatus::ToBpSafe)
    {
        if matches!(
            status,
            LineStatus::ToModelGracious | LineStatus::ToModelGraciousSafe
        ) {
            let tm_type = if status == LineStatus::ToModelGraciousSafe {
                AvoidanceType::FastSafe
            } else {
                AvoidanceType::Fast
            };
            return !point_in_expolygons_units(
                &volumes.get_avoidance(r0, next_layer, tm_type, true, min_xy_dist),
                pt,
            );
        }
        return !point_in_expolygons_units(&volumes.get_collision(r0, next_layer, min_xy_dist), pt);
    }
    false
}

fn split_lines<F>(lines: LineInformations, pred: F) -> (LineInformations, LineInformations)
where
    F: Fn(Point2, LineStatus) -> bool,
{
    let mut keep = Vec::new();
    let mut set_free = Vec::new();
    for line in lines {
        let mut current_keep = true;
        let mut run = Vec::new();
        for (pt, status) in line {
            if pred(pt, status) != current_keep {
                if !run.is_empty() {
                    if current_keep {
                        keep.push(std::mem::take(&mut run));
                    } else {
                        set_free.push(std::mem::take(&mut run));
                    }
                }
                current_keep = !current_keep;
            }
            run.push((pt, status));
        }
        if !run.is_empty() {
            if current_keep {
                keep.push(run);
            } else {
                set_free.push(run);
            }
        }
    }
    (keep, set_free)
}

fn total_perimeter_units(polys: &[ExPolygon]) -> f64 {
    let ring_len = |pts: &[Point2]| -> f64 {
        if pts.len() < 2 {
            return 0.0;
        }
        let open: f64 = pts.windows(2).map(|w| distance_f64(w[0], w[1])).sum();
        open + distance_f64(pts[pts.len() - 1], pts[0])
    };
    polys
        .iter()
        .map(|ex| {
            ring_len(&ex.contour.points) + ex.holes.iter().map(|h| ring_len(&h.points)).sum::<f64>()
        })
        .sum()
}

fn closed_polylines_from_expolys(polys: &[ExPolygon]) -> Vec<Vec<Point2>> {
    let mut lines = Vec::new();
    for ex in polys {
        if ex.contour.points.len() >= 3 {
            let mut pts = ex.contour.points.clone();
            pts.push(pts[0]);
            lines.push(pts);
        }
        for h in &ex.holes {
            if h.points.len() >= 3 {
                let mut pts = h.points.clone();
                pts.push(pts[0]);
                lines.push(pts);
            }
        }
    }
    lines
}

/// Canonical `sample_overhang_area` for one roof or regular overhang region on `layer_idx`.
#[allow(clippy::too_many_arguments)]
pub fn sample_overhang_area(
    mut overhang_area: Vec<ExPolygon>,
    large_horizontal_roof: bool,
    layer_idx: usize,
    num_support_roof_layers: usize,
    connect_length: i64,
    demand_ids: &[String],
    rich_placer: &mut RichInterfacePlacer<'_>,
) {
    let settings = rich_placer.settings;
    let mesh_settings = &settings.settings;
    let volumes = rich_placer.volumes;
    let min_xy_dist = settings.xy_distance > settings.xy_min_distance;
    let r0 = settings.get_radius(0, 0.0);

    let mut overhang_lines: LineInformations = Vec::new();
    let mut dtt_roof = 0usize;

    if large_horizontal_roof && num_support_roof_layers > 0 {
        let mut added_roofs = vec![Vec::new(); num_support_roof_layers];
        let mut last_overhang = overhang_area.clone();

        while dtt_roof < num_support_roof_layers && layer_idx > dtt_roof {
            let next_layer = layer_idx - (dtt_roof + 1);
            let forbidden_raw = if settings.support_rests_on_model {
                volumes.get_collision(r0, next_layer, min_xy_dist)
            } else {
                volumes.get_avoidance(r0, next_layer, AvoidanceType::Fast, false, min_xy_dist)
            };
            let forbidden_next = offset_polys_miter(
                &union_polys(&forbidden_raw, &[]),
                FORBIDDEN_SAFETY_OFFSET_UNITS,
                1.2,
            );
            let overhang_area_next = diff_polys(&overhang_area, &forbidden_next);
            if expolygons_area_units2(&overhang_area_next) < mesh_settings.minimum_roof_area {
                if dtt_roof > 0 {
                    let dtt_before = dtt_roof - 1;
                    let lines_raw = generate_support_infill_lines(
                        &last_overhang,
                        settings,
                        true,
                        layer_idx - dtt_before,
                        mesh_settings.support_roof_line_distance,
                    );
                    let sampled =
                        ensure_maximum_distance_polyline(lines_raw, connect_length as f64, 1);
                    let internal = convert_lines_to_internal(
                        volumes,
                        settings,
                        &sampled,
                        layer_idx - dtt_before,
                    );
                    let (kept, _) = split_lines(internal, |pt, st| {
                        evaluate_point_for_next_layer(
                            volumes,
                            settings,
                            layer_idx - dtt_before,
                            pt,
                            st,
                        )
                    });
                    overhang_lines = kept;
                }
                break;
            }
            added_roofs[dtt_roof] = overhang_area.clone();
            last_overhang = overhang_area;
            overhang_area = overhang_area_next;
            dtt_roof += 1;
        }

        let layer_gen_dtt = dtt_roof.max(1) - 1;
        if overhang_lines.is_empty()
            && dtt_roof != 0
            && generate_support_infill_lines(
                &overhang_area,
                settings,
                true,
                layer_idx - layer_gen_dtt,
                mesh_settings.support_roof_line_distance,
            )
            .is_empty()
        {
            for idx in 0..dtt_roof {
                if generate_support_infill_lines(
                    &added_roofs[idx],
                    settings,
                    true,
                    layer_idx - idx,
                    mesh_settings.support_roof_line_distance,
                )
                .is_empty()
                {
                    dtt_roof = idx;
                    break;
                }
            }
        }
        added_roofs.truncate(dtt_roof);
        rich_placer.placer.add_roofs(added_roofs, layer_idx);
    }

    let layer_generation_dtt = dtt_roof.max(1) - 1;
    if overhang_lines.is_empty() {
        let supports_roof = dtt_roof > 0;
        let continuous_tips = !supports_roof && large_horizontal_roof;
        let infill_dist = if supports_roof {
            mesh_settings.support_roof_line_distance
        } else {
            mesh_settings.support_tree_branch_distance
        };
        let sample_dist = if continuous_tips {
            (settings.min_radius / 2).max(1) as f64
        } else {
            connect_length as f64
        };
        let raw_lines = generate_support_infill_lines(
            &overhang_area,
            settings,
            supports_roof,
            layer_idx.saturating_sub(layer_generation_dtt),
            infill_dist,
        );
        let mut polylines = ensure_maximum_distance_polyline(raw_lines, sample_dist, 1);
        let point_count: usize = polylines.iter().map(Vec::len).sum();
        let min_support_points = ((total_perimeter_units(&overhang_area)
            / connect_length.max(1) as f64) as usize)
            .clamp(1, 3);
        if point_count <= min_support_points {
            let erode_delta = -(((settings.support_line_width as f64 / 2.2) as i64).max(1));
            let reduced = offset_polys_miter(&overhang_area, erode_delta, 1.2);
            let outer_border = diff_polys(&overhang_area, &reduced);
            let use_reduced = !reduced.is_empty()
                && expolygons_area_units2(&offset_polys_miter(
                    &outer_border,
                    settings.support_line_width.max(connect_length),
                    1.2,
                )) < tiny_area_threshold_units2();
            let chosen = if use_reduced {
                &reduced
            } else {
                &overhang_area
            };
            let closed = closed_polylines_from_expolys(chosen);
            polylines =
                ensure_maximum_distance_polyline(closed, connect_length as f64, min_support_points);
        }
        overhang_lines = convert_lines_to_internal(
            volumes,
            settings,
            &polylines,
            layer_idx.saturating_sub(dtt_roof),
        );
    }

    if dtt_roof >= layer_idx && large_horizontal_roof {
        rich_placer
            .placer
            .add_roof_build_plate(overhang_area, dtt_roof);
    } else {
        let roof_enabled = num_support_roof_layers > 0;
        let roof_tip_layers = if rich_placer.force_tip_to_roof {
            num_support_roof_layers.saturating_sub(dtt_roof)
        } else {
            0
        };
        let dont_move_until = if roof_enabled {
            num_support_roof_layers.saturating_sub(dtt_roof)
        } else {
            0
        };
        rich_placer.add_points_along_lines(
            overhang_lines,
            layer_idx.saturating_sub(dtt_roof),
            roof_tip_layers,
            dtt_roof,
            dont_move_until,
            demand_ids,
        );
    }
}

/// Canonical `generate_initial_areas`: converts per-layer overhang regions into initial
/// roof stacks and sampled tip [`SupportElement`]s inside `move_bounds`.
pub fn generate_initial_areas(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    overhangs_per_layer: &[Vec<(ExPolygon, Vec<String>)>],
    raft_layers_count: usize,
    layer_count: usize,
    interface_placer: &mut InterfacePlacer,
    move_bounds: &mut MoveBounds,
) {
    if layer_count == 0 || overhangs_per_layer.is_empty() {
        return;
    }
    let mesh_settings = &settings.settings;
    let z_distance_delta = settings.z_distance_top_layers + 1;
    let min_xy_dist = settings.xy_distance > settings.xy_min_distance;

    let connect_length = ((settings.support_line_width as f64 * 100.0
        / mesh_settings.support_tree_top_rate.max(1.0))
        + (2.0 * settings.min_radius as f64 - settings.support_line_width as f64).max(0.0))
    .max(1.0) as i64;

    let circle_length_to_half_lw = if settings.min_radius < settings.support_line_width {
        (settings.min_radius / 2).max(1)
    } else {
        let r = settings.min_radius as f64;
        let inner = (r - settings.support_line_width as f64 * 0.5).max(0.0);
        ((r * r - inner * inner).max(0.0).sqrt() as i64).max(1)
    };

    let extra_outset = (settings.min_radius - settings.support_line_width / 2).max(0)
        + if min_xy_dist {
            settings.support_line_width / 2
        } else {
            0
        };

    let num_support_roof_layers = mesh_settings.support_roof_layers;
    let roof_enabled = num_support_roof_layers > 0;
    let force_tip_to_roof = roof_enabled
        && (interface_placer.zero_gap_interface_top
            || ((settings.min_radius as f64) * (settings.min_radius as f64) * PI
                > mesh_settings.minimum_roof_area));

    let first_support_layer =
        (raft_layers_count as isize - z_distance_delta as isize).max(1) as usize;
    let num_support_layers = ((layer_count as isize + raft_layers_count as isize
        - z_distance_delta as isize)
        .max(0) as usize)
        .min(move_bounds.len());

    let mut rich_placer = RichInterfacePlacer::new(
        interface_placer,
        volumes,
        settings,
        move_bounds,
        force_tip_to_roof,
        layer_count.max(num_support_layers),
    );

    let r0 = settings.get_radius(0, 0.0);
    for layer_idx in first_support_layer..num_support_layers {
        let overhang_idx = layer_idx + z_distance_delta;
        let Some(entries) = overhangs_per_layer.get(overhang_idx) else {
            continue;
        };
        if entries.is_empty() {
            continue;
        }
        let mut overhang_raw: Vec<ExPolygon> = Vec::with_capacity(entries.len());
        let mut layer_demands: Vec<String> = Vec::new();
        for (poly, ids) in entries {
            if poly.contour.points.len() >= 3 {
                overhang_raw.push(poly.clone());
                for id in ids {
                    if !layer_demands.contains(id) {
                        layer_demands.push(id.clone());
                    }
                }
            }
        }
        if overhang_raw.is_empty() {
            continue;
        }

        let forbidden_raw = if settings.support_rests_on_model {
            volumes.get_collision(r0, layer_idx, min_xy_dist)
        } else {
            volumes.get_avoidance(r0, layer_idx, AvoidanceType::Fast, false, min_xy_dist)
        };
        let relevant_forbidden = offset_polys_miter(
            &union_polys(&forbidden_raw, &[]),
            FORBIDDEN_SAFETY_OFFSET_UNITS,
            1.2,
        );

        let safe_step = (settings.min_radius as f64 * 1.75) as i64 + settings.xy_min_distance;
        let mut overhang_regular =
            safe_offset_inc(&overhang_raw, 0, &relevant_forbidden, safe_step, 0, 1);

        let grown_half_lw = offset_polys_miter(
            &union_polys(&overhang_regular, &[]),
            settings.support_line_width / 2,
            1.2,
        );
        let mut remaining_overhang = intersect_polys(
            &diff_polys(&overhang_raw, &grown_half_lw),
            &relevant_forbidden,
        );
        let mut extra_total_acc = 0i64;
        let coll_zero_min = volumes.get_collision(0, layer_idx, true);
        let offset_step = (settings.xy_min_distance + settings.support_line_width).max(1);
        while !remaining_overhang.is_empty()
            && extra_total_acc + (settings.support_line_width / 8).max(1) < extra_outset
        {
            let step_candidate =
                if extra_total_acc + 2 * settings.support_line_width > settings.min_radius {
                    (settings.support_line_width / 8).max(1)
                } else {
                    circle_length_to_half_lw
                };
            let current_step = step_candidate.min(extra_outset - extra_total_acc);
            extra_total_acc += current_step;

            let cover = safe_offset_inc(
                &overhang_regular,
                (1.5 * extra_total_acc as f64) as i64,
                &coll_zero_min,
                offset_step,
                0,
                1,
            );
            remaining_overhang = diff_polys(&remaining_overhang, &cover);
            let added = diff_polys_clipped(
                &safe_offset_inc(
                    &remaining_overhang,
                    extra_total_acc,
                    &coll_zero_min,
                    offset_step,
                    0,
                    1,
                ),
                &relevant_forbidden,
            );
            overhang_regular = union_polys(&overhang_regular, &added);
        }

        if roof_enabled {
            let roof_step = 2 * settings.min_radius + settings.xy_min_distance;
            let mut overhang_roofs =
                safe_offset_inc(&overhang_raw, 0, &relevant_forbidden, roof_step, 0, 1);
            if mesh_settings.minimum_support_area > 0.0 {
                remove_small_expolygons(&mut overhang_roofs, mesh_settings.minimum_roof_area);
            }
            if !overhang_roofs.is_empty() {
                let roof_clip = offset_polys_miter(&overhang_roofs, 1, 1.2);
                overhang_regular = diff_polys(&overhang_regular, &roof_clip);
                for roof_part in union_polys(&overhang_roofs, &[]) {
                    sample_overhang_area(
                        vec![roof_part],
                        true,
                        layer_idx,
                        num_support_roof_layers,
                        connect_length,
                        &layer_demands,
                        &mut rich_placer,
                    );
                }
            }
        }

        if mesh_settings.minimum_support_area > 0.0 {
            remove_small_expolygons(&mut overhang_regular, mesh_settings.minimum_support_area);
        }
        for support_part in union_polys(&overhang_regular, &[]) {
            sample_overhang_area(
                vec![support_part],
                false,
                layer_idx,
                num_support_roof_layers,
                connect_length,
                &layer_demands,
                &mut rich_placer,
            );
        }
    }
}
