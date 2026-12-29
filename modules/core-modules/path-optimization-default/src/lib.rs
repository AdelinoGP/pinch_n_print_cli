// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/GCode/SeamPlacer.cpp
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Default path-optimization core module.
//!
//! Implements `LayerModule::run_path_optimization` for the canonical
//! `Layer::PathOptimization` stage (docs/04 §Fixed Stage Order).
//!
//! # Travel retract/no-retract policy (packet-15)
//!
//! This module is the canonical decision surface for live travel retraction:
//! - Inter-region travel (moving from one `PerimeterRegionView` to the next)
//!   is classified as **external** → emit Retract + ZHop (if `z_hop > 0`)
//!   + travel Move + Unretract (OrcaSlicer canonical order: lift before travel).
//! - Intra-region travel (within the same `PerimeterRegionView`) is classified
//!   as **internal** → suppress retraction.
//!
//! `DefaultGCodeEmitter` (packet-11) serialises whatever commands this module
//! emits; it does not own the retract/no-retract decision.

#![warn(missing_docs)]
#![warn(unused_imports)]

use slicer_ir::{
    ConfigValue, ConfigView, ExPolygon, ExtrusionRole, Polygon, RegionKey, RetractMode,
};
use slicer_sdk::error::ModuleError;
use slicer_sdk::layer_collection_builder::LayerCollectionBuilder;
use slicer_sdk::postpass_builders::{GcodeMoveCmd, GcodeOutputBuilder};
use slicer_sdk::slicer_module;
use slicer_sdk::traits::LayerModule;
use slicer_sdk::views::OrderedEntityView;
use slicer_sdk::views::PerimeterRegionView;

const DEFAULT_RETRACTION_LENGTH: f32 = 0.8;
const DEFAULT_RETRACTION_SPEED: f32 = 30.0;
const DEFAULT_Z_HOP: f32 = 0.4;

struct NearestNeighborCandidate {
    indices: Vec<u32>,
    start_x: f32,
    start_y: f32,
    end_x: f32,
    end_y: f32,
}

/// Deterministically permutes `entities` using a greedy nearest-neighbor
/// heuristic starting from position (0.0, 0.0).
///
/// At each step the unvisited candidate whose start point (x, y) is nearest
/// (Euclidean distance) to the current cursor position is selected. When two
/// candidates are equidistant within 0.001 mm, ties go to the lower candidate
/// index. After selection the cursor
/// advances to the picked entity's `end_point`. The reversal flag is always
/// `false`.
fn nearest_neighbor_permutation(entities: &[NearestNeighborCandidate]) -> Vec<(usize, bool)> {
    let n = entities.len();
    if n == 0 {
        return Vec::new();
    }
    if n == 1 {
        return vec![(0, false)];
    }

    let mut result = Vec::with_capacity(n);
    let mut used = vec![false; n];
    let mut cur_x: f32 = 0.0;
    let mut cur_y: f32 = 0.0;

    for _ in 0..n {
        let mut best_idx = usize::MAX;
        let mut best_dist = f32::INFINITY;

        for (i, view) in entities.iter().enumerate() {
            if used[i] {
                continue;
            }
            let (sx, sy) = (view.start_x, view.start_y);
            let dx = sx - cur_x;
            let dy = sy - cur_y;
            let dist = (dx * dx + dy * dy).sqrt();

            let better = if best_idx == usize::MAX {
                true
            } else if (dist - best_dist).abs() < 0.001 {
                i < best_idx
            } else {
                dist < best_dist
            };

            if better {
                best_idx = i;
                best_dist = dist;
            }
        }

        used[best_idx] = true;
        let (nx, ny) = (entities[best_idx].end_x, entities[best_idx].end_y);
        cur_x = nx;
        cur_y = ny;
        result.push((best_idx, false));
    }

    result
}

fn coalesce_locked_candidates(entities: &[&OrderedEntityView]) -> Vec<NearestNeighborCandidate> {
    let mut candidates = Vec::new();
    let mut index = 0;
    while index < entities.len() {
        let entity = entities[index];
        let lock = entity.order_lock;
        let end = if let Some(lock) = lock {
            let mut end = index + 1;
            while end < entities.len() && entities[end].order_lock == Some(lock) {
                end += 1;
            }
            end
        } else {
            index + 1
        };
        let last = entities[end - 1];
        candidates.push(NearestNeighborCandidate {
            indices: entities[index..end]
                .iter()
                .map(|entity| entity.original_index)
                .collect(),
            start_x: entity.start_point.x,
            start_y: entity.start_point.y,
            end_x: last.end_point.x,
            end_y: last.end_point.y,
        });
        index = end;
    }
    candidates
}

/// Extracts the tool index from an OrderedEntityView.
///
/// Tool index is a first-class field since the region_id↔tool split;
/// `region_key.region_id` is now a pure region identity (do not read it here).
fn tool_index_of(entity: &OrderedEntityView) -> u32 {
    entity.tool_index
}

