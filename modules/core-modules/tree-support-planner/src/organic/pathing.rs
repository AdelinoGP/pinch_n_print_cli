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

//! Canonical `TreeSupport3D` top-down influence-area propagation, deterministic
//! spatial-bucket branch merging, and bottom-up centerline node placement.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use slicer_ir::slice_ir::{ExPolygon, Point2};

use super::initial_areas::{
    safe_offset_inc, safe_union, AreaIncreaseSettings, MoveBounds, PlacementState,
    PropagationOutcome, RoofRecovery, SupportElement, SupportElementState,
};
use super::settings::OrganicTreeSettings;
use super::volumes::{AvoidanceType, TreeModelVolumes};
use super::{
    diff_polys_clipped, dist_sq_i64, expolygons_area_units2, expolygons_bbox, intersect_polys,
    offset_polys_miter, point_in_expolygons_units, round_up_divide_usize,
    tiny_area_threshold_units2, union_polys,
};

const SAFE_MOVEMENT_FLOOR_UNITS: i64 = 1_000;
const ERROR_THICKEN_UNITS: i64 = 50;
const MERGE_OVERLAP_EROSION_UNITS: i64 = -250;
const EXTRA_SPEED_INITIAL_UNITS: i64 = 1;
const MERGE_STEP_MARGIN_UNITS: i64 = 1;
const MERGE_LEAF_BUCKET_SIZE: usize = 4;
const BISECTOR_SCALE_UNITS: f64 = 100_000.0;

/// Per-run diagnostics accumulated during [`create_layer_pathing`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PathingStats {
    /// Count of branches dropped on each `layer_idx` due to `max_branches_per_layer`.
    pub dropped_by_layer: BTreeMap<usize, usize>,
}

/// Move `from` to the nearest boundary point across `polys` (optionally offset inward by `distance`).
/// Returns `Some(ring_owner_idx)` if updated within `max_dist2`, or `None`.
pub fn move_inside(
    polys: &[ExPolygon],
    from: &mut Point2,
    distance: i64,
    max_dist2: f64,
) -> Option<usize> {
    let p = *from;
    let mut ret = p;
    let mut best_dist2 = f64::INFINITY;
    let mut best_poly: Option<usize> = None;
    let mut already_inside_side = false;

    for (poly_idx, ex) in polys.iter().enumerate() {
        for ring in std::iter::once(&ex.contour).chain(ex.holes.iter()) {
            let pts = &ring.points;
            let n = pts.len();
            if n < 2 {
                continue;
            }
            let mut p0 = pts[n - 2];
            let mut p1 = pts[n - 1];
            let d01x = (p1.x - p0.x) as i128;
            let d01y = (p1.y - p0.y) as i128;
            let d0px = (p.x - p0.x) as i128;
            let d0py = (p.y - p0.y) as i128;
            let mut projected_beyond_prev = d01x * d0px + d01y * d0py >= d01x * d01x + d01y * d01y;

            for &p2 in pts {
                let abx = (p2.x - p1.x) as i128;
                let aby = (p2.y - p1.y) as i128;
                let apx = (p.x - p1.x) as i128;
                let apy = (p.y - p1.y) as i128;
                let ab_len2 = abx * abx + aby * aby;
                if ab_len2 <= 0 {
                    p1 = p2;
                    continue;
                }
                let dot_prod = abx * apx + aby * apy;
                if dot_prod <= 0 {
                    if projected_beyond_prev {
                        projected_beyond_prev = false;
                        let d2 = dist_sq_i64(p1, p);
                        if d2 < best_dist2 {
                            best_dist2 = d2;
                            best_poly = Some(poly_idx);
                            if distance == 0 {
                                ret = p1;
                            } else {
                                let ab_norm = (ab_len2 as f64).sqrt();
                                let in_dx = (p1.x - p0.x) as f64;
                                let in_dy = (p1.y - p0.y) as f64;
                                let in_norm = (in_dx * in_dx + in_dy * in_dy).sqrt().max(1.0);
                                let sum_x = (abx as f64) * (BISECTOR_SCALE_UNITS / ab_norm)
                                    + in_dx * (BISECTOR_SCALE_UNITS / in_norm);
                                let sum_y = (aby as f64) * (BISECTOR_SCALE_UNITS / ab_norm)
                                    + in_dy * (BISECTOR_SCALE_UNITS / in_norm);
                                // Perpendicular `(-sum_y, sum_x)` points inward for CCW contours.
                                let inw_x = -sum_y;
                                let inw_y = sum_x;
                                let inw_norm = (inw_x * inw_x + inw_y * inw_y).sqrt().max(1.0);
                                let step = distance as f64 / inw_norm;
                                ret = Point2 {
                                    x: p1.x + (inw_x * step) as i64,
                                    y: p1.y + (inw_y * step) as i64,
                                };
                                already_inside_side = (inw_x * ((p.x - p1.x) as f64)
                                    + inw_y * ((p.y - p1.y) as f64))
                                    * (distance as f64)
                                    >= 0.0;
                            }
                        }
                    } else {
                        projected_beyond_prev = false;
                    }
                } else if dot_prod >= ab_len2 {
                    projected_beyond_prev = true;
                } else {
                    projected_beyond_prev = false;
                    let t = dot_prod as f64 / ab_len2 as f64;
                    let x = Point2 {
                        x: p1.x + ((abx as f64) * t) as i64,
                        y: p1.y + ((aby as f64) * t) as i64,
                    };
                    let d2 = dist_sq_i64(p, x);
                    if d2 < best_dist2 {
                        best_dist2 = d2;
                        best_poly = Some(poly_idx);
                        if distance == 0 {
                            ret = x;
                        } else {
                            let ab_norm = (ab_len2 as f64).sqrt();
                            let inw_x = -(aby as f64) * (distance as f64 / ab_norm);
                            let inw_y = (abx as f64) * (distance as f64 / ab_norm);
                            ret = Point2 {
                                x: x.x + inw_x as i64,
                                y: x.y + inw_y as i64,
                            };
                            already_inside_side =
                                inw_x * ((p.x - x.x) as f64) + inw_y * ((p.y - x.y) as f64) >= 0.0;
                        }
                    }
                }
                p0 = p1;
                p1 = p2;
            }
        }
    }

    if already_inside_side {
        let dist2_limit = (distance as f64) * (distance as f64);
        if best_dist2 < dist2_limit {
            *from = ret;
        }
        best_poly
    } else if best_dist2 < max_dist2 {
        *from = ret;
        best_poly
    } else {
        None
    }
}

/// Canonical `move_inside_if_outside`: moves `from` onto boundary of `polys` only if outside.
#[must_use]
pub fn move_inside_if_outside(polys: &[ExPolygon], mut from: Point2) -> Point2 {
    if !point_in_expolygons_units(polys, from) {
        let _ = move_inside(polys, &mut from, 0, f64::INFINITY);
    }
    from
}

#[derive(Debug, Clone, Default)]
struct SupportElementMerging {
    state: SupportElementState,
    parents: Vec<usize>,
    influence_areas: Vec<ExPolygon>,
    to_bp_areas: Vec<ExPolygon>,
    to_model_areas: Vec<ExPolygon>,
    demand_ids: Vec<String>,
    bbox: Option<(Point2, Point2)>,
}

impl SupportElementMerging {
    fn set_bbox(&mut self, raw_bbox: Option<(Point2, Point2)>) {
        self.bbox = raw_bbox.map(|(min, max)| {
            (
                Point2 {
                    x: min.x - 1,
                    y: min.y - 1,
                },
                Point2 {
                    x: max.x + 1,
                    y: max.y + 1,
                },
            )
        });
    }

    fn centroid(&self) -> Point2 {
        match self.bbox {
            Some((min, max)) => Point2 {
                x: (min.x + max.x) / 2,
                y: (min.y + max.y) / 2,
            },
            None => self.state.target_position,
        }
    }
}

