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

//! Canonical organic tree support engine (`TreeSupport3D` + `TreeModelVolumes`).
//!
//! Coordinates and distances inside this module use Pinch 'n Print scaled integer
//! units (`1 unit = 100 nm = 10^-4 mm`), except Z coordinates and layer heights
//! which remain in millimeters (`f32`/`f64`) outside `SupportPlanEntry.anchor_z`.

pub mod draw;
pub mod initial_areas;
pub mod pathing;
pub mod settings;
pub mod volumes;

use std::collections::{BTreeMap, BTreeSet, HashMap};

use slicer_core::polygon_ops::{expolygon_area, remove_small_and_small_holes};
use slicer_ir::slice_ir::{ExPolygon, Point2, Polygon};
use slicer_ir::{ConfigValue, ConfigView, PaintValue};
use slicer_sdk::coords::{mm_to_units, units_to_mm};
use slicer_sdk::error::ModuleError;
use slicer_sdk::host::{self, ClipOperation, OffsetJoinType};
use slicer_sdk::host_batch::{ClipRequest, OffsetRequest};
use slicer_sdk::prelude::SupportGeometryOutput;
use slicer_sdk::prepass_types::{
    Diagnostic, DiagnosticSeverity, LayerPlanView, MeshObjectView, RegionSegmentationView,
    SupportAnalysisGeometryEntry, SupportAnalysisPlaneEntry, SupportAnalysisView,
    SupportGeometryView, SupportPlanEntry,
};

use self::draw::{
    organic_draw_branches, organic_smooth_branches_avoid_collisions, region_needs_extra_wall,
    OrganicInterfaceParams,
};
use self::initial_areas::{generate_initial_areas, InterfacePlacer, MoveBounds};
use self::pathing::{create_layer_pathing, create_nodes_from_area, move_inside_if_outside};
use self::settings::{OrganicMeshGroupSettings, OrganicTreeSettings};
use self::volumes::TreeModelVolumes;

/// Canonical vertex-discretization parameter (`25` in Orca nm chord error; 45 segments at 0.01 mm radius).
pub const SUPPORT_TREE_CIRCLE_RESOLUTION: usize = 25;

/// Canonical `EPSILON` in millimeters (`libslic3r.h`).
pub const CANONICAL_EPSILON_MM: f64 = 1e-4;

/// Canonical `tiny_area_threshold()` in squared PnP units (`(0.001 mm)^2 = 100.0 units^2`).
#[must_use]
pub fn tiny_area_threshold_units2() -> f64 {
    let eps = mm_to_units(0.001) as f64;
    eps * eps
}

/// Canonical integer ceiling division `(num + den - 1) / den` for non-negative `num`.
#[must_use]
pub fn round_up_divide_i64(num: i64, den: i64) -> i64 {
    let den = den.max(1);
    if num <= 0 {
        0
    } else {
        num.saturating_add(den - 1) / den
    }
}

/// Canonical integer ceiling division returning `usize`.
#[must_use]
pub fn round_up_divide_usize(num: i64, den: i64) -> usize {
    round_up_divide_i64(num, den).max(0) as usize
}

/// Squared Euclidean distance between two scaled integer points (`f64` overflow-safe).
#[inline]
#[must_use]
pub(crate) fn dist_sq_i64(a: Point2, b: Point2) -> f64 {
    let dx = (a.x - b.x) as f64;
    let dy = (a.y - b.y) as f64;
    dx * dx + dy * dy
}

/// Euclidean distance between two scaled integer points in PnP units.
#[inline]
#[must_use]
pub(crate) fn distance_f64(a: Point2, b: Point2) -> f64 {
    dist_sq_i64(a, b).sqrt()
}

/// Axis-aligned bounding box (`(min, max)`) of `polys` in PnP units.
#[must_use]
pub(crate) fn expolygons_bbox(polys: &[ExPolygon]) -> Option<(Point2, Point2)> {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    let mut any = false;
    for ex in polys {
        for pt in &ex.contour.points {
            any = true;
            min_x = min_x.min(pt.x);
            min_y = min_y.min(pt.y);
            max_x = max_x.max(pt.x);
            max_y = max_y.max(pt.y);
        }
    }
    any.then_some((Point2 { x: min_x, y: min_y }, Point2 { x: max_x, y: max_y }))
}

/// Returns `(on_boundary, strictly_inside)` for `pt` relative to closed `points`.
fn point_on_or_in_ring(points: &[Point2], pt: Point2) -> (bool, bool) {
    let n = points.len();
    if n < 3 {
        return (false, false);
    }
    let px = pt.x as f64;
    let py = pt.y as f64;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let a = points[j];
        let b = points[i];
        let dx = (b.x - a.x) as i128;
        let dy = (b.y - a.y) as i128;
        let apx = (pt.x - a.x) as i128;
        let apy = (pt.y - a.y) as i128;
        let cross = dx * apy - dy * apx;
        if cross == 0 {
            let dot = dx * apx + dy * apy;
            let len2 = dx * dx + dy * dy;
            if dot >= 0 && dot <= len2 {
                return (true, true);
            }
        }
        let ix = b.x as f64;
        let iy = b.y as f64;
        let jx = a.x as f64;
        let jy = a.y as f64;
        if (iy > py) != (jy > py) {
            let x_hit = (jx - ix) * (py - iy) / (jy - iy) + ix;
            if px < x_hit {
                inside = !inside;
            }
        }
        j = i;
    }
    (false, inside)
}

