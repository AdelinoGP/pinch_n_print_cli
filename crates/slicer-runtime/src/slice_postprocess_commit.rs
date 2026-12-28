//! Commit path for the two whole-print PrePass slice-mutator stages
//! (packet 60, `PrePass::SliceTransform` / `PrePass::SlicePostProcess`).
//!
//! Both stages produce [`slicer_core::stage_io::PrepassStageOutput::SlicePostProcess`];
//! the stage id selects the commit semantics:
//!
//! - `SliceTransform`: replace `polygons`, then set `infill_areas = polygons`
//!   for exactly the updated regions.
//! - `SlicePostProcess`: replace `polygons`, then re-clip each of
//!   `top_solid_fill`, `bottom_solid_fill`, `bridge_areas` and
//!   `internal_solid_fill` from the **pre-commit per-object layer union** onto
//!   the updated region's new `polygons`, and set `infill_areas = polygons`.
//!   Untouched regions stay byte-identical.
//!
//! The whole update is validated before anything is mutated, so a rejected
//! commit leaves the blackboard's `SliceIR` unchanged (AC-N2).

use std::collections::BTreeMap;
use std::fmt;
use std::sync::Arc;

use slicer_core::polygon_ops::intersection_ex;
use slicer_ir::{Diagnostic, DiagnosticSeverity, ExPolygon, RegionKey, SliceIR};

use crate::blackboard::Blackboard;

/// Stage semantics selecting the commit rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SliceMutatorStage {
    /// `PrePass::SliceTransform`: sync `infill_areas` only.
    SliceTransform,
    /// `PrePass::SlicePostProcess`: sync `infill_areas` and re-clip fill buckets.
    SlicePostProcess,
}

/// Typed rejection from a slice-mutator commit.
#[derive(Debug, Clone, PartialEq)]
pub enum SlicePostProcessCommitError {
    /// A polygon or footprint update names a region absent from the committed
    /// `SliceIR`. The blackboard is unchanged.
    UnknownRegionKey {
        /// The offending exact region identity.
        key: RegionKey,
    },
    /// A `path_z_updates` entry names a path index outside the region's
    /// effective polygons. The blackboard is unchanged.
    PathIndexOutOfRange {
        /// The offending exact region identity.
        key: RegionKey,
        /// The rejected path index.
        path_index: u32,
        /// How many polygons the region holds after the commit's own polygon
        /// updates (the valid path index range).
        polygon_count: usize,
    },
    /// A `path_z_updates` entry names a vertex index outside the addressed
    /// path's contour. The blackboard is unchanged.
    VertexIndexOutOfRange {
        /// The offending exact region identity.
        key: RegionKey,
        /// The path index that resolved.
        path_index: u32,
        /// The rejected vertex index.
        vertex_index: u32,
        /// How many contour points the addressed path holds.
        vertex_count: usize,
    },
    /// No committed `SliceIR` exists yet (the driver must run the stage after
    /// `PrePass::Slice`).
    MissingSliceIr,
    /// The replacement `SliceIR` was refused by the blackboard.
    Blackboard(String),
}

impl fmt::Display for SlicePostProcessCommitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownRegionKey { key } => write!(
                f,
                "slice-mutator commit names unknown region key \
                 (layer {}, object '{}', region {}, variant chain {:?})",
                key.global_layer_index, key.object_id, key.region_id, key.variant_chain
            ),
            Self::PathIndexOutOfRange {
                key,
                path_index,
                polygon_count,
            } => write!(
                f,
                "slice-mutator commit names path index {path_index} but region (layer {}, \
                 object '{}', region {}) has {polygon_count} polygon(s)",
                key.global_layer_index, key.object_id, key.region_id
            ),
            Self::VertexIndexOutOfRange {
                key,
                path_index,
                vertex_index,
                vertex_count,
            } => write!(
                f,
                "slice-mutator commit names vertex index {vertex_index} on path {path_index} \
                 but region (layer {}, object '{}', region {}) path has {vertex_count} point(s)",
                key.global_layer_index, key.object_id, key.region_id
            ),
            Self::MissingSliceIr => write!(f, "slice-mutator commit requires committed SliceIR"),
            Self::Blackboard(message) => write!(f, "slice-mutator commit failed: {message}"),
        }
    }
}