fn union_bbox(
    a: Option<(Point2, Point2)>,
    b: Option<(Point2, Point2)>,
) -> Option<(Point2, Point2)> {
    match (a, b) {
        (Some((amin, amax)), Some((bmin, bmax))) => Some((
            Point2 {
                x: amin.x.min(bmin.x),
                y: amin.y.min(bmin.y),
            },
            Point2 {
                x: amax.x.max(bmax.x),
                y: amax.y.max(bmax.y),
            },
        )),
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn bboxes_intersect_with_pad(
    a: Option<(Point2, Point2)>,
    b: Option<(Point2, Point2)>,
    pad: i64,
) -> bool {
    let (Some((amin, amax)), Some((bmin, bmax))) = (a, b) else {
        return false;
    };
    amax.x + pad >= bmin.x
        && amin.x - pad <= bmax.x
        && amax.y + pad >= bmin.y
        && amin.y - pad <= bmax.y
}

fn merge_demand_ids(dst: &mut Vec<String>, src: &[String]) {
    for id in src {
        if !dst.contains(id) {
            dst.push(id.clone());
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn increase_single_area(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    area_settings: AreaIncreaseSettings,
    layer_idx: usize,
    parent: &SupportElement,
    relevant_offset: &[ExPolygon],
    to_bp_data: &mut Vec<ExPolygon>,
    to_model_data: &mut Vec<ExPolygon>,
    increased: &mut Vec<ExPolygon>,
    overspeed: i64,
    mergelayer: bool,
) -> Option<SupportElementState> {
    let mut current_elem = parent.state.propagate_down();
    if area_settings.increase_radius {
        current_elem.effective_radius_height += 1;
    }
    let mut radius = current_elem.collision_radius(settings);
    let tiny = tiny_area_threshold_units2();

    *increased = if area_settings.move_area {
        let mut cur = relevant_offset.to_vec();
        if overspeed > 0 {
            let mut safe_movement_distance = if current_elem.use_min_xy_dist {
                settings.xy_min_distance
            } else {
                settings.xy_distance
            } + if settings
                .z_distance_top_layers
                .min(settings.z_distance_bottom_layers)
                > 0
            {
                settings.min_feature_size
            } else {
                0
            };
            if safe_movement_distance <= 0 {
                safe_movement_distance = SAFE_MOVEMENT_FLOOR_UNITS;
            }
            let parent_col_r = parent.state.collision_radius(settings);
            let wall =
                volumes.get_wall_restriction(parent_col_r, layer_idx, parent.state.use_min_xy_dist);
            cur = safe_offset_inc(
                &cur,
                overspeed,
                &wall,
                safe_movement_distance,
                safe_movement_distance + radius,
                1,
            );
        }
        cur
    } else {
        parent.influence_area.clone()
    };

    if mergelayer || current_elem.to_buildplate {
        let avo = volumes.get_avoidance(
            radius,
            layer_idx - 1,
            area_settings.avoid_type,
            false,
            area_settings.use_min_distance,
        );
        *to_bp_data = safe_union(&diff_polys_clipped(increased, &avo), &[]);
        if !current_elem.to_buildplate && expolygons_area_units2(to_bp_data) > tiny {
            current_elem.to_buildplate = true;
        }
    }

    if settings.support_rests_on_model {
        if mergelayer || current_elem.to_model_gracious {
            let avo = volumes.get_avoidance(
                radius,
                layer_idx - 1,
                area_settings.avoid_type,
                true,
                area_settings.use_min_distance,
            );
            *to_model_data = safe_union(&diff_polys_clipped(increased, &avo), &[]);
        }
        if !current_elem.to_model_gracious {
            if mergelayer && expolygons_area_units2(to_model_data) >= tiny {
                current_elem.to_model_gracious = true;
            } else {
                let col =
                    volumes.get_collision(radius, layer_idx - 1, area_settings.use_min_distance);
                *to_model_data = safe_union(&diff_polys_clipped(increased, &col), &[]);
            }
        }
    }

    let check_area = |el: &SupportElementState, bp: &[ExPolygon], tm: &[ExPolygon]| -> f64 {
        if el.to_buildplate {
            expolygons_area_units2(bp)
        } else {
            expolygons_area_units2(tm)
        }
    };

    if area_settings.increase_radius && check_area(&current_elem, to_bp_data, to_model_data) > tiny
    {
        let valid_with_radius = |elem_ref: &SupportElementState, cur_r: i64, next_r: i64| -> bool {
            if volumes.ceil_radius(next_r, area_settings.use_min_distance)
                <= volumes.ceil_radius(cur_r, area_settings.use_min_distance)
            {
                return true;
            }
            let obs = if elem_ref.to_buildplate {
                volumes.get_avoidance(
                    next_r,
                    layer_idx - 1,
                    area_settings.avoid_type,
                    false,
                    area_settings.use_min_distance,
                )
            } else if elem_ref.to_model_gracious {
                volumes.get_avoidance(
                    next_r,
                    layer_idx - 1,
                    area_settings.avoid_type,
                    true,
                    area_settings.use_min_distance,
                )
            } else {
                volumes.get_collision(next_r, layer_idx - 1, area_settings.use_min_distance)
            };
            expolygons_area_units2(&diff_polys_clipped(increased, &obs)) > tiny
        };

        let ceil_radius_before = volumes.ceil_radius(radius, area_settings.use_min_distance);
        let real_r = current_elem.element_radius(settings);
        if radius < settings.increase_radius_until_radius && radius < real_r {
            let target_radius = real_r.min(settings.increase_radius_until_radius);
            let mut cur_ceil = volumes.get_radius_next_ceil(radius, area_settings.use_min_distance);
            while cur_ceil < target_radius {
                let probe =
                    volumes.get_radius_next_ceil(cur_ceil + 1, area_settings.use_min_distance);
                if probe <= cur_ceil || !valid_with_radius(&current_elem, radius, probe) {
                    break;
                }
                cur_ceil = probe;
            }
            let mut eff = current_elem.effective_radius_height;
            while eff + 1 < current_elem.distance_to_top {
                let next_r = settings.get_radius(eff + 1, current_elem.elephant_foot_increases);
                if next_r <= cur_ceil && next_r <= real_r {
                    eff += 1;
                } else {
                    break;
                }
            }
            current_elem.effective_radius_height = eff;
            radius = current_elem.collision_radius(settings);
        }

        let foot_delta =
            settings.bp_radius_increase_per_layer - settings.branch_radius_increase_per_layer;
        if foot_delta > 0.0 && current_elem.to_buildplate {
            let real_r_now = current_elem.element_radius(settings);
            let rec_min = settings.recommended_min_radius((layer_idx - 1) as i32);
            let planned_foot_increase = (((rec_min - real_r_now) as f64) / foot_delta).min(1.0);
            if planned_foot_increase > 0.0
                && real_r_now >= settings.branch_radius
                && real_r_now >= settings.increase_radius_until_radius
            {
                let test_r = settings.get_radius(
                    current_elem.effective_radius_height,
                    current_elem.elephant_foot_increases + planned_foot_increase,
                );
                if valid_with_radius(&current_elem, radius, test_r) {
                    current_elem.elephant_foot_increases += planned_foot_increase;
                    radius = current_elem.collision_radius(settings);
                }
            }
        }

        if ceil_radius_before != volumes.ceil_radius(radius, area_settings.use_min_distance) {
            if current_elem.to_buildplate {
                let avo = volumes.get_avoidance(
                    radius,
                    layer_idx - 1,
                    area_settings.avoid_type,
                    false,
                    area_settings.use_min_distance,
                );
                *to_bp_data = safe_union(&diff_polys_clipped(increased, &avo), &[]);
            }
            if settings.support_rests_on_model && (!current_elem.to_buildplate || mergelayer) {
                let obs = if current_elem.to_model_gracious {
                    volumes.get_avoidance(
                        radius,
                        layer_idx - 1,
                        area_settings.avoid_type,
                        true,
                        area_settings.use_min_distance,
                    )
                } else {
                    volumes.get_collision(radius, layer_idx - 1, area_settings.use_min_distance)
                };
                *to_model_data = safe_union(&diff_polys_clipped(increased, &obs), &[]);
            }
        }
    }

    (check_area(&current_elem, to_bp_data, to_model_data) > tiny).then_some(current_elem)
}

fn push_unique_setting(
    order: &mut Vec<AreaIncreaseSettings>,
    setting: AreaIncreaseSettings,
    back: bool,
) {
    if !order.contains(&setting) {
        if back {
            order.push(setting);
        } else {
            order.insert(0, setting);
        }
    }
}

fn increase_areas_one_layer(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    merging_areas: &mut [SupportElementMerging],
    layer_idx: usize,
    layer_elements: &mut [SupportElement],
    mergelayer: bool,
) {
    let tiny = tiny_area_threshold_units2();
    let max_move = volumes.max_move_for_layer(layer_idx, false);
    let max_move_slow = volumes.max_move_for_layer(layer_idx, true);

    for merging in merging_areas.iter_mut() {
        let parent_idx = merging.parents[0];
        let parent = layer_elements[parent_idx].clone();
        let mut elem = parent.state.propagate_down();
        let mut radius = elem.collision_radius(settings);
        let wall_restriction =
            volumes.get_wall_restriction(radius, layer_idx, parent.state.use_min_xy_dist);

        let mut extra_speed = EXTRA_SPEED_INITIAL_UNITS;
        let mut extra_slow_speed = 0i64;
        let ceiled_parent_radius = volumes.ceil_radius(radius, parent.state.use_min_xy_dist);
        let projected_radius_increased = settings.get_radius(
            parent.state.effective_radius_height + 1,
            parent.state.elephant_foot_increases,
        );
        let projected_radius_delta = (projected_radius_increased - radius).max(0);

        let mut safe_movement_distance = if elem.use_min_xy_dist {
            settings.xy_min_distance
        } else {
            settings.xy_distance
        } + if settings
            .z_distance_top_layers
            .min(settings.z_distance_bottom_layers)
            > 0
        {
            settings.min_feature_size
        } else {
            0
        };
        if safe_movement_distance <= 0 {
            safe_movement_distance = SAFE_MOVEMENT_FLOOR_UNITS;
        }

        if ceiled_parent_radius
            == volumes.ceil_radius(projected_radius_increased, parent.state.use_min_xy_dist)
            || projected_radius_increased < settings.increase_radius_until_radius
        {
            extra_speed += projected_radius_delta;
        } else {
            let cap = (max_move + extra_speed) - (max_move_slow + extra_slow_speed);
            extra_slow_speed += projected_radius_delta.min(cap).max(0);
        }

        if settings.layer_start_bp_radius > layer_idx as i32
            && settings.recommended_min_radius((layer_idx - 1) as i32)
                < settings.get_radius(
                    elem.effective_radius_height + 1,
                    elem.elephant_foot_increases,
                )
        {
            let next_foot_r = settings.get_radius(
                parent.state.effective_radius_height + 1,
                parent.state.elephant_foot_increases + 1.0,
            );
            if ceiled_parent_radius
                == volumes.ceil_radius(next_foot_r, parent.state.use_min_xy_dist)
            {
                extra_speed += settings.bp_radius_increase_per_layer as i64;
            } else {
                let cap = max_move - (max_move_slow + extra_slow_speed);
                extra_slow_speed += (settings.bp_radius_increase_per_layer as i64)
                    .min(cap)
                    .max(0);
            }
        }

        let fast_speed = (max_move + extra_speed).max(0);
        let slow_speed = (max_move_slow + extra_speed + extra_slow_speed).max(0);

        let mut order: Vec<AreaIncreaseSettings> = Vec::new();
        let parent_moved_slow = elem.last_area_increase.increase_speed < max_move;
        let avoidance_speed_mismatch =
            parent_moved_slow && elem.last_area_increase.avoid_type != AvoidanceType::Slow;
        if elem.last_area_increase.move_area
            && elem.last_area_increase.no_error
            && elem.can_use_safe_radius
            && !mergelayer
            && !avoidance_speed_mismatch
            && (elem.distance_to_top >= settings.tip_layers || parent_moved_slow)
        {
            let spd = if parent_moved_slow {
                slow_speed
            } else {
                fast_speed
            };
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: elem.last_area_increase.avoid_type,
                    increase_speed: spd,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: elem.last_area_increase.avoid_type,
                    increase_speed: spd,
                    increase_radius: false,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
        }

        if !elem.can_use_safe_radius {
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Slow,
                    increase_speed: slow_speed,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: false,
                },
                true,
            );
            if elem.distance_to_top < round_up_divide_usize(settings.tip_layers as i64, 2) {
                push_unique_setting(
                    &mut order,
                    AreaIncreaseSettings {
                        avoid_type: AvoidanceType::Fast,
                        increase_speed: slow_speed,
                        increase_radius: true,
                        no_error: true,
                        use_min_distance: false,
                        move_area: false,
                    },
                    true,
                );
            }
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::FastSafe,
                    increase_speed: fast_speed,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: false,
                },
                true,
            );
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::FastSafe,
                    increase_speed: fast_speed,
                    increase_radius: false,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Fast,
                    increase_speed: fast_speed,
                    increase_radius: false,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
        } else {
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Slow,
                    increase_speed: slow_speed,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Slow,
                    increase_speed: slow_speed,
                    increase_radius: false,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
            if elem.distance_to_top < settings.tip_layers {
                push_unique_setting(
                    &mut order,
                    AreaIncreaseSettings {
                        avoid_type: AvoidanceType::FastSafe,
                        increase_speed: slow_speed,
                        increase_radius: true,
                        no_error: true,
                        use_min_distance: false,
                        move_area: true,
                    },
                    true,
                );
            }
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::FastSafe,
                    increase_speed: fast_speed,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::FastSafe,
                    increase_speed: fast_speed,
                    increase_radius: false,
                    no_error: true,
                    use_min_distance: false,
                    move_area: true,
                },
                true,
            );
        }

        if elem.use_min_xy_dist {
            let base_order = order;
            order = Vec::with_capacity(base_order.len() * 2);
            for mut s in base_order {
                s.use_min_distance = false;
                push_unique_setting(&mut order, s, true);
                s.use_min_distance = true;
                push_unique_setting(&mut order, s, true);
            }
        }

        let placeable_at_parent = volumes.get_placeable_areas(radius, layer_idx);
        let gracious_empty_on_parent = elem.to_model_gracious
            && intersect_polys(&parent.influence_area, &placeable_at_parent).is_empty();
        if elem.to_buildplate || gracious_empty_on_parent {
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Fast,
                    increase_speed: fast_speed,
                    increase_radius: false,
                    no_error: false,
                    use_min_distance: elem.use_min_xy_dist,
                    move_area: true,
                },
                true,
            );
        }

        if elem.distance_to_top < elem.dont_move_until && elem.can_use_safe_radius {
            push_unique_setting(
                &mut order,
                AreaIncreaseSettings {
                    avoid_type: AvoidanceType::Slow,
                    increase_speed: 0,
                    increase_radius: true,
                    no_error: true,
                    use_min_distance: false,
                    move_area: false,
                },
                false,
            );
        }

        let slow_steps = round_up_divide_usize(slow_speed, safe_movement_distance) as i64;
        let offset_independant_faster = ((radius / safe_movement_distance)
            - i64::from(fast_speed < radius + safe_movement_distance))
            > slow_steps;

        let mut offset_slow: Option<Vec<ExPolygon>> = None;
        let mut offset_fast: Option<Vec<ExPolygon>> = None;
        let mut to_bp_data: Vec<ExPolygon> = Vec::new();
        let mut to_model_data: Vec<ExPolygon> = Vec::new();
        let mut inc_wo_collision: Vec<ExPolygon> = Vec::new();
        let mut added = false;
        let mut bypass_merge = false;

        for area_settings in order {
            to_bp_data.clear();
            to_model_data.clear();
            inc_wo_collision.clear();

            if area_settings.move_area {
                if offset_slow.is_none()
                    && (area_settings.increase_speed == slow_speed || !offset_independant_faster)
                {
                    let last_free = if offset_independant_faster {
                        safe_movement_distance + radius
                    } else {
                        0
                    };
                    offset_slow = Some(safe_offset_inc(
                        &parent.influence_area,
                        slow_speed,
                        &wall_restriction,
                        safe_movement_distance,
                        last_free,
                        2,
                    ));
                }
                if offset_fast.is_none() && area_settings.increase_speed != slow_speed {
                    let computed = if offset_independant_faster {
                        safe_offset_inc(
                            &parent.influence_area,
                            fast_speed,
                            &wall_restriction,
                            safe_movement_distance,
                            safe_movement_distance + radius,
                            1,
                        )
                    } else {
                        let base_slow = offset_slow.as_deref().unwrap_or(&parent.influence_area);
                        let delta_slow_fast =
                            (max_move - (max_move_slow + extra_slow_speed)).max(0);
                        safe_offset_inc(
                            base_slow,
                            delta_slow_fast,
                            &wall_restriction,
                            safe_movement_distance,
                            safe_movement_distance + radius,
                            1,
                        )
                    };
                    offset_fast = Some(computed);
                }
            }

            let maybe_next = if !area_settings.no_error {
                let thickened =
                    offset_polys_miter(&parent.influence_area, ERROR_THICKEN_UNITS, 1.2);
                let base_error_area = union_polys(&parent.influence_area, &thickened);
                let mut res = increase_single_area(
                    volumes,
                    settings,
                    area_settings,
                    layer_idx,
                    &parent,
                    &base_error_area,
                    &mut to_bp_data,
                    &mut to_model_data,
                    &mut inc_wo_collision,
                    (fast_speed as f64 * 1.5) as i64,
                    mergelayer,
                );
                if let Some(ref mut st) = res {
                    st.propagation = PropagationOutcome::Recovered;
                }
                res
            } else {
                let relevant_offset: &[ExPolygon] = if !area_settings.move_area {
                    &parent.influence_area
                } else if area_settings.increase_speed == slow_speed {
                    offset_slow.as_deref().unwrap_or(&[])
                } else {
                    offset_fast.as_deref().unwrap_or(&[])
                };
                increase_single_area(
                    volumes,
                    settings,
                    area_settings,
                    layer_idx,
                    &parent,
                    relevant_offset,
                    &mut to_bp_data,
                    &mut to_model_data,
                    &mut inc_wo_collision,
                    0,
                    mergelayer,
                )
            };

            if let Some(mut next_state) = maybe_next {
                radius = next_state.collision_radius(settings);
                next_state.last_area_increase = area_settings;
                bypass_merge = !area_settings.move_area
                    || (area_settings.use_min_distance
                        && next_state.distance_to_top < settings.tip_layers);
                if area_settings.move_area {
                    next_state.dont_move_until = 0;
                } else {
                    next_state.result_on_layer = parent.state.result_on_layer;
                }
                next_state.can_use_safe_radius = area_settings.avoid_type != AvoidanceType::Fast;
                if !area_settings.use_min_distance {
                    next_state.use_min_xy_dist = false;
                }
                elem = next_state;
                added = true;
                break;
            }
        }

        if added {
            let col_below = volumes.get_collision(radius, layer_idx - 1, elem.use_min_xy_dist);
            let max_influence_area = safe_union(
                &diff_polys_clipped(&inc_wo_collision, &col_below),
                &safe_union(&to_bp_data, &to_model_data),
            );
            let check_area = expolygons_area_units2(&max_influence_area);
            if check_area > tiny || !to_bp_data.is_empty() || !to_model_data.is_empty() {
                merging.state = elem.clone();
                merging.set_bbox(expolygons_bbox(&max_influence_area));
                merging.influence_areas = max_influence_area;
                if !bypass_merge {
                    if elem.to_buildplate {
                        merging.to_bp_areas = to_bp_data;
                    }
                    if settings.support_rests_on_model {
                        merging.to_model_areas = to_model_data;
                    }
                }
            }
        } else {
            let p_state = &mut layer_elements[parent_idx].state;
            p_state.result_on_layer = None;
            p_state.to_model_gracious = false;
            p_state.propagation = PropagationOutcome::Lost;
        }
    }
}