/// Canonical `contains(polygons, pt, border_result = true)` over PnP `ExPolygon`s.
#[must_use]
pub(crate) fn point_in_expolygons_units(polys: &[ExPolygon], pt: Point2) -> bool {
    for ex in polys {
        let (on_outer, in_outer) = point_on_or_in_ring(&ex.contour.points, pt);
        if on_outer {
            return true;
        }
        if !in_outer {
            continue;
        }
        let mut inside_hole = false;
        for hole in &ex.holes {
            let (on_hole, in_hole) = point_on_or_in_ring(&hole.points, pt);
            if on_hole {
                return true;
            }
            if in_hole {
                inside_hole = true;
                break;
            }
        }
        if !inside_hole {
            return true;
        }
    }
    false
}

/// Total area of `polys` in squared PnP units (`1 mm^2 = 10^8 units^2`).
#[must_use]
pub(crate) fn expolygons_area_units2(polys: &[ExPolygon]) -> f64 {
    polys.iter().map(expolygon_area).sum()
}

/// Simplify all contour and hole rings using iterative Douglas-Peucker (`tol` in PnP units).
#[must_use]
pub(crate) fn simplify_expolygons(polys: &[ExPolygon], tolerance_units: f64) -> Vec<ExPolygon> {
    crate::expolygons_simplify(polys, tolerance_units)
}

/// Remove contours and holes smaller than `min_area_units2`.
pub(crate) fn remove_small_expolygons(polys: &mut Vec<ExPolygon>, min_area_units2: f64) {
    remove_small_and_small_holes(polys, min_area_units2, min_area_units2);
}

/// Union `a` and `b` via the host/Clipper2 backend.
#[must_use]
pub(crate) fn union_polys(a: &[ExPolygon], b: &[ExPolygon]) -> Vec<ExPolygon> {
    if a.is_empty() && b.is_empty() {
        return Vec::new();
    }
    if b.is_empty() {
        return host::clip_polygons(a, &[], ClipOperation::Union);
    }
    if a.is_empty() {
        return host::clip_polygons(b, &[], ClipOperation::Union);
    }
    host::clip_polygons(a, b, ClipOperation::Union)
}

/// Subtract `clip` from `subject` (`subject \ clip`).
#[must_use]
pub(crate) fn diff_polys(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    if subject.is_empty() {
        return Vec::new();
    }
    if clip.is_empty() {
        return subject.to_vec();
    }
    host::clip_polygons(subject, clip, ClipOperation::Difference)
}

/// Pre-filter `clip` to polygons intersecting `subject`'s inflated bbox before `diff_polys`.
#[must_use]
pub(crate) fn diff_polys_clipped(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    if subject.is_empty() {
        return Vec::new();
    }
    if clip.is_empty() {
        return subject.to_vec();
    }
    let Some((smin, smax)) = expolygons_bbox(subject) else {
        return Vec::new();
    };
    let smin_x = smin.x - 1;
    let smin_y = smin.y - 1;
    let smax_x = smax.x + 1;
    let smax_y = smax.y + 1;
    let filtered: Vec<ExPolygon> = clip
        .iter()
        .filter(|ex| {
            let mut cmin_x = i64::MAX;
            let mut cmin_y = i64::MAX;
            let mut cmax_x = i64::MIN;
            let mut cmax_y = i64::MIN;
            for p in &ex.contour.points {
                cmin_x = cmin_x.min(p.x);
                cmin_y = cmin_y.min(p.y);
                cmax_x = cmax_x.max(p.x);
                cmax_y = cmax_y.max(p.y);
            }
            cmax_x >= smin_x && cmin_x <= smax_x && cmax_y >= smin_y && cmin_y <= smax_y
        })
        .cloned()
        .collect();
    if filtered.is_empty() {
        subject.to_vec()
    } else {
        diff_polys(subject, &filtered)
    }
}

/// Intersect `subject` with `clip` (`subject & clip`).
#[must_use]
pub(crate) fn intersect_polys(subject: &[ExPolygon], clip: &[ExPolygon]) -> Vec<ExPolygon> {
    if subject.is_empty() || clip.is_empty() {
        return Vec::new();
    }
    host::clip_polygons(subject, clip, ClipOperation::Intersection)
}