/// Deterministic inclusive segment–segment intersection test in millimetres
/// (`travel_segment_inside_expolygon` boundary check).
fn segments_intersect(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    const EPS: f64 = 1e-9;
    let orient = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> f64 {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let sign = |value: f64| -> i8 {
        if value > EPS {
            1
        } else if value < -EPS {
            -1
        } else {
            0
        }
    };
    let on_segment = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| -> bool {
        r.0 >= p.0.min(q.0) - EPS
            && r.0 <= p.0.max(q.0) + EPS
            && r.1 >= p.1.min(q.1) - EPS
            && r.1 <= p.1.max(q.1) + EPS
    };
    let o1 = sign(orient(a, b, c));
    let o2 = sign(orient(a, b, d));
    let o3 = sign(orient(c, d, a));
    let o4 = sign(orient(c, d, b));
    if o1 * o2 < 0 && o3 * o4 < 0 {
        return true;
    }
    (o1 == 0 && on_segment(a, b, c))
        || (o2 == 0 && on_segment(a, b, d))
        || (o3 == 0 && on_segment(c, d, a))
        || (o4 == 0 && on_segment(c, d, b))
}

/// Full segment containment in one `ExPolygon` (packet orca-feature-gaps_24).
///
/// Both endpoints must lie inside the outer contour and outside every hole,
/// and the travel segment must not intersect any contour or hole boundary
/// edge. Ring points convert through [`Point2::to_mm`]; point classification
/// uses [`slicer_ir::point_in_polygon_winding`] / [`slicer_ir::point_in_contour_winding`].
fn travel_segment_inside_expolygon(
    start: (f64, f64),
    end: (f64, f64),
    expolygon: &ExPolygon,
) -> bool {
    if expolygon.contour.points.len() < 3 {
        return false;
    }
    if !slicer_ir::point_in_polygon_winding(expolygon, start.0, start.1, 0.0)
        || !slicer_ir::point_in_polygon_winding(expolygon, end.0, end.1, 0.0)
    {
        return false;
    }
    for hole in &expolygon.holes {
        if hole.points.len() >= 3
            && (slicer_ir::point_in_contour_winding(hole, start.0, start.1, 0.0)
                || slicer_ir::point_in_contour_winding(hole, end.0, end.1, 0.0))
        {
            return false;
        }
    }
    let hits_ring = |ring: &Polygon| -> bool {
        let point_count = ring.points.len();
        if point_count < 2 {
            return false;
        }
        for (index, point) in ring.points.iter().enumerate() {
            let (ax, ay) = point.to_mm();
            let (bx, by) = ring.points[(index + 1) % point_count].to_mm();
            if segments_intersect(
                start,
                end,
                (f64::from(ax), f64::from(ay)),
                (f64::from(bx), f64::from(by)),
            ) {
                return true;
            }
        }
        false
    };
    if hits_ring(&expolygon.contour) {
        return false;
    }
    !expolygon.holes.iter().any(hits_ring)
}

/// Tool change record emitted at a tool-index boundary during path optimization.
#[derive(Debug, Clone, Copy)]
struct ToolChangeRecord {
    /// Entity index in the final permutation after which this change occurs.
    after_entity_index: u32,
    from_tool: u32,
    to_tool: u32,
}

/// Default path-optimization module.
///
/// Cross-layer tool ordering (avoiding redundant layer-boundary T emissions)
/// is handled by the host's gcode emitter, which post-processes entity order
/// before emission. This module always emits clusters in ascending tool order.
pub struct PathOptimizationDefault {
    emit_layer_markers: bool,
    retraction_length: f32,
    retraction_speed: f32,
    z_hop: f32,
    retract_mode: RetractMode,
    /// Canonical `reduce_infill_retraction` (`GCode::needs_retraction` in
    /// `GCode.cpp`): skip internal-travel retraction when the travel segment
    /// lies fully inside the destination region's sparse-infill area.
    reduce_infill_retraction: bool,
    /// Canonical `sparse_infill_density` percent magnitude (default 20).
    sparse_infill_density: f32,
}

impl Default for PathOptimizationDefault {
    fn default() -> Self {
        Self {
            emit_layer_markers: true,
            retraction_length: DEFAULT_RETRACTION_LENGTH,
            retraction_speed: DEFAULT_RETRACTION_SPEED,
            z_hop: DEFAULT_Z_HOP,
            retract_mode: RetractMode::default(),
            reduce_infill_retraction: false,
            sparse_infill_density: 20.0,
        }
    }
}

impl PathOptimizationDefault {
    /// Wall-loop print order (inner-before-outer vs. outer-before-inner) is owned by
    /// the perimeter modules per ADR-0011; this priority is fixed, not config-driven.
    fn role_group(&self, role: &ExtrusionRole) -> u32 {
        match role {
            ExtrusionRole::Skirt => 0,
            ExtrusionRole::InnerWall => 1,
            ExtrusionRole::OuterWall | ExtrusionRole::OverhangPerimeter => 2,
            ExtrusionRole::ThinWall => 3,
            ExtrusionRole::BottomSolidInfill
            | ExtrusionRole::TopSolidInfill
            | ExtrusionRole::SparseInfill
            | ExtrusionRole::BridgeInfill => 4,
            ExtrusionRole::Ironing => 5,
            ExtrusionRole::SupportMaterial => 6,
            ExtrusionRole::SupportInterface => 7,
            ExtrusionRole::WipeTower | ExtrusionRole::PrimeTower => 8,
            ExtrusionRole::Custom(_) => 9,
            ExtrusionRole::GapFill => 4,
            _ => 9,
        }
    }

    fn is_wall(role: &ExtrusionRole) -> bool {
        matches!(
            role,
            ExtrusionRole::InnerWall | ExtrusionRole::OuterWall | ExtrusionRole::OverhangPerimeter
        )
    }

    fn group_then_nearest_neighbor(
        &self,
        entities: &[OrderedEntityView],
    ) -> (Vec<(u32, bool)>, Vec<ToolChangeRecord>) {
        if entities.is_empty() {
            return (Vec::new(), Vec::new());
        }

        // ADR-0062: paths sharing an `order_lock` tag are an atomic, contiguous,
        // forward-direction sequence, whatever their tool or role. The host
        // (`validate_entity_order_locks`, `slicer-runtime/src/layer_executor.rs`)
        // rejects a proposal that splits one, so a locked block is formed into a
        // unit BEFORE partitioning and the whole unit is assigned to the
        // partition (tool cluster, wall-vs-role-group) of its FIRST member.
        // Units are maximal runs of equal `Some(order_lock)` adjacent in staged
        // input order (the host's own adjacency rule); unlocked entities are
        // singleton units. Candidate start/end are the first member's start and
        // the last member's end.
        let all_entities: Vec<&OrderedEntityView> = entities.iter().collect();
        let units = coalesce_locked_candidates(&all_entities);

        let mut tool_clusters: std::collections::BTreeMap<u32, Vec<NearestNeighborCandidate>> =
            std::collections::BTreeMap::new();
        for unit in units {
            let first = &entities[unit.indices[0] as usize];
            tool_clusters
                .entry(tool_index_of(first))
                .or_default()
                .push(unit);
        }

        let mut final_permutation: Vec<(u32, bool)> = Vec::with_capacity(entities.len());
        for cluster_units in tool_clusters.into_values() {
            // Perimeter modules commit the wall sequence before this stage. The
            // path-optimization view intentionally has no perimeter index, so
            // wall units must remain in their staged relative order. Travel
            // optimization still applies to the non-wall role groups.
            let mut walls: Vec<NearestNeighborCandidate> = Vec::new();
            let mut role_groups: std::collections::BTreeMap<u32, Vec<NearestNeighborCandidate>> =
                std::collections::BTreeMap::new();
            for unit in cluster_units {
                let first = &entities[unit.indices[0] as usize];
                if Self::is_wall(&first.role) {
                    walls.push(unit);
                } else {
                    role_groups
                        .entry(self.role_group(&first.role))
                        .or_default()
                        .push(unit);
                }
            }

            for (&group, candidates) in &role_groups {
                if group >= 1 {
                    break;
                }
                for (candidate_idx, reversal) in nearest_neighbor_permutation(candidates) {
                    for &orig_idx in &candidates[candidate_idx].indices {
                        final_permutation.push((orig_idx, reversal));
                    }
                }
            }
            for unit in walls {
                for orig_idx in unit.indices {
                    final_permutation.push((orig_idx, false));
                }
            }
            for (&group, candidates) in &role_groups {
                if group < 1 {
                    continue;
                }
                for (candidate_idx, reversal) in nearest_neighbor_permutation(candidates) {
                    for &orig_idx in &candidates[candidate_idx].indices {
                        final_permutation.push((orig_idx, reversal));
                    }
                }
            }
        }

        let mut tool_change_records: Vec<ToolChangeRecord> = Vec::new();
        let mut prev_tool = None;
        let mut prev_global_pos = 0usize;

        for (global_pos, &(orig_idx, _)) in final_permutation.iter().enumerate() {
            let current_tool = tool_index_of(&entities[orig_idx as usize]);
            if let Some(prev) = prev_tool {
                if current_tool != prev {
                    tool_change_records.push(ToolChangeRecord {
                        after_entity_index: prev_global_pos as u32,
                        from_tool: prev,
                        to_tool: current_tool,
                    });
                }
            }
            prev_tool = Some(current_tool);
            prev_global_pos = global_pos;
        }

        (final_permutation, tool_change_records)
    }

    /// Canonical `GCode::needs_retraction` (`GCode.cpp`) suppression predicate:
    /// skip the retract/unretract/Z-hop pair iff
    /// `!is_perimeter(role) && reduce_infill_retraction && sparse_infill_density > 0
    ///  && travel_inside_internal_regions(...)`.
    ///
    /// The port reads the destination region's `sparse_infill_area()` and
    /// additionally requires an exact `RegionKey` match between the two
    /// consecutive entities.
    #[allow(clippy::too_many_arguments)]
    fn should_suppress_retraction(
        &self,
        start: (f64, f64),
        end: (f64, f64),
        previous_key: &RegionKey,
        destination_key: &RegionKey,
        destination_role: &ExtrusionRole,
        regions: &[PerimeterRegionView],
    ) -> bool {
        if !self.reduce_infill_retraction || self.sparse_infill_density <= 0.0 {
            return false;
        }
        if previous_key != destination_key {
            return false;
        }
        if matches!(
            destination_role,
            ExtrusionRole::OuterWall
                | ExtrusionRole::InnerWall
                | ExtrusionRole::ThinWall
                | ExtrusionRole::OverhangPerimeter
        ) {
            return false;
        }
        let Some(destination_region) = regions.iter().find(|region| {
            region.object_id() == &destination_key.object_id
                && *region.region_id() == destination_key.region_id
                && region.variant_chain() == destination_key.variant_chain.as_slice()
        }) else {
            return false;
        };
        destination_region
            .sparse_infill_area()
            .iter()
            .any(|area| travel_segment_inside_expolygon(start, end, area))
    }

    /// Emit the configured travel retract sequence for one consecutive
    /// ordered-entity transition unless `reduce_infill_retraction` suppresses
    /// it. Order: Retract → ZHop (when configured) → travel Move → Unretract.
    #[allow(clippy::too_many_arguments)]
    fn emit_travel_transition(
        &self,
        start: (f64, f64),
        end: (f64, f64),
        previous_key: &RegionKey,
        destination_key: &RegionKey,
        destination_role: &ExtrusionRole,
        regions: &[PerimeterRegionView],
        output: &mut GcodeOutputBuilder,
    ) -> Result<(), ModuleError> {
        if self.should_suppress_retraction(
            start,
            end,
            previous_key,
            destination_key,
            destination_role,
            regions,
        ) {
            return Ok(());
        }
        output
            .push_retract(
                self.retraction_length,
                self.retraction_speed,
                self.retract_mode,
            )
            .map_err(|e| ModuleError::fatal(2, e))?;
        // ZHop before the travel move (OrcaSlicer canonical: lift, then move).
        if self.z_hop > 0.0 {
            output
                .push_z_hop(0, self.z_hop)
                .map_err(|e| ModuleError::fatal(3, e))?;
        }
        output
            .push_move(GcodeMoveCmd::new(
                Some(end.0 as f32),
                Some(end.1 as f32),
                None,
                None,
                None,
                ExtrusionRole::Custom("travel".to_string()),
            ))
            .map_err(|e| ModuleError::fatal(4, e))?;
        output
            .push_unretract(
                self.retraction_length,
                self.retraction_speed,
                self.retract_mode,
            )
            .map_err(|e| ModuleError::fatal(5, e))?;
        Ok(())
    }
}

#[slicer_module]
impl LayerModule for PathOptimizationDefault {
    fn from_config(config: &ConfigView) -> Result<Self, ModuleError> {
        // Required read (packet 06 fail-closed semantics): the registry seeds
        // the manifest default (`true`) into a bound view, so absence is a
        // contract violation, not a configurable fallback.
        let emit_layer_markers = config.require_bool("path_optimization_emit_layer_markers")?;
        // The retraction keys keep their `DEFAULT_*` computed fallbacks: those
        // constants are pipeline defaults the manifest mirrors, and the
        // registry seeds the declared defaults into bound views.
        let retraction_length = match config.get("retraction_length") {
            Some(ConfigValue::Float(f)) => *f as f32,
            _ => DEFAULT_RETRACTION_LENGTH,
        };
        let retraction_speed = match config.get("retraction_speed") {
            Some(ConfigValue::Float(f)) => *f as f32,
            _ => DEFAULT_RETRACTION_SPEED,
        };
        let z_hop = match config.get("z_hop") {
            Some(ConfigValue::Float(f)) => *f as f32,
            _ => DEFAULT_Z_HOP,
        };
        let retract_mode = match config.get("retract_mode") {
            Some(ConfigValue::String(s)) => match s.as_str() {
                "gcode" => RetractMode::Gcode,
                "firmware" => RetractMode::Firmware,
                other => {
                    return Err(ModuleError::fatal(
                        8,
                        format!("invalid retract_mode '{other}'; expected 'gcode' or 'firmware'"),
                    ));
                }
            },
            _ => RetractMode::default(),
        };
        let reduce_infill_retraction = config.get_bool("reduce_infill_retraction").unwrap_or(false);
        let sparse_infill_density = match config.get("sparse_infill_density") {
            Some(ConfigValue::Float(value)) => *value as f32,
            Some(ConfigValue::Int(value)) => *value as f32,
            Some(ConfigValue::Percent(value)) => *value as f32,
            Some(ConfigValue::FloatOrPercent { value, .. }) => *value as f32,
            _ => 20.0,
        };
        Ok(Self {
            emit_layer_markers,
            retraction_length,
            retraction_speed,
            z_hop,
            retract_mode,
            reduce_infill_retraction,
            sparse_infill_density,
        })
    }

    fn run_path_optimization(
        &self,
        layer_index: u32,
        regions: &[PerimeterRegionView],
        output: &mut GcodeOutputBuilder,
        collection: &mut LayerCollectionBuilder,
        _config: &ConfigView,
    ) -> Result<(), ModuleError> {
        let snapshot = collection.get_ordered_entities();
        let pending_order = if snapshot.is_empty() {
            None
        } else {
            let (items, tool_changes) = self.group_then_nearest_neighbor(snapshot);
            for record in tool_changes {
                output
                    .push_tool_change(record.after_entity_index, record.from_tool, record.to_tool)
                    .map_err(|e| ModuleError::fatal(7, e))?;
            }
            Some(items)
        };

        if self.emit_layer_markers {
            let region_count = regions.len();
            let entity_count: usize = regions.iter().map(|r| r.wall_loops().len()).sum();
            output
                .push_comment(format!(
                    "path-optimization layer {layer_index} regions={region_count} entities={entity_count}"
                ))
                .map_err(|e| ModuleError::fatal(1, e))?;
        }

        // Emit inter-layer travel retract for any non-first layer (packet 34, Issue #1).
        // Without this, single-region per-layer prints (e.g. Benchy perimeters) emit zero
        // retracts in the live G-code path. Safer-variant first cut: retract → unretract
        // only (no z-hop, no travel move) since the layer planner already handles the
        // Z transition and the move to the first entity start.
        if layer_index > 0
            && regions
                .first()
                .and_then(|r| r.wall_loops().first())
                .and_then(|w| w.path.points.first())
                .is_some()
        {
            output
                .push_retract(
                    self.retraction_length,
                    self.retraction_speed,
                    self.retract_mode,
                )
                .map_err(|e| ModuleError::fatal(8, e))?;
            output
                .push_unretract(
                    self.retraction_length,
                    self.retraction_speed,
                    self.retract_mode,
                )
                .map_err(|e| ModuleError::fatal(9, e))?;
        }

        // Ordered-entity travel retract decisions (packet orca-feature-gaps_24,
        // canonical `GCode::needs_retraction` in `GCode.cpp`). Evaluate each
        // consecutive ordered-entity transition (`end_point` → `start_point`)
        // against the destination region's `sparse_infill_area()`. When no
        // ordered-entity snapshot is staged (legacy unit fixtures), the
        // regions' wall loops stand in as the ordered entity sequence.
        if !snapshot.is_empty() {
            for pair in snapshot.windows(2) {
                let previous = &pair[0];
                let destination = &pair[1];
                self.emit_travel_transition(
                    (
                        f64::from(previous.end_point.x),
                        f64::from(previous.end_point.y),
                    ),
                    (
                        f64::from(destination.start_point.x),
                        f64::from(destination.start_point.y),
                    ),
                    &previous.region_key,
                    &destination.region_key,
                    &destination.role,
                    regions,
                    output,
                )?;
            }
        } else {
            struct PseudoEntity {
                start: (f64, f64),
                end: (f64, f64),
                role: ExtrusionRole,
                region_key: RegionKey,
            }
            let mut pseudo_entities: Vec<PseudoEntity> = Vec::new();
            for region in regions {
                let key = RegionKey {
                    global_layer_index: layer_index,
                    object_id: region.object_id().clone(),
                    region_id: *region.region_id(),
                    variant_chain: region.variant_chain().to_vec(),
                };
                for wall_loop in region.wall_loops() {
                    let Some(first) = wall_loop.path.points.first() else {
                        continue;
                    };
                    let Some(last) = wall_loop.path.points.last() else {
                        continue;
                    };
                    pseudo_entities.push(PseudoEntity {
                        start: (f64::from(first.x), f64::from(first.y)),
                        end: (f64::from(last.x), f64::from(last.y)),
                        role: wall_loop.path.role.clone(),
                        region_key: key.clone(),
                    });
                }
            }
            for pair in pseudo_entities.windows(2) {
                let previous = &pair[0];
                let destination = &pair[1];
                self.emit_travel_transition(
                    previous.end,
                    destination.start,
                    &previous.region_key,
                    &destination.region_key,
                    &destination.role,
                    regions,
                    output,
                )?;
            }
        }

        if let Some(items) = pending_order {
            collection
                .set_entity_order(items)
                .map_err(|e| ModuleError::fatal(6, e))?;
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{Point3WithWidth, RegionKey};
    use slicer_sdk::layer_collection_builder::LayerCollectionBuilder;
    use slicer_sdk::postpass_builders::GcodeOutputBuilder;
    use slicer_sdk::traits::LayerModule;
    use std::collections::HashMap;

    #[test]
    fn defaults_emit_layer_markers_true() {
        // Declared key (path-optimization-default.toml) seeded at its
        // manifest default, mirroring the production `seed_registry_defaults`
        // step; the empty-map probe now behaves like a bound view.
        let config = ConfigView::from_map(HashMap::from([(
            "path_optimization_emit_layer_markers".to_string(),
            ConfigValue::Bool(true),
        )]));
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        assert!(module.emit_layer_markers);
    }

    #[test]
    fn explicit_false_config_disables_markers() {
        let mut fields: HashMap<String, ConfigValue> = HashMap::new();
        fields.insert(
            "path_optimization_emit_layer_markers".into(),
            ConfigValue::Bool(false),
        );
        let config = ConfigView::from_map(fields);
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        assert!(!module.emit_layer_markers);
    }

    #[test]
    fn disabled_markers_emit_no_comments() {
        let mut fields: HashMap<String, ConfigValue> = HashMap::new();
        fields.insert(
            "path_optimization_emit_layer_markers".into(),
            ConfigValue::Bool(false),
        );
        let config = ConfigView::from_map(fields);
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        let mut output = GcodeOutputBuilder::new();
        let mut collection = LayerCollectionBuilder::new();

        module
            .run_path_optimization(3, &[], &mut output, &mut collection, &config)
            .expect("path optimization should succeed with markers disabled");

        assert!(
            output.commands().is_empty(),
            "emit_layer_markers=false must suppress all marker comments"
        );
    }

    #[test]
    fn path_optimization_processes_pre_ordered_entity_sequence() {
        // Verifies the module correctly processes a pre-ordered PerimeterRegionView
        // list (the host ordering helper guarantees this order before dispatch).
        // With emit_layer_markers=true and an empty regions list the module emits
        // one marker comment referencing layer 0 with 0 regions and 0 entities.
        // The declared key is seeded at its manifest default (production
        // `seed_registry_defaults` step).
        let config = ConfigView::from_map(HashMap::from([(
            "path_optimization_emit_layer_markers".to_string(),
            ConfigValue::Bool(true),
        )]));
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        let mut output = GcodeOutputBuilder::new();
        let mut collection = LayerCollectionBuilder::new();

        module
            .run_path_optimization(0, &[], &mut output, &mut collection, &config)
            .expect("path optimization must succeed on a pre-ordered (empty) entity list");

        assert_eq!(
            output.commands().len(),
            1,
            "one marker comment expected for a pre-ordered layer with no entities"
        );
    }

    #[test]
    fn retraction_length_read_from_config() {
        let mut fields: HashMap<String, ConfigValue> = HashMap::new();
        fields.insert("retraction_length".into(), ConfigValue::Float(1.5));
        fields.insert(
            "path_optimization_emit_layer_markers".into(),
            ConfigValue::Bool(true),
        );
        let config = ConfigView::from_map(fields);
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        assert!(
            (module.retraction_length - 1.5_f32).abs() < 1e-4,
            "retraction_length must be read from config"
        );
    }

    #[test]
    fn retraction_speed_read_from_config() {
        // Ticket 101 renamed `retract_speed` -> `retraction_speed`; this pin
        // fails if the read site reverts, which the module suite otherwise
        // could not see (the read has a silent in-code fallback).
        let mut fields: HashMap<String, ConfigValue> = HashMap::new();
        fields.insert("retraction_speed".into(), ConfigValue::Float(40.0));
        fields.insert(
            "path_optimization_emit_layer_markers".into(),
            ConfigValue::Bool(true),
        );
        let config = ConfigView::from_map(fields);
        let module = PathOptimizationDefault::from_config(&config).unwrap();
        assert!(
            (module.retraction_speed - 40.0_f32).abs() < 1e-4,
            "retraction_speed must be read from config"
        );
    }

    fn make_entity(original_index: u32, role: ExtrusionRole, x: f32, y: f32) -> OrderedEntityView {
        OrderedEntityView {
            original_index,
            tool_index: 0,
            order_lock: None,
            region_key: RegionKey {
                global_layer_index: 0,
                object_id: "test".to_string(),
                region_id: 0,
                variant_chain: Vec::new(),
            },
            role,
            start_point: Point3WithWidth {
                x,
                y,
                z: 0.0,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            },
            end_point: Point3WithWidth {
                x,
                y,
                z: 0.0,
                width: 0.4,
                flow_factor: 1.0,
                overhang_quartile: None,
                dist_to_top_mm: 0.0,
                overhang_distance_mm: None,
            },
            point_count: 0,
        }
    }

    fn make_locked_entity(
        original_index: u32,
        role: ExtrusionRole,
        start: (f32, f32),
        end: (f32, f32),
        order_lock: u64,
    ) -> OrderedEntityView {
        let mut entity = make_entity(original_index, role, start.0, start.1);
        entity.end_point.x = end.0;
        entity.end_point.y = end.1;
        entity.order_lock = Some(order_lock);
        entity
    }

    #[test]
    fn locked_block_is_single_non_reversible_candidate() {
        let entities = vec![
            make_locked_entity(
                0,
                ExtrusionRole::SparseInfill,
                (100.0, 0.0),
                (110.0, 0.0),
                7,
            ),
            make_locked_entity(1, ExtrusionRole::SparseInfill, (0.0, 0.0), (10.0, 0.0), 7),
            make_entity(2, ExtrusionRole::SparseInfill, 200.0, 0.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);

        assert_eq!(perm, vec![(0, false), (1, false), (2, false)]);
    }

    #[test]
    fn locked_block_never_split_or_reversed() {
        let entities = vec![
            make_locked_entity(
                0,
                ExtrusionRole::SparseInfill,
                (100.0, 0.0),
                (110.0, 0.0),
                9,
            ),
            make_locked_entity(1, ExtrusionRole::SparseInfill, (0.0, 0.0), (10.0, 0.0), 9),
            make_entity(2, ExtrusionRole::SparseInfill, 200.0, 0.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);

        assert_eq!(perm[0..2], [(0, false), (1, false)]);
        assert_eq!(
            perm.iter().map(|&(index, _)| index).collect::<Vec<_>>(),
            [0, 1, 2]
        );
        assert!(perm.iter().all(|&(_, reversed)| !reversed));
    }

    /// Regression: ADR-0062 locked blocks that span role groups or tools.
    ///
    /// Root cause: `group_then_nearest_neighbor` partitioned entities by tool
    /// cluster and role group BEFORE coalescing locked runs, so a valid
    /// contiguous block whose members fell into different partitions was split
    /// (the host's `validate_entity_order_locks` then rejects the proposal
    /// with `locked block N was interleaved or reordered`).
    ///
    /// Failing input on the pre-fix code: a same-region two-entity lock tag 5 on
    /// `[SparseInfill (group 4), Ironing (group 5)]` followed by an unrelated
    /// `SparseInfill` produced `[0, 2, 1]`; a lock tag 6 on `[tool 0, tool 1]`
    /// followed by one unlocked entity per tool produced `[0, 2, 1, 3]`.
    #[test]
    fn cross_role_and_cross_tool_locked_blocks_stay_adjacent_and_forward() {
        let module = PathOptimizationDefault::default();

        let cross_role = vec![
            make_locked_entity(1, ExtrusionRole::Ironing, (0.0, 0.0), (1.0, 0.0), 5),
            make_entity(2, ExtrusionRole::SparseInfill, 50.0, 0.0),
        ];
        let mut cross_role_all = vec![make_locked_entity(
            0,
            ExtrusionRole::SparseInfill,
            (0.0, 0.0),
            (1.0, 0.0),
            5,
        )];
        cross_role_all.extend(cross_role);
        let (perm, _changes) = module.group_then_nearest_neighbor(&cross_role_all);
        assert_eq!(
            perm,
            vec![(0, false), (1, false), (2, false)],
            "tag 5 spans role groups 4 and 5 and must stay adjacent, forward, unreversed"
        );

        let mut tool_one =
            make_locked_entity(1, ExtrusionRole::SparseInfill, (2.0, 0.0), (3.0, 0.0), 6);
        tool_one.tool_index = 1;
        let mut unlocked_tool_one = make_entity(3, ExtrusionRole::SparseInfill, 60.0, 0.0);
        unlocked_tool_one.tool_index = 1;
        let cross_tool = vec![
            make_locked_entity(0, ExtrusionRole::SparseInfill, (0.0, 0.0), (1.0, 0.0), 6),
            tool_one,
            make_entity(2, ExtrusionRole::SparseInfill, 50.0, 0.0),
            unlocked_tool_one,
        ];
        let (perm, changes) = module.group_then_nearest_neighbor(&cross_tool);
        assert_eq!(
            perm,
            vec![(0, false), (1, false), (2, false), (3, false)],
            "tag 6 spans tools 0 and 1: the block is placed whole in its first member's cluster"
        );
        assert_eq!(
            changes
                .iter()
                .map(|c| (c.after_entity_index, c.from_tool, c.to_tool))
                .collect::<Vec<_>>(),
            vec![(0, 0, 1), (1, 1, 0), (2, 0, 1)],
            "tool-change records are derived from the final permutation"
        );
    }

    #[test]
    fn all_none_locks_neutrality() {
        let entities = vec![
            make_entity(0, ExtrusionRole::SparseInfill, 10.0, 0.0),
            make_entity(1, ExtrusionRole::SparseInfill, 0.0, 0.0),
            make_entity(2, ExtrusionRole::SparseInfill, 100.0, 0.0),
        ];
        let module = PathOptimizationDefault::default();

        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);

        assert_eq!(perm, vec![(1, false), (0, false), (2, false)]);
    }

    // ------------------------------------------------------------------
    // Role-ordering tests (TDD red step for packet 61)
    // ------------------------------------------------------------------

    #[test]
    fn role_orders_inner_before_outer() {
        let entities = vec![
            make_entity(0, ExtrusionRole::InnerWall, 0.0, 100.0),
            make_entity(1, ExtrusionRole::OuterWall, 0.0, 10.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);
        assert!(
            entities[perm[0].0 as usize].role == ExtrusionRole::InnerWall,
            "InnerWall must precede OuterWall (role-priority ordering)"
        );
    }

    #[test]
    fn role_orders_walls_before_infill() {
        let entities = vec![
            make_entity(0, ExtrusionRole::InnerWall, 0.0, 100.0),
            make_entity(1, ExtrusionRole::SparseInfill, 0.0, 5.0),
            make_entity(2, ExtrusionRole::TopSolidInfill, 0.0, 20.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);
        let first_role = &entities[perm[0].0 as usize].role;
        assert!(
            matches!(first_role, ExtrusionRole::InnerWall),
            "First entity must be a wall role, got {:?}",
            first_role
        );
    }

    #[test]
    fn role_chains_infill_together() {
        let entities = vec![
            make_entity(0, ExtrusionRole::SparseInfill, 0.0, 5.0),
            make_entity(1, ExtrusionRole::BridgeInfill, 0.0, 100.0),
            make_entity(2, ExtrusionRole::TopSolidInfill, 0.0, 20.0),
            make_entity(3, ExtrusionRole::InnerWall, 0.0, 10.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);
        let infill_positions: Vec<usize> = perm
            .iter()
            .enumerate()
            .filter(|(_, &(idx, _))| {
                matches!(
                    entities[idx as usize].role,
                    ExtrusionRole::SparseInfill
                        | ExtrusionRole::BridgeInfill
                        | ExtrusionRole::TopSolidInfill
                )
            })
            .map(|(i, _)| i)
            .collect();
        for i in 1..infill_positions.len() {
            assert_eq!(
                infill_positions[i],
                infill_positions[i - 1] + 1,
                "Infill entities must be consecutive, not interleaved with other roles"
            );
        }
    }

    #[test]
    fn role_handles_all_extrusion_roles() {
        let roles = [
            ExtrusionRole::Skirt,
            ExtrusionRole::InnerWall,
            ExtrusionRole::OuterWall,
            ExtrusionRole::ThinWall,
            ExtrusionRole::SparseInfill,
            ExtrusionRole::BridgeInfill,
            ExtrusionRole::BottomSolidInfill,
            ExtrusionRole::TopSolidInfill,
            ExtrusionRole::SupportMaterial,
            ExtrusionRole::SupportInterface,
            ExtrusionRole::Ironing,
            ExtrusionRole::WipeTower,
            ExtrusionRole::PrimeTower,
            ExtrusionRole::Custom("test".to_string()),
        ];
        let module = PathOptimizationDefault::default();
        for role in &roles {
            let _group = module.role_group(role);
        }
    }

    #[test]
    fn role_preserves_global_sequence() {
        // Positions are decreasing from origin so nearest-neighbor picks
        // highest-group entities first — the assertion will fail until
        // role-aware grouping is implemented.
        let entities = [
            make_entity(0, ExtrusionRole::Skirt, 0.0, 500.0),
            make_entity(1, ExtrusionRole::InnerWall, 0.0, 400.0),
            make_entity(2, ExtrusionRole::OuterWall, 0.0, 300.0),
            make_entity(3, ExtrusionRole::ThinWall, 0.0, 200.0),
            make_entity(4, ExtrusionRole::SparseInfill, 0.0, 100.0),
            make_entity(5, ExtrusionRole::Ironing, 0.0, 50.0),
            make_entity(6, ExtrusionRole::SupportMaterial, 0.0, 10.0),
            make_entity(7, ExtrusionRole::SupportInterface, 0.0, 5.0),
            make_entity(8, ExtrusionRole::WipeTower, 0.0, 1.0),
            make_entity(9, ExtrusionRole::Custom("seq".to_string()), 0.0, 0.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm, _changes) = module.group_then_nearest_neighbor(&entities);
        let groups: Vec<u32> = perm
            .iter()
            .map(|&(idx, _)| module.role_group(&entities[idx as usize].role))
            .collect();
        for i in 1..groups.len() {
            assert!(
                groups[i] >= groups[i - 1],
                "Role groups must be non-decreasing: group {} < group {} at position {}",
                groups[i],
                groups[i - 1],
                i
            );
        }
    }

    #[test]
    fn role_ordering_is_deterministic() {
        let entities = vec![
            make_entity(0, ExtrusionRole::InnerWall, 0.0, 100.0),
            make_entity(1, ExtrusionRole::OuterWall, 0.0, 10.0),
        ];
        let module = PathOptimizationDefault::default();
        let (perm1, _changes1) = module.group_then_nearest_neighbor(&entities);
        let (perm2, _changes2) = module.group_then_nearest_neighbor(&entities);
        assert_eq!(
            perm1, perm2,
            "permutation must be byte-identical across runs"
        );
    }

    #[test]
    fn committed_wall_sequence_is_not_reordered_by_role_priority() {
        let module = PathOptimizationDefault::default();
        for committed_roles in [
            vec![
                ExtrusionRole::InnerWall,
                ExtrusionRole::InnerWall,
                ExtrusionRole::OuterWall,
            ],
            vec![
                ExtrusionRole::OuterWall,
                ExtrusionRole::InnerWall,
                ExtrusionRole::InnerWall,
            ],
            vec![
                ExtrusionRole::InnerWall,
                ExtrusionRole::OuterWall,
                ExtrusionRole::InnerWall,
            ],
        ] {
            let entities: Vec<_> = committed_roles
                .into_iter()
                .enumerate()
                .map(|(index, role)| {
                    make_entity(index as u32, role, 100.0 - index as f32 * 10.0, 0.0)
                })
                .collect();
            let (perm, _changes) = module.group_then_nearest_neighbor(&entities);
            let wall_indices: Vec<u32> = perm
                .iter()
                .map(|&(index, _)| index)
                .filter(|index| {
                    matches!(
                        entities[*index as usize].role,
                        ExtrusionRole::InnerWall | ExtrusionRole::OuterWall
                    )
                })
                .collect();
            let expected: Vec<u32> = (0..entities.len() as u32).collect();
            assert_eq!(wall_indices, expected);
        }
    }
}

#[cfg(test)]
#[cfg(feature = "property_testing")]
mod property_tests;