fn merge_support_element_states(
    first: &SupportElementState,
    second: &SupportElementState,
    next_position: Point2,
    child_layer_idx: usize,
    settings: &OrganicTreeSettings,
) -> SupportElementState {
    let min_avoid = if (first.last_area_increase.avoid_type as u8)
        <= (second.last_area_increase.avoid_type as u8)
    {
        first.last_area_increase.avoid_type
    } else {
        second.last_area_increase.avoid_type
    };
    let last_area_increase = AreaIncreaseSettings {
        avoid_type: min_avoid,
        increase_speed: first
            .last_area_increase
            .increase_speed
            .min(second.last_area_increase.increase_speed),
        increase_radius: first.last_area_increase.increase_radius
            || second.last_area_increase.increase_radius,
        no_error: first.last_area_increase.no_error || second.last_area_increase.no_error,
        use_min_distance: first.last_area_increase.use_min_distance
            && second.last_area_increase.use_min_distance,
        move_area: first.last_area_increase.move_area || second.last_area_increase.move_area,
    };

    let (target_height, target_position) = if first.target_height > second.target_height {
        (first.target_height, first.target_position)
    } else {
        (second.target_height, second.target_position)
    };

    let mut out = SupportElementState {
        next_position,
        layer_idx: child_layer_idx,
        target_height,
        target_position,
        use_min_xy_dist: first.use_min_xy_dist || second.use_min_xy_dist,
        supports_roof: first.supports_roof || second.supports_roof,
        can_use_safe_radius: first.can_use_safe_radius || second.can_use_safe_radius,
        dont_move_until: first.dont_move_until.max(second.dont_move_until),
        effective_radius_height: first
            .effective_radius_height
            .max(second.effective_radius_height),
        distance_to_top: first.distance_to_top.max(second.distance_to_top),
        to_buildplate: first.to_buildplate && second.to_buildplate,
        to_model_gracious: first.to_model_gracious && second.to_model_gracious,
        last_area_increase,
        roof_recovery: RoofRecovery::merge_of(first.roof_recovery, second.roof_recovery),
        ..SupportElementState::default()
    };
    let foot_delta =
        settings.bp_radius_increase_per_layer - settings.branch_radius_increase_per_layer;
    if settings.bp_radius_increase_per_layer > 0.0 && foot_delta > 0.0 {
        let foot_increase_radius = (second
            .collision_radius(settings)
            .max(first.collision_radius(settings))
            - out.collision_radius(settings))
        .abs();
        out.elephant_foot_increases = foot_increase_radius as f64 / foot_delta;
    }
    out
}