/// Offset `polys` by `delta_units` with miter corners (`miter_limit`).
#[must_use]
pub(crate) fn offset_polys_miter(
    polys: &[ExPolygon],
    delta_units: i64,
    miter_limit: f32,
) -> Vec<ExPolygon> {
    if polys.is_empty() {
        return Vec::new();
    }
    if delta_units == 0 {
        return polys.to_vec();
    }
    host::offset_polygons_with_miter_limit(
        polys,
        units_to_mm(delta_units),
        OffsetJoinType::Miter,
        0.0,
        miter_limit,
    )
}

/// Offset `polys` by `delta_units` with rounded corners (`arc_tolerance_units` in PnP units).
#[must_use]
pub(crate) fn offset_polys_round(
    polys: &[ExPolygon],
    delta_units: i64,
    arc_tolerance_units: f64,
) -> Vec<ExPolygon> {
    if polys.is_empty() {
        return Vec::new();
    }
    if delta_units == 0 {
        return polys.to_vec();
    }
    let arc_mm = (arc_tolerance_units / 10_000.0).max(0.0) as f32;
    host::offset_polygons(
        polys,
        units_to_mm(delta_units),
        OffsetJoinType::Round,
        arc_mm,
    )
}

/// Execute capped host clip batches preserving request ordering.
#[must_use]
pub(crate) fn batch_clip_capped(requests: &[ClipRequest]) -> Vec<Vec<ExPolygon>> {
    crate::run_clip_batches(requests)
}

/// Execute capped host offset batches preserving request ordering.
#[must_use]
pub(crate) fn batch_offset_capped(requests: &[OffsetRequest]) -> Vec<Vec<ExPolygon>> {
    crate::run_offset_batches(requests)
}

/// Execute capped exact-union batches preserving request ordering.
#[must_use]
pub(crate) fn batch_exact_union(
    requests: Vec<(Vec<ExPolygon>, Vec<ExPolygon>)>,
) -> Vec<Vec<ExPolygon>> {
    crate::run_exact_union_batch(requests)
}

/// Discretize a CCW closed circle centered at `center` with `radius_units` and `segments` vertices.
#[must_use]
pub(crate) fn make_circle_polygon(center: Point2, radius_units: i64, segments: usize) -> Polygon {
    let segs = segments.max(6);
    let r = radius_units.max(1) as f64;
    let mut points = Vec::with_capacity(segs);
    for idx in 0..segs {
        let angle = (idx as f64 / segs as f64) * std::f64::consts::TAU;
        points.push(Point2 {
            x: center.x + (r * libm::cos(angle)).round() as i64,
            y: center.y + (r * libm::sin(angle)).round() as i64,
        });
    }
    Polygon { points }
}

fn read_opt_f32(config: &ConfigView, key: &str) -> Option<f32> {
    match config.get(key) {
        Some(ConfigValue::Float(v)) if v.is_finite() => Some(*v as f32),
        Some(ConfigValue::Int(v)) => Some(*v as f32),
        _ => None,
    }
}

fn collect_plate_outlines(
    layer_count: usize,
    layer_idx_by_global: &HashMap<u32, usize>,
    support_geometry: &SupportGeometryView,
    support_analysis: &SupportAnalysisView,
) -> Vec<Vec<ExPolygon>> {
    let mut plate_outlines: Vec<Vec<ExPolygon>> = vec![Vec::new(); layer_count];
    for entry in &support_geometry.entries {
        if let Some(&layer_idx) = layer_idx_by_global.get(&entry.global_support_layer_index) {
            for ex in &entry.outlines {
                if ex.contour.points.len() >= 3 {
                    plate_outlines[layer_idx].push(ex.clone());
                }
            }
        }
    }
    if plate_outlines.iter().all(Vec::is_empty) {
        for entry in &support_analysis.model_occupancy {
            if let Some(&layer_idx) = layer_idx_by_global.get(&entry.global_support_layer_index) {
                for ex in &entry.polygons {
                    if ex.contour.points.len() >= 3 {
                        plate_outlines[layer_idx].push(ex.clone());
                    }
                }
            }
        }
    }
    plate_outlines
}