impl std::error::Error for SlicePostProcessCommitError {}

#[derive(Default)]
struct BucketUnion {
    top_solid_fill: Vec<ExPolygon>,
    bottom_solid_fill: Vec<ExPolygon>,
    top_surface_polygons: Vec<ExPolygon>,
    bottom_surface_polygons: Vec<ExPolygon>,
    bridge_areas: Vec<ExPolygon>,
    internal_solid_fill: Vec<ExPolygon>,
}

fn find_region(layers: &[SliceIR], key: &RegionKey) -> Option<(usize, usize)> {
    let layer = layers
        .iter()
        .enumerate()
        .find(|(_, layer)| layer.global_layer_index == key.global_layer_index)?;
    let region = layer.1.regions.iter().enumerate().find(|(_, region)| {
        region.object_id == key.object_id
            && region.region_id == key.region_id
            && region.variant_chain == key.variant_chain
    })?;
    Some((layer.0, region.0))
}

/// Apply a slice-mutator output to the committed `SliceIR`.
///
/// Validation happens first: every region key must exist in the committed
/// `SliceIR`, and every `path_z_updates` target must address a path and vertex
/// the commit will actually leave in place. Only then is anything mutated, so
/// a rejected commit leaves the blackboard's `SliceIR` untouched. `path_z`
/// values themselves have no `SlicedRegion` carrier yet (ticket 228): a valid
/// non-empty list yields one non-fatal typed `Warn` diagnostic per entry and
/// does not fail the commit.
pub fn apply_slice_mutator_output(
    blackboard: &mut Blackboard,
    stage: SliceMutatorStage,
    polygon_updates: Vec<(RegionKey, Vec<ExPolygon>)>,
    path_z_updates: Vec<slicer_core::stage_io::SlicePathZUpdate>,
    uncompensated_updates: Vec<(RegionKey, Vec<ExPolygon>)>,
) -> Result<Vec<Diagnostic>, SlicePostProcessCommitError> {
    let committed = blackboard
        .slice_ir()
        .ok_or(SlicePostProcessCommitError::MissingSliceIr)?
        .as_ref()
        .clone();

    // Validate every key before mutating anything.
    for (key, _) in &polygon_updates {
        if find_region(&committed, key).is_none() {
            return Err(SlicePostProcessCommitError::UnknownRegionKey { key: key.clone() });
        }
    }
    for (key, _) in &uncompensated_updates {
        if find_region(&committed, key).is_none() {
            return Err(SlicePostProcessCommitError::UnknownRegionKey { key: key.clone() });
        }
    }
    // `path_z_updates` are validated against the polygons this commit will
    // leave in place: the last `polygon_updates` entry for the key when the
    // same output also rewrites it, else the committed region's polygons.
    for update in &path_z_updates {
        let (layer_index, region_index) = find_region(&committed, &update.key).ok_or(
            SlicePostProcessCommitError::UnknownRegionKey {
                key: update.key.clone(),
            },
        )?;
        // A later entry for the same key wins — the commit applies
        // `polygon_updates` in order, so the last one is what survives.
        let effective = polygon_updates
            .iter()
            .rev()
            .find(|(key, _)| key == &update.key)
            .map(|(_, polygons)| polygons)
            .unwrap_or(&committed[layer_index].regions[region_index].polygons);
        let Some(poly) = effective.get(update.path_index as usize) else {
            return Err(SlicePostProcessCommitError::PathIndexOutOfRange {
                key: update.key.clone(),
                path_index: update.path_index,
                polygon_count: effective.len(),
            });
        };
        if update.vertex_index as usize >= poly.contour.points.len() {
            return Err(SlicePostProcessCommitError::VertexIndexOutOfRange {
                key: update.key.clone(),
                path_index: update.path_index,
                vertex_index: update.vertex_index,
                vertex_count: poly.contour.points.len(),
            });
        }
    }

    let mut diagnostics = Vec::new();
    if !path_z_updates.is_empty() {
        for update in &path_z_updates {
            diagnostics.push(Diagnostic {
                severity: DiagnosticSeverity::Warn,
                code: 3001,
                layer: Some(update.key.global_layer_index as i32),
                object_id: Some(update.key.object_id.clone()),
                message: format!(
                    "path_z_updates carries (region {}, path {}, vertex {}) but SlicedRegion \
                     has no path/Z carrier yet; update discarded (ticket 228)",
                    update.key.region_id, update.path_index, update.vertex_index
                ),
            });
        }
    }

    let mut updated = committed;
    // Pre-commit per-(layer, object) bucket unions for the PostProcess re-clip.
    let mut pre_commit_buckets: BTreeMap<(usize, String), BucketUnion> = BTreeMap::new();
    if stage == SliceMutatorStage::SlicePostProcess {
        for (layer_index, layer) in updated.iter().enumerate() {
            for region in &layer.regions {
                let union = pre_commit_buckets
                    .entry((layer_index, region.object_id.clone()))
                    .or_default();
                union
                    .top_solid_fill
                    .extend(region.top_solid_fill.iter().cloned());
                union
                    .bottom_solid_fill
                    .extend(region.bottom_solid_fill.iter().cloned());
                union
                    .top_surface_polygons
                    .extend(region.top_surface_polygons.iter().cloned());
                union
                    .bottom_surface_polygons
                    .extend(region.bottom_surface_polygons.iter().cloned());
                union
                    .bridge_areas
                    .extend(region.bridge_areas.iter().cloned());
                union
                    .internal_solid_fill
                    .extend(region.internal_solid_fill.iter().cloned());
            }
        }
    }

    // Track exactly which (layer, region) slots were polygon-updated so an
    // untouched sibling is not rewritten.
    let mut updated_slots: Vec<(usize, usize)> = Vec::new();
    for (key, polygons) in polygon_updates {
        let (layer_index, region_index) = find_region(&updated, &key)
            .ok_or(SlicePostProcessCommitError::UnknownRegionKey { key: key.clone() })?;
        let region = &mut updated[layer_index].regions[region_index];
        region.polygons = polygons;
        region.infill_areas = region.polygons.clone();
        updated_slots.push((layer_index, region_index));
    }

    for (key, polygons) in uncompensated_updates {
        let (layer_index, region_index) = find_region(&updated, &key)
            .ok_or(SlicePostProcessCommitError::UnknownRegionKey { key: key.clone() })?;
        updated[layer_index].regions[region_index].uncompensated_polygons = Some(polygons);
    }

    if stage == SliceMutatorStage::SlicePostProcess {
        for (layer_index, region_index) in updated_slots {
            let object_id = updated[layer_index].regions[region_index].object_id.clone();
            let Some(union) = pre_commit_buckets.get(&(layer_index, object_id)) else {
                continue;
            };
            let region = &mut updated[layer_index].regions[region_index];
            let polygons = region.polygons.clone();
            region.top_solid_fill = intersection_ex(&union.top_solid_fill, &polygons);
            region.bottom_solid_fill = intersection_ex(&union.bottom_solid_fill, &polygons);
            region.top_surface_polygons = intersection_ex(&union.top_surface_polygons, &polygons);
            region.bottom_surface_polygons =
                intersection_ex(&union.bottom_surface_polygons, &polygons);
            region.bridge_areas = intersection_ex(&union.bridge_areas, &polygons);
            region.internal_solid_fill = intersection_ex(&union.internal_solid_fill, &polygons);
            // The re-clip can leave a bucket empty; `infill_areas` stays the
            // region's full printable polygon set.
            region.infill_areas = polygons;
        }
    }

    blackboard
        .replace_slice_ir(Arc::new(updated))
        .map_err(|error| SlicePostProcessCommitError::Blackboard(error.to_string()))?;

    Ok(diagnostics)
}