fn merge_influence_areas_two_elements(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_idx: usize,
    dst: &mut SupportElementMerging,
    src: &mut SupportElementMerging,
) -> bool {
    if dst.state.to_model_gracious != src.state.to_model_gracious
        || dst.state.use_min_xy_dist != src.state.use_min_xy_dist
    {
        return false;
    }

    let dst_col_r = dst.state.collision_radius(settings);
    let src_col_r = src.state.collision_radius(settings);
    let dst_is_bigger = dst_col_r > src_col_r;
    let real_radius_delta =
        (dst.state.element_radius(settings) - src.state.element_radius(settings)).abs();

    if !bboxes_intersect_with_pad(dst.bbox, src.bbox, real_radius_delta) {
        return false;
    }

    let merging_to_bp = dst.state.to_buildplate && src.state.to_buildplate;
    let mut increased_to_model_radius = 0i64;
    if !merging_to_bp {
        if dst.state.to_buildplate != src.state.to_buildplate {
            let rdst = dst.state.element_radius(settings);
            let rsrc = src.state.element_radius(settings);
            if dst.state.to_buildplate && rsrc < rdst {
                increased_to_model_radius = src.state.increased_to_model_radius + (rdst - rsrc);
            } else if !dst.state.to_buildplate && rsrc > rdst {
                increased_to_model_radius = dst.state.increased_to_model_radius + (rsrc - rdst);
            }
            if increased_to_model_radius > settings.max_to_model_radius_increase {
                return false;
            }
        }
        if !dst.state.supports_roof
            && !src.state.supports_roof
            && dst.state.distance_to_top.max(src.state.distance_to_top) < settings.min_dtt_to_model
        {
            return false;
        }
    }

    let (smaller_ref, bigger_ref) = if dst_is_bigger {
        (&*src, &*dst)
    } else {
        (&*dst, &*src)
    };
    if !bigger_ref.state.can_use_safe_radius && smaller_ref.state.can_use_safe_radius {
        return false;
    }

    let use_min_radius = bigger_ref.state.use_min_xy_dist && smaller_ref.state.use_min_xy_dist;
    let smaller_col_r = smaller_ref.state.collision_radius(settings);
    let collision = volumes.get_collision(smaller_col_r, layer_idx - 1, use_min_radius);
    let step_size = (2 * (settings.xy_distance + smaller_col_r) - MERGE_STEP_MARGIN_UNITS).max(1);
    let intersect_small_with_bigger =
        |small: &[ExPolygon], bigger: &[ExPolygon]| -> Vec<ExPolygon> {
            let grown = safe_offset_inc(small, real_radius_delta, &collision, step_size, 0, 0);
            intersect_polys(&grown, bigger)
        };

    let (small_target, big_target) = if merging_to_bp {
        (&smaller_ref.to_bp_areas, &bigger_ref.to_bp_areas)
    } else {
        (&smaller_ref.to_model_areas, &bigger_ref.to_model_areas)
    };
    let intersect = intersect_small_with_bigger(small_target, big_target);
    let tiny = tiny_area_threshold_units2();
    if expolygons_area_units2(&intersect) <= tiny {
        return false;
    }
    let eroded = offset_polys_miter(&intersect, MERGE_OVERLAP_EROSION_UNITS, 1.2);
    if expolygons_area_units2(&eroded) <= tiny {
        return false;
    }

    let new_pos = move_inside_if_outside(&intersect, dst.state.next_position);
    let mut new_state =
        merge_support_element_states(&dst.state, &src.state, new_pos, layer_idx - 1, settings);
    new_state.increased_to_model_radius = if increased_to_model_radius == 0 {
        dst.state
            .increased_to_model_radius
            .max(src.state.increased_to_model_radius)
    } else {
        increased_to_model_radius
    };

    let mut influence_areas = safe_union(
        &intersect_small_with_bigger(&smaller_ref.influence_areas, &bigger_ref.influence_areas),
        &intersect,
    );
    let mut to_model_areas = Vec::new();
    if merging_to_bp && settings.support_rests_on_model {
        to_model_areas = if new_state.to_model_gracious {
            safe_union(
                &intersect_small_with_bigger(
                    &smaller_ref.to_model_areas,
                    &bigger_ref.to_model_areas,
                ),
                &intersect,
            )
        } else {
            influence_areas.clone()
        };
    }

    let src_parents = std::mem::take(&mut src.parents);
    let src_demands = std::mem::take(&mut src.demand_ids);
    dst.parents.extend(src_parents);
    merge_demand_ids(&mut dst.demand_ids, &src_demands);
    dst.state = new_state;
    dst.influence_areas = std::mem::take(&mut influence_areas);
    if merging_to_bp {
        dst.to_bp_areas = intersect;
        dst.to_model_areas = if settings.support_rests_on_model {
            to_model_areas
        } else {
            Vec::new()
        };
    } else {
        dst.to_bp_areas.clear();
        dst.to_model_areas = intersect;
    }

    let combined_bbox = union_bbox(
        union_bbox(
            expolygons_bbox(&dst.influence_areas),
            expolygons_bbox(&dst.to_bp_areas),
        ),
        expolygons_bbox(&dst.to_model_areas),
    );
    dst.set_bbox(combined_bbox);

    src.influence_areas.clear();
    src.to_bp_areas.clear();
    src.to_model_areas.clear();
    true
}