/// Entry point for the canonical organic tree support planner (`TreeSupport3D` +
/// `TreeModelVolumes`) called from [`crate::SupportPlanner`].
#[allow(clippy::too_many_arguments)]
pub fn plan_organic_tree(
    planner: &crate::SupportPlanner,
    objects: &[MeshObjectView],
    layer_plan: &LayerPlanView,
    region_segmentation: &RegionSegmentationView,
    support_analysis: &SupportAnalysisView,
    support_geometry: &SupportGeometryView,
    output: &mut SupportGeometryOutput,
    config: &ConfigView,
) -> Result<(), ModuleError> {
    // Packet 08 (MR-012): first statement. `plan_organic_tree` is `pub` in a
    // `pub mod organic`, so an SDK caller can pass an empty plan directly;
    // without this guard `layer_count - 1` underflows and
    // `layer_heights_mm[0]` indexes an empty vec below. Same code and message
    // as `PrepassModule::run_support_geometry_with_analysis`'s existing
    // refusal, so the two layers report identically.
    if layer_plan.layers.is_empty() {
        return Err(ModuleError::fatal(1, "empty layer-plan-view"));
    }
    let layer_count = layer_plan.layers.len();
    let layer_zs_mm: Vec<f32> = layer_plan.layers.iter().map(|l| l.z).collect();
    let bottom_zs_mm: Vec<f32> = (0..layer_count)
        .map(|i| {
            if i == 0 {
                (layer_plan.layers[0].z - layer_plan.layers[0].effective_layer_height).max(0.0)
            } else {
                layer_plan.layers[i - 1].z
            }
        })
        .collect();
    let layer_heights_mm: Vec<f32> = layer_plan
        .layers
        .iter()
        .map(|l| {
            if l.effective_layer_height > 0.0 {
                l.effective_layer_height
            } else {
                0.2
            }
        })
        .collect();
    let nominal_h_mm = if planner.support_layer_height_mm > 0.0 {
        planner.support_layer_height_mm
    } else {
        layer_heights_mm.first().copied().unwrap_or(0.2)
    };

    // `tree-support-planner.toml` declares `line_width` and `support_line_width`
    // rather than per-role wall/interface line widths; `bind_module_config_view`
    // strips undeclared keys, so derive those widths directly from the bound
    // manifest fields while reading declared `support_bottom_interface_spacing`.
    // Use the configured widths verbatim (e.g. 0.2 mm nozzles); fall back to 0.4 mm only
    // when a width is unset/non-positive, mirroring canonical `SupportParameters`'
    // `support_extrusion_width > 0 ? ... : extrusion_width` fallback.
    let positive_or = |w: f32, fallback: f32| if w > 0.0 { w } else { fallback };
    let ext_perim_mm = positive_or(planner.line_width_mm, 0.4);
    let interface_lw_mm = positive_or(
        planner.support_line_width_mm,
        positive_or(planner.line_width_mm, 0.4),
    );
    let bottom_interface_spacing_mm = read_opt_f32(config, "support_bottom_interface_spacing")
        .filter(|&v| v >= 0.0)
        .unwrap_or(planner.organic_config.interface_spacing_mm);

    let mesh_settings = OrganicMeshGroupSettings::new(
        nominal_h_mm,
        planner.support_line_width_mm,
        interface_lw_mm,
        ext_perim_mm,
        planner.support_object_xy_distance,
        planner.support_top_z_distance,
        planner.tree_support_branch_diameter_angle,
        planner.support_interface_top_layers,
        planner.num_top_base_interface_layers,
        planner.support_interface_bottom_layers,
        planner.support_on_build_plate_only,
        planner.tree_support_wall_count,
        &planner.organic_config,
    );
    let tree_settings = OrganicTreeSettings::new(mesh_settings.clone());
    let interface_params = OrganicInterfaceParams {
        num_top_interface_layers: mesh_settings.support_roof_layers,
        num_top_base_interface_layers: mesh_settings.num_top_base_interface_layers,
        num_bottom_interface_layers: mesh_settings.support_floor_layers,
        num_bottom_base_interface_layers: 0,
        top_interface_spacing_mm: planner.organic_config.interface_spacing_mm,
        bottom_interface_spacing_mm,
        interface_line_width_mm: interface_lw_mm,
        zero_top_z_gap: tree_settings.zero_top_z_gap,
    };

    let layer_idx_by_global: HashMap<u32, usize> = layer_plan
        .layers
        .iter()
        .enumerate()
        .map(|(idx, layer)| (layer.global_layer_index, idx))
        .collect();

    let plate_outlines = collect_plate_outlines(
        layer_count,
        &layer_idx_by_global,
        support_geometry,
        support_analysis,
    );

    let mut foreign_territory: Vec<Vec<ExPolygon>> = vec![Vec::new(); layer_count];
    for entry in &support_analysis.support_territory {
        if let Some(&layer_idx) = layer_idx_by_global.get(&entry.global_support_layer_index) {
            let owned_by_tree = support_analysis
                .family_of(&entry.object_id, &entry.region_id, &entry.variant_chain)
                .is_some_and(|family| {
                    crate::canonical_support_family_alias(Some(family)) == "tree"
                });
            if !owned_by_tree {
                foreign_territory[layer_idx].extend(entry.polygons.iter().cloned());
            }
        }
    }

    let territory_clearance = (planner.support_line_width_mm * 0.5).max(0.0);
    let mut dropped_totals: BTreeMap<i32, usize> = BTreeMap::new();
    let raft_layers_count = planner.support_raft_layers.max(0) as usize;

    for obj in objects {
        let segmented_sources: BTreeSet<(&str, &[(String, PaintValue)])> = region_segmentation
            .entries
            .iter()
            .filter(|entry| entry.object_id == obj.object_id)
            .flat_map(|entry| {
                entry
                    .region_origins
                    .iter()
                    .map(|origin| (origin.region_id.as_str(), origin.variant_chain.as_slice()))
            })
            .collect();
        let mut seg_origins_by_layer: HashMap<u32, Vec<(&str, &[(String, PaintValue)])>> =
            HashMap::new();
        let mut seg_origin_set: BTreeSet<(u32, &str, &[(String, PaintValue)])> = BTreeSet::new();
        for entry in region_segmentation
            .entries
            .iter()
            .filter(|e| e.object_id == obj.object_id)
        {
            let layer_list = seg_origins_by_layer.entry(entry.layer_index).or_default();
            for origin in &entry.region_origins {
                let pair = (origin.region_id.as_str(), origin.variant_chain.as_slice());
                layer_list.push(pair);
                seg_origin_set.insert((entry.layer_index, pair.0, pair.1));
            }
        }

        let mut model_occ_by_layer: HashMap<u32, Vec<&SupportAnalysisGeometryEntry>> =
            HashMap::new();
        for entry in support_analysis
            .model_occupancy
            .iter()
            .filter(|e| e.object_id == obj.object_id)
        {
            model_occ_by_layer
                .entry(entry.global_support_layer_index)
                .or_default()
                .push(entry);
        }
        let mut print_occ_by_layer: HashMap<u32, Vec<&SupportAnalysisPlaneEntry>> = HashMap::new();
        for entry in support_analysis
            .print_plane_occupancy
            .iter()
            .filter(|e| e.object_id == obj.object_id)
        {
            print_occ_by_layer
                .entry(entry.global_support_layer_index)
                .or_default()
                .push(entry);
        }

        let mut declined_identities: BTreeSet<(String, i32, String, Vec<(String, PaintValue)>)> =
            BTreeSet::new();
        let mut anti_overhang: Vec<Vec<ExPolygon>> = vec![Vec::new(); layer_count];
        for candidate in support_analysis.candidates.iter().filter(|candidate| {
            candidate.object_id == obj.object_id
                && candidate.blocked
                && crate::candidate_family(candidate, support_analysis).as_deref() == Some("tree")
        }) {
            if let Some(&l_idx) = layer_idx_by_global.get(&candidate.global_layer_index) {
                anti_overhang[l_idx].extend(candidate.geometry.iter().cloned());
            }
            declined_identities.insert((
                obj.object_id.clone(),
                candidate.global_layer_index as i32,
                candidate.region_id.clone(),
                candidate.variant_chain.clone(),
            ));
            let _ = output.push_support_plan_entry(SupportPlanEntry {
                global_layer_index: candidate.global_layer_index as i32,
                object_id: obj.object_id.clone(),
                region_id: candidate.region_id.clone(),
                family_id: "tree".to_string(),
                demand_ids: vec![format!("demand-{}", candidate.id)],
                body_ids: Vec::new(),
                anchor_layer_index: candidate.global_layer_index,
                anchor_z: candidate.z_units,
                roles: Vec::new(),
                skeleton: None,
                capabilities: Vec::new(),
                provenance: vec!["support-planner".to_string()],
                decline_reason: Some(slicer_ir::SupportPlanDeclineReason::Blocked),
                variant_chain: candidate.variant_chain.clone(),
            });
        }

        let mut overhangs_per_layer: Vec<Vec<(ExPolygon, Vec<String>)>> =
            vec![Vec::new(); layer_count];
        let has_analysis_contacts = support_analysis.candidates.iter().any(|candidate| {
            candidate.object_id == obj.object_id
                && candidate
                    .geometry
                    .iter()
                    .any(|polygon| polygon.contour.points.len() >= 3)
        });
        if has_analysis_contacts {
            for candidate in support_analysis.candidates.iter().filter(|candidate| {
                candidate.object_id == obj.object_id
                    && !candidate.blocked
                    && crate::candidate_family(candidate, support_analysis).as_deref()
                        == Some("tree")
                    && candidate
                        .geometry
                        .iter()
                        .any(|polygon| polygon.contour.points.len() >= 3)
                    && seg_origin_set.contains(&(
                        candidate.global_layer_index,
                        candidate.region_id.as_str(),
                        candidate.variant_chain.as_slice(),
                    ))
            }) {
                if let Some(&l_idx) = layer_idx_by_global.get(&candidate.global_layer_index) {
                    let demand = vec![format!("demand-{}", candidate.id)];
                    for poly in &candidate.geometry {
                        if poly.contour.points.len() >= 3 {
                            overhangs_per_layer[l_idx].push((poly.clone(), demand.clone()));
                        }
                    }
                }
            }
        } else if let Some((bmin, _)) = crate::compute_bounds(&obj.vertices) {
            let blockers = crate::collect_paint_blocker_polygons(obj);
            let blocker_polys: Vec<ExPolygon> = blockers
                .iter()
                .filter(|b| b.len() >= 3)
                .map(|b| ExPolygon {
                    contour: Polygon {
                        points: b.iter().map(|p| Point2::from_mm(p[0], p[1])).collect(),
                    },
                    holes: Vec::new(),
                })
                .collect();
            let mut per_layer_tris: BTreeMap<usize, Vec<ExPolygon>> = BTreeMap::new();
            for (v0, v1, v2) in crate::detect_overhang_facets(obj, crate::OVERHANG_THRESHOLD_DEG) {
                let z = (v0[2] + v1[2] + v2[2]) / 3.0;
                if z <= bmin[2] + layer_heights_mm[0] * 0.5 {
                    continue;
                }
                let cx =
                    Point2::from_mm((v0[0] + v1[0] + v2[0]) / 3.0, (v0[1] + v1[1] + v2[1]) / 3.0);
                if point_in_expolygons_units(&blocker_polys, cx) {
                    continue;
                }
                let l_idx = layer_plan
                    .layers
                    .iter()
                    .position(|layer| layer.z >= z)
                    .unwrap_or(layer_count - 1);
                per_layer_tris.entry(l_idx).or_default().push(ExPolygon {
                    contour: Polygon {
                        points: vec![
                            Point2::from_mm(v0[0], v0[1]),
                            Point2::from_mm(v1[0], v1[1]),
                            Point2::from_mm(v2[0], v2[1]),
                        ],
                    },
                    holes: Vec::new(),
                });
            }
            for (l_idx, tris) in per_layer_tris {
                let demand = vec![format!(
                    "mesh-demand-{}-0",
                    layer_plan.layers[l_idx].global_layer_index
                )];
                for poly in union_polys(&tris, &[]) {
                    overhangs_per_layer[l_idx].push((poly, demand.clone()));
                }
            }
        }

        let mut volumes = TreeModelVolumes::from_settings(
            &tree_settings,
            &mesh_settings,
            plate_outlines.clone(),
            anti_overhang,
            foreign_territory.clone(),
            None,
            &layer_heights_mm,
            mm_to_units(territory_clearance),
        );
        if layer_count > 0 {
            volumes.precalculate(&tree_settings, layer_count - 1);
        }

        let mut interface_placer = InterfacePlacer::new(
            layer_count,
            mesh_settings.support_roof_layers,
            mesh_settings.num_top_base_interface_layers,
            tree_settings.zero_top_z_gap,
        );
        let mut move_bounds: MoveBounds = vec![Vec::new(); layer_count];
        generate_initial_areas(
            &volumes,
            &tree_settings,
            &overhangs_per_layer,
            raft_layers_count,
            layer_count,
            &mut interface_placer,
            &mut move_bounds,
        );

        let path_stats = create_layer_pathing(
            &volumes,
            &tree_settings,
            &mut move_bounds,
            planner.max_branches_per_layer,
        );
        for (l_idx, count) in path_stats.dropped_by_layer {
            if let Some(layer) = layer_plan.layers.get(l_idx) {
                *dropped_totals
                    .entry(layer.global_layer_index as i32)
                    .or_insert(0) += count;
            }
        }

        create_nodes_from_area(&volumes, &tree_settings, &mut move_bounds);
        organic_smooth_branches_avoid_collisions(
            &volumes,
            &tree_settings,
            &layer_zs_mm,
            &mut move_bounds,
        );
        let mut draw_out = organic_draw_branches(
            &volumes,
            &tree_settings,
            &layer_zs_mm,
            &bottom_zs_mm,
            None,
            &interface_params,
            &mut interface_placer,
            &mut move_bounds,
        );

        let occ_inflate_mm = if tree_settings.zero_top_z_gap {
            units_to_mm(tree_settings.xy_min_distance)
        } else {
            planner.support_object_xy_distance
        };

        let mut object_entries: Vec<SupportPlanEntry> = Vec::new();
        for l_idx in 0..layer_count {
            let g_idx = layer_plan.layers[l_idx].global_layer_index;
            let print_z_mm = layer_zs_mm[l_idx];
            let bot_z_mm = bottom_zs_mm[l_idx];

            let mut roof_regions = if interface_params.num_top_interface_layers > 0 {
                union_polys(
                    &draw_out.top_contacts[l_idx],
                    &draw_out.top_interfaces[l_idx],
                )
            } else {
                Vec::new()
            };
            let mut body_regions = std::mem::take(&mut draw_out.support_body[l_idx]);
            let mut base_if_regions = std::mem::take(&mut draw_out.base_interfaces[l_idx]);
            let mut floor_regions = std::mem::take(&mut draw_out.bottom_interfaces[l_idx]);

            if body_regions.is_empty()
                && roof_regions.is_empty()
                && base_if_regions.is_empty()
                && floor_regions.is_empty()
            {
                continue;
            }

            if let Some(belt) = &planner.belt_floor {
                for polys in [
                    &mut body_regions,
                    &mut roof_regions,
                    &mut base_if_regions,
                    &mut floor_regions,
                ] {
                    if !polys.is_empty() {
                        *polys = belt.clip_polygons_above_floor(polys, print_z_mm);
                    }
                }
            }

            let mut origins_for_this: Vec<(String, Vec<(String, PaintValue)>)> =
                seg_origins_by_layer
                    .get(&g_idx)
                    .map(|origins| {
                        origins
                            .iter()
                            .map(|(rid, chain)| ((*rid).to_string(), chain.to_vec()))
                            .collect()
                    })
                    .unwrap_or_default();
            origins_for_this.extend(
                support_analysis
                    .family_assignments
                    .iter()
                    .filter(|assignment| {
                        assignment.object_id == obj.object_id
                            && crate::canonical_support_family_alias(Some(&assignment.family_id))
                                == "tree"
                            && !segmented_sources.contains(&(
                                assignment.region_id.as_str(),
                                assignment.variant_chain.as_slice(),
                            ))
                    })
                    .map(|assignment| {
                        (
                            assignment.region_id.clone(),
                            assignment.variant_chain.clone(),
                        )
                    }),
            );
            origins_for_this.sort();
            origins_for_this.dedup();

            let eligible_origins: Vec<(String, Vec<(String, PaintValue)>, String)> =
                origins_for_this
                    .into_iter()
                    .filter_map(|(region_id, variant_chain)| {
                        let support_family = support_analysis
                            .family_of(&obj.object_id, &region_id, &variant_chain)
                            .map(|family| crate::canonical_support_family_alias(Some(family)))?;
                        if support_family != "tree" {
                            return None;
                        }
                        if declined_identities.contains(&(
                            obj.object_id.clone(),
                            g_idx as i32,
                            region_id.clone(),
                            variant_chain.clone(),
                        )) {
                            return None;
                        }
                        Some((region_id, variant_chain, support_family))
                    })
                    .collect();

            if eligible_origins.is_empty() {
                continue;
            }

            let mut occ_memo: HashMap<u64, crate::OccupancyMemoEntry> = HashMap::new();
            let layer_model_occ_payload: Vec<ExPolygon> = model_occ_by_layer
                .get(&g_idx)
                .map(|entries| {
                    entries
                        .iter()
                        .flat_map(|entry| entry.polygons.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            let mut plate_collision = crate::inflate_model_occupancy_memoized(
                &mut occ_memo,
                layer_model_occ_payload,
                occ_inflate_mm,
            );
            let layer_print_occ_payload: Vec<ExPolygon> = print_occ_by_layer
                .get(&g_idx)
                .map(|entries| {
                    entries
                        .iter()
                        .flat_map(|entry| entry.polygons.iter().cloned())
                        .collect()
                })
                .unwrap_or_default();
            let print_plane_collision = crate::inflate_model_occupancy_memoized(
                &mut occ_memo,
                layer_print_occ_payload,
                occ_inflate_mm,
            );
            plate_collision.extend(print_plane_collision.iter().cloned());
            let foreign_keepout = volumes.foreign_keepout_at(l_idx);

            let layer_demands: Vec<String> = {
                let mut seen = BTreeSet::new();
                let mut list = Vec::new();
                for el in &move_bounds[l_idx] {
                    for id in &el.demand_ids {
                        if seen.insert(id.clone()) {
                            list.push(id.clone());
                        }
                    }
                }
                if list.is_empty() {
                    list.push(format!("organic-tree-{}-{}", obj.object_id, g_idx));
                }
                list
            };

            for (origin_idx, (region_id, variant_chain, support_family)) in
                eligible_origins.iter().enumerate()
            {
                let is_last = origin_idx + 1 == eligible_origins.len();
                let origin_occ_payload: Vec<ExPolygon> = model_occ_by_layer
                    .get(&g_idx)
                    .map(|entries| {
                        entries
                            .iter()
                            .filter(|entry| {
                                entry.region_id == *region_id
                                    && entry.variant_chain.as_slice() == variant_chain.as_slice()
                            })
                            .flat_map(|entry| entry.polygons.iter().cloned())
                            .collect()
                    })
                    .unwrap_or_default();
                let mut collision = if origin_occ_payload.is_empty() {
                    plate_collision.clone()
                } else {
                    let mut m = crate::inflate_model_occupancy_memoized(
                        &mut occ_memo,
                        origin_occ_payload,
                        occ_inflate_mm,
                    );
                    m.extend(print_plane_collision.iter().cloned());
                    m
                };
                collision.extend(foreign_keepout.iter().cloned());

                let own_territory = support_analysis.region_territory(
                    &obj.object_id,
                    g_idx,
                    region_id,
                    variant_chain,
                );

                let carve_role = |raw: Vec<ExPolygon>| -> Vec<ExPolygon> {
                    if raw.is_empty() {
                        return raw;
                    }
                    let cleared = if collision.is_empty() {
                        raw
                    } else {
                        diff_polys(&raw, &collision)
                    };
                    if let Some(terr) = own_territory {
                        intersect_polys(&cleared, terr)
                    } else {
                        cleared
                    }
                };

                let (body, roof, base_if, floor) = if is_last {
                    (
                        carve_role(std::mem::take(&mut body_regions)),
                        carve_role(std::mem::take(&mut roof_regions)),
                        carve_role(std::mem::take(&mut base_if_regions)),
                        carve_role(std::mem::take(&mut floor_regions)),
                    )
                } else {
                    (
                        carve_role(body_regions.clone()),
                        carve_role(roof_regions.clone()),
                        carve_role(base_if_regions.clone()),
                        carve_role(floor_regions.clone()),
                    )
                };

                let mut roles = Vec::new();
                if !body.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::SupportBody,
                        regions: body.clone(),
                    });
                }
                if !roof.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::TopInterface,
                        regions: roof,
                    });
                }
                if !base_if.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::BaseInterface,
                        regions: base_if,
                    });
                }
                if !floor.is_empty() {
                    roles.push(slicer_ir::SupportPlanRoleRegion {
                        role: slicer_ir::SupportPlanRole::BottomInterface,
                        regions: floor,
                    });
                }
                if roles.is_empty() {
                    continue;
                }

                let mut skel_points = Vec::new();
                let mut skel_walls = Vec::new();
                let mut any_extra_wall = false;
                for el in &move_bounds[l_idx] {
                    let pt = el.state.result_on_layer.unwrap_or(el.state.next_position);
                    let (px_mm, py_mm) = (units_to_mm(pt.x), units_to_mm(pt.y));
                    if let Some(terr) = own_territory {
                        if !point_in_expolygons_units(terr, pt) {
                            continue;
                        }
                    }
                    let extra_wall = body.iter().any(|reg| {
                        point_in_expolygons_units(std::slice::from_ref(reg), pt)
                            && region_needs_extra_wall(
                                reg,
                                planner.tree_support_wall_count,
                                print_z_mm,
                                bot_z_mm,
                            )
                    });
                    any_extra_wall |= extra_wall;
                    let wc = u32::from(extra_wall);
                    let p3 = slicer_ir::Point3 {
                        x: px_mm,
                        y: py_mm,
                        z: print_z_mm,
                    };
                    skel_points.push(p3);
                    skel_points.push(p3);
                    skel_walls.push(wc);
                    skel_walls.push(wc);
                }
                if skel_points.is_empty() {
                    // Fallback skeleton point when sliced extra slices extended below `first_l`.
                    let rep_region = roles[0].regions.first();
                    let rep_pt = rep_region
                        .and_then(|r| expolygons_bbox(std::slice::from_ref(r)))
                        .map(|(mn, mx)| {
                            let mid = Point2 {
                                x: (mn.x + mx.x) / 2,
                                y: (mn.y + mx.y) / 2,
                            };
                            move_inside_if_outside(&roles[0].regions, mid)
                        })
                        .unwrap_or(Point2 { x: 0, y: 0 });
                    let p3 = slicer_ir::Point3 {
                        x: units_to_mm(rep_pt.x),
                        y: units_to_mm(rep_pt.y),
                        z: print_z_mm,
                    };
                    let extra = body.iter().any(|reg| {
                        region_needs_extra_wall(
                            reg,
                            planner.tree_support_wall_count,
                            print_z_mm,
                            bot_z_mm,
                        )
                    });
                    any_extra_wall |= extra;
                    let wc = u32::from(extra);
                    skel_points.push(p3);
                    skel_points.push(p3);
                    skel_walls.push(wc);
                    skel_walls.push(wc);
                }

                let provenance = if any_extra_wall {
                    vec![
                        "support-planner".to_string(),
                        "tree-branch-extra-wall".to_string(),
                    ]
                } else {
                    vec!["support-planner".to_string()]
                };

                object_entries.push(SupportPlanEntry {
                    global_layer_index: g_idx as i32,
                    object_id: obj.object_id.clone(),
                    region_id: region_id.clone(),
                    family_id: support_family.clone(),
                    demand_ids: layer_demands.clone(),
                    body_ids: vec![format!("tree-body-{}-{}", obj.object_id, g_idx)],
                    anchor_layer_index: l_idx as u32,
                    anchor_z: mm_to_units(print_z_mm),
                    roles,
                    skeleton: Some(slicer_ir::SupportPlanSkeleton {
                        points: skel_points,
                        wall_counts: skel_walls,
                    }),
                    capabilities: vec!["tree-branch-skeleton".to_string()],
                    provenance,
                    decline_reason: None,
                    variant_chain: variant_chain.clone(),
                });
            }
        }
        planner.apply_independent_support_layer_height(layer_plan, &mut object_entries)?;
        for entry in object_entries {
            output.push_support_plan_entry(entry).map_err(|e| {
                ModuleError::fatal(1, format!("push_support_plan_entry failed: {e}"))
            })?;
        }
    }

    let cap = planner.max_branches_per_layer;
    for (global_layer, dropped_count) in dropped_totals {
        let _ = output.push_diagnostic(Diagnostic {
            severity: DiagnosticSeverity::Warn,
            code: 1001,
            layer: Some(global_layer),
            object_id: None,
            message: format!(
                "support-planner cap: max_branches_per_layer cap exceeded: dropped_count={dropped_count} kept_count={cap}"
            ),
        });
    }

    Ok(())
}