fn spatial_partition_order(slice: &mut [SupportElementMerging]) {
    if slice.len() <= MERGE_LEAF_BUCKET_SIZE {
        return;
    }
    let overall = slice
        .iter()
        .fold(None::<(Point2, Point2)>, |acc, e| union_bbox(acc, e.bbox));
    let Some((min, max)) = overall else {
        return;
    };
    let split_x = (max.x - min.x) >= (max.y - min.y);
    let mid = slice.len() / 2;
    slice.select_nth_unstable_by(mid, |a, b| {
        let ca = a.centroid();
        let cb = b.centroid();
        if split_x {
            ca.x.cmp(&cb.x)
                .then(ca.y.cmp(&cb.y))
                .then(a.state.target_position.x.cmp(&b.state.target_position.x))
                .then(a.state.target_position.y.cmp(&b.state.target_position.y))
        } else {
            ca.y.cmp(&cb.y)
                .then(ca.x.cmp(&cb.x))
                .then(a.state.target_position.y.cmp(&b.state.target_position.y))
                .then(a.state.target_position.x.cmp(&b.state.target_position.x))
        }
    });
    let (left, right) = slice.split_at_mut(mid);
    spatial_partition_order(left);
    spatial_partition_order(right);
}

fn merge_influence_areas_leaves(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_idx: usize,
    items: &mut [SupportElementMerging],
    begin: usize,
    mut end: usize,
) -> usize {
    let mut i = begin;
    while i + 1 < end {
        let mut merged_any = false;
        let mut j = i + 1;
        while j < end {
            let (left, right) = items.split_at_mut(j);
            if merge_influence_areas_two_elements(
                volumes,
                settings,
                layer_idx,
                &mut left[i],
                &mut right[0],
            ) {
                end -= 1;
                if j < end {
                    items.swap(j, end);
                }
                merged_any = true;
                break;
            }
            j += 1;
        }
        if !merged_any {
            i += 1;
        }
    }
    end
}

fn merge_influence_areas_two_sets(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_idx: usize,
    items: &mut [SupportElementMerging],
    dst_begin: usize,
    mut dst_end: usize,
    src_begin: usize,
    src_end: usize,
) -> (usize, usize) {
    let mut cur_src_begin = src_begin;
    let mut idx = src_begin;
    while idx < src_end {
        let mut merged_dst_idx: Option<usize> = None;
        for d in dst_begin..dst_end {
            let (left, right) = items.split_at_mut(idx);
            if merge_influence_areas_two_elements(
                volumes,
                settings,
                layer_idx,
                &mut left[d],
                &mut right[0],
            ) {
                if idx != cur_src_begin {
                    items.swap(idx, cur_src_begin);
                }
                cur_src_begin += 1;
                merged_dst_idx = Some(d);
                break;
            }
        }
        if let Some(m_idx) = merged_dst_idx {
            let mut k = m_idx + 1;
            while k < dst_end {
                let (left, right) = items.split_at_mut(k);
                if merge_influence_areas_two_elements(
                    volumes,
                    settings,
                    layer_idx,
                    &mut left[m_idx],
                    &mut right[0],
                ) {
                    dst_end -= 1;
                    if k < dst_end {
                        items.swap(k, dst_end);
                    }
                } else {
                    k += 1;
                }
            }
        }
        idx += 1;
    }

    // Compact remaining unmerged items in `[cur_src_begin..src_end]` right behind `dst_end`.
    let rem = src_end - cur_src_begin;
    for offset in 0..rem {
        items.swap(dst_end + offset, cur_src_begin + offset);
    }
    (dst_begin, dst_end + rem)
}

fn merge_influence_areas(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    layer_idx: usize,
    items: &mut [SupportElementMerging],
) {
    if items.len() <= 1 {
        return;
    }
    spatial_partition_order(items);

    let input_size = items.len();
    let num_initial = (input_size + 2) / MERGE_LEAF_BUCKET_SIZE;
    let mut buckets: Vec<(usize, usize)> = Vec::with_capacity(num_initial + 1);
    let mut cursor = 0usize;
    for _ in 0..num_initial {
        let end = (cursor + MERGE_LEAF_BUCKET_SIZE).min(input_size);
        let merged_end =
            merge_influence_areas_leaves(volumes, settings, layer_idx, items, cursor, end);
        buckets.push((cursor, merged_end));
        cursor = end;
    }
    if cursor < input_size {
        buckets.push((cursor, input_size));
    }

    while buckets.len() > 1 {
        let mut next_buckets = Vec::with_capacity(buckets.len().div_ceil(2));
        let mut b = 0usize;
        while b + 1 < buckets.len() {
            let (d0, d1) = buckets[b];
            let (s0, s1) = buckets[b + 1];
            let combined =
                merge_influence_areas_two_sets(volumes, settings, layer_idx, items, d0, d1, s0, s1);
            next_buckets.push(combined);
            b += 2;
        }
        if b < buckets.len() {
            next_buckets.push(buckets[b]);
        }
        buckets = next_buckets;
    }
}

fn enforce_layer_branch_cap(
    layer: &mut Vec<SupportElement>,
    max_branches: usize,
    dropped_by_layer: &mut BTreeMap<usize, usize>,
    layer_idx: usize,
) {
    if max_branches == 0 || layer.len() <= max_branches {
        return;
    }
    let dropped = layer.len() - max_branches;
    let mut ranked: Vec<usize> = (0..layer.len()).collect();
    ranked.sort_by_key(|&idx| {
        let s = &layer[idx].state;
        (
            !s.supports_roof,
            !s.to_buildplate,
            Reverse(s.distance_to_top),
            s.target_position.x,
            s.target_position.y,
            idx,
        )
    });
    ranked.truncate(max_branches);
    ranked.sort_unstable();
    let mut keep_flags = vec![false; layer.len()];
    for idx in ranked {
        keep_flags[idx] = true;
    }
    let mut flag_iter = keep_flags.into_iter();
    layer.retain(|_| flag_iter.next().unwrap_or(false));
    *dropped_by_layer.entry(layer_idx).or_insert(0) += dropped;
}

/// Canonical `create_layer_pathing`: propagates influence areas top-down from highest layer to `0`,
/// merges compatible branches, and enforces optional `max_branches_per_layer`.
pub fn create_layer_pathing(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    move_bounds: &mut MoveBounds,
    max_branches_per_layer: usize,
) -> PathingStats {
    let mut stats = PathingStats::default();
    if move_bounds.is_empty() {
        return stats;
    }

    let top_layer = move_bounds.len() - 1;
    enforce_layer_branch_cap(
        &mut move_bounds[top_layer],
        max_branches_per_layer,
        &mut stats.dropped_by_layer,
        top_layer,
    );

    let max_move = volumes.max_move_for_layer(top_layer, false).max(1);
    let max_move_slow = volumes.max_move_for_layer(top_layer, true).max(1);
    let max_merge_every_x_layers = ((50 / max_move)
        .min(10 / max_move_slow)
        .min(30 / settings.layer_height.max(1))) as usize;
    let mut last_merge_layer_idx = move_bounds.len();
    let mut new_element = false;
    let mut merge_every_x_layers = 1usize;

    for layer_idx in (1..move_bounds.len()).rev() {
        if move_bounds[layer_idx].is_empty() {
            enforce_layer_branch_cap(
                &mut move_bounds[layer_idx - 1],
                max_branches_per_layer,
                &mut stats.dropped_by_layer,
                layer_idx - 1,
            );
            new_element = !move_bounds[layer_idx - 1].is_empty();
            continue;
        }
        let had_new_element = new_element;
        let merge_this_layer =
            had_new_element || (last_merge_layer_idx - layer_idx) >= merge_every_x_layers;
        if had_new_element {
            merge_every_x_layers = 1;
        }

        let mut influence_areas: Vec<SupportElementMerging> = move_bounds[layer_idx]
            .iter()
            .enumerate()
            .map(|(element_idx, el)| SupportElementMerging {
                state: el.state.clone(),
                parents: vec![element_idx],
                demand_ids: el.demand_ids.clone(),
                ..SupportElementMerging::default()
            })
            .collect();

        {
            let prev_layer = &mut move_bounds[layer_idx];
            increase_areas_one_layer(
                volumes,
                settings,
                &mut influence_areas,
                layer_idx,
                prev_layer,
                merge_this_layer,
            );
        }

        let mut merge_candidates: Vec<SupportElementMerging> =
            Vec::with_capacity(influence_areas.len());
        let mut bypass_elements: Vec<SupportElement> = Vec::new();
        for elem in influence_areas {
            if elem.influence_areas.is_empty() {
                continue;
            }
            if elem.to_bp_areas.is_empty() && elem.to_model_areas.is_empty() {
                let area = safe_union(&elem.influence_areas, &[]);
                bypass_elements.push(SupportElement {
                    state: elem.state,
                    parents: elem.parents,
                    influence_area: area,
                    demand_ids: elem.demand_ids,
                });
            } else {
                merge_candidates.push(elem);
            }
        }

        move_bounds[layer_idx - 1].extend(bypass_elements);
        new_element = !move_bounds[layer_idx - 1].is_empty();

        if merge_this_layer {
            if merge_candidates.len() > 1 {
                merge_influence_areas(volumes, settings, layer_idx, &mut merge_candidates);
            }
            last_merge_layer_idx = layer_idx;
            if !had_new_element {
                merge_every_x_layers = (merge_every_x_layers + 1).min(max_merge_every_x_layers);
            }
        }

        for elem in merge_candidates {
            if elem.influence_areas.is_empty() {
                continue;
            }
            let new_area = safe_union(&elem.influence_areas, &[]);
            move_bounds[layer_idx - 1].push(SupportElement {
                state: elem.state,
                parents: elem.parents,
                influence_area: new_area,
                demand_ids: elem.demand_ids,
            });
        }

        enforce_layer_branch_cap(
            &mut move_bounds[layer_idx - 1],
            max_branches_per_layer,
            &mut stats.dropped_by_layer,
            layer_idx - 1,
        );
    }

    stats
}

fn set_points_on_areas(elem: &SupportElement, layer_above: Option<&mut [SupportElement]>) {
    let Some(center) = elem.state.result_on_layer else {
        return;
    };
    let Some(above) = layer_above else {
        return;
    };
    for &next_idx in &elem.parents {
        let next = &mut above[next_idx];
        if next.state.placement.is_deleted() {
            continue;
        }
        if next.state.result_on_layer.is_none() {
            next.state.result_on_layer = Some(move_inside_if_outside(&next.influence_area, center));
        }
        next.state.placement = PlacementState::Reached;
    }
}

fn set_to_model_contact_simple(elem: &mut SupportElement) {
    elem.state.result_on_layer = Some(move_inside_if_outside(
        &elem.influence_area,
        elem.state.next_position,
    ));
}

fn set_to_model_contact_to_model_gracious(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    move_bounds: &mut MoveBounds,
    layer_idx: usize,
    elem_idx: usize,
    promoted_roots: &mut BTreeSet<(usize, usize)>,
) {
    let mut cur_layer = layer_idx;
    let mut cur_idx = elem_idx;
    let mut chain: Vec<(usize, usize)> = Vec::new();
    let mut last_successful: Option<(usize, usize)> = None;

    loop {
        let placeable = {
            let elem = &move_bounds[cur_layer][cur_idx];
            let col_r = elem.state.collision_radius(settings);
            let p_area = volumes.get_placeable_areas(col_r, cur_layer);
            !intersect_polys(&elem.influence_area, &p_area).is_empty()
        };
        if !placeable {
            break;
        }
        last_successful = Some((cur_layer, cur_idx));
        chain.push((cur_layer, cur_idx));
        let parents = &move_bounds[cur_layer][cur_idx].parents;
        if parents.len() != 1 || cur_layer + 1 >= move_bounds.len() {
            break;
        }
        cur_idx = parents[0];
        cur_layer += 1;
    }

    let Some((succ_layer, succ_idx)) = last_successful else {
        let elem = &mut move_bounds[layer_idx][elem_idx];
        elem.state.to_model_gracious = false;
        set_to_model_contact_simple(elem);
        return;
    };

    for &(c_layer, c_idx) in &chain {
        if (c_layer, c_idx) != (succ_layer, succ_idx) {
            move_bounds[c_layer][c_idx].state.placement = PlacementState::Deleted;
        }
    }
    let next_pos = move_bounds[succ_layer][succ_idx].state.next_position;
    let snapped =
        move_inside_if_outside(&move_bounds[succ_layer][succ_idx].influence_area, next_pos);
    move_bounds[succ_layer][succ_idx].state.result_on_layer = Some(snapped);
    // Record promoted landing root across layers so lower-tail deletions do not wipe it.
    promoted_roots.insert((succ_layer, succ_idx));
}

/// Top-down compaction removing deleted elements while keeping `parents` indices valid.
pub fn remove_deleted_elements(move_bounds: &mut MoveBounds) {
    let mut map_parents: Vec<Option<usize>> = Vec::new();
    for layer_idx in (0..move_bounds.len()).rev() {
        let layer = &mut move_bounds[layer_idx];
        let mut map_current: Vec<Option<usize>> = Vec::new();
        let mut orig_idx: Vec<usize> = Vec::new();
        let mut i = 0usize;
        while i < layer.len() {
            if layer[i].state.placement.is_deleted() {
                if map_current.is_empty() {
                    map_current = (0..layer.len()).map(Some).collect();
                    orig_idx = (0..layer.len()).collect();
                }
                while i < layer.len()
                    && layer
                        .last()
                        .is_some_and(|back| back.state.placement.is_deleted())
                {
                    layer.pop();
                    if let Some(oid) = orig_idx.pop() {
                        map_current[oid] = None;
                    }
                }
                if i + 1 < layer.len() {
                    layer.swap_remove(i);
                    let removed_orig = orig_idx.swap_remove(i);
                    map_current[removed_orig] = None;
                    map_current[orig_idx[i]] = Some(i);
                }
            } else {
                if !map_parents.is_empty() {
                    let mut remapped = Vec::with_capacity(layer[i].parents.len());
                    for &p in &layer[i].parents {
                        if let Some(new_p) = map_parents.get(p).copied().flatten() {
                            remapped.push(new_p);
                        }
                    }
                    layer[i].parents = remapped;
                }
                i += 1;
            }
        }
        map_parents = map_current;
    }
}

/// Canonical `create_nodes_from_area`: resolves concrete XY centers (`result_on_layer`)
/// bottom-up across all layers and prunes orphaned/deleted branches cleanly.
pub fn create_nodes_from_area(
    volumes: &TreeModelVolumes,
    settings: &OrganicTreeSettings,
    move_bounds: &mut MoveBounds,
) {
    if move_bounds.is_empty() {
        return;
    }

    if move_bounds.len() > 1 {
        for el in &mut move_bounds[1] {
            el.state.placement.clear_reached();
        }
        let (layer0_slice, rest) = move_bounds.split_at_mut(1);
        let layer_above = &mut rest[0];
        for el in &mut layer0_slice[0] {
            el.state.result_on_layer = Some(move_inside_if_outside(
                &el.influence_area,
                el.state.next_position,
            ));
            set_points_on_areas(el, Some(layer_above));
        }
    } else {
        for el in &mut move_bounds[0] {
            el.state.result_on_layer = Some(move_inside_if_outside(
                &el.influence_area,
                el.state.next_position,
            ));
        }
    }

    let mut promoted_roots: BTreeSet<(usize, usize)> = BTreeSet::new();

    for layer_idx in 1..move_bounds.len() {
        if layer_idx + 1 < move_bounds.len() {
            for el in &mut move_bounds[layer_idx + 1] {
                el.state.placement.clear_reached();
            }
        }
        let elem_count = move_bounds[layer_idx].len();
        for elem_idx in 0..elem_count {
            if move_bounds[layer_idx][elem_idx]
                .state
                .placement
                .is_deleted()
            {
                // Element already marked deleted when a lower gracious contact trimmed redundant tail.
                continue;
            }
            let result_missing = move_bounds[layer_idx][elem_idx]
                .state
                .result_on_layer
                .is_none();
            if result_missing {
                let st = &move_bounds[layer_idx][elem_idx].state;
                let too_short_non_roof =
                    st.distance_to_top < settings.min_dtt_to_model && !st.supports_roof;
                if st.to_buildplate || too_short_non_roof {
                    move_bounds[layer_idx][elem_idx].state.placement = PlacementState::Deleted;
                } else if st.to_model_gracious {
                    set_to_model_contact_to_model_gracious(
                        volumes,
                        settings,
                        move_bounds,
                        layer_idx,
                        elem_idx,
                        &mut promoted_roots,
                    );
                } else {
                    set_to_model_contact_simple(&mut move_bounds[layer_idx][elem_idx]);
                }
            }

            {
                let is_promoted = promoted_roots.contains(&(layer_idx, elem_idx));
                let el = &mut move_bounds[layer_idx][elem_idx];
                if el.state.placement == PlacementState::Unreached
                    && !is_promoted
                    && el.state.target_height == layer_idx
                {
                    el.state.placement = PlacementState::Deleted;
                }
            }

            if move_bounds[layer_idx][elem_idx]
                .state
                .placement
                .is_deleted()
            {
                if layer_idx + 1 < move_bounds.len() {
                    let parents = move_bounds[layer_idx][elem_idx].parents.clone();
                    for p in parents {
                        if !promoted_roots.contains(&(layer_idx + 1, p)) {
                            move_bounds[layer_idx + 1][p].state.result_on_layer = None;
                        }
                    }
                }
            } else if layer_idx + 1 < move_bounds.len() {
                let (left, right) = move_bounds.split_at_mut(layer_idx + 1);
                set_points_on_areas(&left[layer_idx][elem_idx], Some(&mut right[0]));
            } else {
                set_points_on_areas(&move_bounds[layer_idx][elem_idx], None);
            }
        }
    }

    remove_deleted_elements(move_bounds);
}

#[cfg(test)]
mod tests {
    use slicer_ir::slice_ir::Polygon;

    use super::super::settings::{OrganicConfig, OrganicMeshGroupSettings};
    use super::*;

    #[test]
    fn move_inside_clamps_exterior_point_to_rectangle() {
        let poly = ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(10.0, 10.0),
                    Point2::from_mm(20.0, 10.0),
                    Point2::from_mm(20.0, 20.0),
                    Point2::from_mm(10.0, 20.0),
                ],
            },
            holes: Vec::new(),
        };
        let snapped = move_inside_if_outside(&[poly], Point2::from_mm(25.0, 15.0));
        assert_eq!(snapped, Point2::from_mm(20.0, 15.0));
    }

    #[test]
    fn merge_states_guards_equal_slope_division() {
        let organic = OrganicConfig {
            branch_diameter_organic_mm: 7.5,
            ..OrganicConfig::default()
        };
        let s = OrganicTreeSettings::new(OrganicMeshGroupSettings::new(
            0.2, 0.4, 0.4, 0.4, 0.35, 0.2, 0.0, 0, 0, 0, false, 0, &organic,
        ));
        let a = SupportElementState::default();
        let b = SupportElementState::default();
        let merged = merge_support_element_states(&a, &b, Point2 { x: 0, y: 0 }, 0, &s);
        assert!(merged.elephant_foot_increases.is_finite());
    }

    fn test_settings() -> OrganicTreeSettings {
        OrganicTreeSettings::new(OrganicMeshGroupSettings::new(
            0.2,
            0.4,
            0.4,
            0.4,
            0.35,
            0.2,
            0.0,
            0,
            0,
            0,
            false,
            0,
            &OrganicConfig::default(),
        ))
    }

    /// AC-1 (M-07): a pending roof recovery retires its depth together with its
    /// last pending layer. Pre-fix the first case left `roof_recovery_dtt == 3`
    /// beside `missing_roof_layers == 0` — a stale depth with no pending layer.
    #[test]
    fn propagate_down_retires_the_roof_depth_with_the_last_pending_layer() {
        let mut state = SupportElementState {
            roof_recovery: RoofRecovery::pending(1, 2),
            ..SupportElementState::default()
        };
        state = state.propagate_down();
        assert_eq!(state.roof_recovery, RoofRecovery::Inactive);
        assert_eq!(state.roof_recovery.depth(), None);
        assert_eq!(state.roof_recovery.remaining(), 0);

        let mut state = SupportElementState {
            roof_recovery: RoofRecovery::pending(2, 2),
            ..SupportElementState::default()
        };
        state = state.propagate_down();
        assert_eq!(state.roof_recovery.remaining(), 1);
        assert_eq!(state.roof_recovery.depth(), Some(3));

        let state = state.propagate_down();
        assert_eq!(state.roof_recovery, RoofRecovery::Inactive);
        let state = state.propagate_down();
        assert_eq!(state.roof_recovery, RoofRecovery::Inactive);
    }

    /// AC-2 (M-07): a merge takes the depth of an armed element, never a
    /// ticked-out one. Pre-fix the first pair yielded depth `3` (the stale
    /// `max(3, 1)` of the independent-maximum merge).
    #[test]
    fn merge_pairs_a_live_roof_depth_and_drops_a_ticked_out_one() {
        let settings = test_settings();

        let ticked_out = SupportElementState {
            roof_recovery: RoofRecovery::pending(1, 2),
            ..SupportElementState::default()
        }
        .propagate_down();
        assert_eq!(ticked_out.roof_recovery, RoofRecovery::Inactive);
        let live = SupportElementState {
            roof_recovery: RoofRecovery::pending(2, 1),
            ..SupportElementState::default()
        };
        let merged =
            merge_support_element_states(&ticked_out, &live, Point2 { x: 0, y: 0 }, 0, &settings);
        assert_eq!(merged.roof_recovery.remaining(), 2);
        assert_eq!(merged.roof_recovery.depth(), Some(1));

        let a = SupportElementState {
            roof_recovery: RoofRecovery::pending(1, 2),
            ..SupportElementState::default()
        };
        let b = SupportElementState {
            roof_recovery: RoofRecovery::pending(3, 4),
            ..SupportElementState::default()
        };
        let merged = merge_support_element_states(&a, &b, Point2 { x: 0, y: 0 }, 0, &settings);
        assert_eq!(merged.roof_recovery.remaining(), 3);
        assert_eq!(merged.roof_recovery.depth(), Some(4));
    }

    /// AC-N2: an unarmed recovery arms nothing — `pending(0, 5)` is `Inactive`.
    #[test]
    fn zero_pending_layers_arm_nothing() {
        let recovery = RoofRecovery::pending(0, 5);
        assert_eq!(recovery, RoofRecovery::Inactive);
        assert_eq!(recovery.depth(), None);
        assert_eq!(recovery.remaining(), 0);
        assert_eq!(recovery.tick(), RoofRecovery::Inactive);
    }

    /// AC-5 (X-SM-02): a merge resets the propagation outcome to `Regular`,
    /// preserving the `..SupportElementState::default()` semantics.
    #[test]
    fn merge_resets_the_propagation_outcome_to_regular() {
        let settings = test_settings();

        let lost = SupportElementState {
            propagation: PropagationOutcome::Lost,
            ..SupportElementState::default()
        };
        let recovered = SupportElementState {
            propagation: PropagationOutcome::Recovered,
            ..SupportElementState::default()
        };
        let merged =
            merge_support_element_states(&lost, &recovered, Point2 { x: 0, y: 0 }, 0, &settings);
        assert_eq!(merged.propagation, PropagationOutcome::Regular);

        let merged = merge_support_element_states(
            &recovered,
            &recovered,
            Point2 { x: 0, y: 0 },
            0,
            &settings,
        );
        assert_eq!(merged.propagation, PropagationOutcome::Regular);
    }

    /// AC-4 (X-SM-02): placement reachability is one enum with a terminal
    /// tombstone — `set_points_on_areas` marks `Reached` without resurrecting
    /// a `Deleted` element, and `clear_reached` is a no-op on the tombstone.
    #[test]
    fn set_points_on_areas_marks_reached_without_resurrecting_a_tombstone() {
        let center = Point2::from_mm(5.0, 5.0);
        let elem = SupportElement {
            state: SupportElementState {
                result_on_layer: Some(center),
                ..SupportElementState::default()
            },
            parents: vec![0, 1, 2],
            ..SupportElement::default()
        };

        // One unit-square influence area around (5.0, 5.0) mm per parent, so
        // `move_inside_if_outside` keeps the centre instead of projecting it.
        let square = || ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(4.5, 4.5),
                    Point2::from_mm(5.5, 4.5),
                    Point2::from_mm(5.5, 5.5),
                    Point2::from_mm(4.5, 5.5),
                ],
            },
            holes: Vec::new(),
        };

        let mut layer_above: Vec<SupportElement> = vec![
            SupportElement {
                influence_area: vec![square()],
                ..SupportElement::default()
            },
            SupportElement {
                state: SupportElementState {
                    placement: PlacementState::Deleted,
                    ..SupportElementState::default()
                },
                influence_area: vec![square()],
                ..SupportElement::default()
            },
            SupportElement {
                state: SupportElementState {
                    result_on_layer: Some(Point2::from_mm(1.0, 1.0)),
                    ..SupportElementState::default()
                },
                influence_area: vec![square()],
                ..SupportElement::default()
            },
        ];

        set_points_on_areas(&elem, Some(&mut layer_above));

        // Parent 0: Unreached -> Reached, centre recorded.
        assert_eq!(layer_above[0].state.placement, PlacementState::Reached);
        assert_eq!(layer_above[0].state.result_on_layer, Some(center));

        // Parent 1: Deleted tombstone is skipped, stays Deleted, and
        // `clear_reached` cannot resurrect it.
        assert_eq!(layer_above[1].state.placement, PlacementState::Deleted);
        assert_eq!(layer_above[1].state.result_on_layer, None);
        layer_above[1].state.placement.clear_reached();
        assert_eq!(layer_above[1].state.placement, PlacementState::Deleted);

        // Parent 2: the is_none guard never overwrites a live centre, and the
        // element still becomes Reached.
        assert_eq!(layer_above[2].state.placement, PlacementState::Reached);
        assert_eq!(
            layer_above[2].state.result_on_layer,
            Some(Point2::from_mm(1.0, 1.0))
        );
    }
}
