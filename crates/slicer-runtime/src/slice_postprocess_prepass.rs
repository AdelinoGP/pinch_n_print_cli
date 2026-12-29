//! Host built-in `PrePass::ShellClassification`.
//!
//! Ports the two-pass OrcaSlicer surface classification:
//! 0. **Unsupported-bottom bridges** — `classify_unsupported_bridges_in_slices`
//!    (packet 60, D3) writes `bridge_areas` / `is_bridge` from the committed
//!    slices before anything below reads them.
//! 1. **Pass 1 (depth 0)** — per-region polygon `diff` against the next
//!    active layer (for top exposure) and the previous active layer's object
//!    reference footprint (for bottom exposure; `SliceIR::object_reference_footprint`,
//!    canonical `lower_layer->lslices`) in that region's own timeline. The diff polygons become the
//!    layer-0 `top_solid_fill` / `bottom_solid_fill` AFTER canonical's opening,
//!    `opening_ex(diff, external_perimeter_width / 10)` with `jtMiter` and miter
//!    limit 3, which strips the slivers that coincident-edge subtraction
//!    produces without deleting real narrow surfaces.
//! 2. **Pass 2 (depths 1..k-1 or until the configured thickness floor)** —
//!    shadow projection. For each region layer marked as depth-0, walk
//!    outward through the region's timeline (backward for top, forward for
//!    bottom) and `intersection` the seed shadow with each neighbor's
//!    polygons. Each non-empty intersection stamps that neighbor with the
//!    minimum reached depth and unions the shadow into its solid-fill.
//!    Canonical `discover_horizontal_shells` keeps its `solid` seed unchanged
//!    across the walk (the chained `solid = new_internal_solid` line is
//!    commented out upstream and the only write-back is the thin-wall trim),
//!    so the walk does not shrink the shadow by a line width per layer.
//!
//! # Where the parallelism is, and where it is not
//!
//! **The parallel axis is the timeline (layers), not the set of regions.**
//!
//! The outer loop over `timelines` stays sequential, but not for the reason
//! previously recorded here. That reason — "rayon's coordination overhead
//! exceeded the per-region work; per-region work runs in microseconds" — was an
//! artifact of the old `benches/shell_classification.rs` fixture, which swept
//! the *object* count and gave every layer the same 4-point square (so the
//! `difference` was empty, `apply_opening` short-circuited, and the `offset`
//! calls never ran). The real reason is that **the region axis is degenerate**:
//! `build_region_timelines` keys on `(object_id, region_id)`, and
//! `layer-planner-default`'s `run_layer_planning` emits `region_id: "0"` at
//! every emission site, so a single-material single-object print has exactly
//! one timeline. Measured on a 0.1 mm benchy: `timelines=1 lengths=[480]`, with
//! all 8.46 s of the stage's 8.48 s inside one `compute_region_updates` call.
//! Parallelising that outer loop has a maximum speedup of 1.0x there. The two
//! mechanisms that mint further `RegionId`s (paint variants, modifier
//! sub-regions) both run strictly after this stage.
//!
//! So `compute_region_updates` parallelises internally over the timeline
//! instead — see the per-pass notes on its body.
//!
//! References:
//! - canonical `detect_surfaces_type` (`PrintObject.cpp`) — Pass 1 reference.
//! - canonical `discover_horizontal_shells` (`PrintObject.cpp`) — Pass 2
//!   reference. Note its own comment: "Scattering process is inherently serial,
//!   it is difficult to parallelize without locking." That applies to canonical
//!   because it mutates each neighbour's `fill_surfaces` in place; this port
//!   accumulates into a separate `local` map keyed by slice index, which is
//!   what makes the per-seed chains independent here.
//!
//! See `docs/DEVIATION_LOG.md` for documented divergences (hollow-object
//! continue path not ported; `top_solid_fill` flattened across shell sources).

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

use rayon::prelude::*;
use slicer_core::algos::prepass_slice::update_external_bridge_orientation;
use slicer_core::algos::top_surface_expansion::{
    expand_top_surfaces, parse_direction, TopSurfaceExpansionDirection, TopSurfaceExpansionParams,
};
use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops::{
    closing_ex, difference, expolygon_area, intersection, offset, offset2_ex, opening, opening_ex,
    union, union_ex, OffsetJoinType,
};
use slicer_ir::{
    ConfigValue, ExPolygon, ObjectId, PaintValue, RegionId, RegionKey, RegionMapIR, ResolvedConfig,
    SliceIR, SupportSourceKey,
};

use slicer_ir::BlackboardError;

use crate::blackboard::Blackboard;

/// Structured failures for `PrePass::ShellClassification`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ShellClassificationError {
    /// `commit_slice_builtin` (PrePass::Slice) must have committed `SliceIR`
    /// before this stage runs.
    SliceIRNotCommitted,
    /// `commit_region_mapping_builtin` must have committed `RegionMapIR`
    /// before this stage runs.
    RegionMapNotCommitted,
    /// Blackboard replace_slice_ir or related slot manipulation failed.
    Blackboard(BlackboardError),
    /// `top_surface_expansion_direction` carried an unknown string value.
    InvalidTopSurfaceExpansionDirection {
        /// The rejected value.
        value: String,
    },
    /// The inner-wall line width / layer height pair produced a non-positive
    /// Flow spacing while resolving expansion parameters.
    TopSurfaceExpansionSpacing {
        /// Human-readable `NegativeSpacingError` detail.
        detail: String,
    },
    /// `ensure_vertical_shell_thickness` carried an unknown enum spelling.
    InvalidEnsureVerticalShellThickness {
        /// The rejected value.
        value: String,
    },
}

impl fmt::Display for ShellClassificationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SliceIRNotCommitted => write!(
                f,
                "PrePass::ShellClassification requires PrePass::Slice to commit SliceIR first"
            ),
            Self::RegionMapNotCommitted => write!(
                f,
                "PrePass::ShellClassification requires PrePass::RegionMapping to commit RegionMapIR first"
            ),
            Self::Blackboard(inner) => write!(
                f,
                "PrePass::ShellClassification blackboard error: {inner}"
            ),
            Self::InvalidTopSurfaceExpansionDirection { value } => write!(
                f,
                "PrePass::ShellClassification: invalid top_surface_expansion_direction {value:?}; \
                 expected one of [\"inward_and_outward\", \"inward\", \"outward\"]"
            ),
            Self::TopSurfaceExpansionSpacing { detail } => write!(
                f,
                "PrePass::ShellClassification: top-surface expansion spacing resolution failed: {detail}"
            ),
            Self::InvalidEnsureVerticalShellThickness { value } => write!(
                f,
                "ensure_vertical_shell_thickness = {value:?} is not one of {:?}",
                slicer_ir::resolved_config::ENSURE_VERTICAL_SHELL_THICKNESS_VALUES
            ),
        }
    }
}

impl From<BlackboardError> for ShellClassificationError {
    fn from(value: BlackboardError) -> Self {
        Self::Blackboard(value)
    }
}

impl std::error::Error for ShellClassificationError {}

/// `PrePass::ShellClassification` host built-in entry point. Reads the
/// committed `Vec<SliceIR>` plus `RegionMapIR`, runs the two-pass
/// classification per region timeline, and atomically replaces the
/// blackboard's SliceIR slot with the annotated Vec.
///
/// Build-immutably + commit-atomically: a mid-pass error leaves the prior
/// (depth-0-only) Vec intact; the new Vec is only published on full success.
pub fn commit_shell_classification_builtin(
    blackboard: &mut Blackboard,
) -> Result<(), ShellClassificationError> {
    let old_arc = blackboard
        .slice_ir()
        .ok_or(ShellClassificationError::SliceIRNotCommitted)?
        .clone();
    let region_map = blackboard
        .region_map()
        .ok_or(ShellClassificationError::RegionMapNotCommitted)?
        .clone();
    let raft_layer_indices: HashSet<u32> = blackboard
        .layer_plan()
        .into_iter()
        .flat_map(|plan| &plan.global_layers)
        .filter(|layer| layer.is_raft)
        .map(|layer| layer.index)
        .collect();

    let mut new_vec: Vec<SliceIR> = old_arc.as_ref().clone();

    // Unsupported-bottom bridges (packet 60, D3), computed once and first:
    // canonical `PrintObject::detect_surfaces_type` diffs each region's
    // post-closing slices against the lower layer's reference footprint
    // (`SliceIR::object_reference_footprint`, canonical `lower_layer->lslices`)
    // and opens the result by a tenth of the external-perimeter width. It must
    // precede the shell passes, `convert_small_sparse_islands` (which reads
    // `region.bridge_areas`) and `update_external_bridge_orientation`, and it
    // reads the committed slices, so any `PrePass::SliceTransform` edit is
    // already in its inputs.
    slicer_core::algos::prepass_slice::classify_unsupported_bridges_in_slices(
        &mut new_vec,
        Some(region_map.as_ref()),
    );

    // Counterbore hole bridging (packet 48): canonical
    // `PerimeterGenerator::process_no_bridge`, run per region strictly after
    // the unsupported-bottom classifier (which supplies the unsupported rim)
    // and before the shell passes, `convert_small_sparse_islands`,
    // `update_external_bridge_orientation` and `gate_internal_bridge_sites`.
    // It reads the previous layer's reference footprint
    // (`SliceIR::object_reference_footprint`) and unions its spans into
    // `region.bridge_areas`.
    slicer_core::algos::counterbore_bridge::classify_counterbore_bridges_in_slices(
        &mut new_vec,
        Some(region_map.as_ref()),
    );

    // Build per-region timelines: ordered Vec<usize> of slice indices where
    // the region appears, keyed by the region's full source identity (the same
    // key `SliceIR::find_region` matches). Slices retain their
    // `global_layer_index` ordering by construction (built per the layer plan),
    // so iteration order is already plan-order.
    let timelines = build_region_timelines(&new_vec, &raft_layer_indices);

    // Collective neighbour geometry for `interface_shells = false` (canonical
    // default): one union per slice index over every region's reference
    // footprint, computed once before the per-timeline loop so every timeline
    // sees identical shared cover geometry regardless of iteration order.
    let collective_polys = collective_neighbour_polygons(&new_vec);

    // Per-region computation produces a Vec<(slice_idx, RegionUpdate)> tagged
    // with the region's full source key. Reads are against the immutable
    // `new_vec` snapshot — Pass 1 and Pass 2 both consume the original
    // per-slice polygons, never the in-flight solid-fill writes, so each region
    // is independent of the others. This loop stays sequential because the axis
    // is degenerate on ordinary prints (one timeline; see the module header);
    // `compute_region_updates` parallelises over the timeline instead.
    let per_region_updates: Vec<Vec<RegionEdit>> = timelines
        .iter()
        .map(|(source_key, timeline)| {
            let shell = resolve_shell_counts(region_map.as_ref(), source_key, timeline, &new_vec);
            let params =
                resolve_opening_params(region_map.as_ref(), source_key, timeline, &new_vec);
            let mode = resolve_shell_mode(region_map.as_ref(), source_key, timeline, &new_vec)?;
            let interface_shells =
                resolve_interface_shells(region_map.as_ref(), source_key, timeline, &new_vec);
            let vertical = (mode == EnsureVerticalShellMode::All).then(|| {
                resolve_vertical_shell_params(region_map.as_ref(), source_key, timeline, &new_vec)
            });
            compute_region_updates_for_mode(
                &new_vec,
                region_map.as_ref(),
                source_key,
                timeline,
                shell.k_top,
                shell.k_bot,
                shell.top_thickness_mm,
                shell.bottom_thickness_mm,
                shell.layer_height_mm,
                params,
                mode,
                vertical.as_ref(),
                interface_shells,
                &collective_polys,
            )
        })
        .collect::<Result<Vec<_>, _>>()?;

    // Apply updates serially. Each update targets a single SlicedRegion (by
    // its full source key within the SliceIR at slice_idx); regions from
    // different timelines never collide.
    for edits in per_region_updates {
        for edit in edits {
            let key = SupportSourceKey {
                object_id: edit.object_id.clone(),
                region_id: edit.region_id,
                variant_chain: edit.variant_chain.clone(),
            };
            if let Some(region) = new_vec[edit.slice_idx].find_region_mut(&key) {
                if let Some(idx) = edit.update.top_shell_index {
                    region.top_shell_index = Some(idx);
                }
                if let Some(idx) = edit.update.bottom_shell_index {
                    region.bottom_shell_index = Some(idx);
                }
                if let Some(fill) = edit.update.top_solid_fill {
                    region.top_solid_fill = fill;
                }
                if let Some(surfaces) = edit.update.top_surface_polygons {
                    region.top_surface_polygons = surfaces;
                }
                if let Some(fill) = edit.update.bottom_solid_fill {
                    region.bottom_solid_fill = fill;
                }
                if let Some(surfaces) = edit.update.bottom_surface_polygons {
                    region.bottom_surface_polygons = surfaces;
                }
                if let Some(fill) = edit.update.internal_solid_fill {
                    region.internal_solid_fill = fill;
                }
            }
        }
    }

    // `extra_solid_infills` runs before the `evstAll` horizontal-shell skip
    // in canonical `discover_horizontal_shells`; matching 1-based layers turn
    // their sparse-infill domain into internal solid fill.
    apply_extra_solid_infills(&mut new_vec, region_map.as_ref());

    // Too-small sparse islands become internal solid fill before anything
    // downstream reads the sparse/solid split (canonical
    // `LayerRegion::process_external_surfaces`'s `minimum_sparse_infill_area`
    // block). Runs after the two shell passes so the already-solid roles are
    // final, and before the internal-bridge gate so an island that just turned solid
    // counts as solid support for the layer above.
    convert_small_sparse_islands(&mut new_vec, region_map.as_ref());

    // Infill combination (canonical `PrintObject::combine_infill`) runs after
    // solid-vs-sparse classification is final and before bridge orientation /
    // internal-bridge gating. It only writes the additive combination carriers
    // on `SlicedRegion`; wall heights and locked bridge carriers are untouched.
    apply_infill_combination(&mut new_vec, region_map.as_ref());

    // Bridge classification ran at the top of this stage (canonical
    // `detect_surfaces_type`'s difference against the lower reference
    // footprint). This block only re-derives the orientation from the
    // classified areas and the committed lower-layer polygons; it must not
    // subtract a second lower layer.
    let mut object_layers: HashMap<ObjectId, HashSet<u32>> = HashMap::new();
    let mut lower_layer_polygons: HashMap<(ObjectId, u32), Vec<ExPolygon>> = HashMap::new();
    for slice in &new_vec {
        for region in &slice.regions {
            object_layers
                .entry(region.object_id.clone())
                .or_default()
                .insert(slice.global_layer_index);
            let entry = lower_layer_polygons
                .entry((region.object_id.clone(), slice.global_layer_index))
                .or_default();
            entry.extend(region.infill_areas.iter().cloned());
            // Counterbore `sacrificiallayer` fill inside the cleared hole is
            // solid support for the layer above (`detect_surfaces_type`'s
            // `chbFilled` slice union), so orientation / internal-bridge
            // support maps include fill outside the committed slice footprint.
            if !region.bridge_areas.is_empty() {
                entry.extend(difference(&region.bridge_areas, &region.infill_areas));
            }
        }
    }
    // Each slice reads only the immutable lower-layer maps and mutates its own
    // regions, so the axis is embarrassingly parallel.
    new_vec.par_iter_mut().for_each(|slice| {
        let global_layer_index = slice.global_layer_index;
        for region in &mut slice.regions {
            let lower_layer_slices = global_layer_index
                .checked_sub(1)
                .filter(|lower_index| {
                    object_layers
                        .get(&region.object_id)
                        .is_some_and(|layers| layers.contains(lower_index))
                })
                .and_then(|lower_index| {
                    lower_layer_polygons
                        .get(&(region.object_id.clone(), lower_index))
                        .map(Vec::as_slice)
                });
            // Packet 235 Step 2: orientation derives from the classified
            // geometry + committed lower contours.
            update_external_bridge_orientation(region, lower_layer_slices);
        }
    });

    // Packet 234a: qualify internal-bridge sites against the committed layer
    // below and author anchored bridge centerlines per region. Runs after the
    // shell passes (top/bottom solid fills are populated for every layer
    // above) and strictly after 234's false-site gate. Material exclusion
    // flows through `bridge_areas`: the partition subtracts it from the sparse
    // zone at Perimeters commit, so module sparse infill never covers the
    // gated area. (`sparse_infill_area` itself is NOT mutated here — it does
    // not exist yet at this stage and would be overwritten.)
    let gate_stats = gate_internal_bridge_sites(
        &mut new_vec,
        &timelines,
        &region_map,
        &object_layers,
        &lower_layer_polygons,
    );
    log::debug!(
        "internal bridge gate prep_layers={} clusters={} recomputed={} speculation_misses={}",
        gate_stats.prep_layers,
        gate_stats.clusters,
        gate_stats.recomputed,
        gate_stats.speculation_misses
    );

    blackboard.replace_slice_ir(Arc::new(new_vec))?;
    Ok(())
}

// ============================================================================
// Per-region computation
// ============================================================================

/// Update batched against a single source region at one slice, keyed by the
/// region's full source identity so the apply loop can address chain-differing
/// siblings distinctly.
struct RegionEdit {
    slice_idx: usize,
    object_id: ObjectId,
    region_id: RegionId,
    variant_chain: Vec<(String, PaintValue)>,
    update: RegionUpdate,
}

/// One layer that survived `gate_internal_bridge_sites`' qualification phase,
/// carrying the geometry that phase needed to compute. Splitting qualification
/// from commit is what lets the former run over the layer axis in parallel.
struct LayerPrep {
    timeline_position: usize,
    slice_idx: usize,
    layer_index: u32,
    print_z: f32,
    target_flow_height: f32,
    qualify_spacing_mm: f32,
    /// `qualify_internal_bridge_surface`'s accepted polygons, per
    /// `internal_solid_fill` surface index, in surface order. Never empty.
    surface_qualifications: Vec<(usize, Vec<ExPolygon>)>,
}

#[derive(Default)]
struct RegionUpdate {
    top_shell_index: Option<u8>,
    bottom_shell_index: Option<u8>,
    top_solid_fill: Option<Vec<ExPolygon>>,
    top_solid_seed: Option<Vec<ExPolygon>>,
    top_surface_polygons: Option<Vec<ExPolygon>>,
    bottom_solid_fill: Option<Vec<ExPolygon>>,
    bottom_surface_polygons: Option<Vec<ExPolygon>>,
    internal_solid_fill: Option<Vec<ExPolygon>>,
}

/// One layer's worth of shadow projected onto it by a single Pass-2 seed.
struct ShadowContribution {
    slice_idx: usize,
    depth: u8,
    shadow: Vec<ExPolygon>,
}

/// Collect the depth-0 seeds for one Pass-2 walk, in ascending timeline
/// position, snapshotting each seed's own fill.
///
/// Taking this snapshot before any Pass-2 write lands is what keeps seeds
/// independent of one another — and, for the forward-walking bottom pass, is
/// what makes the result match canonical (see the call site).
fn gather_seeds<'a, F>(
    timeline: &[usize],
    local: &'a HashMap<usize, RegionUpdate>,
    select: F,
) -> Vec<(usize, Vec<ExPolygon>)>
where
    F: Fn(&'a RegionUpdate) -> (Option<u8>, Option<&'a Vec<ExPolygon>>),
{
    (0..timeline.len())
        .filter_map(|pos| {
            let update = local.get(&timeline[pos])?;
            let (depth, fill) = select(update);
            // Only project from depth-0 layers (the depth Pass 1 stamped).
            (depth == Some(0)).then(|| (pos, fill.cloned().unwrap_or_default()))
        })
        .collect()
}

/// Walk one seed's shadow along `steps`, an iterator of
/// `(depth, neighbour_position)` pairs ordered outward from the seed.
///
/// Reads only the immutable `snapshot`, so chains from different seeds are
/// independent and may run concurrently. Stops at the first empty intersection,
/// matching the sequential `break`.
///
/// Canonical `discover_horizontal_shells` does **not** shrink `solid` by one
/// extrusion line width per neighbour (`solid = new_internal_solid` is
/// commented out upstream; only thin-wall trimming writes back). Offsetting
/// each step here would make thickness-extended shells at depth 3+ visibly
/// smaller than OrcaSlicer's, so the projection carries the un-shrunk seed.
fn project_shadow<I>(
    seed_fill: &[ExPolygon],
    snapshot: &[SliceIR],
    source_key: &SupportSourceKey,
    timeline: &[usize],
    steps: I,
) -> Vec<ShadowContribution>
where
    I: Iterator<Item = (u8, usize)>,
{
    let mut shadow = seed_fill.to_vec();
    let mut out = Vec::new();
    for (depth, n_pos) in steps {
        let n_slice_idx = timeline[n_pos];
        let neighbor_polys = snapshot[n_slice_idx]
            .find_region(source_key)
            .map(|region| region.polygons.clone())
            .unwrap_or_default();
        let new_shadow = intersection(&shadow, &neighbor_polys);
        if new_shadow.is_empty() {
            break;
        }
        out.push(ShadowContribution {
            slice_idx: n_slice_idx,
            depth,
            shadow: new_shadow.clone(),
        });
        shadow = new_shadow;
    }
    out
}

/// Which shell a Pass-2 walk feeds.
#[derive(Clone, Copy)]
enum ShellSide {
    Top,
    Bottom,
}

/// Fold one Pass-2 walk's shadow contributions into `local`, returning the
/// slices that received at least one.
///
/// The sequential fold visited `contributions` seed by seed and, per
/// contribution, replaced the target's fill with `union(fill, shadow)` and its
/// depth with the minimum. Each target slice therefore sees only its own
/// subsequence of contributions, in that global order, and no other slice's.
/// Grouping by target while preserving that order and folding the groups in
/// parallel performs the identical `union` sequence on every slice.
fn merge_shadow_contributions(
    local: &mut HashMap<usize, RegionUpdate>,
    contributions: Vec<Vec<ShadowContribution>>,
    side: ShellSide,
) -> HashSet<usize> {
    let mut grouped: HashMap<usize, Vec<ShadowContribution>> = HashMap::new();
    for contribution in contributions.into_iter().flatten() {
        grouped
            .entry(contribution.slice_idx)
            .or_default()
            .push(contribution);
    }
    let received: HashSet<usize> = grouped.keys().copied().collect();
    let jobs: Vec<(
        usize,
        Option<Vec<ExPolygon>>,
        Option<u8>,
        Vec<ShadowContribution>,
    )> = grouped
        .into_iter()
        .map(|(slice_idx, group)| {
            let entry = local.entry(slice_idx).or_default();
            let (fill, depth) = match side {
                ShellSide::Top => (entry.top_solid_fill.take(), entry.top_shell_index),
                ShellSide::Bottom => (entry.bottom_solid_fill.take(), entry.bottom_shell_index),
            };
            (slice_idx, fill, depth, group)
        })
        .collect();
    let merged: Vec<(usize, Vec<ExPolygon>, Option<u8>)> = jobs
        .into_par_iter()
        .map(|(slice_idx, mut fill, mut depth, group)| {
            for contribution in group {
                let existing_fill = fill.unwrap_or_default();
                fill = Some(union(&existing_fill, &contribution.shadow));
                depth = Some(match depth {
                    None => contribution.depth,
                    Some(prev) => prev.min(contribution.depth),
                });
            }
            (slice_idx, fill.unwrap_or_default(), depth)
        })
        .collect();
    for (slice_idx, fill, depth) in merged {
        let entry = local.entry(slice_idx).or_default();
        match side {
            ShellSide::Top => {
                entry.top_solid_fill = Some(fill);
                entry.top_shell_index = depth;
            }
            ShellSide::Bottom => {
                entry.bottom_solid_fill = Some(fill);
                entry.bottom_shell_index = depth;
            }
        }
    }
    received
}

/// Canonical `EnsureVerticalShellThickness` mode (`PrintConfig.hpp`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EnsureVerticalShellMode {
    /// No vertical-shell projection.
    None,
    /// Critical slopes only (horizontal scatter path).
    CriticalOnly,
    /// Moderate slopes (horizontal scatter path).
    Moderate,
    /// Canonical default: vertical-shell projection and horizontal-shell
    /// scattering bypassed.
    All,
}

impl EnsureVerticalShellMode {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "none" => Some(Self::None),
            "ensure_critical_only" => Some(Self::CriticalOnly),
            "ensure_moderate" => Some(Self::Moderate),
            "ensure_all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Resolve the `ResolvedConfig` for a region timeline from its first key.
fn first_timeline_config<'a>(
    region_map: &'a RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> Option<&'a ResolvedConfig> {
    let &first_idx = timeline.first()?;
    let key = RegionKey {
        global_layer_index: slices[first_idx].global_layer_index,
        object_id: source_key.object_id.clone(),
        region_id: source_key.region_id,
        variant_chain: source_key.variant_chain.clone(),
    };
    region_map
        .entries
        .contains_key(&key)
        .then(|| region_map.config_for(&key))
}

/// Resolve `ensure_vertical_shell_thickness` for a region timeline. Missing
/// key or missing plan entry uses the canonical default `ensure_all`; an
/// unknown string is a typed error naming the key.
fn resolve_shell_mode(
    region_map: &RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> Result<EnsureVerticalShellMode, ShellClassificationError> {
    let Some(config) = first_timeline_config(region_map, source_key, timeline, slices) else {
        return Ok(EnsureVerticalShellMode::All);
    };
    match config.extensions.get("ensure_vertical_shell_thickness") {
        None => Ok(EnsureVerticalShellMode::All),
        Some(ConfigValue::String(value)) => {
            EnsureVerticalShellMode::parse(value).ok_or_else(|| {
                ShellClassificationError::InvalidEnsureVerticalShellThickness {
                    value: value.clone(),
                }
            })
        }
        Some(other) => Err(
            ShellClassificationError::InvalidEnsureVerticalShellThickness {
                value: format!("{other:?}"),
            },
        ),
    }
}

const VERTICAL_SHELL_EXPANSION_COEFF: f32 = 0.05;

/// Geometry constants of canonical `PrintObject::discover_vertical_shells`.
#[derive(Clone, Copy, Debug)]
struct VerticalShellParams {
    expansion_mm: f32,
    solid_infill_spacing_mm: f32,
    external_perimeter_spacing_mm: f32,
    /// Approximate wall-band inset from the raw region boundary to the fill
    /// domain, matching canonical's `fill_expolygons` (`perimeter_offset` in
    /// `PrintObject::discover_vertical_shells`). The prepass runs before
    /// perimeters exist, so the vertical shell projection clips its internal
    /// domain by this resolved width; otherwise the shell strip would land in
    /// the wall band and be discarded at `Layer::Perimeters` partition.
    fill_inset_mm: f32,
}

fn resolve_vertical_shell_params(
    region_map: &RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> VerticalShellParams {
    let Some(config) = first_timeline_config(region_map, source_key, timeline, slices) else {
        return VerticalShellParams {
            expansion_mm: FALLBACK_LINE_WIDTH_MM * VERTICAL_SHELL_EXPANSION_COEFF,
            solid_infill_spacing_mm: FALLBACK_LINE_WIDTH_MM,
            external_perimeter_spacing_mm: FALLBACK_LINE_WIDTH_MM,
            fill_inset_mm: 0.0,
        };
    };
    let mut layer_height_mm = timeline
        .first()
        .and_then(|&idx| slices[idx].find_region(source_key))
        .map(|region| region.effective_layer_height)
        .filter(|height| height.is_finite() && *height > 0.0)
        .unwrap_or_else(|| {
            read_extension_float(config, "layer_height")
                .map(|value| value as f32)
                .filter(|height| height.is_finite() && *height > 0.0)
                .unwrap_or(0.2)
        });
    if !layer_height_mm.is_finite() || layer_height_mm <= 0.0 {
        layer_height_mm = 0.2;
    }
    let line_width = if config.line_width > 0.0 {
        config.line_width as f32
    } else {
        FALLBACK_LINE_WIDTH_MM
    };
    let nozzle = read_extension_float(config, "nozzle_diameter")
        .filter(|value| *value > 0.0)
        .unwrap_or(0.4);
    let solid_infill_width_mm =
        resolve_extension_width_mm(config, "internal_solid_infill_line_width", nozzle)
            .unwrap_or(line_width);
    let external_width_mm = resolve_shell_external_width_mm(config);
    let solid_infill_spacing_mm = line_width_to_spacing(solid_infill_width_mm, layer_height_mm)
        .unwrap_or(solid_infill_width_mm);
    let external_perimeter_spacing_mm =
        line_width_to_spacing(external_width_mm, layer_height_mm).unwrap_or(external_width_mm);
    let wall_loops = config.wall_loops;
    let inner_wall_width_mm =
        resolve_extension_width_mm(config, "inner_wall_line_width", nozzle).unwrap_or(line_width);
    let inner_spacing_mm =
        line_width_to_spacing(inner_wall_width_mm, layer_height_mm).unwrap_or(inner_wall_width_mm);
    let fill_inset_mm = if wall_loops == 0 {
        0.0
    } else {
        0.5 * (external_width_mm + external_perimeter_spacing_mm)
            + (wall_loops.saturating_sub(1) as f32) * inner_spacing_mm
    };
    VerticalShellParams {
        expansion_mm: solid_infill_spacing_mm * VERTICAL_SHELL_EXPANSION_COEFF,
        solid_infill_spacing_mm,
        external_perimeter_spacing_mm,
        fill_inset_mm,
    }
}

/// Run Pass 1 + Pass 2 for a single source region's timeline against the
/// read-only `snapshot`. Returns one `RegionEdit` per slice that the region
/// touched. The closure tracks all state in `local`, keyed by slice index.
///
/// This wrapper preserves the pre-packet horizontal-scatter baseline (mode
/// `None`) used by the direct unit fixtures.
#[cfg(test)]
fn compute_region_updates(
    snapshot: &[SliceIR],
    region_map: &RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    k_top: u8,
    k_bot: u8,
    params: ShellClassificationParams,
) -> Result<Vec<RegionEdit>, ShellClassificationError> {
    let collective_polys = collective_neighbour_polygons(snapshot);
    let interface_shells = resolve_interface_shells(region_map, source_key, timeline, snapshot);
    compute_region_updates_for_mode(
        snapshot,
        region_map,
        source_key,
        timeline,
        k_top,
        k_bot,
        0.0,
        0.0,
        0.2,
        params,
        EnsureVerticalShellMode::None,
        None,
        interface_shells,
        &collective_polys,
    )
}

/// Mode-aware per-region shell classification: Pass 1 always; `ensure_all`
/// runs canonical vertical-shell projection instead of Pass 2 horizontal
/// scattering, while the remaining modes keep the Pass-2 horizontal scatter.
#[allow(clippy::too_many_arguments)]
fn compute_region_updates_for_mode(
    snapshot: &[SliceIR],
    region_map: &RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    k_top: u8,
    k_bot: u8,
    top_thickness_mm: f32,
    bottom_thickness_mm: f32,
    layer_height_mm: f32,
    params: ShellClassificationParams,
    mode: EnsureVerticalShellMode,
    vertical_params: Option<&VerticalShellParams>,
    interface_shells: bool,
    collective_polys: &[Vec<ExPolygon>],
) -> Result<Vec<RegionEdit>, ShellClassificationError> {
    // Pass 1's canonical anti-sliver opening radius; Pass 2 carries the
    // un-shrunk seed shadow (canonical `discover_horizontal_shells` does not
    // shrink `solid` per neighbour).
    let ShellClassificationParams { opening_radius_mm } = params;
    // Pass 1: depth-0 classification.
    //
    // A pure map over the timeline: position `pos` reads only the immutable
    // `snapshot` at `pos-1..=pos+1` and produces the entry for its own slice,
    // never a neighbour's. Rayon's ordered `collect` keeps the produced order
    // equal to plan order, and each `slice_idx` is produced by exactly one
    // iteration, so the resulting map is identical to the previous sequential
    // build. This pass performs two `difference` calls and one canonical
    // `opening_ex` per exposed side, on full-layer geometry.
    let pass1: Vec<Result<Option<(usize, RegionUpdate)>, ShellClassificationError>> = timeline
        .par_iter()
        .enumerate()
        .map(|(pos, &slice_idx)| {
            // Canonical `detect_surfaces_type`'s `layerm_slices_surfaces`:
            // the region's slices plus (for `chbFilled`) the perimeter
            // generator's fill surfaces. After the counterbore carve the
            // carved `polygons` no longer carry the authored sacrificial span,
            // so unioning `bridge_areas` restores the raw slice footprint for
            // `partiallybridge` and adds the sacrificial hole fill for
            // `sacrificiallayer` — counting it as solid layer geometry.
            let region_polys = |slice: &SliceIR| {
                slice
                    .find_region(source_key)
                    .map(region_classification_surfaces)
                    .unwrap_or_default()
            };
            let r_polys = region_polys(&snapshot[slice_idx]);

            // Canonical `detect_surfaces_type`: with `interface_shells = false`
            // (canonical default) the upper/bottom diffs see the collective
            // union of every region/object on the adjacent layer; with `true`
            // they see only the same-timeline region polygons (self-standing
            // bodies, which also yields the canonical extra bottom on other
            // material).
            let upper_polys = match timeline.get(pos + 1) {
                Some(&up_idx) if !interface_shells => {
                    collective_polys.get(up_idx).cloned().unwrap_or_default()
                }
                Some(&up_idx) => region_polys(&snapshot[up_idx]),
                None => Vec::new(),
            };
            // Canonical `detect_surfaces_type` diffs this region's printable
            // slices against `lower_layer->lslices`, the lower layer's
            // reference footprint: on an elephant-foot-compensated layer that
            // is the un-compensated outline (packet 60, D8). At
            // `interface_shells = true` the source narrows to the region's own
            // previous-timeline polygons (canonical's same-region lower diff
            // unioned with its extra non-bridging bottom). Counterbore
            // `sacrificiallayer` fill inside the lower layer's hole also counts
            // as solid support for the layer above (issue 277).
            let lower_polys = if pos == 0 {
                Vec::new()
            } else if interface_shells {
                region_polys(&snapshot[timeline[pos - 1]])
            } else {
                let lower_slice = &snapshot[timeline[pos - 1]];
                let mut footprint = collective_polys
                    .get(timeline[pos - 1])
                    .cloned()
                    .unwrap_or_default();
                let has_carved_region = lower_slice.regions.iter().any(|region| {
                    region.object_id == source_key.object_id
                        && region.infill_areas != region.polygons
                });
                if has_carved_region {
                    footprint.extend(layer_support_footprint(lower_slice, &source_key.object_id));
                }
                footprint
            };

            let mut update = RegionUpdate::default();
            let mut touched = false;

            let top_diff = if k_top > 0 {
                apply_opening(&difference(&r_polys, &upper_polys), opening_radius_mm)
            } else {
                Vec::new()
            };
            let bot_diff = if k_bot > 0 {
                apply_opening(&difference(&r_polys, &lower_polys), opening_radius_mm)
            } else {
                Vec::new()
            };

            if !top_diff.is_empty() {
                let layer = &snapshot[slice_idx];
                let layer_key = RegionKey {
                    global_layer_index: layer.global_layer_index,
                    object_id: source_key.object_id.clone(),
                    region_id: source_key.region_id,
                    variant_chain: source_key.variant_chain.clone(),
                };
                let effective_layer_height = layer
                    .find_region(source_key)
                    .map(|region| region.effective_layer_height)
                    .filter(|height| height.is_finite() && *height > 0.0);
                let new_top = if let Some(plan) = region_map.entries.get(&layer_key) {
                    let config = region_map.config_for_raw(plan.config);
                    let layer_height_mm = effective_layer_height.unwrap_or_else(|| {
                        read_extension_float(config, "layer_height")
                            .map(|v| v as f32)
                            .filter(|h| h.is_finite() && *h > 0.0)
                            .unwrap_or(0.2)
                    });
                    let expansion = resolve_top_surface_expansion_params(config, layer_height_mm)?;
                    if expansion.expansion_mm > 0.0
                        && expansion.top_shell_layers > 0
                        && expansion.top_surface_density_pct > 0.0
                    {
                        expand_top_surfaces(&r_polys, &top_diff, &bot_diff, &expansion)
                    } else {
                        top_diff
                    }
                } else {
                    top_diff
                };
                update.top_shell_index = Some(0);
                update.top_solid_seed = Some(new_top.clone());
                update.top_solid_fill = Some(new_top.clone());
                update.top_surface_polygons = Some(new_top);
                touched = true;
            }

            if !bot_diff.is_empty() {
                update.bottom_shell_index = Some(0);
                let bottom_surface = {
                    let bridge_areas = snapshot[slice_idx]
                        .find_region(source_key)
                        .map(|region| region.bridge_areas.as_slice())
                        .unwrap_or_default();
                    difference(&bot_diff, bridge_areas)
                };
                update.bottom_solid_fill = Some(bot_diff);
                update.bottom_surface_polygons = Some(bottom_surface);
                touched = true;
            }

            Ok(touched.then_some((slice_idx, update)))
        })
        .collect();
    let pass1: Vec<(usize, RegionUpdate)> = pass1
        .into_iter()
        .collect::<Result<Vec<Option<(usize, RegionUpdate)>>, _>>()?
        .into_iter()
        .flatten()
        .collect();
    let mut local: HashMap<usize, RegionUpdate> = pass1.into_iter().collect();
    if mode == EnsureVerticalShellMode::All {
        // Canonical `discover_horizontal_shells` skips its scatter entirely
        // after `extra_solid_infills` when the mode is `ensure_all`; the
        // vertical shell projection below is the solid-fill producer instead.
        let default_vertical;
        let vertical = match vertical_params {
            Some(vertical) => vertical,
            None => {
                default_vertical = VerticalShellParams {
                    expansion_mm: FALLBACK_LINE_WIDTH_MM * VERTICAL_SHELL_EXPANSION_COEFF,
                    solid_infill_spacing_mm: FALLBACK_LINE_WIDTH_MM,
                    external_perimeter_spacing_mm: FALLBACK_LINE_WIDTH_MM,
                    fill_inset_mm: 0.0,
                };
                &default_vertical
            }
        };
        apply_vertical_shell_projection(
            snapshot,
            source_key,
            timeline,
            k_top,
            k_bot,
            top_thickness_mm,
            bottom_thickness_mm,
            layer_height_mm,
            vertical,
            &mut local,
        );
    } else {
        // Slices that received at least one top Pass-2 shadow. Every other
        // slice's `top_solid_fill` is still the Pass-1 seed clone.
        let mut top_received: HashSet<usize> = HashSet::new();
        // Pass 2: seed-shadow projection for top (walk backward).
        //
        // Seeds are gathered from `local` *before* any Pass-2 write lands, so
        // each seed's shadow starts from its own Pass-1 depth-0 fill — the
        // layer's own classified top surface. That matches canonical
        // `discover_horizontal_shells` (`PrintObject.cpp`), which builds its
        // `solid` seed from the layer's own `slices`/`fill_surfaces` of the
        // target type rather than from whatever a previous seed projected onto
        // it. See the bottom walk below for why this matters there.
        //
        // The count floor (`d < k_top`) ORs with the canonical thickness arm
        // (`seed print_z - neighbour print_z < top_shell_thickness - EPSILON`),
        // so a thin-layer print keeps walking past the count cap until the
        // configured shell thickness is reached; `k_top == 0` still disables
        // the arm entirely, matching `num_solid_layers == 0` in canonical.
        if k_top > 0 {
            let seeds = gather_seeds(timeline, &local, |u| {
                (u.top_shell_index, u.top_solid_fill.as_ref())
            });
            let contributions: Vec<Vec<ShadowContribution>> = seeds
                .par_iter()
                .map(|(pos, seed_fill)| {
                    let max_depth =
                        top_shell_walk_depth(snapshot, timeline, *pos, k_top, top_thickness_mm);
                    project_shadow(
                        seed_fill,
                        snapshot,
                        source_key,
                        timeline,
                        (1..=max_depth as u8).map(|d| (d, *pos - usize::from(d))),
                    )
                })
                .collect();
            top_received = merge_shadow_contributions(&mut local, contributions, ShellSide::Top);
        }

        // Pass 2: seed-shadow projection for bottom (walk forward).
        //
        // Unlike the top walk, this one projects *forward*, so it writes into
        // positions the sequential version had not visited yet. Seeding each
        // chain from the live `local` therefore fed one seed's projection into
        // the next seed's shadow whenever two depth-0 bottom layers sat within
        // `k_bot` of each other — letting a shadow propagate further than
        // `k_bot` allows. Canonical `discover_horizontal_shells`
        // (`PrintObject.cpp`) does not do this: it rebuilds `solid` for each
        // seed layer from that layer's own `slices` / `fill_surfaces` of the
        // target type, and only the *scatter target* is mutated. Gathering
        // seeds up front restores that, and makes the chains independent as a
        // side effect. See `docs/DEVIATION_LOG.md`.
        //
        // Bottom distance is canonical `neighbour.bottom_z() - seed.bottom_z()`
        // with `bottom_z() = print_z - layer_height`, strict `< thickness -
        // EPSILON`; again the count floor ORs with the thickness arm and
        // `k_bot == 0` disables the walk.
        if k_bot > 0 {
            let seeds = gather_seeds(timeline, &local, |u| {
                (u.bottom_shell_index, u.bottom_solid_fill.as_ref())
            });
            let contributions: Vec<Vec<ShadowContribution>> = seeds
                .par_iter()
                .map(|(pos, seed_fill)| {
                    let max_depth = bottom_shell_walk_depth(
                        snapshot,
                        timeline,
                        source_key,
                        *pos,
                        k_bot,
                        bottom_thickness_mm,
                        layer_height_mm,
                    );
                    project_shadow(
                        seed_fill,
                        snapshot,
                        source_key,
                        timeline,
                        (1..=max_depth as u8).map(|d| (d, *pos + usize::from(d))),
                    )
                })
                .collect();
            merge_shadow_contributions(&mut local, contributions, ShellSide::Bottom);
        }

        // The depth-0 exposed seed remains top solid, not internal solid. Only
        // geometry propagated down from an upper shell layer is an
        // internal-solid bridge candidate.
        //
        // Each entry's difference reads only that entry, so the map is
        // processed in parallel. A slice that no top Pass-2 shadow reached
        // still holds the fill Pass 1 wrote, which is a clone of its seed, and
        // `A \ A` is empty: the clipper call is skipped for it.
        local.par_iter_mut().for_each(|(slice_idx, update)| {
            if let Some(top_fill) = update.top_solid_fill.as_ref() {
                update.internal_solid_fill = Some(if top_received.contains(slice_idx) {
                    let top_seed = update.top_solid_seed.as_deref().unwrap_or_default();
                    difference(top_fill, top_seed)
                } else {
                    Vec::new()
                });
            }
        });
    }

    Ok(local
        .into_iter()
        .map(|(slice_idx, update)| RegionEdit {
            slice_idx,
            object_id: source_key.object_id.clone(),
            region_id: source_key.region_id,
            variant_chain: source_key.variant_chain.clone(),
            update,
        })
        .collect())
}

/// Canonical `PrintObject::discover_vertical_shells` projection for one
/// region timeline, restricted to the `ensure_all` mode.
///
/// `local` carries the Pass-1 depth-0 top/bottom fills keyed by slice index.
/// Every layer gathers the top surfaces projected from layers above within
/// `top_shell_layers` (and bottom surfaces from below within
/// `bottom_shell_layers`), intersects the accumulated shell with the region's
/// internal fill domain, adds the internal area not covered by the
/// intersection of the gathered layers' fill domains (the sloping-wall
/// guarantee), regularizes it exactly as canonical does, and unions the
/// resulting `stInternalSolid` polygons into `internal_solid_fill`.
#[allow(clippy::too_many_arguments)]
fn apply_vertical_shell_projection(
    snapshot: &[SliceIR],
    source_key: &SupportSourceKey,
    timeline: &[usize],
    k_top: u8,
    k_bot: u8,
    top_thickness_mm: f32,
    bottom_thickness_mm: f32,
    fallback_layer_height_mm: f32,
    params: &VerticalShellParams,
    local: &mut HashMap<usize, RegionUpdate>,
) {
    let len = timeline.len();
    if len == 0 {
        return;
    }
    let layer_height_at = |timeline_pos: usize| -> f32 {
        let slice_idx = timeline[timeline_pos];
        snapshot[slice_idx]
            .find_region(source_key)
            .map(|region| region.effective_layer_height)
            .filter(|height| height.is_finite() && *height > 0.0)
            .unwrap_or(fallback_layer_height_mm)
    };
    let bottom_z_at = |timeline_pos: usize| -> f32 {
        snapshot[timeline[timeline_pos]].z - layer_height_at(timeline_pos)
    };
    let top_surfaces: Vec<Vec<ExPolygon>> = timeline
        .iter()
        .map(|slice_idx| {
            let fill = local
                .get(slice_idx)
                .and_then(|update| update.top_solid_fill.as_deref())
                .unwrap_or(&[]);
            offset(fill, params.expansion_mm, OffsetJoinType::Miter, 0.0)
        })
        .collect();
    let bottom_surfaces: Vec<Vec<ExPolygon>> = timeline
        .iter()
        .map(|slice_idx| {
            let fill = local
                .get(slice_idx)
                .and_then(|update| update.bottom_solid_fill.as_deref())
                .unwrap_or(&[]);
            offset(fill, params.expansion_mm, OffsetJoinType::Miter, 0.0)
        })
        .collect();
    let inset_to_fill = |regions: &[slicer_ir::SlicedRegion]| -> Vec<ExPolygon> {
        let mut fills = Vec::new();
        for region in regions {
            let source = if region.infill_areas.is_empty() {
                &region.polygons
            } else {
                &region.infill_areas
            };
            if params.fill_inset_mm > 0.0 {
                fills.extend(offset(
                    source,
                    -params.fill_inset_mm,
                    OffsetJoinType::Miter,
                    0.0,
                ));
            } else {
                fills.extend(source.iter().cloned());
            }
        }
        union_ex(&fills)
    };
    let holes_by_pos: Vec<Vec<ExPolygon>> = timeline
        .iter()
        .map(|&slice_idx| inset_to_fill(&snapshot[slice_idx].regions))
        .collect();
    let slice_footprints: Vec<Vec<ExPolygon>> = timeline
        .iter()
        .map(|&slice_idx| layer_support_footprint(&snapshot[slice_idx], &source_key.object_id))
        .collect();

    let combine_holes = |holes: &mut Vec<ExPolygon>, holes2: &[ExPolygon]| {
        if holes.is_empty() || holes2.is_empty() {
            holes.clear();
        } else {
            *holes = intersection(holes, holes2);
        }
    };
    let combine_shell = |shell: &mut Vec<ExPolygon>, shells2: &[ExPolygon]| {
        if shell.is_empty() {
            *shell = shells2.to_vec();
        } else if !shells2.is_empty() {
            shell.extend_from_slice(shells2);
            *shell = union_ex(shell);
        }
    };

    for pos in 0..len {
        let slice = &snapshot[timeline[pos]];
        let Some(region) = slice.find_region(source_key) else {
            continue;
        };
        let top_cur = local
            .get(&timeline[pos])
            .and_then(|update| update.top_solid_fill.clone())
            .unwrap_or_default();
        let bottom_cur = local
            .get(&timeline[pos])
            .and_then(|update| update.bottom_solid_fill.clone())
            .unwrap_or_default();
        let not_sparse = union(&union(&top_cur, &bottom_cur), &region.bridge_areas);
        let fill_domain = if params.fill_inset_mm > 0.0 {
            offset(
                &region.infill_areas,
                -params.fill_inset_mm,
                OffsetJoinType::Miter,
                0.0,
            )
        } else {
            region.infill_areas.clone()
        };
        let mut polygons_internal = difference(&fill_domain, &not_sparse);
        if !region.internal_solid_fill.is_empty() {
            polygons_internal = union(&polygons_internal, &region.internal_solid_fill);
        }
        if polygons_internal.is_empty() {
            continue;
        }

        let mut shell: Vec<ExPolygon> = Vec::new();
        let mut holes = holes_by_pos[pos].clone();
        // Canonical `PrintObject::discover_vertical_shells` first/last-layer
        // loops carry the same count-OR-thickness condition as the horizontal
        // pass: a candidate neighbour is gathered while `i < itop` (top) /
        // `i > ibottom` (bottom) OR its print-z / bottom-z distance from the
        // seed stays below `thickness - EPSILON`. `k == 0` still skips the
        // block entirely (canonical `n_*_layers > 0` guard).
        if k_top > 0 {
            let mut i = pos + 1;
            let itop = pos + k_top as usize;
            let seed_print_z = slice.z;
            let top_limit = top_thickness_mm - SHELL_THICKNESS_EPSILON_MM;
            let mut at_least_one = false;
            while i < len && (i < itop || snapshot[timeline[i]].z - seed_print_z < top_limit) {
                at_least_one = true;
                combine_holes(&mut holes, &holes_by_pos[i]);
                combine_shell(&mut shell, &top_surfaces[i]);
                i += 1;
            }
            if !at_least_one && i < len {
                let anchor_area = intersection(
                    &offset(
                        &top_surfaces[pos],
                        params.external_perimeter_spacing_mm,
                        OffsetJoinType::Miter,
                        0.0,
                    ),
                    &slice_footprints[i],
                );
                combine_shell(&mut shell, &anchor_area);
            }
        }
        if k_bot > 0 {
            let mut i = pos as isize - 1;
            let ibottom = pos as isize - k_bot as isize;
            let seed_bottom_z = bottom_z_at(pos);
            let bottom_limit = bottom_thickness_mm - SHELL_THICKNESS_EPSILON_MM;
            let mut at_least_one = false;
            while i >= 0 && (i > ibottom || seed_bottom_z - bottom_z_at(i as usize) < bottom_limit)
            {
                at_least_one = true;
                let index = i as usize;
                combine_holes(&mut holes, &holes_by_pos[index]);
                combine_shell(&mut shell, &bottom_surfaces[index]);
                i -= 1;
            }
            if !at_least_one && i >= 0 {
                let index = i as usize;
                let anchor_area = intersection(
                    &offset(
                        &bottom_surfaces[pos],
                        params.external_perimeter_spacing_mm,
                        OffsetJoinType::Miter,
                        0.0,
                    ),
                    &slice_footprints[index],
                );
                combine_shell(&mut shell, &anchor_area);
            }
        }

        let mut trimmed_shell = intersection(&shell, &polygons_internal);
        let outside_holes = difference(&polygons_internal, &holes);
        trimmed_shell.extend(outside_holes);
        if trimmed_shell.is_empty() {
            continue;
        }
        if !region.internal_solid_fill.is_empty() {
            trimmed_shell.extend(region.internal_solid_fill.iter().cloned());
        }
        let shell_union = union_ex(&trimmed_shell);
        if shell_union.is_empty() {
            continue;
        }

        let min_spacing = params.solid_infill_spacing_mm * 1.05;
        let r1 = 0.5 * 0.65 * min_spacing;
        let narrow_sparse = 0.5 * 1.2 * min_spacing;
        let tiny_overlap = 0.2 * min_spacing;
        let closed = offset2_ex(
            &shell_union,
            f64::from(-r1),
            f64::from(r1 + narrow_sparse),
            OffsetJoinType::Square,
            2.0,
        );
        let regularized: Vec<ExPolygon> = offset(
            &closed,
            -(narrow_sparse - tiny_overlap),
            OffsetJoinType::Square,
            0.0,
        )
        .into_iter()
        .filter(|polygon| {
            let object_volume = if pos > 0 && pos + 1 < len {
                intersection(&slice_footprints[pos - 1], &slice_footprints[pos + 1])
            } else {
                Vec::new()
            };
            let internal_volume = closing_ex(&polygons_internal, 0.0001, OffsetJoinType::Miter);
            let area_mm2 = expolygon_area(polygon) / MM2_IN_SQUARED_UNITS;
            let tiny = area_mm2 < f64::from(min_spacing) * 1.5;
            let covered_tiny = area_mm2 < f64::from(min_spacing) * 8.0
                && difference(std::slice::from_ref(polygon), &object_volume).is_empty();
            if !(tiny || covered_tiny) {
                return true;
            }
            let grown = offset(
                std::slice::from_ref(polygon),
                min_spacing,
                OffsetJoinType::Miter,
                0.0,
            );
            difference(&internal_volume, &grown).len() < internal_volume.len()
        })
        .collect();
        if regularized.is_empty() {
            continue;
        }
        let new_internal_solid = intersection(&polygons_internal, &regularized);
        if new_internal_solid.is_empty() {
            continue;
        }
        let merged = union(&region.internal_solid_fill, &new_internal_solid);
        local.entry(timeline[pos]).or_default().internal_solid_fill = Some(merged);
    }
}

/// Canonical `check_layer_id_pattern` (`utils.cpp`): 1-based dynamic solid
/// layer pattern matching for `extra_solid_infills`.
///
/// Accepted forms: `N` (every Nth layer, matching 1-based layers whose
/// `% N == 0`), `N#K` (K consecutive layers every N), and a comma-separated
/// explicit list where each token may be `N` or `N#K`. Whitespace and
/// surrounding single/double quotes are stripped; malformed tokens are
/// ignored (canonical `catch (...)`).
pub fn check_layer_id_pattern(pattern: &str, layer_id: i32) -> bool {
    if pattern.is_empty() || layer_id < 0 {
        return false;
    }
    let layer_id = layer_id + 1;

    let mut p: String = pattern
        .chars()
        .filter(|c| !matches!(c, ' ' | '\t' | '\n' | '\r'))
        .collect();
    if p.starts_with('"') || p.starts_with('\'') {
        p.remove(0);
    }
    if p.ends_with('"') || p.ends_with('\'') {
        p.pop();
    }
    if p.is_empty() {
        return false;
    }

    let parse = |token: &str| -> Option<i32> {
        if token.is_empty() {
            return None;
        }
        token.parse::<i32>().ok()
    };

    if p.contains(',') {
        for token in p.split(',') {
            if token.is_empty() {
                continue;
            }
            let Some((base, count_str)) = token.split_once('#') else {
                if let Some(value) = parse(token) {
                    if value == layer_id {
                        return true;
                    }
                }
                continue;
            };
            let Some(base_layer) = parse(base) else {
                continue;
            };
            let local_count = if count_str.is_empty() {
                1
            } else {
                let Some(count) = parse(count_str) else {
                    continue;
                };
                count
            };
            if base_layer > 0
                && local_count > 0
                && layer_id >= base_layer
                && layer_id < base_layer.saturating_add(local_count)
            {
                return true;
            }
        }
        return false;
    }

    let (interval, count) = match p.split_once('#') {
        Some((base, count_str)) => {
            let Some(interval) = parse(base) else {
                return false;
            };
            let count = if count_str.is_empty() {
                1
            } else {
                let Some(count) = parse(count_str) else {
                    return false;
                };
                count
            };
            (interval, count)
        }
        None => {
            let Some(interval) = parse(&p) else {
                return false;
            };
            (interval, 1)
        }
    };
    if interval <= 0 || count <= 0 {
        return false;
    }
    if layer_id < interval {
        return false;
    }
    let modulus = layer_id % interval;
    modulus >= 0 && modulus < count
}

/// Apply `extra_solid_infills` after shell projection: each matching layer's
/// sparse-infill domain becomes internal solid fill (`stInternal` ->
/// `stInternalSolid`). Top/bottom solid fills and locked bridge carriers are
/// excluded from the conversion.
fn apply_extra_solid_infills(slices: &mut [SliceIR], region_map: &RegionMapIR) {
    for slice in slices.iter_mut() {
        let layer_id = slice.global_layer_index as i32;
        let layer_index = slice.global_layer_index;
        for region in &mut slice.regions {
            let exact = RegionKey {
                global_layer_index: layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: region.variant_chain.clone(),
            };
            let resolved = if let Some(plan) = region_map.entries.get(&exact) {
                Some(region_map.config_for_raw(plan.config))
            } else {
                crate::layer_executor::config_for_region_smallest_chain(
                    region_map,
                    layer_index,
                    &region.object_id,
                    region.region_id,
                )
                .map(|config| region_map.config_for_raw(config))
            };
            let Some(resolved) = resolved else {
                continue;
            };
            let pattern = match resolved.extensions.get("extra_solid_infills") {
                Some(ConfigValue::String(text)) => text.as_str(),
                _ => continue,
            };
            if !check_layer_id_pattern(pattern, layer_id) {
                continue;
            }
            let solids = union(
                &union(&region.top_solid_fill, &region.bottom_solid_fill),
                &region.bridge_areas,
            );
            let sparse = difference(&region.infill_areas, &solids);
            if !sparse.is_empty() {
                region.internal_solid_fill = union(&region.internal_solid_fill, &sparse);
            }
        }
    }
}

/// Group contiguous sparse-infill layers per region (`PrintObject::combine_infill`).
///
/// Writes only the additive combination carriers on `SlicedRegion`:
/// `sparse_infill_height_mm` (summed height on the uppermost layer of each
/// group), `combined_sparse_infill_areas` (the thick intersection), and
/// `sparse_infill_void_areas` (the cleared zone excluded from sparse emission).
/// Walls (`effective_layer_height`) and locked bridge carriers are untouched.
fn apply_infill_combination(slices: &mut [SliceIR], region_map: &RegionMapIR) {
    let mut timelines: HashMap<SupportSourceKey, Vec<usize>> = HashMap::new();
    for (idx, slice) in slices.iter().enumerate() {
        for region in &slice.regions {
            timelines.entry(region.source_key()).or_default().push(idx);
        }
    }
    let canonical_epsilon = 1e-4_f64;
    for (source_key, timeline) in timelines {
        let Some(first_idx) = timeline.first().copied() else {
            continue;
        };
        let first_slice = &slices[first_idx];
        let exact = RegionKey {
            global_layer_index: first_slice.global_layer_index,
            object_id: source_key.object_id.clone(),
            region_id: source_key.region_id,
            variant_chain: source_key.variant_chain.clone(),
        };
        let resolved = if let Some(plan) = region_map.entries.get(&exact) {
            Some(region_map.config_for_raw(plan.config))
        } else {
            crate::layer_executor::config_for_region_smallest_chain(
                region_map,
                first_slice.global_layer_index,
                &source_key.object_id,
                source_key.region_id,
            )
            .map(|config| region_map.config_for_raw(config))
        };
        let Some(config) = resolved else {
            continue;
        };
        let enabled = matches!(
            config.extensions.get("infill_combination"),
            Some(ConfigValue::Bool(true))
        );
        if !enabled || config.sparse_infill_density == 0.0 {
            continue;
        }
        let nozzle_diameter = read_extension_float(config, "nozzle_diameter")
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(0.4);
        let max_lh = config
            .extensions
            .get("infill_combination_max_layer_height")
            .map(|value| match value {
                ConfigValue::FloatOrPercent {
                    value,
                    is_percent: true,
                } => value / 100.0 * nozzle_diameter,
                ConfigValue::FloatOrPercent {
                    value,
                    is_percent: false,
                } => *value,
                ConfigValue::Float(value) => *value,
                ConfigValue::Int(value) => *value as f64,
                ConfigValue::Percent(value) => value / 100.0 * nozzle_diameter,
                _ => 0.0,
            })
            .unwrap_or(nozzle_diameter);
        let cap = if max_lh > 0.0 {
            max_lh.min(nozzle_diameter)
        } else {
            nozzle_diameter
        };

        let layer_height_for = |region: &slicer_ir::SlicedRegion| -> f64 {
            let height = f64::from(region.effective_layer_height);
            if height.is_finite() && height > 0.0 {
                height
            } else {
                read_extension_float(config, "layer_height")
                    .filter(|value| value.is_finite() && *value > 0.0)
                    .unwrap_or(0.2)
            }
        };

        let mut combine = vec![0usize; timeline.len()];
        {
            let mut current_height = 0.0_f64;
            let mut num_layers = 0usize;
            for (pos, &slice_idx) in timeline.iter().enumerate() {
                let slice = &slices[slice_idx];
                if slice.global_layer_index == 0 {
                    continue;
                }
                let Some(region) = slice.find_region(&source_key) else {
                    continue;
                };
                let layer_height = layer_height_for(region);
                if current_height + layer_height >= cap + canonical_epsilon {
                    if pos > 0 {
                        combine[pos - 1] = num_layers;
                    }
                    current_height = 0.0;
                    num_layers = 0;
                }
                current_height += layer_height;
                num_layers += 1;
            }
            if let Some(last) = combine.last_mut() {
                *last = num_layers;
            }
        }

        // Geometry constants from the first grouped layer's config.
        let line_width = if config.line_width > 0.0 {
            config.line_width as f32
        } else {
            FALLBACK_LINE_WIDTH_MM
        };
        let mut width_context = slicer_core::flow::RoleWidthContext {
            line_width,
            nozzle_diameter: nozzle_diameter as f32,
            ..Default::default()
        };
        width_context.inner_wall_line_width =
            resolve_extension_width_mm(config, "inner_wall_line_width", nozzle_diameter).unwrap_or(
                if config.line_width > 0.0 {
                    config.line_width as f32
                } else {
                    line_width
                },
            );
        width_context.internal_solid_infill_line_width =
            resolve_extension_width_mm(config, "internal_solid_infill_line_width", nozzle_diameter)
                .unwrap_or(line_width);
        width_context.sparse_infill_line_width =
            resolve_extension_width_mm(config, "sparse_infill_line_width", nozzle_diameter)
                .unwrap_or(line_width);
        width_context.outer_wall_line_width = width_context.inner_wall_line_width;
        let perimeter_width = slicer_core::flow::resolve_role_width(
            slicer_ir::ExtrusionRole::InnerWall,
            false,
            false,
            &width_context,
        );
        let solid_infill_width = slicer_core::flow::resolve_role_width(
            slicer_ir::ExtrusionRole::InternalSolidInfill,
            false,
            false,
            &width_context,
        );

        for (pos, &num_layers) in combine.iter().enumerate() {
            if num_layers <= 1 {
                continue;
            }
            let start = pos + 1 - num_layers;
            let group_positions: Vec<usize> = (start..=pos).collect();
            let group_sparse: Vec<Vec<ExPolygon>> = group_positions
                .iter()
                .map(|&position| {
                    let slice = &slices[timeline[position]];
                    slice
                        .find_region(&source_key)
                        .map(sparse_zone_of_region)
                        .unwrap_or_default()
                })
                .collect();
            if group_sparse.iter().any(Vec::is_empty) {
                continue;
            }
            let mut intersection_polys = group_sparse[0].clone();
            for sparse in &group_sparse[1..] {
                intersection_polys = intersection(&intersection_polys, sparse);
                if intersection_polys.is_empty() {
                    break;
                }
            }
            if intersection_polys.is_empty() {
                continue;
            }
            let first_layer_height = slices[timeline[start]]
                .find_region(&source_key)
                .map(layer_height_for)
                .unwrap_or(0.2);
            let solid_spacing =
                line_width_to_spacing(solid_infill_width, first_layer_height as f32)
                    .unwrap_or(solid_infill_width);
            let area_threshold_units =
                f64::from(solid_spacing) * f64::from(solid_spacing) * MM2_IN_SQUARED_UNITS;
            if area_threshold_units > 0.0 {
                intersection_polys.retain(|polygon| expolygon_area(polygon) > area_threshold_units);
            }
            if intersection_polys.is_empty() {
                continue;
            }
            // Pattern-dependent clearance: sparse pattern selection is
            // holder-only (ADR-0076); use the canonical 1.5x factor for the
            // rectilinear/grid/line/monotonic/honeycomb class conservatively.
            let clearance_offset = 0.5 * perimeter_width + 1.5 * solid_infill_width;
            let mut clearance = Vec::new();
            for polygon in &intersection_polys {
                clearance.extend(offset(
                    std::slice::from_ref(polygon),
                    clearance_offset,
                    OffsetJoinType::Miter,
                    0.0,
                ));
            }
            let clearance = union_ex(&clearance);
            let mut summed_height = 0.0_f32;
            for &position in &group_positions {
                if let Some(region) = slices[timeline[position]].find_region(&source_key) {
                    summed_height += layer_height_for(region) as f32;
                }
            }
            for (group_index, &position) in group_positions.iter().enumerate() {
                let slice_idx = timeline[position];
                let sparse = {
                    let Some(region) = slices[slice_idx].find_region(&source_key) else {
                        continue;
                    };
                    sparse_zone_of_region(region)
                };
                let cleared = intersection(&sparse, &clearance);
                let is_upper = group_index + 1 == group_positions.len();
                let Some(region) = slices[slice_idx].find_region_mut(&source_key) else {
                    continue;
                };
                if is_upper {
                    region.combined_sparse_infill_areas =
                        union(&region.combined_sparse_infill_areas, &intersection_polys);
                    region.sparse_infill_height_mm = Some(summed_height);
                    let cleared_ring = difference(&cleared, &intersection_polys);
                    region.sparse_infill_void_areas =
                        union(&region.sparse_infill_void_areas, &cleared_ring);
                } else {
                    region.sparse_infill_void_areas =
                        union(&region.sparse_infill_void_areas, &cleared);
                }
            }
        }
    }
}

/// Sparse-only fill domain of a pre-partition region: `infill_areas` minus
/// the solid roles (top, bottom, internal-solid, bridges).
fn sparse_zone_of_region(region: &slicer_ir::SlicedRegion) -> Vec<ExPolygon> {
    let solids = union(
        &union(
            &union(&region.top_solid_fill, &region.bottom_solid_fill),
            &region.internal_solid_fill,
        ),
        &region.bridge_areas,
    );
    difference(&region.infill_areas, &solids)
}

// ============================================================================
// Canonical top/bottom opening
// ============================================================================

/// Fallback extrusion width (mm) when no per-region `line_width` is known.
/// The 0.4 mm nominal width; both the opening radius and the shadow step derive
/// from it.
const FALLBACK_LINE_WIDTH_MM: f32 = 0.4;

/// Canonical `detect_surfaces_type` divides the external-perimeter width by
/// this to get the opening radius: `opening_ex(diff, fw / 10)`.
const OPENING_RADIUS_DIVISOR: f32 = 10.0;

/// Canonical's `DefaultMiterLimit` (`ClipperUtils.hpp`), also used for the
/// bridge opening in `classify_unsupported_bridge_areas`.
const OPENING_MITER_LIMIT: f64 = 3.0;

/// Pass-1 opening radius in millimetres.
///
/// `opening_radius_mm` is canonical `PrintObject::detect_surfaces_type`'s
/// `opening_ex(diff, flow(frExternalPerimeter).scaled_width() / 10)` — a
/// tenth of the external-perimeter width, an anti-sliver opening that strips
/// features narrower than a fifth of an extrusion line. Pass 2 carries the
/// un-shrunk seed shadow (canonical `discover_horizontal_shells` keeps
/// `solid` constant across the scatter loop; see `project_shadow`).
struct ShellClassificationParams {
    opening_radius_mm: f32,
}

impl Default for ShellClassificationParams {
    fn default() -> Self {
        Self {
            opening_radius_mm: FALLBACK_LINE_WIDTH_MM / OPENING_RADIUS_DIVISOR,
        }
    }
}

/// Canonical morphological opening, `opening_ex(diff, radius)` with
/// `jtMiter` and miter limit 3 — the same call
/// `classify_unsupported_bridge_areas` makes for canonical's bridge opening,
/// and the same parameters canonical uses for the top/bottom surfaces.
///
/// The pre-t166 code used `offset(-r, Round)` then `offset(+r, Round)` with
/// `r = line_width / 2`, about 5x canonical's radius, which classified narrow
/// top/bottom features as non-solid where canonical keeps them.
fn apply_opening(polys: &[ExPolygon], r: f32) -> Vec<ExPolygon> {
    if polys.is_empty() || !(r > 0.0) {
        return polys.to_vec();
    }
    opening_ex(polys, r as f64, OffsetJoinType::Miter, OPENING_MITER_LIMIT)
}

/// Resolve the external-perimeter extrusion width (mm) that canonical's
/// `flow(frExternalPerimeter).scaled_width()` would report for this region.
///
/// The matched job authors `outer_wall_line_width = 0`, which is canonical's
/// **auto sentinel**, not a zero-width wall: `Flow` resolves it to the
/// profile's `line_width` before either classifier sees it. A resolver that
/// returns the literal `0.0` therefore does not "use canonical's width", it
/// disables the opening entirely — measured: with the literal value the
/// opening is a no-op (5,201,451 points in, 5,201,451 out, 6.8 ms for 974
/// calls) and every layer carries a depth-0 seed.
///
/// The policy lives in one place,
/// [`slicer_core::algos::prepass_slice::resolve_external_perimeter_width_mm`],
/// because `classify_unsupported_bridge_areas` resolves the same canonical
/// quantity for the bridge opening. Two copies drifted once (t168: the bridge
/// copy returned the literal zero and its opening was a no-op); there is one.
fn resolve_shell_external_width_mm(config: &ResolvedConfig) -> f32 {
    slicer_core::algos::prepass_slice::resolve_external_perimeter_width_mm(config)
}

/// Resolve the Pass-1 opening radius from the region's `ResolvedConfig`: a
/// tenth of the external-perimeter width. A region with no `RegionPlan` entry
/// takes the default fallback (`FALLBACK_LINE_WIDTH_MM / 10`).
fn resolve_opening_params(
    region_map: &RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> ShellClassificationParams {
    let Some(&first_idx) = timeline.first() else {
        return ShellClassificationParams::default();
    };
    let key = RegionKey {
        global_layer_index: slices[first_idx].global_layer_index,
        object_id: source_key.object_id.clone(),
        region_id: source_key.region_id,
        variant_chain: source_key.variant_chain.clone(),
    };
    if !region_map.entries.contains_key(&key) {
        return ShellClassificationParams::default();
    }
    let config = region_map.config_for(&key);
    let external_width_mm = resolve_shell_external_width_mm(config);
    ShellClassificationParams {
        opening_radius_mm: external_width_mm / OPENING_RADIUS_DIVISOR,
    }
}

fn read_extension_float(config: &ResolvedConfig, key: &str) -> Option<f64> {
    match config.extensions.get(key)? {
        ConfigValue::Float(value) => Some(*value),
        ConfigValue::Int(value) => Some(*value as f64),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } => Some(*value),
        ConfigValue::String(text) => text.trim().parse::<f64>().ok(),
        _ => None,
    }
}

fn read_extension_bool(config: &ResolvedConfig, key: &str) -> Option<bool> {
    match config.extensions.get(key)? {
        ConfigValue::Bool(value) => Some(*value),
        ConfigValue::Int(0) => Some(false),
        ConfigValue::Int(1) => Some(true),
        _ => None,
    }
}

fn resolve_extension_width_mm(config: &ResolvedConfig, key: &str, base_mm: f64) -> Option<f32> {
    match config.extensions.get(key)? {
        ConfigValue::Float(value) if *value > 0.0 => Some(*value as f32),
        ConfigValue::Int(value) if *value > 0 => Some(*value as f32),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        } if *value > 0.0 => Some(*value as f32),
        ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        } if *value > 0.0 && base_mm > 0.0 => Some((*value / 100.0 * base_mm) as f32),
        _ => None,
    }
}

fn resolve_top_surface_density_pct(config: &ResolvedConfig) -> f64 {
    match config.extensions.get("top_surface_density") {
        Some(ConfigValue::Percent(value)) => *value,
        Some(ConfigValue::Float(value)) => *value,
        Some(ConfigValue::Int(value)) => *value as f64,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: true,
        }) => *value,
        Some(ConfigValue::FloatOrPercent {
            value,
            is_percent: false,
        }) => *value,
        Some(ConfigValue::String(text)) => {
            let trimmed = text.trim();
            trimmed
                .strip_suffix('%')
                .unwrap_or(trimmed)
                .parse::<f64>()
                .unwrap_or(100.0)
        }
        _ => 100.0,
    }
}

/// Resolve the P94 top-surface expansion parameters for one region layer from
/// its `ResolvedConfig`. All three P94 keys live in
/// `ResolvedConfig::extensions`; `top_surface_density` is optional until
/// ticket 221 declares it and defaults to canonical 100%.
fn resolve_top_surface_expansion_params(
    config: &ResolvedConfig,
    layer_height_mm: f32,
) -> Result<TopSurfaceExpansionParams, ShellClassificationError> {
    let expansion_mm = read_extension_float(config, "top_surface_expansion").unwrap_or(0.0) as f32;
    let margin_mm =
        read_extension_float(config, "top_surface_expansion_margin").unwrap_or(0.0) as f32;
    let direction = match config.extensions.get("top_surface_expansion_direction") {
        None => TopSurfaceExpansionDirection::InwardAndOutward,
        Some(ConfigValue::String(text)) => parse_direction(text).map_err(|error| {
            ShellClassificationError::InvalidTopSurfaceExpansionDirection { value: error.value }
        })?,
        Some(other) => {
            return Err(
                ShellClassificationError::InvalidTopSurfaceExpansionDirection {
                    value: format!("{other:?}"),
                },
            )
        }
    };
    let ext_perimeter_width_mm = resolve_shell_external_width_mm(config);
    let nozzle_diameter_mm = read_extension_float(config, "nozzle_diameter")
        .filter(|value| *value > 0.0)
        .unwrap_or(0.4);
    let inner_wall_width_mm =
        resolve_extension_width_mm(config, "inner_wall_line_width", nozzle_diameter_mm)
            .unwrap_or(ext_perimeter_width_mm);
    let perimeter_spacing_mm = line_width_to_spacing(inner_wall_width_mm, layer_height_mm)
        .map_err(
            |error| ShellClassificationError::TopSurfaceExpansionSpacing {
                detail: error.to_string(),
            },
        )?;
    let top_solid_infill_width_mm =
        resolve_extension_width_mm(config, "top_surface_line_width", nozzle_diameter_mm).unwrap_or(
            if config.line_width > 0.0 {
                config.line_width as f32
            } else {
                FALLBACK_LINE_WIDTH_MM
            },
        );

    Ok(TopSurfaceExpansionParams {
        expansion_mm,
        margin_mm,
        direction,
        top_shell_layers: config.top_shell_layers,
        top_surface_density_pct: resolve_top_surface_density_pct(config),
        wall_loops: config.wall_loops,
        only_one_wall_top: read_extension_bool(config, "only_one_wall_top").unwrap_or(false),
        ext_perimeter_width_mm,
        perimeter_spacing_mm,
        top_solid_infill_width_mm,
    })
}

// ============================================================================
// Internal helpers
// ============================================================================

/// Fully computed internal-bridge commit for one layer. The expensive
/// per-layer clipper work depends only on committed geometry and on this
/// layer's own fields, so it can run in the independent qualification phase;
/// only the lower-layer candidate subtraction is order-dependent.
struct InternalBridgeLayerResult {
    qualified: Vec<ExPolygon>,
    angles: Vec<f32>,
}

/// Rectangular clip window for the negative `deep_infill_area` offset: the
/// union bounding box of the layer's internal-bridge candidates, grown by
/// enough to cover the erosion delta plus Clipper's miter reach (`miter_limit`
/// is 2.0 in [`offset`]). Every point whose erosion can reach a candidate lies
/// inside the window, so the eroded set is unchanged wherever a candidate
/// consumes it.
///
/// Only the erosion is windowed. The positive offset stays whole-layer because
/// `internal_bridge_angles` intersects the layer's sparse expansion area with
/// it and derives bridge directions from that whole-layer boundary anchor set;
/// clipping the positive operand moves bridge directions even though every
/// candidate is local (measured: eight benchy layers, up to 22 mm of fill
/// re-routing).
///
/// The window exists because the offset is a local operation: a point farther
/// than `miter_limit x |delta|` from the candidate bounding box cannot change
/// the eroded set inside it. `deep_infill_area` on a large plate extends far
/// beyond the candidate set, and paying to erode that geometry is what the
/// window removes.
fn internal_bridge_offset_window(
    region: &slicer_ir::SlicedRegion,
    qualify_spacing_mm: f32,
) -> Option<ExPolygon> {
    let mut min_x = i64::MAX;
    let mut min_y = i64::MAX;
    let mut max_x = i64::MIN;
    let mut max_y = i64::MIN;
    let mut any = false;
    for surface in &region.internal_solid_fill {
        for ring in std::iter::once(&surface.contour).chain(surface.holes.iter()) {
            for point in &ring.points {
                min_x = min_x.min(point.x);
                min_y = min_y.min(point.y);
                max_x = max_x.max(point.x);
                max_y = max_y.max(point.y);
                any = true;
            }
        }
    }
    if !any {
        return None;
    }
    // 4.5 * spacing is the erosion delta; miter_limit 2.0 doubles its reach.
    // One extra spacing keeps the rectangle clear of the offset boundary so
    // the clipped operand is not itself the clip boundary.
    let margin_mm = (2.0 * 4.5 + 1.0) * qualify_spacing_mm;
    let margin = (f64::from(margin_mm) * slicer_ir::UNITS_PER_MM).ceil() as i64;
    Some(ExPolygon {
        contour: slicer_ir::Polygon {
            points: vec![
                slicer_ir::Point2 {
                    x: min_x - margin,
                    y: min_y - margin,
                },
                slicer_ir::Point2 {
                    x: max_x + margin,
                    y: min_y - margin,
                },
                slicer_ir::Point2 {
                    x: max_x + margin,
                    y: max_y + margin,
                },
                slicer_ir::Point2 {
                    x: min_x - margin,
                    y: max_y + margin,
                },
            ],
        },
        holes: Vec::new(),
    })
}

/// Compute the exact commit result for one layer from `deep_infill_area`
/// (already lower-candidate-subtracted by the caller when required).
///
/// A surface contributes its qualified polygons when it passes both the
/// deep-sparse clip test and `qualify_internal_bridge_surface`. The two tests
/// are independent filters and the second depends only on the layer's own
/// unsupported set, never on `deep_infill_area`, so phase A runs it once per
/// surface up front (`surface_qualifications`) and this function applies only
/// the first — the same retained polygons, extended in the same surface order.
#[allow(clippy::too_many_arguments)]
fn compute_internal_bridge_layer(
    region: &slicer_ir::SlicedRegion,
    surface_qualifications: &[(usize, Vec<ExPolygon>)],
    qualify_spacing_mm: f32,
    bridge_spacing_mm: f32,
    internal_bridge_angle: f32,
    deep_infill_area: Vec<ExPolygon>,
    object_id: &ObjectId,
    region_id: RegionId,
    layer_index: u32,
    print_z: f32,
) -> Option<InternalBridgeLayerResult> {
    let deep_infill_clip_area = offset(
        &deep_infill_area,
        1.5 * qualify_spacing_mm,
        OffsetJoinType::Miter,
        0.0,
    );
    let mut qualified: Vec<ExPolygon> = Vec::new();
    for (surface_index, polys) in surface_qualifications {
        let surface = &region.internal_solid_fill[*surface_index];
        let expanded_candidate = offset(
            std::slice::from_ref(surface),
            qualify_spacing_mm,
            OffsetJoinType::Miter,
            0.0,
        );
        if intersection(&expanded_candidate, &deep_infill_clip_area).is_empty() {
            log::debug!(
                "internal bridge skip object={} region={} layer={} print_z={} reason=deep_sparse_clip_empty",
                object_id, region_id, layer_index, print_z
            );
            continue;
        }
        qualified.extend(polys.iter().cloned());
    }
    // Only the surviving candidates are filtered against this erosion,
    // so an empty candidate set skips the offset entirely.
    let internal_unsupported_area = if qualified.is_empty() || deep_infill_area.is_empty() {
        Vec::new()
    } else {
        // Only the surviving candidates consume this erosion, and each is
        // inside the offset window by construction, so the whole-layer operand
        // can be clipped without changing the retained set.
        let window = internal_bridge_offset_window(region, qualify_spacing_mm);
        let clipped;
        let operand: &[ExPolygon] = match &window {
            Some(rect) => {
                clipped = intersection(&deep_infill_area, std::slice::from_ref(rect));
                &clipped
            }
            None => &deep_infill_area,
        };
        offset(
            operand,
            -(4.5 * qualify_spacing_mm),
            OffsetJoinType::Miter,
            0.0,
        )
    };
    qualified.retain(|polygon| {
        !intersection(std::slice::from_ref(polygon), &internal_unsupported_area).is_empty()
    });
    if qualified.is_empty() {
        log::debug!(
            "internal bridge skip object={} region={} layer={} print_z={} reason=qualified_empty_or_deep_sparse_clip surfaces={}",
            object_id,
            region_id,
            layer_index,
            print_z,
            region.internal_solid_fill.len()
        );
        return None;
    }
    // One bridge direction per qualified polygon (canonical
    // `bridge_over_infill` direction step). The fill module draws each
    // polygon at its own angle; the region-wide
    // `bridge_orientation_deg` stays the external-bridge direction.
    slicer_core::algos::bridge_over_infill::presort_bridge_candidates(&mut qualified);
    let expansion_area = {
        let not_sparse = union(
            &union(&region.top_solid_fill, &region.bottom_solid_fill),
            &region.bridge_areas,
        );
        union(
            &difference(&region.infill_areas, &not_sparse),
            &region.internal_solid_fill,
        )
    };
    let angles = slicer_core::algos::bridge_over_infill::internal_bridge_angles(
        &qualified,
        &slicer_core::algos::bridge_over_infill::InternalBridgeAngleInputs {
            deep_infill_clip_area: &deep_infill_clip_area,
            internal_unsupported_area: &internal_unsupported_area,
            expansion_area: &expansion_area,
            total_fill_area: &region.infill_areas,
            spacing_mm: bridge_spacing_mm,
            override_deg: internal_bridge_angle,
        },
    );
    Some(InternalBridgeLayerResult { qualified, angles })
}

/// Add the model rotation to every angle of an internal-bridge result when
/// `internal_bridge_alignment_deg` is `Some` (canonical absolute
/// `internal_bridge_angle` arm with `align_infill_direction_to_model`).
fn align_internal_bridge_angles(
    mut result: Option<InternalBridgeLayerResult>,
    internal_bridge_alignment_deg: Option<f32>,
) -> Option<InternalBridgeLayerResult> {
    if let (Some(result), Some(rotation_deg)) = (result.as_mut(), internal_bridge_alignment_deg) {
        for angle in &mut result.angles {
            *angle += rotation_deg;
        }
    }
    result
}

/// `committed` returns the internal-bridge polygons phase B has already
/// committed on a slice, if any. A commit appends them to the slice's
/// `bridge_areas`, so they are appended after the slice's own `bridge_areas`
/// here — the exact sequence the committed slice would hold.
#[allow(clippy::too_many_arguments)]
fn build_bridge_depth_layers<'c>(
    slices: &[SliceIR],
    timeline: &[usize],
    depth_start: usize,
    timeline_position: usize,
    source_key: &SupportSourceKey,
    density_for: &dyn Fn(&slicer_ir::SlicedRegion, u32) -> f32,
    committed: &dyn Fn(usize) -> Option<&'c [ExPolygon]>,
) -> Vec<slicer_core::algos::bridge_over_infill::BridgeDepthLayer> {
    timeline[depth_start..=timeline_position]
        .iter()
        .filter_map(|&lower_idx| {
            let lower = slices[lower_idx].find_region(source_key)?;
            let density = density_for(lower, slices[lower_idx].global_layer_index);
            let mut not_sparse = lower.top_solid_fill.clone();
            not_sparse.extend(lower.bottom_solid_fill.iter().cloned());
            not_sparse.extend(lower.internal_solid_fill.iter().cloned());
            not_sparse.extend(lower.bridge_areas.iter().cloned());
            if let Some(polys) = committed(lower_idx) {
                not_sparse.extend(polys.iter().cloned());
            }
            Some(slicer_core::algos::bridge_over_infill::BridgeDepthLayer {
                print_z: slices[lower_idx].z,
                sparse_infill: if density < 99.9 {
                    lower.infill_areas.clone()
                } else {
                    Vec::new()
                },
                not_sparse_infill: if density >= 99.9 {
                    let mut dense = lower.infill_areas.clone();
                    dense.extend(not_sparse);
                    dense
                } else {
                    not_sparse
                },
            })
        })
        .collect()
}

/// Settle one commit cluster's speculative outcomes, in member order.
///
/// `speculated[k]` is member `k`'s outcome computed under the assumption that
/// every earlier member committed exactly its `precomputed` result (an
/// outcome is `None` = publish the precomputed result, `Some(result)` = a
/// recompute). A member's step reads earlier members only through their
/// committed polygons (`commit`), so while every earlier member's real commit
/// equals its precomputed one, the assumption held for this member and its
/// speculative outcome is the real one. From the first member whose real
/// commit differs, every remaining member is evaluated with `evaluate`
/// against the real commits so far, keyed by slice (`slice_of`) — the plain
/// sequential loop. With `trust_speculation = false` every member is
/// evaluated that way and `speculated` is ignored. Returns the outcomes and
/// whether the speculation missed.
#[allow(clippy::too_many_arguments)]
fn settle_speculation<R>(
    members: std::ops::Range<usize>,
    trust_speculation: bool,
    speculated: Vec<Option<Option<R>>>,
    precomputed: &[Option<R>],
    commit: impl Fn(&R) -> &[ExPolygon],
    slice_of: impl Fn(usize) -> usize,
    evaluate: impl Fn(usize, &HashMap<usize, &[ExPolygon]>) -> Option<Option<R>>,
) -> (Vec<(usize, Option<Option<R>>)>, bool) {
    debug_assert!(!trust_speculation || members.len() == speculated.len());
    // Polygons really committed so far, by slice.
    let mut committed: HashMap<usize, Vec<ExPolygon>> = HashMap::new();
    let mut diverged = !trust_speculation;
    let mut missed = false;
    let mut speculated = speculated.into_iter();
    let mut outcomes = Vec::with_capacity(members.len());
    for member in members {
        let outcome = match speculated.next() {
            Some(speculated) if !diverged => speculated,
            _ => {
                let view: HashMap<usize, &[ExPolygon]> = committed
                    .iter()
                    .map(|(&slice_idx, polys)| (slice_idx, polys.as_slice()))
                    .collect();
                evaluate(member, &view)
            }
        };
        let result = match &outcome {
            Some(recomputed) => recomputed.as_ref(),
            None => precomputed[member].as_ref(),
        };
        let real_commit = result.map(&commit);
        if real_commit != precomputed[member].as_ref().map(&commit) {
            missed |= !diverged;
            diverged = true;
        }
        if let Some(polys) = real_commit {
            committed.insert(slice_of(member), polys.to_vec());
        }
        outcomes.push((member, outcome));
    }
    (outcomes, missed)
}

/// Partition commit-phase layers into independent clusters.
///
/// `positions[i]` is layer `i`'s timeline position (strictly ascending) and
/// `dependency_starts[i]` the first timeline position whose commits layer `i`
/// can read; it reads nothing at or above its own position. Returns
/// contiguous, ascending index ranges into `positions` covering every layer
/// once, such that **every earlier layer `j` with `positions[j] >=
/// dependency_starts[i]` is in layer `i`'s range**. That is the property that
/// makes running each range sequentially, ranges in parallel, equal to one
/// sequential pass: a layer can only observe commits made inside its own
/// range, and inside a range the order is the sequential order.
///
/// The windows' readable layers form a suffix of the earlier layers, so the
/// earliest readable layer decides: a layer whose window reaches back into one
/// or more earlier ranges merges them all with itself. This matters when
/// layer heights vary — a later layer's window can reach past the layer that
/// started the current range, into the range before it.
fn dependent_layer_clusters(
    positions: &[usize],
    dependency_starts: &[usize],
) -> Vec<std::ops::Range<usize>> {
    debug_assert_eq!(positions.len(), dependency_starts.len());
    debug_assert!(positions.windows(2).all(|pair| pair[0] < pair[1]));
    let mut clusters: Vec<std::ops::Range<usize>> = Vec::new();
    for (index, &dependency_start) in dependency_starts.iter().enumerate() {
        let first_read =
            positions[..index].partition_point(|&position| position < dependency_start);
        if first_read == index {
            clusters.push(index..index + 1);
            continue;
        }
        let first_cluster = clusters.partition_point(|cluster| cluster.end <= first_read);
        let start = clusters[first_cluster].start;
        clusters.truncate(first_cluster);
        clusters.push(start..index + 1);
    }
    clusters
}

/// Packet 234a — canonical `bridge_over_infill` gather port (the support-math
/// functions landed in `slicer_core::algos::bridge_over_infill`). For each
/// region timeline, qualifies the upper layer's `internal_solid_fill` surfaces
/// against the committed layer below and authors the qualified internal-bridge
/// polygons into `SlicedRegion::internal_bridge_areas`, with one bridge
/// direction per polygon in `SlicedRegion::internal_bridge_angles_deg` for the
/// same-layer InfillPostProcess arm to construct and emit. This is the single
/// internal-bridge producer: the fill module holding the bridge claim emits
/// each polygon at its own angle. Extends `bridge_areas` with the qualified
/// polygons so the existing partition dataflow (`region_partition` derives
/// `sparse_infill_area = difference(wall_inset, bridge ∪ bottom ∪ top)` at
/// Perimeters commit) keeps module sparse infill out of the gated area.
///
/// Qualification runs in parallel, followed by ordered commits that can read
/// earlier layers' bridge areas; the commits run sequentially inside each
/// cluster of mutually dependent layers and in parallel across clusters (see
/// `dependent_layer_clusters`). Only this prepass legally sees every
/// committed layer; per-layer stage arms run with private arenas. Config
/// resolves through `region_map.config_for(...).extensions`, mirroring how
/// undeclared module keys are routed there by the host resolver.
fn gate_internal_bridge_sites(
    slices: &mut [SliceIR],
    timelines: &HashMap<SupportSourceKey, Vec<usize>>,
    region_map: &RegionMapIR,
    object_layers: &HashMap<ObjectId, HashSet<u32>>,
    lower_layer_polygons: &HashMap<(ObjectId, u32), Vec<ExPolygon>>,
) -> InternalBridgeGateStats {
    gate_internal_bridge_sites_clustered(
        slices,
        timelines,
        region_map,
        object_layers,
        lower_layer_polygons,
        dependent_layer_clusters,
        true,
    )
}

/// Counters for one `gate_internal_bridge_sites` run, summed over timelines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InternalBridgeGateStats {
    /// Layers that left phase A with at least one qualifying surface.
    prep_layers: usize,
    /// Commit clusters those layers were split into.
    clusters: usize,
    /// Layers recomputed against committed lower layers in phase B.
    recomputed: usize,
    /// Clusters in which some layer committed something other than its
    /// precomputed result, so the speculation was abandoned from there on.
    speculation_misses: usize,
}

/// Signature of the phase-B partitioner (see `dependent_layer_clusters`).
type CommitClustering = fn(&[usize], &[usize]) -> Vec<std::ops::Range<usize>>;

/// `gate_internal_bridge_sites` with the phase-B partitioner and the
/// speculation as parameters, so tests can compare the production
/// configuration against one whole-timeline cluster without speculation —
/// the plain sequential loop — and against no grouping at all.
fn gate_internal_bridge_sites_clustered(
    slices: &mut [SliceIR],
    timelines: &HashMap<SupportSourceKey, Vec<usize>>,
    region_map: &RegionMapIR,
    object_layers: &HashMap<ObjectId, HashSet<u32>>,
    lower_layer_polygons: &HashMap<(ObjectId, u32), Vec<ExPolygon>>,
    clustering: CommitClustering,
    speculate: bool,
) -> InternalBridgeGateStats {
    let mut stats = InternalBridgeGateStats::default();
    // Keep first-pass qualifications separate from carrier-free duplicates so a
    // duplicated area cannot become a new qualification candidate on the next
    // timeline entry.
    // Qualified polygons and their index-aligned bridge angles.
    type QualifiedSites = (Vec<ExPolygon>, Vec<f32>);
    let mut qualified_by_entry: HashMap<(usize, SupportSourceKey), QualifiedSites> = HashMap::new();
    let density_for = |region: &slicer_ir::SlicedRegion, layer_index: u32| {
        let exact = RegionKey {
            global_layer_index: layer_index,
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
        };
        // `sparse_infill_density` is the canonical percent key (default 20 =
        // 20%); the fully-dense threshold below is expressed in percent.
        if let Some(plan) = region_map.entries.get(&exact) {
            return region_map.config_for_raw(plan.config).sparse_infill_density;
        }
        crate::layer_executor::config_for_region_smallest_chain(
            region_map,
            layer_index,
            &region.object_id,
            region.region_id,
        )
        .map(|config| region_map.config_for_raw(config).sparse_infill_density)
        .unwrap_or(0.0)
    };
    // Lower-layer solid support is pooled across regions. Dense regions are
    // wholly solid; sparse regions contribute every persisted solid surface.
    let mut lower_layer_solids: HashMap<(ObjectId, u32), Vec<ExPolygon>> = HashMap::new();
    for slice in slices.iter() {
        for region in &slice.regions {
            let entry = lower_layer_solids
                .entry((region.object_id.clone(), slice.global_layer_index))
                .or_default();
            let density = density_for(region, slice.global_layer_index);
            if density >= 99.9 {
                entry.extend(region.infill_areas.iter().cloned());
            } else {
                entry.extend(region.top_solid_fill.iter().cloned());
                entry.extend(region.bottom_solid_fill.iter().cloned());
                entry.extend(region.internal_solid_fill.iter().cloned());
                entry.extend(region.bridge_areas.iter().cloned());
            }
        }
    }

    for (source_key, timeline) in timelines {
        // Resolve this region's flow settings once from its first timeline
        // entry, mirroring `resolve_opening_radius`'s key construction and
        // contains_key guard (`config_for` panics on unknown keys).
        let Some(&first_idx) = timeline.first() else {
            continue;
        };
        let key = RegionKey {
            global_layer_index: slices[first_idx].global_layer_index,
            object_id: source_key.object_id.clone(),
            region_id: source_key.region_id,
            variant_chain: source_key.variant_chain.clone(),
        };
        let resolved = if region_map.entries.contains_key(&key) {
            Some(region_map.config_for(&key))
        } else {
            None
        };
        let ext_float = |name: &str, default: f32| -> f32 {
            resolved
                .and_then(|config| config.extensions.get(name))
                .and_then(|value| match value {
                    ConfigValue::Float(f) => Some(*f as f32),
                    ConfigValue::Int(i) => Some(*i as f32),
                    _ => None,
                })
                .unwrap_or(default)
        };
        let ext_abs = |name: &str, base: f32| -> Option<f32> {
            match resolved?.extensions.get(name)? {
                ConfigValue::Float(value) => Some(*value as f32),
                ConfigValue::Int(value) => Some(*value as f32),
                ConfigValue::Percent(value) => Some(*value as f32 / 100.0 * base),
                ConfigValue::FloatOrPercent { value, is_percent } => Some(if *is_percent {
                    *value as f32 / 100.0 * base
                } else {
                    *value as f32
                }),
                _ => None,
            }
        };
        let nofilter = resolved
            .and_then(|config| config.extensions.get("dont_filter_internal_bridges"))
            .and_then(|value| match value {
                ConfigValue::Bool(flag) => Some(*flag),
                _ => None,
            })
            .unwrap_or(false);
        let extra_bridge_layer = resolved
            .and_then(|config| config.extensions.get("enable_extra_bridge_layer"))
            .is_some_and(|value| match value {
                ConfigValue::Bool(flag) => *flag,
                ConfigValue::Int(value) => *value != 0,
                ConfigValue::Float(value) | ConfigValue::Percent(value) => *value != 0.0,
                ConfigValue::FloatOrPercent { value, .. } => *value != 0.0,
                ConfigValue::String(value) => !value.is_empty() && value != "0" && value != "false",
                ConfigValue::List(values) => !values.is_empty(),
            });
        let nozzle_diameter = ext_float("nozzle_diameter", 0.4);
        let solid_infill_width = slicer_core::flow::resolve_role_width(
            slicer_ir::ExtrusionRole::InternalSolidInfill,
            false,
            false,
            &slicer_core::flow::RoleWidthContext {
                line_width: resolved.map_or(0.0, |config| config.line_width as f32),
                nozzle_diameter,
                internal_solid_infill_line_width: ext_abs(
                    "internal_solid_infill_line_width",
                    nozzle_diameter,
                )
                .unwrap_or(0.0),
                ..Default::default()
            },
        );
        // Canonical: expansion_multiplier 3 under strict filtering, 1 when the
        // filter is relaxed in any way (ibfLimited / ibfNofilter).
        let expansion_multiplier: f64 = if nofilter { 1.0 } else { 3.0 };
        // Bridging-flow spacing for the direction step (canonical
        // `bridging_flow(frSolidInfill, true).scaled_spacing()` per candidate).
        let bridge_spacing_mm = slicer_core::flow::canonical_bridging_flow(
            ext_abs("bridge_line_width", nozzle_diameter).unwrap_or(0.0),
            ext_float("internal_bridge_flow", 1.0),
            nozzle_diameter,
        )
        .spacing_mm;
        // Canonical absolute `internal_bridge_angle` override; 0 = automatic.
        let internal_bridge_angle = ext_float("internal_bridge_angle", 0.0);
        // Canonical `PrintObject::bridge_over_infill` absolute arm: the model
        // rotation is added to a positive `internal_bridge_angle` override only
        // when `align_infill_direction_to_model` is on. The `> 0` gate is
        // evaluated on the raw key before adding, so a negative sum stays an
        // override; automatic (detected) angles are never aligned.
        let internal_bridge_alignment_deg: Option<f32> = if internal_bridge_angle > 0.0
            && resolved.is_some_and(slicer_ir::ResolvedConfig::align_infill_direction_to_model)
        {
            Some(resolved.map_or(0.0, slicer_ir::ResolvedConfig::model_rotation_deg) as f32)
        } else {
            None
        };

        // Ascending print_z for this timeline, resolved once. Both bridge-depth
        // windows below are expressed against it, so neither has to materialise
        // the layers it will not read.
        let timeline_zs: Vec<f32> = timeline.iter().map(|&idx| slices[idx].z).collect();

        // Phase A — qualification. Every step below reads only committed
        // geometry (`slices`, and the two lower-layer maps built before this
        // loop), and touches no field that phase B writes, so the layer axis is
        // independent here even though the commit phase that follows is not.
        // `unsupported_span_areas` alone is four full-layer clipper ops per
        // layer and was the stage's largest serial block.
        let slices_ro: &[SliceIR] = slices;
        let preps: Vec<LayerPrep> = timeline
            .par_iter()
            .enumerate()
            .filter_map(|(timeline_position, &slice_idx)| {
            // The first layer has no lower layer — nothing can span it.
            let lower_index = slices_ro[slice_idx]
                .global_layer_index
                .checked_sub(1)
                .filter(|lower_index| {
                    object_layers
                        .get(&source_key.object_id)
                        .is_some_and(|layers| layers.contains(lower_index))
                })?;
            let lower_fills = lower_layer_polygons
                .get(&(source_key.object_id.clone(), lower_index))?;
            let empty_solids: Vec<ExPolygon> = Vec::new();
            let lower_solids = lower_layer_solids
                .get(&(source_key.object_id.clone(), lower_index))
                .unwrap_or(&empty_solids);
            let layer_index = slices_ro[slice_idx].global_layer_index;
            let print_z = slices_ro[slice_idx].z;
            let candidate = slices_ro[slice_idx].find_region(source_key);
            let target_flow_height = candidate
                .and_then(|candidate| {
                    let key = RegionKey {
                        global_layer_index: layer_index,
                        object_id: source_key.object_id.clone(),
                        region_id: source_key.region_id,
                        variant_chain: candidate.variant_chain.clone(),
                    };
                    let key = if region_map.entries.contains_key(&key) {
                        key
                    } else {
                        RegionKey {
                            variant_chain: Vec::new(),
                            ..key
                        }
                    };
                    region_map.entries.contains_key(&key).then(|| {
                        region_map
                            .config_for(&key)
                            .extensions
                            .get("layer_height")
                            .and_then(|value| match value {
                                ConfigValue::Float(value) => Some(*value as f32),
                                ConfigValue::Int(value) => Some(*value as f32),
                                _ => None,
                            })
                    })
                })
                .flatten()
                .unwrap_or(0.2);
            let Ok(qualify_spacing_mm) =
                slicer_core::flow::line_width_to_spacing(solid_infill_width, target_flow_height)
            else {
                log::error!(
                    "internal bridge skip object={} region={} layer={} print_z={} reason=invalid_solid_infill_flow",
                    source_key.object_id,
                    source_key.region_id,
                    layer_index,
                    print_z
                );
                return None;
            };
            // Both early-outs below are hoisted ahead of the depth gather and
            // its offsets. They decide the layer entirely from geometry already
            // in hand, and on ordinary models they reject the large majority of
            // layer-visits (see DEV-148's skip histogram) — running them last
            // meant paying for two full-layer `offset`s per rejected layer and
            // throwing the result away. Guard order is preserved so the skip
            // histogram is unchanged.
            let candidate = match candidate {
                Some(candidate) if !candidate.internal_solid_fill.is_empty() => candidate,
                _ => {
                    log::debug!(
                        "internal bridge skip object={} region={} layer={} print_z={} reason=internal_solid_fill_empty",
                        source_key.object_id,
                        source_key.region_id,
                        layer_index,
                        print_z
                    );
                    return None;
                }
            };
            // The unsupported set is only ever read through
            // `intersection(surface, unsupported)` below, so lower-layer
            // geometry beyond the surfaces' reach is dropped first (whole
            // polygons and holes only, never clipped; see
            // `unsupported_span_areas_near`).
            let unsupported = slicer_core::algos::bridge_over_infill::unsupported_span_areas_near(
                lower_fills,
                lower_solids,
                qualify_spacing_mm,
                expansion_multiplier,
                &candidate.internal_solid_fill,
            );
            if unsupported.is_empty() {
                log::debug!(
                    "internal bridge skip object={} region={} layer={} print_z={} reason=unsupported_empty",
                    source_key.object_id,
                    source_key.region_id,
                    layer_index,
                    print_z
                );
                return None;
            }
            // `qualify_internal_bridge_surface` reads only the surface, the
            // unsupported set and the layer's spacing — not the deep-infill
            // area the later steps gather — so it is decided here, once per
            // surface. A layer none of whose surfaces qualify can only ever
            // produce an empty candidate set, in the precompute and in any
            // phase-B recompute alike, so it leaves the pipeline now instead
            // of paying for the depth gather and its offsets.
            let surface_qualifications: Vec<(usize, Vec<ExPolygon>)> = candidate
                .internal_solid_fill
                .iter()
                .enumerate()
                .filter_map(|(surface_index, surface)| {
                    slicer_core::algos::bridge_over_infill::qualify_internal_bridge_surface(
                        surface,
                        &unsupported,
                        qualify_spacing_mm,
                        nofilter,
                    )
                    // An empty acceptance extends nothing downstream.
                    .filter(|polys| !polys.is_empty())
                    .map(|polys| (surface_index, polys))
                })
                .collect();
            if surface_qualifications.is_empty() {
                log::debug!(
                    "internal bridge skip object={} region={} layer={} print_z={} reason=qualified_empty_or_deep_sparse_clip surfaces={}",
                    source_key.object_id,
                    source_key.region_id,
                    layer_index,
                    print_z,
                    candidate.internal_solid_fill.len()
                );
                return None;
            }
            Some(LayerPrep {
                timeline_position,
                slice_idx,
                layer_index,
                print_z,
                target_flow_height,
                qualify_spacing_mm,
                surface_qualifications,
            })
            })
            .collect();

        // Precompute the exact commit result for every qualified layer in
        // parallel. The only order-dependent input is the set of lower-layer
        // bridge polygons subtracted by
        // `remove_filled_polygons_on_lower_layers`; when that set is empty the
        // result below is exact and phase B merely publishes it.
        let no_commits = |_: usize| -> Option<&[ExPolygon]> { None };
        let mut precomputed: Vec<Option<InternalBridgeLayerResult>> = preps
            .par_iter()
            .map(|prep| {
                let region = slices_ro[prep.slice_idx].find_region(source_key)?;
                let depth_start = slicer_core::algos::bridge_over_infill::depth_window_start(
                    &timeline_zs[..=prep.timeline_position],
                    prep.timeline_position,
                    prep.target_flow_height,
                    slicer_core::algos::bridge_over_infill::BRIDGE_FLOW_HEIGHT_FACTOR,
                );
                let depth_layers = build_bridge_depth_layers(
                    slices_ro,
                    timeline,
                    depth_start,
                    prep.timeline_position,
                    source_key,
                    &density_for,
                    &no_commits,
                );
                let deep_infill_area = slicer_core::algos::bridge_over_infill::gather_areas_w_depth(
                    &depth_layers,
                    depth_layers.len().saturating_sub(1),
                    prep.target_flow_height,
                    slicer_core::algos::bridge_over_infill::BRIDGE_FLOW_HEIGHT_FACTOR,
                );
                align_internal_bridge_angles(
                    compute_internal_bridge_layer(
                        region,
                        &prep.surface_qualifications,
                        prep.qualify_spacing_mm,
                        bridge_spacing_mm,
                        internal_bridge_angle,
                        deep_infill_area,
                        &source_key.object_id,
                        source_key.region_id,
                        prep.layer_index,
                        prep.print_z,
                    ),
                    internal_bridge_alignment_deg,
                )
            })
            .collect();

        // Phase B — commit. A layer reads the commits of earlier layers of
        // this same pass in exactly two places, both over a window that ends
        // just below it: `lower_candidates` reads `internal_bridge_areas` over
        // the `filled_window_start` window, and the recompute's depth gather
        // reads `bridge_areas` over the `depth_window_start` window. Only a
        // layer in `preps` can commit. `dependent_layer_clusters` groups the
        // layers so that every earlier prep layer inside a layer's window sits
        // in that layer's own cluster; each cluster then runs the sequential
        // commit loop over its own layers in timeline order, seeing its own
        // earlier commits through `committed` and nothing else, which is
        // exactly the state the whole-timeline sequential loop would have
        // shown it. Clusters are independent and run in parallel.
        let dependency_starts: Vec<usize> = preps
            .iter()
            .map(|prep| {
                let depth_start = slicer_core::algos::bridge_over_infill::depth_window_start(
                    &timeline_zs[..=prep.timeline_position],
                    prep.timeline_position,
                    prep.target_flow_height,
                    slicer_core::algos::bridge_over_infill::BRIDGE_FLOW_HEIGHT_FACTOR,
                );
                let filled_start = slicer_core::algos::bridge_over_infill::filled_window_start(
                    &timeline_zs[..prep.timeline_position],
                    prep.print_z,
                    prep.target_flow_height,
                );
                depth_start.min(filled_start)
            })
            .collect();
        let positions: Vec<usize> = preps.iter().map(|prep| prep.timeline_position).collect();
        let clusters = clustering(&positions, &dependency_starts);
        stats.prep_layers += preps.len();
        stats.clusters += clusters.len();
        let precomputed_ro = &precomputed;
        // One layer's commit-phase step against a view of the commits made
        // below it (`committed_on(slice)` = that slice's committed qualified
        // polygons, if any). `None` publishes the precomputed result;
        // `Some(result)` is a recompute against the committed lower layers.
        let evaluate = |prep_index: usize,
                        committed: &HashMap<usize, &[ExPolygon]>|
         -> Option<Option<InternalBridgeLayerResult>> {
            let prep = &preps[prep_index];
            // The layer's own slice is never committed before its own step.
            let committed_on = |slice_idx: usize| {
                (slice_idx != prep.slice_idx)
                    .then(|| committed.get(&slice_idx).copied())
                    .flatten()
            };
            // Same reasoning as `depth_start`: the callee keeps only layers at
            // or above `print_z - target_flow_height`.
            let filled_start = slicer_core::algos::bridge_over_infill::filled_window_start(
                &timeline_zs[..prep.timeline_position],
                prep.print_z,
                prep.target_flow_height,
            );
            let lower_candidates: Vec<
                slicer_core::algos::bridge_over_infill::BridgeCandidateLayer,
            > = timeline[filled_start..prep.timeline_position]
                .iter()
                .filter_map(|&lower_idx| {
                    let lower = slices_ro[lower_idx].find_region(source_key)?;
                    Some(
                        slicer_core::algos::bridge_over_infill::BridgeCandidateLayer {
                            print_z: slices_ro[lower_idx].z,
                            // A commit replaces the slice's
                            // `internal_bridge_areas` with its qualified
                            // polygons.
                            new_polys: committed_on(lower_idx)
                                .map(<[ExPolygon]>::to_vec)
                                .unwrap_or_else(|| lower.internal_bridge_areas.clone()),
                        },
                    )
                })
                .collect();
            // `remove_filled_polygons_on_lower_layers` is the only input that
            // depends on phase B's own earlier writes. When no lower layer
            // carries a bridge polygon the subtraction is a no-op, so the
            // independently precomputed result is exact. Otherwise recompute
            // this layer against the committed lower candidates.
            if !lower_candidates
                .iter()
                .any(|candidate| !candidate.new_polys.is_empty())
            {
                return None;
            }
            let depth_start = slicer_core::algos::bridge_over_infill::depth_window_start(
                &timeline_zs[..=prep.timeline_position],
                prep.timeline_position,
                prep.target_flow_height,
                slicer_core::algos::bridge_over_infill::BRIDGE_FLOW_HEIGHT_FACTOR,
            );
            let depth_layers = build_bridge_depth_layers(
                slices_ro,
                timeline,
                depth_start,
                prep.timeline_position,
                source_key,
                &density_for,
                &committed_on,
            );
            let deep_infill_area = slicer_core::algos::bridge_over_infill::gather_areas_w_depth(
                &depth_layers,
                depth_layers.len().saturating_sub(1),
                prep.target_flow_height,
                slicer_core::algos::bridge_over_infill::BRIDGE_FLOW_HEIGHT_FACTOR,
            );
            let deep_infill_area =
                slicer_core::algos::bridge_over_infill::remove_filled_polygons_on_lower_layers(
                    &deep_infill_area,
                    &lower_candidates,
                    prep.print_z,
                    prep.target_flow_height,
                );
            Some(
                slices_ro[prep.slice_idx]
                    .find_region(source_key)
                    .and_then(|region| {
                        compute_internal_bridge_layer(
                            region,
                            &prep.surface_qualifications,
                            prep.qualify_spacing_mm,
                            bridge_spacing_mm,
                            internal_bridge_angle,
                            deep_infill_area,
                            &source_key.object_id,
                            source_key.region_id,
                            prep.layer_index,
                            prep.print_z,
                        )
                    })
                    .and_then(|result| {
                        align_internal_bridge_angles(Some(result), internal_bridge_alignment_deg)
                    }),
            )
        };

        // Speculation: evaluate every layer at once, in parallel, under the
        // assumption that each earlier layer commits exactly its precomputed
        // result. The assumption is checked below, in order, against what
        // each layer really commits. The only thing a later layer ever reads
        // from an earlier one is its committed qualified polygons, so a layer
        // whose earlier window members all committed their precomputed
        // polygons saw exactly the state the assumption described, and its
        // speculative outcome is its real one.
        let assumed: HashMap<usize, &[ExPolygon]> = preps
            .iter()
            .zip(precomputed_ro)
            .filter_map(|(prep, result)| {
                result
                    .as_ref()
                    .map(|result| (prep.slice_idx, result.qualified.as_slice()))
            })
            .collect();
        let speculative: Vec<Option<Option<InternalBridgeLayerResult>>> = if speculate {
            (0..preps.len())
                .into_par_iter()
                .map(|prep_index| evaluate(prep_index, &assumed))
                .collect()
        } else {
            Vec::new()
        };

        // Settle each cluster in timeline order. While every commit so far
        // matched its precomputed polygons the speculative outcome stands;
        // from the first mismatch on, the cluster's remaining layers are
        // evaluated one by one against the real commits (`committed`), which
        // is the plain sequential loop. Clusters are independent (see
        // `dependent_layer_clusters`), so they settle in parallel.
        type CommitOutcome = (usize, Option<Option<InternalBridgeLayerResult>>);
        type Speculated = Vec<Option<Option<InternalBridgeLayerResult>>>;
        let mut speculative = speculative.into_iter();
        let jobs: Vec<(std::ops::Range<usize>, Speculated)> = clusters
            .iter()
            .map(|cluster| {
                (
                    cluster.clone(),
                    speculative.by_ref().take(cluster.len()).collect(),
                )
            })
            .collect();
        let settled: Vec<(Vec<CommitOutcome>, bool)> = jobs
            .into_par_iter()
            .map(|(cluster, speculated)| {
                settle_speculation(
                    cluster,
                    speculate,
                    speculated,
                    precomputed_ro,
                    |result: &InternalBridgeLayerResult| result.qualified.as_slice(),
                    |prep_index| preps[prep_index].slice_idx,
                    evaluate,
                )
            })
            .collect();
        let mut outcomes: Vec<Vec<CommitOutcome>> = Vec::with_capacity(settled.len());
        for (cluster_outcomes, diverged) in settled {
            stats.speculation_misses += usize::from(diverged);
            outcomes.push(cluster_outcomes);
        }

        // Publish in timeline order. Each commit writes only its own slice.
        for (prep_index, outcome) in outcomes.into_iter().flatten() {
            stats.recomputed += usize::from(outcome.is_some());
            let slice_idx = preps[prep_index].slice_idx;
            let computed = match outcome {
                Some(recomputed) => recomputed,
                None => precomputed[prep_index].take(),
            };
            let Some(InternalBridgeLayerResult { qualified, angles }) = computed else {
                continue;
            };
            let Some(region) = slices[slice_idx].find_region_mut(source_key) else {
                continue;
            };
            // The qualified polygons are the final bridge geometry: they join
            // `bridge_areas`, so the Perimeters-commit partition cuts them out
            // of sparse infill (canonical `cut_from_infill`), and the fill
            // module emits them. Canonical anchor-driven growth beyond the
            // candidate is DEV-150.
            region.internal_bridge_areas = qualified.clone();
            region.internal_bridge_angles_deg = angles.clone();
            region.bridge_areas.extend(qualified.iter().cloned());
            qualified_by_entry.insert((slice_idx, source_key.clone()), (qualified, angles));
        }

        if extra_bridge_layer {
            for pair in timeline.windows(2) {
                let [current_idx, upper_idx] = pair else {
                    continue;
                };
                if slices[*current_idx].global_layer_index.checked_add(1)
                    != Some(slices[*upper_idx].global_layer_index)
                {
                    continue;
                }
                let Some((current_areas, current_angles)) =
                    qualified_by_entry.get(&(*current_idx, source_key.clone()))
                else {
                    continue;
                };
                // Canonical caches the source layer's stInternalBridge polys
                // with a shrink-expand by the solid-infill extrusion WIDTH
                // (`offset_ex(shrink_ex(cache.polys, offset_distance),
                // offset_distance)` with `offset_distance =
                // flow(frSolidInfill).scaled_width()`); the same cleanup is
                // applied to the overlap below. `opening` is that
                // shrink-then-expand.
                let cleanup_width_mm = f64::from(solid_infill_width);
                let current_cleaned =
                    opening(current_areas, cleanup_width_mm, OffsetJoinType::Miter);
                if current_cleaned.is_empty() {
                    continue;
                }
                let Some(upper) = slices[*upper_idx].find_region_mut(source_key) else {
                    continue;
                };
                // Canonical converts only the upper layer's stInternal /
                // stInternalSolid surfaces; its own internal bridges stay as
                // they are, so they are excluded here. See
                // `upper_convertible_surfaces` for the class mapping.
                let upper_convertible = upper_convertible_surfaces(upper);
                let mut duplicates = intersection(&upper_convertible, &current_cleaned);
                if !upper.internal_bridge_areas.is_empty() {
                    duplicates = difference(&duplicates, &upper.internal_bridge_areas);
                }
                // Shrink-expand to remove trivial overlap slivers
                // (canonical `overlap = offset_ex(shrink_ex(overlap,
                // offset_distance), offset_distance)`).
                duplicates = opening(&duplicates, cleanup_width_mm, OffsetJoinType::Miter);
                if duplicates.is_empty() {
                    continue;
                }
                // Canonical second internal bridge: the layer's cached bridge
                // angle (the last internal bridge on the layer wins) turned by
                // 90 degrees, so the second layer crosses the first.
                let second_angle = current_angles
                    .last()
                    .map_or(upper.bridge_orientation_deg, |angle| {
                        (angle + 90.0).rem_euclid(180.0)
                    });
                let existing: Vec<f32> = (0..upper.internal_bridge_areas.len())
                    .map(|index| upper.internal_bridge_angle_deg(index))
                    .collect();
                upper.internal_bridge_angles_deg = existing;
                upper
                    .internal_bridge_angles_deg
                    .extend(std::iter::repeat_n(second_angle, duplicates.len()));
                upper
                    .internal_bridge_areas
                    .extend(duplicates.iter().cloned());
                // The duplicates are bridge fill: they join `bridge_areas` so
                // the partition removes them from sparse infill and the fill
                // module emits them.
                upper.bridge_areas.extend(duplicates.iter().cloned());
                // Canonical replaces the converted surfaces: the overlap
                // leaves stInternal/stInternalSolid and becomes the second
                // bridge, while the non-overlapping leftover keeps its
                // original type. `internal_solid_fill` is not part of the
                // partition's bridge cut, so remove the converted area here
                // (`top_solid_fill` too: the dense-interior marker is a subset
                // of it, and the `only_one_wall_top` exposed-top derivation
                // (`top_solid_fill - internal_solid_fill`) runs at the
                // pre-partition perimeters stage — removing from the marker
                // alone would make the converted area read as exposed top).
                if !upper.internal_solid_fill.is_empty() {
                    upper.internal_solid_fill = difference(&upper.internal_solid_fill, &duplicates);
                }
                if !upper.top_solid_fill.is_empty() {
                    upper.top_solid_fill = difference(&upper.top_solid_fill, &duplicates);
                }
            }
        }
    }
    stats
}

/// The surfaces `detect_surfaces_type` compares against neighbours for one
/// region: its current printable polygons unioned with any bridge fill.
///
/// For an ordinary region `bridge_areas` lies inside `polygons`, so this is
/// the plain slice polygon set. After the counterbore pass carves the
/// unsupported spans out of `polygons`, unioning `bridge_areas` restores the
/// raw slice footprint for `partiallybridge` and — for `sacrificiallayer` —
/// adds the sacrificial fill inside the hole, matching canonical's `chbFilled`
/// `union_ex(layerm->slices, fill_surfaces)`.
fn region_classification_surfaces(region: &slicer_ir::SlicedRegion) -> Vec<ExPolygon> {
    if region.infill_areas != region.polygons {
        // Counterbore carve: `polygons` is the carved perimeter surface while
        // `infill_areas` still holds the raw committed slice footprint.
        if region.bridge_areas.is_empty() {
            region.infill_areas.clone()
        } else {
            union(&region.infill_areas, &region.bridge_areas)
        }
    } else {
        region.polygons.clone()
    }
}

/// Support/reference footprint of one committed layer for the layer above.
///
/// Mirrors canonical `lower_layer->lslices` plus the `chbFilled` sacrificial
/// fill that `detect_surfaces_type` counts as solid support: the layer's
/// reference polygons (uncompensated outline when elephant-foot-compensated,
/// else `polygons`) plus the pre-carve committed slice footprint and the
/// counterbore fill outside it, so a layer above never treats a filled
/// counterbore hole as unsupported air and never sees the carved perimeter
/// surface as missing material. Ordinary (uncarved) regions keep their exact
/// previous footprint with no union pass.
fn layer_support_footprint(slice: &SliceIR, object_id: &ObjectId) -> Vec<ExPolygon> {
    let mut footprint = slice.object_reference_footprint(object_id);
    for region in slice
        .regions
        .iter()
        .filter(|region| &region.object_id == object_id)
    {
        if region.infill_areas == region.polygons {
            continue;
        }
        // Pre-carve slice footprint (canonical `layer->lslices`).
        footprint.extend(region.infill_areas.iter().cloned());
        if !region.bridge_areas.is_empty() {
            // Sacrificial fill outside the raw slice footprint (hole interior)
            // counts as solid support for layers above.
            footprint.extend(difference(&region.bridge_areas, &region.infill_areas));
        }
    }
    footprint
}

fn build_region_timelines(
    slices: &[SliceIR],
    raft_layer_indices: &HashSet<u32>,
) -> HashMap<SupportSourceKey, Vec<usize>> {
    // Keyed by the region's full source identity — the same key
    // `SliceIR::find_region` matches — so chain-differing siblings each get
    // their own timeline instead of merging into one two-field entry.
    let mut timelines: HashMap<SupportSourceKey, Vec<usize>> = HashMap::new();
    for (idx, slice) in slices.iter().enumerate() {
        // Raft layers may reference the model's regions so the raft module can
        // key its output, but they are not part of the model's shell timeline.
        // In particular, they must not consume the bottom-shell depth budget.
        if raft_layer_indices.contains(&slice.global_layer_index) {
            continue;
        }
        for region in &slice.regions {
            timelines.entry(region.source_key()).or_default().push(idx);
        }
    }
    timelines
}

/// One mm^2 expressed in squared coordinate units.
///
/// A coordinate unit is 100 nm (`docs/08_coordinate_system.md`), so 1 mm is
/// 10_000 units and 1 mm^2 is 1e8 squared units. This is the Rust spelling of
/// canonical's `scale_(scale_(value))` double-scale.
const MM2_IN_SQUARED_UNITS: f64 = 1e8;

/// Reclassify sparse islands at or below `minimum_sparse_infill_area` as
/// internal solid fill.
///
/// Ports the `minimum_sparse_infill_area` block of canonical
/// `LayerRegion::process_external_surfaces` (`LayerRegion.cpp`): with
/// `sparse_infill_density > 0`, every internal (sparse) expolygon whose area is
/// `<= scale_(scale_(minimum_sparse_infill_area))` is erased from the sparse
/// zone and unioned into the internal-solid zone.
///
/// The islands land in `SlicedRegion::internal_solid_fill` — the dedicated
/// internal-solid domain, which already exists as a polygon field (WIT-mirrored
/// on `slice-region-view`). Two consequences of the domain, both recorded on
/// wayfinder ticket 35:
///
/// 1. **The sparse zone is measured before the wall inset.** Canonical runs
///    this inside `process_external_surfaces`, after `make_perimeters`, so its
///    `fill_surfaces` are already inset by the walls. This port classifies
///    shells in a prepass that runs before perimeters exist, so the zone here
///    is the region footprint (`infill_areas`) minus the solid roles. Every
///    island therefore measures larger than canonical would measure it, which
///    makes the conversion strictly **conservative**: this port converts a
///    subset of what canonical converts, never a superset.
/// 2. **No `bottom_shell_index` is stamped.** The converted polygons carry
///    their role through the bucket itself: the fill-stage partition
///    (`region_partition::sync_perimeter_infill_areas_into_slice`) carves
///    `internal_solid_fill` out of the sparse zone with precedence
///    `bridge > bottom > top > internal > sparse`, and the `claim:top-fill`
///    holders emit that bucket under `ExtrusionRole::InternalSolidInfill`
///    directly — canonical's per-surface role decision, instead of the earlier
///    shell-index stamp that made a converted island in a mixed region emit at
///    the exposed-bottom width and speed.
///
/// `spiral_mode` is part of canonical's guard and has no counterpart here — it
/// is an unimplemented queue key, so the guard reduces to the density test.
fn convert_small_sparse_islands(slices: &mut [SliceIR], region_map: &slicer_ir::RegionMapIR) {
    for slice in slices.iter_mut() {
        let layer_index = slice.global_layer_index;
        for region in &mut slice.regions {
            let exact = RegionKey {
                global_layer_index: layer_index,
                object_id: region.object_id.clone(),
                region_id: region.region_id,
                variant_chain: region.variant_chain.clone(),
            };
            let resolved = if let Some(plan) = region_map.entries.get(&exact) {
                Some(region_map.config_for_raw(plan.config))
            } else {
                crate::layer_executor::config_for_region_smallest_chain(
                    region_map,
                    layer_index,
                    &region.object_id,
                    region.region_id,
                )
                .map(|config| region_map.config_for_raw(config))
            };
            let Some(resolved) = resolved else {
                continue;
            };
            // Canonical guard: the block is skipped entirely for a fully
            // hollow region. `0` on the threshold disables the feature.
            if resolved.minimum_sparse_infill_area <= 0.0 || resolved.sparse_infill_density <= 0.0 {
                continue;
            }
            let min_area_units =
                f64::from(resolved.minimum_sparse_infill_area) * MM2_IN_SQUARED_UNITS;

            let mut solids = region.top_solid_fill.clone();
            solids.extend(region.bottom_solid_fill.iter().cloned());
            solids.extend(region.bridge_areas.iter().cloned());
            let small: Vec<ExPolygon> = difference(&region.infill_areas, &solids)
                .into_iter()
                .filter(|island| expolygon_area(island) <= min_area_units)
                .collect();
            if small.is_empty() {
                continue;
            }

            // The dedicated internal-solid domain. The fill-stage partition
            // subtracts this bucket from the sparse zone (see
            // `region_partition::sync_perimeter_infill_areas_into_slice`) and
            // the `claim:top-fill` holders emit it as `InternalSolidInfill`,
            // so no shell-index stamp is needed here.
            region.internal_solid_fill = union(&region.internal_solid_fill, &small);
        }
    }
}

/// Collective neighbour polygons for `interface_shells = false`: one entry per
/// snapshot slice index, the union of every region's reference footprint
/// (`uncompensated_polygons` when present, else `polygons`). Canonical
/// `PrintObject::detect_surfaces_type` compares a region against
/// `upper_layer->lslices` / `lower_layer->lslices` when interface shells are
/// disabled; this port's slice list holds every object's regions together, so
/// the collective index covers all timelines present on the slice.
fn collective_neighbour_polygons(snapshot: &[SliceIR]) -> Vec<Vec<ExPolygon>> {
    snapshot
        .iter()
        .map(|slice| {
            let mut polys = Vec::new();
            let mut only_source: Option<&[ExPolygon]> = None;
            let mut contributors = 0usize;
            for region in &slice.regions {
                let source = region
                    .uncompensated_polygons
                    .as_deref()
                    .unwrap_or(&region.polygons);
                if contributors == 0 {
                    only_source = Some(source);
                }
                contributors += 1;
                polys.extend(source.iter().cloned());
            }
            // Single-contributor slices keep the raw reference footprint
            // byte-for-byte (no clipper normalisation), so the canonical
            // default is identity on single-body prints.
            if contributors <= 1 {
                only_source.map(<[ExPolygon]>::to_vec).unwrap_or_default()
            } else {
                union_ex(&polys)
            }
        })
        .collect()
}

/// Resolve canonical `detect_surfaces_type`'s effective interface-shells gate
/// for a region timeline. The key rides `ResolvedConfig::extensions` (canonical
/// default `false`); canonical ANDs it with `!spiral_mode`. Missing key or
/// missing plan entry resolves to `false`.
fn resolve_interface_shells(
    region_map: &slicer_ir::RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> bool {
    let Some(config) = first_timeline_config(region_map, source_key, timeline, slices) else {
        return false;
    };
    let spiral_mode = read_extension_bool(config, "spiral_mode").unwrap_or(false);
    config.interface_shells() && !spiral_mode
}

/// Resolved shell-projection inputs for one region timeline: the layer-count
/// caps, the two thickness floors in millimetres, and the config-level layer
/// height used only when a slice lacks a positive `effective_layer_height`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct ShellCounts {
    k_top: u8,
    k_bot: u8,
    top_thickness_mm: f32,
    bottom_thickness_mm: f32,
    layer_height_mm: f32,
}

fn resolve_shell_counts(
    region_map: &slicer_ir::RegionMapIR,
    source_key: &SupportSourceKey,
    timeline: &[usize],
    slices: &[SliceIR],
) -> ShellCounts {
    // Use the first timeline entry's RegionKey to pick up the per-region
    // resolved config. Saturating cast u32 → u8 captures pathological shell
    // counts > 255 without overflow.
    if let Some(&first_idx) = timeline.first() {
        let key = RegionKey {
            global_layer_index: slices[first_idx].global_layer_index,
            object_id: source_key.object_id.clone(),
            region_id: source_key.region_id,
            variant_chain: source_key.variant_chain.clone(),
        };
        if region_map.entries.contains_key(&key) {
            let resolved = region_map.config_for(&key);
            let k_top: u8 = resolved.top_shell_layers.try_into().unwrap_or(u8::MAX);
            let k_bot: u8 = resolved.bottom_shell_layers.try_into().unwrap_or(u8::MAX);
            let layer_height_mm = read_extension_float(resolved, "layer_height")
                .map(|value| value as f32)
                .filter(|height| height.is_finite() && *height > 0.0)
                .unwrap_or(0.2);
            return ShellCounts {
                k_top,
                k_bot,
                top_thickness_mm: resolved.top_shell_thickness(),
                bottom_thickness_mm: resolved.bottom_shell_thickness(),
                layer_height_mm,
            };
        }
    }
    // OrcaSlicer default fallback: 3/3 shell layers and canonical thickness
    // defaults when no plan entry exists.
    ShellCounts {
        k_top: 3,
        k_bot: 3,
        top_thickness_mm: slicer_ir::resolved_config::DEFAULT_TOP_SHELL_THICKNESS_MM,
        bottom_thickness_mm: slicer_ir::resolved_config::DEFAULT_BOTTOM_SHELL_THICKNESS_MM,
        layer_height_mm: 0.2,
    }
}

/// Canonical `EPSILON` margin (`libslic3r.h`) subtracted from the configured
/// shell thickness before the strict `<` distance comparison in
/// `discover_horizontal_shells` / `discover_vertical_shells`.
const SHELL_THICKNESS_EPSILON_MM: f32 = 1e-4;

/// Maximum Pass-2 top walk depth for one seed, mirroring canonical
/// `discover_horizontal_shells`: visit depth `d` while `d < k_top` OR
/// `seed.print_z - neighbour.print_z < top_thickness - EPSILON`.
fn top_shell_walk_depth(
    snapshot: &[SliceIR],
    timeline: &[usize],
    seed_pos: usize,
    k_top: u8,
    top_thickness_mm: f32,
) -> usize {
    if k_top == 0 {
        return 0;
    }
    let seed_print_z = snapshot[timeline[seed_pos]].z;
    let limit = top_thickness_mm - SHELL_THICKNESS_EPSILON_MM;
    let mut depth = 0usize;
    let mut d = 1usize;
    while d <= seed_pos && d <= usize::from(u8::MAX) {
        let neighbour_z = snapshot[timeline[seed_pos - d]].z;
        let count_arm = d < usize::from(k_top);
        let thickness_arm = seed_print_z - neighbour_z < limit;
        if !(count_arm || thickness_arm) {
            break;
        }
        depth = d;
        d += 1;
    }
    depth
}

/// Maximum Pass-2 bottom walk depth for one seed, mirroring canonical
/// `discover_horizontal_shells`: visit depth `d` while `d < k_bot` OR
/// `neighbour.bottom_z() - seed.bottom_z() < bottom_thickness - EPSILON`,
/// with `bottom_z() = print_z - layer_height`.
fn bottom_shell_walk_depth(
    snapshot: &[SliceIR],
    timeline: &[usize],
    source_key: &SupportSourceKey,
    seed_pos: usize,
    k_bot: u8,
    bottom_thickness_mm: f32,
    fallback_layer_height_mm: f32,
) -> usize {
    if k_bot == 0 {
        return 0;
    }
    let layer_height_at = |timeline_pos: usize| -> f32 {
        let slice_idx = timeline[timeline_pos];
        snapshot[slice_idx]
            .find_region(source_key)
            .map(|region| region.effective_layer_height)
            .filter(|height| height.is_finite() && *height > 0.0)
            .unwrap_or(fallback_layer_height_mm)
    };
    let seed_idx = timeline[seed_pos];
    let seed_bottom_z = snapshot[seed_idx].z - layer_height_at(seed_pos);
    let limit = bottom_thickness_mm - SHELL_THICKNESS_EPSILON_MM;
    let mut depth = 0usize;
    let mut d = 1usize;
    while seed_pos + d < timeline.len() && d <= usize::from(u8::MAX) {
        let neighbour_pos = seed_pos + d;
        let neighbour_idx = timeline[neighbour_pos];
        let neighbour_bottom_z = snapshot[neighbour_idx].z - layer_height_at(neighbour_pos);
        let count_arm = d < usize::from(k_bot);
        let thickness_arm = neighbour_bottom_z - seed_bottom_z < limit;
        if !(count_arm || thickness_arm) {
            break;
        }
        depth = d;
        d += 1;
    }
    depth
}

/// Upper-layer surfaces canonical's extra-bridge-layer pass may convert:
/// `next_region->fill_surfaces.filter_by_types({stInternal, stInternalSolid})`.
///
/// `internal_solid_fill` is this IR's `stInternalSolid` carrier. The
/// `stInternal` half is the sparse claim — `infill_areas` minus the denser
/// claims (top, bottom, external bridge) — the same derivation the
/// qualification step uses for its expansion area. Internal-bridge surfaces
/// are excluded by the caller (canonical keeps them as they are).
fn upper_convertible_surfaces(region: &slicer_ir::SlicedRegion) -> Vec<ExPolygon> {
    let not_sparse = union(
        &union(&region.top_solid_fill, &region.bottom_solid_fill),
        &region.bridge_areas,
    );
    let st_internal = difference(&region.infill_areas, &not_sparse);
    union(&st_internal, &region.internal_solid_fill)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{Point2, Polygon, SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION};

    fn rect(min_x: f32, max_x: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(min_x, 0.0),
                    Point2::from_mm(max_x, 0.0),
                    Point2::from_mm(max_x, 10.0),
                    Point2::from_mm(min_x, 10.0),
                ],
            },
            holes: vec![],
        }
    }

    fn rect_box(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x0, y0),
                    Point2::from_mm(x1, y0),
                    Point2::from_mm(x1, y1),
                    Point2::from_mm(x0, y1),
                ],
            },
            holes: vec![],
        }
    }

    fn area_mm2(polys: &[ExPolygon]) -> f64 {
        polys.iter().map(expolygon_area).sum::<f64>() / MM2_IN_SQUARED_UNITS
    }

    fn flat_box_slices(layers: u32, side: f32) -> Vec<SliceIR> {
        (0..layers)
            .map(|index| {
                let square = vec![rect_box(0.0, 0.0, side, side)];
                slice_with(index, square)
            })
            .collect()
    }

    fn shell_test_config(
        mode: Option<&str>,
        top_shell_layers: u32,
        bottom_shell_layers: u32,
    ) -> ResolvedConfig {
        let mut extensions = std::collections::BTreeMap::new();
        if let Some(mode) = mode {
            extensions.insert(
                "ensure_vertical_shell_thickness".to_owned(),
                ConfigValue::String(mode.to_owned()),
            );
        }
        extensions.insert("nozzle_diameter".to_owned(), ConfigValue::Float(0.4));
        ResolvedConfig {
            top_shell_layers,
            bottom_shell_layers,
            wall_loops: 1,
            line_width: 0.4,
            sparse_infill_density: 15.0,
            minimum_sparse_infill_area: 0.0,
            extensions,
            ..Default::default()
        }
    }

    fn commit_with_config(
        slices: Vec<SliceIR>,
        config: ResolvedConfig,
    ) -> Result<Vec<SliceIR>, ShellClassificationError> {
        let mut region_map = RegionMapIR::default();
        let config_id = region_map.intern_config(config);
        for slice in &slices {
            for region in &slice.regions {
                region_map.entries.insert(
                    RegionKey {
                        global_layer_index: slice.global_layer_index,
                        object_id: region.object_id.clone(),
                        region_id: region.region_id,
                        variant_chain: region.variant_chain.clone(),
                    },
                    slicer_ir::RegionPlan {
                        config: config_id,
                        ..Default::default()
                    },
                );
            }
        }
        let mut bb = crate::blackboard::Blackboard::new(Arc::new(Default::default()), slices.len());
        bb.commit_region_map(Arc::new(region_map))
            .expect("commit region map");
        bb.commit_slice_ir(Arc::new(slices))
            .expect("commit slice IR");
        commit_shell_classification_builtin(&mut bb)?;
        Ok(bb.slice_ir().expect("classified slices").as_ref().clone())
    }

    fn slice_with(index: u32, polygons: Vec<ExPolygon>) -> SliceIR {
        SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index,
            z: 0.2 * (index + 1) as f32,
            regions: vec![object_region("o", polygons)],
        }
    }

    fn object_region(object_id: &str, polygons: Vec<ExPolygon>) -> SlicedRegion {
        SlicedRegion {
            object_id: object_id.to_owned(),
            region_id: 0,
            polygons: polygons.clone(),
            infill_areas: polygons,
            ..Default::default()
        }
    }

    fn layered_slice(index: u32, regions: Vec<SlicedRegion>) -> SliceIR {
        SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index,
            z: 0.2 * (index + 1) as f32,
            regions,
        }
    }

    fn interface_shells_config(flag: Option<bool>) -> ResolvedConfig {
        let mut config = shell_test_config(None, 1, 1);
        if let Some(flag) = flag {
            config
                .extensions
                .insert("interface_shells".to_owned(), ConfigValue::Bool(flag));
        }
        config
    }

    /// Ordered `(paint_semantic_name, value)` chain fixture, mirroring the
    /// slicer-ir invariant tests.
    fn chain(value: &str) -> Vec<(String, slicer_ir::PaintValue)> {
        vec![(
            String::from("seam"),
            slicer_ir::PaintValue::Custom(String::from(value)),
        )]
    }

    fn source_key(
        object_id: &str,
        region_id: RegionId,
        variant_chain: Vec<(String, slicer_ir::PaintValue)>,
    ) -> slicer_ir::SupportSourceKey {
        slicer_ir::SupportSourceKey {
            object_id: String::from(object_id),
            region_id,
            variant_chain,
        }
    }

    fn min_x_mm(polys: &[ExPolygon]) -> f32 {
        let min_unit = polys
            .iter()
            .flat_map(|p| p.contour.points.iter())
            .map(|p| p.x)
            .min()
            .expect("non-empty fill");
        min_unit as f32 / 10_000.0
    }

    /// A bottom seed must project its *own* depth-0 surface, not whatever an
    /// earlier seed already unioned onto it.
    ///
    /// Layers 0..3 form a staircase: L0 covers x∈[0,10], L1..L3 cover x∈[0,20].
    /// That makes L0 a bottom seed (nothing below it) and L1 a bottom seed too
    /// (its x∈[10,20] strip overhangs L0). With `k_bot = 3` each seed reaches
    /// two layers up, so L0 may influence L1 and L2 — never L3.
    ///
    /// Seeding L1's chain from the live accumulator let L0's [0,10] surface ride
    /// along on L1's projection and reach L3, i.e. four solid layers from a
    /// three-layer setting. Canonical `discover_horizontal_shells`
    /// (`PrintObject.cpp`) rebuilds its `solid` seed from the seed layer's own
    /// classified surfaces each time, so the strip never accumulates.
    #[test]
    fn bottom_shadow_does_not_propagate_past_k_bot_via_a_later_seed() {
        let snapshot = vec![
            slice_with(0, vec![rect(0.0, 10.0)]),
            slice_with(1, vec![rect(0.0, 20.0)]),
            slice_with(2, vec![rect(0.0, 20.0)]),
            slice_with(3, vec![rect(0.0, 20.0)]),
        ];
        // Zero widths keep the fixture about propagation depth, not geometry:
        // no opening is applied and the shadow never shrinks.
        let edits = compute_region_updates(
            &snapshot,
            &RegionMapIR::default(),
            &source_key("o", 0, Vec::new()),
            &[0, 1, 2, 3],
            0,
            3,
            ShellClassificationParams {
                opening_radius_mm: 0.0,
            },
        )
        .expect("region updates resolve");

        let l3 = edits
            .iter()
            .find(|e| e.slice_idx == 3)
            .expect("L3 receives a projection from the L1 seed");
        let fill = l3
            .update
            .bottom_solid_fill
            .as_ref()
            .expect("L3 has bottom solid fill");

        // Only L1's own overhang strip may reach L3. If L0's surface leaked
        // through L1's seed, this fill would start at x = 0.
        assert!(
            min_x_mm(fill) >= 9.99,
            "L0's bottom surface propagated past k_bot into L3: fill starts at x = {} mm, expected x >= 10 mm",
            min_x_mm(fill)
        );
    }

    /// The parallel passes must not let worker scheduling reach the output.
    #[test]
    fn internal_bridge_gate_is_thread_count_independent_with_mixed_skips() {
        let mut snapshot: Vec<_> = (0..8)
            .map(|i| slice_with(i, vec![rect(0.0, 20.0)]))
            .collect();
        // L1, L3 and L7 bridge over sparse layers. L4 is solid but fully
        // supported by L3; L2 has neither a solid candidate nor unsupported
        // area, exercising the overlapping early-out conditions as well.
        for index in [1, 3, 4, 7] {
            snapshot[index].regions[0].internal_solid_fill = vec![rect(0.0, 20.0)];
        }
        let mut region_map = RegionMapIR::default();
        let config = region_map.intern_config(slicer_ir::ResolvedConfig {
            sparse_infill_density: 0.2,
            line_width: 0.4,
            ..Default::default()
        });
        for slice in &snapshot {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: slice.global_layer_index,
                    object_id: "o".into(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                slicer_ir::RegionPlan {
                    config,
                    ..Default::default()
                },
            );
        }
        let timelines = build_region_timelines(&snapshot, &HashSet::new());
        let object_layers = HashMap::from([("o".into(), (0..8).collect())]);
        let lower_fills = snapshot
            .iter()
            .map(|slice| {
                (
                    ("o".into(), slice.global_layer_index),
                    slice.regions[0].infill_areas.clone(),
                )
            })
            .collect();
        let run = |threads| {
            let mut slices = snapshot.clone();
            rayon::ThreadPoolBuilder::new()
                .num_threads(threads)
                .build()
                .unwrap()
                .install(|| {
                    gate_internal_bridge_sites(
                        &mut slices,
                        &timelines,
                        &region_map,
                        &object_layers,
                        &lower_fills,
                    );
                });
            let qualified: Vec<_> = slices
                .iter()
                .filter(|slice| !slice.regions[0].internal_bridge_areas.is_empty())
                .map(|slice| slice.global_layer_index)
                .collect();
            assert_eq!(
                qualified,
                vec![1, 3, 7],
                "qualification must not be vacuous"
            );
            serde_json::to_vec(&slices).expect("serialize gated slices")
        };
        let serial = run(1);
        for _ in 0..4 {
            assert_eq!(serial, run(4), "worker scheduling changed bridge output");
        }
    }

    /// The parallel shell passes must not let worker scheduling reach the output.
    #[test]
    fn repeated_runs_are_identical() {
        let snapshot: Vec<SliceIR> = (0..24u32)
            .map(|i| {
                let inset = (i % 5) as f32;
                slice_with(i, vec![rect(inset, 20.0 - inset)])
            })
            .collect();
        let timeline: Vec<usize> = (0..snapshot.len()).collect();

        let normalize = |mut edits: Vec<RegionEdit>| {
            edits.sort_by_key(|e| e.slice_idx);
            edits
                .into_iter()
                .map(|e| {
                    (
                        e.slice_idx,
                        e.update.top_shell_index,
                        e.update.bottom_shell_index,
                        e.update.top_solid_fill,
                        e.update.bottom_solid_fill,
                    )
                })
                .collect::<Vec<_>>()
        };

        // Production widths: the canonical opening runs on every layer here, so
        // a scheduling-dependent result would show up.
        let baseline = normalize(
            compute_region_updates(
                &snapshot,
                &RegionMapIR::default(),
                &source_key("o", 0, Vec::new()),
                &timeline,
                3,
                3,
                ShellClassificationParams::default(),
            )
            .expect("baseline region updates resolve"),
        );
        for _ in 0..8 {
            let again = normalize(
                compute_region_updates(
                    &snapshot,
                    &RegionMapIR::default(),
                    &source_key("o", 0, Vec::new()),
                    &timeline,
                    3,
                    3,
                    ShellClassificationParams::default(),
                )
                .expect("repeated region updates resolve"),
            );
            assert_eq!(baseline, again, "shell classification output is not stable");
        }
    }

    /// AC-2 (packet orca-feature-gaps_47): with `interface_shells = false` (the
    /// canonical default) object `b`'s upper layer covers object `a`'s exposed
    /// right-half ring, so `a`'s lower top diff is empty; at `true` the
    /// self-standing same-timeline source restores the x∈[10,20] mm strip.
    /// Repeated `false` runs serialize byte-identically.
    #[test]
    fn interface_shells_false_uses_collective_upper_cover() {
        let make = || {
            vec![
                layered_slice(
                    0,
                    vec![
                        object_region("a", vec![rect(0.0, 20.0)]),
                        object_region("b", vec![rect(0.0, 20.0)]),
                    ],
                ),
                layered_slice(
                    1,
                    vec![
                        object_region("a", vec![rect(0.0, 10.0)]),
                        object_region("b", vec![rect(0.0, 20.0)]),
                    ],
                ),
            ]
        };
        let a_key = source_key("a", 0, Vec::new());
        let b_key = source_key("b", 0, Vec::new());

        let false_run = commit_with_config(make(), interface_shells_config(Some(false)))
            .expect("interface_shells=false commit");
        let a_lower = false_run[0].find_region(&a_key).expect("a lower region");
        assert!(
            a_lower.top_solid_fill.is_empty(),
            "false: a's exposed ring is covered by b's upper layer; got {:.3} mm²",
            area_mm2(&a_lower.top_solid_fill)
        );
        let b_lower = false_run[0].find_region(&b_key).expect("b lower region");
        assert!(b_lower.top_solid_fill.is_empty());

        let true_run = commit_with_config(make(), interface_shells_config(Some(true)))
            .expect("interface_shells=true commit");
        let a_lower = true_run[0].find_region(&a_key).expect("a lower region");
        let top = a_lower.top_solid_fill.as_slice();
        assert!(
            !top.is_empty(),
            "true: a's self-standing ring must be stamped"
        );
        assert!(
            (min_x_mm(top) - 10.0).abs() < 0.05,
            "true: strip starts at x=10 mm, got {}",
            min_x_mm(top)
        );
        assert!(
            (area_mm2(top) - 100.0).abs() < 1.0,
            "true: strip is the 10x10 mm right half, got {:.3} mm²",
            area_mm2(top)
        );

        let repeated = commit_with_config(make(), interface_shells_config(Some(false)))
            .expect("repeated interface_shells=false commit");
        assert_eq!(
            serde_json::to_vec(&false_run).expect("serialize false run"),
            serde_json::to_vec(&repeated).expect("serialize repeated false run"),
            "repeated false runs must be identical"
        );
    }

    /// AC-3 (packet orca-feature-gaps_47): object `a`'s upper layer overhangs
    /// its own lower layer but rests on object `b`'s lower layer. At
    /// `interface_shells = true` the same-timeline lower source stamps the
    /// x∈[10,20] mm overhang as non-bridging bottom (canonical extra bottom on
    /// other material); `false` subtracts the collective lower union and
    /// stamps nothing.
    #[test]
    fn interface_shells_true_marks_bottom_on_other_material() {
        let make = || {
            vec![
                layered_slice(
                    0,
                    vec![
                        object_region("a", vec![rect(0.0, 10.0)]),
                        object_region("b", vec![rect(0.0, 20.0)]),
                    ],
                ),
                layered_slice(
                    1,
                    vec![
                        object_region("a", vec![rect(0.0, 20.0)]),
                        object_region("b", vec![rect(0.0, 20.0)]),
                    ],
                ),
            ]
        };
        let a_key = source_key("a", 0, Vec::new());

        let true_run = commit_with_config(make(), interface_shells_config(Some(true)))
            .expect("interface_shells=true commit");
        let a_upper = true_run[1].find_region(&a_key).expect("a upper region");
        let bottom = a_upper.bottom_solid_fill.as_slice();
        assert!(
            !bottom.is_empty(),
            "true: the overhang resting on object b must be stamped as bottom"
        );
        assert!(
            (min_x_mm(bottom) - 10.0).abs() < 0.05,
            "true: bottom strip starts at x=10 mm, got {}",
            min_x_mm(bottom)
        );
        assert!(
            (area_mm2(bottom) - 100.0).abs() < 1.0,
            "true: bottom strip is the 10x10 mm overhang, got {:.3} mm²",
            area_mm2(bottom)
        );

        let false_run = commit_with_config(make(), interface_shells_config(Some(false)))
            .expect("interface_shells=false commit");
        let a_upper = false_run[1].find_region(&a_key).expect("a upper region");
        assert!(
            a_upper.bottom_solid_fill.is_empty(),
            "false: object b's lower layer covers the overhang; got {:.3} mm²",
            area_mm2(&a_upper.bottom_solid_fill)
        );
    }

    /// AC-4 (packet orca-feature-gaps_47): on a single-object cuboid (one
    /// timeline) the collective union at each neighbour equals the region's own
    /// reference footprint, so the key unset, explicit `false`, and explicit
    /// `true` all serialize byte-identically and retain the pre-packet
    /// top/bottom shell placement.
    #[test]
    fn interface_shells_defaults_are_identity_single_region() {
        let slices = flat_box_slices(3, 20.0);
        let unset = commit_with_config(slices.clone(), shell_test_config(None, 1, 1))
            .expect("unset baseline commit");
        let explicit_false =
            commit_with_config(slices.clone(), interface_shells_config(Some(false)))
                .expect("explicit false commit");
        let explicit_true = commit_with_config(slices, interface_shells_config(Some(true)))
            .expect("explicit true commit");

        let expected = serde_json::to_vec(&unset).expect("serialize baseline");
        assert_eq!(
            expected,
            serde_json::to_vec(&explicit_false).expect("serialize explicit false"),
            "unset must equal explicit false"
        );
        assert_eq!(
            expected,
            serde_json::to_vec(&explicit_true).expect("serialize explicit true"),
            "default false must equal true on a one-timeline cuboid"
        );

        assert!(!unset[0].regions[0].bottom_solid_fill.is_empty());
        assert!(unset[0].regions[0].top_solid_fill.is_empty());
        assert!(unset[1].regions[0].top_solid_fill.is_empty());
        assert!(unset[1].regions[0].bottom_solid_fill.is_empty());
        assert!(!unset[2].regions[0].top_solid_fill.is_empty());
        assert!(unset[2].regions[0].bottom_solid_fill.is_empty());
    }

    /// AC-N1 (packet orca-feature-gaps_47): two bodies with disjoint footprints
    /// never cover each other, so the collective union and the same-timeline
    /// source produce identical committed slices while both expose non-empty
    /// top rings.
    #[test]
    fn interface_shells_disjoint_objects_unaffected() {
        let make = || {
            vec![
                layered_slice(
                    0,
                    vec![
                        object_region("a", vec![rect(0.0, 10.0)]),
                        object_region("b", vec![rect(20.0, 40.0)]),
                    ],
                ),
                layered_slice(
                    1,
                    vec![
                        object_region("a", vec![rect(0.0, 5.0)]),
                        object_region("b", vec![rect(20.0, 30.0)]),
                    ],
                ),
            ]
        };
        let a_key = source_key("a", 0, Vec::new());
        let b_key = source_key("b", 0, Vec::new());
        let false_run = commit_with_config(make(), interface_shells_config(Some(false)))
            .expect("interface_shells=false commit");
        let true_run = commit_with_config(make(), interface_shells_config(Some(true)))
            .expect("interface_shells=true commit");
        assert_eq!(
            serde_json::to_vec(&false_run).expect("serialize false"),
            serde_json::to_vec(&true_run).expect("serialize true"),
            "disjoint bodies must be byte-identical with interface_shells off vs on"
        );
        let a_top = &false_run[0]
            .find_region(&a_key)
            .expect("a lower")
            .top_solid_fill;
        let b_top = &false_run[0]
            .find_region(&b_key)
            .expect("b lower")
            .top_solid_fill;
        assert!(
            !a_top.is_empty() && !b_top.is_empty(),
            "fixture must exercise non-empty top rings"
        );
        assert!((min_x_mm(a_top) - 5.0).abs() < 0.05);
        assert!((min_x_mm(b_top) - 30.0).abs() < 0.05);
    }

    /// Packet drift reconciliation: per-region resolution reads each timeline's
    /// own config, and canonical `detect_surfaces_type`'s `!spiral_mode`
    /// conjunct disables interface shells when spiral mode is on (the key is
    /// live on master since packet 25).
    #[test]
    fn interface_shells_resolves_per_region_with_spiral_conjunct() {
        let slices = vec![layered_slice(
            0,
            vec![
                object_region("a", vec![rect(0.0, 10.0)]),
                object_region("b", vec![rect(0.0, 10.0)]),
                object_region("c", vec![rect(0.0, 10.0)]),
            ],
        )];
        let mut region_map = RegionMapIR::default();
        let mut a_config = interface_shells_config(Some(true));
        let a_id = region_map.intern_config(a_config.clone());
        a_config
            .extensions
            .insert("spiral_mode".to_owned(), ConfigValue::Bool(true));
        let b_id = region_map.intern_config(a_config);
        let c_id = region_map.intern_config(interface_shells_config(None));
        for (object, config) in [("a", a_id), ("b", b_id), ("c", c_id)] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: 0,
                    object_id: object.to_owned(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                slicer_ir::RegionPlan {
                    config,
                    ..Default::default()
                },
            );
        }
        let timeline = [0usize];
        assert!(resolve_interface_shells(
            &region_map,
            &source_key("a", 0, Vec::new()),
            &timeline,
            &slices
        ));
        assert!(!resolve_interface_shells(
            &region_map,
            &source_key("b", 0, Vec::new()),
            &timeline,
            &slices
        ));
        assert!(!resolve_interface_shells(
            &region_map,
            &source_key("c", 0, Vec::new()),
            &timeline,
            &slices
        ));
    }

    /// Canonical's extra-bridge-layer pass converts
    /// `fill_surfaces.filter_by_types({stInternal, stInternalSolid})`, i.e.
    /// BOTH the sparse and the dense-interior surfaces of the layer above.
    /// This IR carries the dense class as `internal_solid_fill`; the sparse
    /// class is derived as `infill_areas − (top ∪ bottom ∪ external bridge)`.
    ///
    /// A fixture where the upper layer's sparse claim sits over a bridged
    /// lower layer must therefore be offered to the conversion — the previous
    /// operand (`internal_solid_fill` alone) never saw a sparse-only layer and
    /// produced no second bridge there.
    #[test]
    fn upper_convertible_surfaces_include_the_sparse_class() {
        let mut region = slicer_ir::SlicedRegion {
            object_id: String::from("o"),
            region_id: 0,
            polygons: vec![rect(0.0, 20.0)],
            infill_areas: vec![rect(0.0, 20.0)],
            ..Default::default()
        };
        // Sparse-only layer: no dense interior, a top claim covering the left
        // half. The convertible set must be the sparse remainder, [10,20].
        region.top_solid_fill = vec![rect(0.0, 10.0)];

        let convertible = upper_convertible_surfaces(&region);
        assert!(
            !convertible.is_empty(),
            "a sparse-only layer is still stInternal and must be convertible"
        );
        assert_eq!(
            min_x_mm(&convertible),
            10.0,
            "the top claim is not convertible (canonical keeps non-stInternal/\
             stInternalSolid surfaces as they are); the sparse remainder is"
        );

        // Dense-interior layer: `internal_solid_fill` is offered as well.
        region.internal_solid_fill = vec![rect(10.0, 20.0)];
        let convertible = upper_convertible_surfaces(&region);
        assert!(
            !convertible.is_empty(),
            "stInternalSolid must be convertible even where the sparse \
             remainder is empty"
        );
        assert_eq!(
            min_x_mm(&convertible),
            10.0,
            "the dense-interior class is stInternalSolid and must be included"
        );

        // A layer whose whole fill is top surface offers nothing.
        let mut all_top = slicer_ir::SlicedRegion {
            object_id: String::from("o"),
            region_id: 0,
            polygons: vec![rect(0.0, 20.0)],
            infill_areas: vec![rect(0.0, 20.0)],
            ..Default::default()
        };
        all_top.top_solid_fill = vec![rect(0.0, 20.0)];
        assert!(
            upper_convertible_surfaces(&all_top).is_empty(),
            "no stInternal/stInternalSolid surface means nothing to convert"
        );
    }

    /// Canonical's opening keeps a surface that the pre-t166 `line_width / 2`
    /// round opening deleted. This is the parity statement the stage now
    /// implements: the strip is 0.3 mm wide, so `2 × 0.04 mm` cannot remove it
    /// while the legacy `2 × 0.2 mm` must.
    #[test]
    fn canonical_opening_keeps_a_sub_line_width_surface_the_legacy_opening_deleted() {
        let strip = vec![rect(0.0, 0.3)];
        let kept = apply_opening(&strip, 0.04);
        assert!(
            !kept.is_empty(),
            "canonical opening (radius = external_perimeter_width / 10) must keep a \
             0.3 mm wide surface; the pre-t166 radius deleted it"
        );

        // The control: the legacy radius really does delete this fixture, or the
        // assertion above proves nothing.
        let eroded = offset(&strip, -0.2, OffsetJoinType::Round, 0.0);
        let legacy = offset(&eroded, 0.2, OffsetJoinType::Round, 0.0);
        assert!(
            legacy.is_empty(),
            "the fixture must fail under the legacy 0.2 mm round opening"
        );
    }

    /// `outer_wall_line_width = 0` is canonical's **auto** sentinel, not a
    /// zero-width wall. Resolving it literally disables the opening, which was
    /// the t166 defect: measured as a no-op (5,201,451 points in and out).
    #[test]
    fn opening_widths_resolve_the_auto_sentinel_and_split_the_two_widths() {
        let mut region_map = RegionMapIR::default();
        let mut auto = slicer_ir::ResolvedConfig {
            line_width: 0.4,
            ..Default::default()
        };
        auto.extensions
            .insert("outer_wall_line_width".into(), ConfigValue::Float(0.0));
        let auto_id = region_map.intern_config(auto);
        let mut explicit = slicer_ir::ResolvedConfig {
            line_width: 0.4,
            ..Default::default()
        };
        explicit
            .extensions
            .insert("outer_wall_line_width".into(), ConfigValue::Float(0.62));
        let explicit_id = region_map.intern_config(explicit);

        for (object, config_id) in [("auto", auto_id), ("explicit", explicit_id)] {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: 0,
                    object_id: object.into(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                slicer_ir::RegionPlan {
                    config: config_id,
                    ..Default::default()
                },
            );
        }

        let slices = [slice_with(0, vec![])];
        let auto_params = resolve_opening_params(
            &region_map,
            &source_key("auto", 0, Vec::new()),
            &[0],
            &slices,
        );
        assert!(
            (auto_params.opening_radius_mm - 0.04).abs() < 1e-6,
            "auto sentinel must resolve to line_width / 10 = 0.04, got {}",
            auto_params.opening_radius_mm
        );

        let explicit_params = resolve_opening_params(
            &region_map,
            &source_key("explicit", 0, Vec::new()),
            &[0],
            &slices,
        );
        assert!(
            (explicit_params.opening_radius_mm - 0.062).abs() < 1e-6,
            "an absolute outer_wall_line_width must win, got {}",
            explicit_params.opening_radius_mm
        );
    }

    /// AC-5 (packet 11, step 6): the region-map key must carry the slice's own
    /// `global_layer_index`, not its Vec position. Position 1 holds the slice
    /// with identity 9, so the entry keyed 9 must resolve — a position-as-index
    /// key (1) misses it and falls back to 3/3 and the default params.
    #[test]
    fn region_map_keys_use_the_slice_global_layer_index_not_its_position() {
        let slices = vec![slice_with(4, vec![]), slice_with(9, vec![])];
        assert_eq!(slices[1].global_layer_index, 9);
        let object_id: ObjectId = "o".into();
        let region_id: RegionId = 0;

        let mut region_map = RegionMapIR::default();
        let mut config = slicer_ir::ResolvedConfig {
            line_width: 0.8,
            top_shell_layers: 5,
            bottom_shell_layers: 2,
            ..Default::default()
        };
        config
            .extensions
            .insert("outer_wall_line_width".into(), ConfigValue::Float(0.0));
        let config_id = region_map.intern_config(config);
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: object_id.clone(),
                region_id,
                variant_chain: Vec::new(),
            },
            slicer_ir::RegionPlan {
                config: config_id,
                ..Default::default()
            },
        );

        // The timeline's first entry is the Vec POSITION of the index-9 slice.
        let timeline = [1usize];
        let key = source_key("o", region_id, Vec::new());
        let shell = resolve_shell_counts(&region_map, &key, &timeline, &slices);
        assert_eq!(
            (shell.k_top, shell.k_bot),
            (5, 2),
            "the RegionMapIR entry keyed 9 must win over the 3/3 fallback"
        );
        assert_eq!(
            (shell.top_thickness_mm, shell.bottom_thickness_mm),
            (
                slicer_ir::resolved_config::DEFAULT_TOP_SHELL_THICKNESS_MM,
                slicer_ir::resolved_config::DEFAULT_BOTTOM_SHELL_THICKNESS_MM,
            ),
            "the entry's thickness pair must resolve to the canonical defaults"
        );

        let params = resolve_opening_params(&region_map, &key, &timeline, &slices);
        assert!(
            (params.opening_radius_mm - 0.08).abs() < 1e-6,
            "opening radius must come from the entry keyed 9, got {}",
            params.opening_radius_mm
        );
    }

    /// AC-6(ii) (packet 11, step 7): region-map resolution is chain-aware.
    /// Two regions share `(object_id, region_id)` and differ only by
    /// `variant_chain`; the RegionMapIR holds an entry for the second chain
    /// only. The chain-a region must take the 3/3 and
    /// `ShellClassificationParams::default()` fallbacks, and the chain-b
    /// region must resolve the entry's own shell counts and opening params.
    /// Pre-fix both regions were keyed through the same two-field identity
    /// with an empty chain, so both took the fallback.
    #[test]
    fn chain_differing_regions_take_their_own_resolved_config() {
        let object_id: ObjectId = String::from("o");
        let region_id: RegionId = 7;
        let chain_a = chain("a");
        let chain_b = chain("b");

        // One slice holding both chain-differing siblings.
        let mut slice = slice_with(0, vec![]);
        let mut region_a = slice.regions[0].clone();
        region_a.object_id = object_id.clone();
        region_a.region_id = region_id;
        region_a.variant_chain = chain_a.clone();
        let mut region_b = region_a.clone();
        region_b.variant_chain = chain_b.clone();
        slice.regions = vec![region_a, region_b];
        let slices = vec![slice];

        let mut region_map = RegionMapIR::default();
        let mut config = slicer_ir::ResolvedConfig {
            line_width: 0.8,
            top_shell_layers: 5,
            bottom_shell_layers: 2,
            ..Default::default()
        };
        config
            .extensions
            .insert("outer_wall_line_width".into(), ConfigValue::Float(0.0));
        let config_id = region_map.intern_config(config);
        // Entry for the SECOND chain only.
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: object_id.clone(),
                region_id,
                variant_chain: chain_b.clone(),
            },
            slicer_ir::RegionPlan {
                config: config_id,
                ..Default::default()
            },
        );

        let timeline = [0usize];
        let key_a = source_key("o", region_id, chain_a.clone());
        let key_b = source_key("o", region_id, chain_b.clone());
        // The chain-a region takes the fallbacks.
        let shell_a = resolve_shell_counts(&region_map, &key_a, &timeline, &slices);
        assert_eq!(
            (shell_a.k_top, shell_a.k_bot),
            (3, 3),
            "the chain-a region must take the 3/3 fallback"
        );
        let params_a = resolve_opening_params(&region_map, &key_a, &timeline, &slices);
        let default = ShellClassificationParams::default();
        assert!(
            (params_a.opening_radius_mm - default.opening_radius_mm).abs() < 1e-6,
            "the chain-a region must take the default opening params"
        );

        // The chain-b region resolves the entry keyed with its own chain.
        let shell_b = resolve_shell_counts(&region_map, &key_b, &timeline, &slices);
        assert_eq!(
            (shell_b.k_top, shell_b.k_bot),
            (5, 2),
            "the chain-b region must resolve the entry keyed with its chain"
        );
        let params_b = resolve_opening_params(&region_map, &key_b, &timeline, &slices);
        assert!(
            (params_b.opening_radius_mm - 0.08).abs() < 1e-6,
            "chain-b opening radius must come from the entry, got {}",
            params_b.opening_radius_mm
        );
    }

    /// AC-6(iii) (packet 11, step 7): the internal-bridge gate addresses each
    /// region by its full source key. Every layer holds two siblings sharing
    /// `(object_id, region_id)` and differing only by `variant_chain`; the
    /// bridge candidate geometry sits on sibling B for L1/L2 and on sibling
    /// A for L3. Each layer's qualified `internal_bridge_areas` must land on
    /// the chain-matching sibling only, with the other sibling left empty.
    /// Pre-fix every lookup resolved through the two-field matcher, which
    /// always returns the first sibling: sibling B's sites were never
    /// written, while sibling A's L3 slice was committed twice.
    #[test]
    fn chain_differing_siblings_take_their_own_bridge_sites() {
        let chain_a = chain("a");
        let chain_b = chain("b");
        let key_a = source_key("o", 0, chain_a.clone());
        let key_b = source_key("o", 0, chain_b.clone());

        // Four layers; every slice holds both siblings, A first.
        let mut snapshot: Vec<SliceIR> = (0..4u32)
            .map(|i| {
                let base = slice_with(i, vec![rect(0.0, 20.0)]);
                let mut region_a = base.regions[0].clone();
                region_a.variant_chain = chain_a.clone();
                let mut region_b = region_a.clone();
                region_b.variant_chain = chain_b.clone();
                SliceIR {
                    regions: vec![region_a, region_b],
                    ..base
                }
            })
            .collect();
        // Bridge candidates: B on L1/L2 (mirroring dependent_bridge_fixture's
        // L1/L2 geometry), A on L3.
        snapshot[1].regions[1].internal_solid_fill = vec![rect(0.0, 8.0)];
        snapshot[2].regions[1].internal_solid_fill = vec![rect(10.0, 20.0)];
        snapshot[3].regions[0].internal_solid_fill = vec![rect(0.0, 20.0)];

        let mut region_map = RegionMapIR::default();
        let config = region_map.intern_config(slicer_ir::ResolvedConfig {
            sparse_infill_density: 0.2,
            line_width: 0.4,
            ..Default::default()
        });
        for slice in &snapshot {
            // Entries for the empty chain and both sibling chains, so config
            // resolution behaves identically pre- and post-fix and the only
            // variable under test is the region addressing.
            for variant_chain in [Vec::new(), chain_a.clone(), chain_b.clone()] {
                region_map.entries.insert(
                    RegionKey {
                        global_layer_index: slice.global_layer_index,
                        object_id: String::from("o"),
                        region_id: 0,
                        variant_chain,
                    },
                    slicer_ir::RegionPlan {
                        config,
                        ..Default::default()
                    },
                );
            }
        }

        let (bytes, _stats, _bridged) =
            run_gate_with(&snapshot, &region_map, dependent_layer_clusters, true);
        let slices: Vec<SliceIR> =
            serde_json::from_slice(&bytes).expect("deserialize gated slices");

        for slice in &slices {
            // Every assertion reads through the full source key, never
            // regions[0], so the assertion itself cannot address the wrong
            // sibling.
            let a = slice.find_region(&key_a).expect("sibling A readable");
            let b = slice.find_region(&key_b).expect("sibling B readable");
            match slice.global_layer_index {
                1 | 2 => {
                    assert!(
                        !b.internal_bridge_areas.is_empty(),
                        "L{}: sibling B holds the candidate and must receive the qualified sites",
                        slice.global_layer_index
                    );
                    assert!(
                        a.internal_bridge_areas.is_empty(),
                        "L{}: sibling A must stay empty",
                        slice.global_layer_index
                    );
                }
                3 => {
                    assert!(
                        !a.internal_bridge_areas.is_empty(),
                        "L3: sibling A holds the candidate and must receive the qualified sites"
                    );
                    assert!(
                        b.internal_bridge_areas.is_empty(),
                        "L3: sibling B must stay empty"
                    );
                }
                other => {
                    assert!(
                        a.internal_bridge_areas.is_empty() && b.internal_bridge_areas.is_empty(),
                        "L{other}: no candidate, so no sites on either sibling"
                    );
                }
            }
        }
    }

    /// The erosion window is a locality bound, not an approximation: clipping
    /// the deep-infill operand to the candidate bbox plus the miter reach must
    /// leave the eroded set identical *inside the candidate bbox*, even when
    /// the operand carries a separate island far outside the window.
    #[test]
    fn internal_bridge_window_preserves_the_erosion_inside_the_candidate_bbox() {
        let mut region = slicer_ir::SlicedRegion {
            object_id: String::from("o"),
            region_id: 0,
            ..Default::default()
        };
        region.internal_solid_fill = vec![rect(20.0, 30.0)];
        let deep_infill_area = vec![rect(0.0, 10.0), rect(20.0, 30.0)];
        let qualify_spacing_mm = 0.4;
        let window = internal_bridge_offset_window(&region, qualify_spacing_mm)
            .expect("a non-empty candidate set has a window");
        let clipped = intersection(&deep_infill_area, std::slice::from_ref(&window));
        assert_ne!(
            clipped, deep_infill_area,
            "the far island must be clipped away or the fixture proves nothing"
        );
        let candidate_bbox = vec![rect(20.0, 30.0)];
        let delta = -4.5 * qualify_spacing_mm;
        let whole = offset(&deep_infill_area, delta, OffsetJoinType::Miter, 0.0);
        let windowed = offset(&clipped, delta, OffsetJoinType::Miter, 0.0);
        let whole_inside = intersection(&whole, &candidate_bbox);
        let windowed_inside = intersection(&windowed, &candidate_bbox);
        assert_eq!(
            whole_inside, windowed_inside,
            "the erosion moved inside the candidate bbox"
        );
    }

    /// Index of the cluster holding layer `index`.
    fn cluster_of(clusters: &[std::ops::Range<usize>], index: usize) -> usize {
        clusters
            .iter()
            .position(|cluster| cluster.contains(&index))
            .expect("every layer is in a cluster")
    }

    /// Every earlier layer a layer can read shares its cluster.
    fn respects_dependencies(
        clusters: &[std::ops::Range<usize>],
        positions: &[usize],
        dependency_starts: &[usize],
    ) -> bool {
        (0..positions.len()).all(|reader| {
            (0..reader)
                .filter(|&earlier| positions[earlier] >= dependency_starts[reader])
                .all(|earlier| cluster_of(clusters, earlier) == cluster_of(clusters, reader))
        })
    }

    /// The pre-fix rule this partition replaced in the prototype: chain a layer
    /// to the current cluster only when its immediate predecessor is readable.
    fn previous_layer_clusters(
        positions: &[usize],
        dependency_starts: &[usize],
    ) -> Vec<std::ops::Range<usize>> {
        let mut clusters: Vec<std::ops::Range<usize>> = Vec::new();
        for index in 0..positions.len() {
            let joins = index > 0 && positions[index - 1] >= dependency_starts[index];
            match clusters.last_mut() {
                Some(cluster) if joins => cluster.end = index + 1,
                _ => clusters.push(index..index + 1),
            }
        }
        clusters
    }

    /// Commit clusters must contain every layer a member can read, and must not
    /// merge layers that no dependency joins (that would only cost parallelism).
    #[test]
    fn dependent_layer_clusters_hold_every_readable_layer_and_nothing_more() {
        // Variable layer heights: layer 1's window stops above layer 0, but
        // layer 2's longer window reaches past layer 1 into layer 0.
        let positions = [3, 6, 7];
        let dependency_starts = [2, 5, 3];
        assert_eq!(
            dependent_layer_clusters(&positions, &dependency_starts),
            vec![0..3]
        );
        let naive = previous_layer_clusters(&positions, &dependency_starts);
        assert!(
            !respects_dependencies(&naive, &positions, &dependency_starts),
            "negative control: chaining to the predecessor alone splits layer 2 from layer 0"
        );

        let mut state = 0x0001_84c1_u64;
        let mut next = |bound: usize| {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            (state % bound as u64) as usize
        };
        let mut split_cases = 0;
        let mut merge_cases = 0;
        for _ in 0..4_000 {
            let count = 1 + next(12);
            let mut positions = Vec::with_capacity(count);
            let mut position = next(3);
            for _ in 0..count {
                positions.push(position);
                position += 1 + next(4);
            }
            let dependency_starts: Vec<usize> = positions
                .iter()
                .map(|&position| position.saturating_sub(next(7)))
                .collect();
            let clusters = dependent_layer_clusters(&positions, &dependency_starts);
            // A contiguous, ascending cover of every layer.
            assert_eq!(clusters.first().map(|c| c.start), Some(0));
            assert_eq!(clusters.last().map(|c| c.end), Some(count));
            assert!(clusters.windows(2).all(|pair| pair[0].end == pair[1].start));
            assert!(clusters.iter().all(|cluster| !cluster.is_empty()));
            assert!(
                respects_dependencies(&clusters, &positions, &dependency_starts),
                "positions {positions:?} starts {dependency_starts:?} -> {clusters:?}"
            );
            // Minimal: every internal boundary of a cluster is crossed by a
            // dependency, so no cluster could be split further.
            for cluster in &clusters {
                for boundary in cluster.start + 1..cluster.end {
                    let crossed = (boundary..cluster.end).any(|reader| {
                        (cluster.start..boundary)
                            .any(|earlier| positions[earlier] >= dependency_starts[reader])
                    });
                    assert!(crossed, "{clusters:?} over-merges at {boundary} for {positions:?} / {dependency_starts:?}");
                }
            }
            split_cases += usize::from(clusters.len() > 1);
            merge_cases += usize::from(!respects_dependencies(
                &previous_layer_clusters(&positions, &dependency_starts),
                &positions,
                &dependency_starts,
            ));
        }
        assert!(
            split_cases > 1_000,
            "too few fixtures split into parallel clusters"
        );
        assert!(
            merge_cases > 0,
            "no fixture needed a merge past the predecessor"
        );
    }

    /// Fixture for the commit-phase tests: L1 bridges over sparse L0 on the
    /// left, L2 bridges over sparse L1 on the right — and L2 sits inside L1's
    /// one-flow-height window, so its commit must see L1's. L6 bridges over
    /// sparse L5 far above, independently.
    fn dependent_bridge_fixture() -> (Vec<SliceIR>, RegionMapIR) {
        let mut snapshot: Vec<_> = (0..9)
            .map(|i| slice_with(i, vec![rect(0.0, 20.0)]))
            .collect();
        snapshot[1].regions[0].internal_solid_fill = vec![rect(0.0, 8.0)];
        snapshot[2].regions[0].internal_solid_fill = vec![rect(10.0, 20.0)];
        snapshot[6].regions[0].internal_solid_fill = vec![rect(0.0, 20.0)];
        let mut region_map = RegionMapIR::default();
        let config = region_map.intern_config(slicer_ir::ResolvedConfig {
            sparse_infill_density: 0.2,
            line_width: 0.4,
            ..Default::default()
        });
        for slice in &snapshot {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index: slice.global_layer_index,
                    object_id: "o".into(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                slicer_ir::RegionPlan {
                    config,
                    ..Default::default()
                },
            );
        }
        (snapshot, region_map)
    }

    fn run_gate_with(
        snapshot: &[SliceIR],
        region_map: &RegionMapIR,
        clustering: CommitClustering,
        speculate: bool,
    ) -> (Vec<u8>, InternalBridgeGateStats, Vec<u32>) {
        let timelines = build_region_timelines(snapshot, &HashSet::new());
        let object_layers = HashMap::from([(
            "o".into(),
            snapshot
                .iter()
                .map(|slice| slice.global_layer_index)
                .collect(),
        )]);
        let lower_fills = snapshot
            .iter()
            .map(|slice| {
                (
                    ("o".into(), slice.global_layer_index),
                    slice.regions[0].infill_areas.clone(),
                )
            })
            .collect();
        let mut slices = snapshot.to_vec();
        let stats = gate_internal_bridge_sites_clustered(
            &mut slices,
            &timelines,
            region_map,
            &object_layers,
            &lower_fills,
            clustering,
            speculate,
        );
        let bridged = slices
            .iter()
            .filter(|slice| !slice.regions[0].internal_bridge_areas.is_empty())
            .map(|slice| slice.global_layer_index)
            .collect();
        (
            serde_json::to_vec(&slices).expect("serialize gated slices"),
            stats,
            bridged,
        )
    }

    /// The production commit phase (dependency clusters in parallel,
    /// speculative recomputes) must reproduce the plain sequential loop — one
    /// whole-timeline cluster, no speculation — exactly. The singleton
    /// partition without speculation is the negative control: it hides L1's
    /// commit from L2, which shows the fixture really has a cross-layer read.
    #[test]
    fn clustered_commits_equal_the_sequential_commit_loop() {
        let (snapshot, region_map) = dependent_bridge_fixture();
        let sequential: CommitClustering = |positions, _| {
            (!positions.is_empty())
                .then_some(0..positions.len())
                .into_iter()
                .collect()
        };
        let singletons: CommitClustering =
            |positions, _| (0..positions.len()).map(|i| i..i + 1).collect();

        let (clustered, clustered_stats, bridged) =
            run_gate_with(&snapshot, &region_map, dependent_layer_clusters, true);
        let (serial, serial_stats, _) = run_gate_with(&snapshot, &region_map, sequential, false);
        let (unspeculated, _, _) =
            run_gate_with(&snapshot, &region_map, dependent_layer_clusters, false);
        let (_, singleton_stats, _) = run_gate_with(&snapshot, &region_map, singletons, false);

        assert!(
            bridged.contains(&1) && bridged.contains(&6),
            "bridged layers: {bridged:?}"
        );
        assert!(
            clustered_stats.clusters > 1,
            "the fixture must split into parallel clusters: {clustered_stats:?}"
        );
        assert!(
            singleton_stats.recomputed < serial_stats.recomputed,
            "negative control: no layer read a lower commit ({singleton_stats:?} vs {serial_stats:?})"
        );
        assert_eq!(clustered_stats.recomputed, serial_stats.recomputed);
        assert_eq!(
            clustered, serial,
            "clustered commits diverged from the sequential loop"
        );
        assert_eq!(
            unspeculated, serial,
            "unspeculated clusters diverged from the sequential loop"
        );
    }

    /// Pass 2's per-target parallel merge must equal the sequential union fold
    /// bit for bit, and the skipped `internal_solid_fill` differences must be
    /// exactly the empty ones. (The per-target fold order is preserved by
    /// construction; clipper's unions on this fixture happen to be
    /// order-insensitive, so the test pins the result, not the order.)
    #[test]
    fn pass2_merge_matches_the_sequential_union_fold_and_skips_only_empty_diffs() {
        // Three top seeds (L2's right strip, L4's middle strip, L5 whole),
        // two of them projecting onto L3 and L2.
        let widths = [30.0, 30.0, 30.0, 20.0, 20.0, 10.0];
        let snapshot: Vec<SliceIR> = widths
            .iter()
            .enumerate()
            .map(|(i, &width)| slice_with(i as u32, vec![rect(0.0, width)]))
            .collect();
        let timeline: Vec<usize> = (0..snapshot.len()).collect();
        let k_top = 4u8;
        let edits = compute_region_updates(
            &snapshot,
            &RegionMapIR::default(),
            &source_key("o", 0, Vec::new()),
            &timeline,
            k_top,
            0,
            ShellClassificationParams {
                opening_radius_mm: 0.0,
            },
        )
        .expect("region updates resolve");

        // Sequential oracle: seeds from the immutable snapshot, then every
        // seed's chain folded in ascending seed order.
        let polys: Vec<Vec<ExPolygon>> = snapshot
            .iter()
            .map(|s| s.regions[0].polygons.clone())
            .collect();
        let mut seeds: HashMap<usize, Vec<ExPolygon>> = HashMap::new();
        for pos in 0..polys.len() {
            let upper = polys.get(pos + 1).cloned().unwrap_or_default();
            let seed = difference(&polys[pos], &upper);
            if !seed.is_empty() {
                seeds.insert(pos, seed);
            }
        }
        let mut fills: HashMap<usize, Vec<ExPolygon>> = seeds.clone();
        let mut contributions: HashMap<usize, usize> = HashMap::new();
        let mut seed_positions: Vec<usize> = seeds.keys().copied().collect();
        seed_positions.sort_unstable();
        for &pos in &seed_positions {
            let mut shadow = seeds[&pos].clone();
            for depth in 1..k_top.min((pos + 1) as u8) {
                let target = pos - depth as usize;
                let projected = intersection(&shadow, &polys[target]);
                if projected.is_empty() {
                    break;
                }
                let existing = fills.remove(&target).unwrap_or_default();
                fills.insert(target, union(&existing, &projected));
                *contributions.entry(target).or_default() += 1;
                shadow = projected;
            }
        }
        assert!(
            contributions.values().any(|&count| count >= 2),
            "no slice received two shadows, so merge order went untested"
        );
        assert!(
            seeds.keys().any(|pos| !contributions.contains_key(pos)),
            "no seed slice went without a shadow, so the skipped difference went untested"
        );

        for edit in &edits {
            let want_fill = fills.get(&edit.slice_idx);
            assert_eq!(
                edit.update.top_solid_fill.as_ref(),
                want_fill,
                "slice {}: top fill differs from the sequential fold",
                edit.slice_idx
            );
            if let Some(fill) = want_fill {
                let seed = seeds.get(&edit.slice_idx).cloned().unwrap_or_default();
                assert_eq!(
                    edit.update.internal_solid_fill.as_ref(),
                    Some(&difference(fill, &seed)),
                    "slice {}: internal solid fill differs from fill \\ seed",
                    edit.slice_idx
                );
            }
        }
    }

    /// Minimal commit result for driving `settle_speculation` directly.
    #[derive(Clone, Debug, PartialEq)]
    struct Commit(Vec<ExPolygon>);

    fn commit_of(width: f32) -> Option<Commit> {
        Some(Commit(vec![rect(0.0, width)]))
    }

    /// While every real commit equals its precomputed one, speculative
    /// outcomes are published as they are and nothing is re-evaluated.
    #[test]
    fn settled_speculation_keeps_outcomes_while_commits_match() {
        let precomputed = vec![commit_of(1.0), None, commit_of(3.0)];
        // Member 0 publishes its precomputed result, member 1 recomputes to
        // the same nothing, member 2 recomputes to the same polygons.
        let speculated = vec![None, Some(None), Some(commit_of(3.0))];
        let (outcomes, missed) = settle_speculation(
            0..3,
            true,
            speculated.clone(),
            &precomputed,
            |commit: &Commit| commit.0.as_slice(),
            |member| 10 + member,
            |member, _| panic!("member {member} must not be re-evaluated"),
        );
        assert!(!missed);
        assert_eq!(
            outcomes,
            vec![
                (0, speculated[0].clone()),
                (1, speculated[1].clone()),
                (2, speculated[2].clone())
            ]
        );
    }

    /// The first commit that differs from its precomputed one invalidates the
    /// speculation for every later member, which is then evaluated against
    /// the real commits; the differing member's own outcome stands, since its
    /// inputs were still as assumed.
    #[test]
    fn settled_speculation_reevaluates_every_member_after_a_miss() {
        let precomputed = vec![commit_of(1.0), commit_of(2.0), commit_of(3.0), None];
        let speculated = vec![
            None,
            Some(commit_of(2.5)),
            Some(commit_of(99.0)),
            Some(commit_of(98.0)),
        ];
        let seen = std::cell::RefCell::new(Vec::new());
        let (outcomes, missed) = settle_speculation(
            0..4,
            true,
            speculated,
            &precomputed,
            |commit: &Commit| commit.0.as_slice(),
            |member| 10 + member,
            |member, committed| {
                let mut view: Vec<(usize, Vec<ExPolygon>)> = committed
                    .iter()
                    .map(|(&slice, polys)| (slice, polys.to_vec()))
                    .collect();
                view.sort_by_key(|(slice, _)| *slice);
                seen.borrow_mut().push((member, view));
                Some(commit_of(7.0 + member as f32))
            },
        );
        assert!(missed);
        assert_eq!(
            outcomes,
            vec![
                (0, None),
                (1, Some(commit_of(2.5))),
                (2, Some(commit_of(9.0))),
                (3, Some(commit_of(10.0))),
            ]
        );
        let seen = seen.into_inner();
        assert_eq!(
            seen.len(),
            2,
            "exactly the members after the miss are re-evaluated"
        );
        assert_eq!(
            seen[0],
            (
                2,
                vec![(10, vec![rect(0.0, 1.0)]), (11, vec![rect(0.0, 2.5)])]
            ),
            "member 2 sees member 0's precomputed and member 1's real commit"
        );
        assert_eq!(seen[1].1.last(), Some(&(12, vec![rect(0.0, 9.0)])));
    }

    /// Without trusting the speculation every member is evaluated in order.
    #[test]
    fn untrusted_speculation_is_the_sequential_loop() {
        let precomputed = vec![commit_of(1.0), commit_of(2.0)];
        let calls = std::cell::Cell::new(0);
        let (outcomes, missed) = settle_speculation(
            0..2,
            false,
            Vec::new(),
            &precomputed,
            |commit: &Commit| commit.0.as_slice(),
            |member| member,
            |_, _| {
                calls.set(calls.get() + 1);
                None
            },
        );
        assert!(!missed, "nothing was speculated, so nothing can miss");
        assert_eq!(calls.get(), 2);
        assert_eq!(outcomes, vec![(0, None), (1, None)]);
    }

    /// AC-2: canonical default `ensure_vertical_shell_thickness = ensure_all`
    /// runs vertical-shell projection; an unset key matches it, and `none`
    /// keeps the pre-packet horizontal-scatter baseline (strictly less
    /// `internal_solid_fill` on slope-adjacent layers).
    #[test]
    fn vertical_shell_mode_drives_solid_fill() {
        // 45-degree slope (0.2 mm inset per 0.2 mm layer): Mode `none` keeps
        // the horizontal scatter (count floor pinned with thickness 0) while
        // `ensure_all` switches to vertical-shell projection. Canonical
        // OrcaSlicer 2.5.1 measures `ensure_all` ≈ `none` in total internal
        // solid on a steep wedge, so the distinguishing observable is the
        // projected solid geometry itself, not a strict total-area inequality.
        let make_wedge = || -> Vec<SliceIR> {
            (0..8u32)
                .map(|index| {
                    let x_max = 20.0 - 0.2 * index as f32;
                    let footprint = vec![rect_box(0.0, 0.0, x_max, 10.0)];
                    slice_with(index, footprint)
                })
                .collect()
        };
        // Pin the P74 thickness floors off so this packet-45 check isolates
        // the vertical-vs-horizontal mode difference at the count floor.
        let default_run = commit_with_config(
            make_wedge(),
            with_shell_thickness(shell_test_config(None, 2, 1), Some(0.0), Some(0.0)),
        )
        .expect("default");
        let all_run = commit_with_config(
            make_wedge(),
            with_shell_thickness(
                shell_test_config(Some("ensure_all"), 2, 1),
                Some(0.0),
                Some(0.0),
            ),
        )
        .expect("ensure_all");
        let none_run = commit_with_config(
            make_wedge(),
            with_shell_thickness(shell_test_config(Some("none"), 2, 1), Some(0.0), Some(0.0)),
        )
        .expect("none");

        assert_eq!(
            serde_json::to_vec(&default_run).unwrap(),
            serde_json::to_vec(&all_run).unwrap(),
            "unset ensure_vertical_shell_thickness must match explicit ensure_all"
        );
        let internal_area = |slices: &[SliceIR], layer: u32| {
            area_mm2(&slices[layer as usize].regions[0].internal_solid_fill)
        };
        let total = |slices: &[SliceIR]| -> f64 {
            (0..slices.len() as u32)
                .map(|layer| internal_area(slices, layer))
                .sum()
        };
        let all_total = total(&all_run);
        assert!(
            all_total > 1.0,
            "ensure_all vertical-shell projection must populate internal_solid_fill on a slope (got {all_total} mm2)"
        );
        assert_ne!(
            serde_json::to_vec(&all_run).unwrap(),
            serde_json::to_vec(&none_run).unwrap(),
            "ensure_all must not fall back to the horizontal-scatter `none` output"
        );
        let mut differing_slope_layers = 0usize;
        for layer in 1..7u32 {
            if (internal_area(&all_run, layer) - internal_area(&none_run, layer)).abs() > 1e-6 {
                differing_slope_layers += 1;
            }
        }
        assert!(
            differing_slope_layers >= 1,
            "no slope-adjacent layer's internal solid geometry differed between ensure_all and none"
        );
    }

    /// AC-3: `extra_solid_infills` uses canonical 1-based
    /// `check_layer_id_pattern` semantics and converts matching layers'
    /// sparse domain to internal solid fill.
    #[test]
    fn extra_solid_pattern_inserts_solid_layers() {
        assert!(check_layer_id_pattern("3", 2));
        assert!(!check_layer_id_pattern("3", 0));
        assert!(!check_layer_id_pattern("3", 1));
        assert!(!check_layer_id_pattern("3", 3));
        assert!(check_layer_id_pattern("2#2", 1));
        assert!(check_layer_id_pattern("2#2", 2));
        assert!(check_layer_id_pattern("2#2", 3));
        assert!(!check_layer_id_pattern("2#2", 0));
        assert!(check_layer_id_pattern("1,4#2", 0));
        assert!(!check_layer_id_pattern("1,4#2", 2));
        assert!(check_layer_id_pattern("1,4#2", 3));
        assert!(check_layer_id_pattern("1,4#2", 4));
        assert!(check_layer_id_pattern(" 2 ", 1));
        assert!(check_layer_id_pattern("\"3\"", 2));
        assert!(!check_layer_id_pattern("bad", 0));
        assert!(!check_layer_id_pattern("0", 0));
        assert!(!check_layer_id_pattern("3#0", 2));
        assert!(!check_layer_id_pattern("", 0));
        assert!(!check_layer_id_pattern("3", -1));
        assert!(check_layer_id_pattern("1x,bad,4#2", 3));

        let converted_layers = |pattern: &str| -> Vec<u32> {
            // Pin the shell-thickness floor disabled so this test isolates
            // `extra_solid_infills` (the canonical default 0.6 mm would
            // otherwise add vertical-shell solid fill below the top layer).
            let mut config =
                with_shell_thickness(shell_test_config(None, 1, 1), Some(0.0), Some(0.0));
            config.extensions.insert(
                "extra_solid_infills".to_owned(),
                ConfigValue::String(pattern.to_owned()),
            );
            let slices =
                commit_with_config(flat_box_slices(6, 20.0), config).expect("extra_solid commit");
            slices
                .iter()
                .filter(|slice| {
                    !slice.regions[0].internal_solid_fill.is_empty()
                        && slice.regions[0].sparse_infill_area.is_empty()
                })
                .map(|slice| slice.global_layer_index)
                .collect()
        };

        assert_eq!(converted_layers(""), Vec::<u32>::new());
        assert_eq!(converted_layers("3"), vec![2]);
        assert_eq!(converted_layers("2#2"), vec![1, 2, 3, 4]);
        assert_eq!(converted_layers("1,4#2"), vec![3, 4]);
        assert_eq!(converted_layers(" 2 "), vec![1, 3]);
        assert_eq!(converted_layers("\"3\""), vec![2]);
        assert_eq!(converted_layers("1x,bad,4#2"), vec![3, 4]);
    }

    /// AC-N1: unknown `ensure_vertical_shell_thickness` is rejected both at
    /// config resolution (typed error naming the key) and at the prepass.
    #[test]
    fn unknown_shell_mode_rejects() {
        let error = commit_with_config(
            flat_box_slices(2, 20.0),
            shell_test_config(Some("bogus_mode"), 1, 1),
        )
        .expect_err("unknown shell mode must not decay silently");
        assert_eq!(
            error,
            ShellClassificationError::InvalidEnsureVerticalShellThickness {
                value: "bogus_mode".to_owned()
            }
        );
        assert!(error
            .to_string()
            .contains("ensure_vertical_shell_thickness"));

        let registry =
            slicer_config::assemble_registry(&[], &slicer_config::HostChannels::from_live())
                .expect("live registry")
                .registry;
        let scoped = slicer_config::ScopedConfig {
            deltas: std::collections::BTreeMap::from([(
                slicer_config::ConfigScope::Global,
                slicer_config::ScopeDelta {
                    values: std::collections::BTreeMap::from([(
                        "ensure_vertical_shell_thickness".to_owned(),
                        ConfigValue::String("bogus_mode".to_owned()),
                    )]),
                },
            )]),
            ..Default::default()
        };
        let error = slicer_config::resolve_scope_stack(
            &registry,
            &scoped,
            &slicer_config::ResolutionTarget::default(),
            &slicer_config::ExpansionContext::default(),
        )
        .expect_err("strict config validation must reject the unknown enum value");
        assert!(
            matches!(
                error,
                slicer_config::ResolutionError::InvalidEnumValue { ref key, .. }
                    if key == "ensure_vertical_shell_thickness"
            ),
            "expected typed enum rejection naming the key, got {error:?}"
        );
        assert!(error
            .to_string()
            .contains("ensure_vertical_shell_thickness"));
    }

    fn combination_config(enabled: bool, max_height: ConfigValue, density: f32) -> ResolvedConfig {
        // Pin both shell-thickness floors disabled: these fixtures isolate
        // infill-combination geometry, not the P74 thickness extension.
        let mut config = with_shell_thickness(shell_test_config(None, 1, 1), Some(0.0), Some(0.0));
        config.sparse_infill_density = density;
        config
            .extensions
            .insert("infill_combination".to_owned(), ConfigValue::Bool(enabled));
        config
            .extensions
            .insert("infill_combination_max_layer_height".to_owned(), max_height);
        config
    }

    /// Verification anchor for the `--lib shell_classification` filter:
    /// `extra_solid_infills` still runs when `ensure_vertical_shell_thickness`
    /// is `ensure_all` (canonical `discover_horizontal_shells` applies it
    /// before the `evstAll` continue).
    #[test]
    fn shell_classification_extra_solid_runs_before_evst_all_skip() {
        let mut config = with_shell_thickness(
            shell_test_config(Some("ensure_all"), 1, 1),
            Some(0.0),
            Some(0.0),
        );
        config.extensions.insert(
            "extra_solid_infills".to_owned(),
            ConfigValue::String("2#2".to_owned()),
        );
        let slices = commit_with_config(flat_box_slices(5, 20.0), config)
            .expect("ensure_all + extra_solid commit");
        let converted: Vec<u32> = slices
            .iter()
            .filter(|slice| !slice.regions[0].internal_solid_fill.is_empty())
            .map(|slice| slice.global_layer_index)
            .collect();
        assert_eq!(
            converted,
            vec![1, 2, 3],
            "ensure_all must not skip extra_solid_infills on matching layers"
        );
    }

    /// AC-5: 4-layer 0.2 mm box combines layers 1+2 at `100%` (0.4 mm nozzle),
    /// leaves layer 0 uncombined, capping at `0.2` yields strictly fewer
    /// combined layers, and `infill_combination=false` matches the pre-packet
    /// baseline (no carriers written).
    #[test]
    fn infill_combination_groups_sparse_layers() {
        let hundred = ConfigValue::FloatOrPercent {
            value: 100.0,
            is_percent: true,
        };
        let tenth = ConfigValue::FloatOrPercent {
            value: 0.2,
            is_percent: false,
        };
        let full = commit_with_config(
            flat_box_slices(4, 20.0),
            combination_config(true, hundred.clone(), 15.0),
        )
        .expect("100% combination");
        let combined_layers: Vec<u32> = full
            .iter()
            .filter(|slice| !slice.regions[0].combined_sparse_infill_areas.is_empty())
            .map(|slice| slice.global_layer_index)
            .collect();
        assert_eq!(
            combined_layers,
            vec![2],
            "layers 1+2 combine onto uppermost layer 2; layer 0 stays uncombined"
        );
        let upper = &full[2].regions[0];
        assert_eq!(upper.sparse_infill_height_mm, Some(0.4));
        assert!(
            (area_mm2(&upper.combined_sparse_infill_areas) - 400.0).abs() < 1.0,
            "combined thick area should cover the 20x20 sparse intersection"
        );
        assert!(
            !full[1].regions[0].sparse_infill_void_areas.is_empty(),
            "lower grouped layer marks the cleared zone as void"
        );
        assert_eq!(full[0].regions[0].sparse_infill_height_mm, None);
        assert!(full[0].regions[0].combined_sparse_infill_areas.is_empty());

        let capped = commit_with_config(
            flat_box_slices(4, 20.0),
            combination_config(true, tenth, 15.0),
        )
        .expect("0.2 cap combination");
        let capped_layers: Vec<u32> = capped
            .iter()
            .filter(|slice| !slice.regions[0].combined_sparse_infill_areas.is_empty())
            .map(|slice| slice.global_layer_index)
            .collect();
        assert!(
            capped_layers.len() < combined_layers.len(),
            "0.2 cap ({capped_layers:?}) must combine strictly fewer layers than 100% ({combined_layers:?})"
        );

        let baseline = commit_with_config(
            flat_box_slices(4, 20.0),
            combination_config(false, hundred.clone(), 15.0),
        )
        .expect("baseline combination=false");
        // Both sides pin the P74 thickness floors disabled: the canonical 0.6
        // default now extends vertical-shell solid fill on this 4-layer box,
        // which is outside what this combination-isolation test compares.
        let no_key = commit_with_config(
            flat_box_slices(4, 20.0),
            with_shell_thickness(shell_test_config(None, 1, 1), Some(0.0), Some(0.0)),
        )
        .expect("pre-packet baseline");
        assert_eq!(
            serde_json::to_vec(&baseline).unwrap(),
            serde_json::to_vec(&no_key).unwrap(),
            "infill_combination=false must match the pre-packet baseline"
        );
        for slice in &baseline {
            let region = &slice.regions[0];
            assert_eq!(region.sparse_infill_height_mm, None);
            assert!(region.combined_sparse_infill_areas.is_empty());
            assert!(region.sparse_infill_void_areas.is_empty());
        }
    }

    /// AC-N2: zero sparse density makes `infill_combination=true` a no-op
    /// identical to `false`.
    #[test]
    fn combination_zero_density_is_noop() {
        let max = ConfigValue::FloatOrPercent {
            value: 100.0,
            is_percent: true,
        };
        let enabled = commit_with_config(
            flat_box_slices(5, 20.0),
            combination_config(true, max.clone(), 0.0),
        )
        .expect("zero-density combination");
        let disabled = commit_with_config(
            flat_box_slices(5, 20.0),
            combination_config(false, max, 0.0),
        )
        .expect("zero-density baseline");
        assert_eq!(
            serde_json::to_vec(&enabled).unwrap(),
            serde_json::to_vec(&disabled).unwrap(),
            "zero density must skip combination entirely"
        );
        for slice in &enabled {
            assert!(slice.regions[0].combined_sparse_infill_areas.is_empty());
            assert!(slice.regions[0].sparse_infill_void_areas.is_empty());
            assert_eq!(slice.regions[0].sparse_infill_height_mm, None);
        }
    }

    /// AC-N3: locked bridge carriers (wave-overhangs anchors / internal
    /// bridge sites) are neither clipped nor merged when both `ensure_all`
    /// vertical shells and `infill_combination` engage.
    #[test]
    fn combination_and_shell_bypass_locked_paths() {
        let mut slices = flat_box_slices(4, 20.0);
        // Layer 2 overhangs a 5 mm bridge tab over layer 1, so canonical
        // bridge classification produces its locked bridge carrier.
        slices[2].regions[0].polygons = vec![rect_box(0.0, 0.0, 25.0, 10.0)];
        slices[2].regions[0].infill_areas = slices[2].regions[0].polygons.clone();
        // Pre-author an internal-bridge subset inside the overhang tab; the
        // prepass must leave the aligned angle carrier untouched.
        let locked_internal = vec![rect_box(21.0, 1.0, 24.0, 9.0)];
        slices[2].regions[0].internal_bridge_areas = locked_internal.clone();
        slices[2].regions[0].internal_bridge_angles_deg = vec![42.0];
        let mut config = combination_config(
            true,
            ConfigValue::FloatOrPercent {
                value: 100.0,
                is_percent: true,
            },
            15.0,
        );
        config.top_shell_layers = 0;
        config.extensions.insert(
            "ensure_vertical_shell_thickness".to_owned(),
            ConfigValue::String("ensure_all".to_owned()),
        );
        let result = commit_with_config(slices, config).expect("combined + vertical shells");
        let layer2 = &result[2].regions[0];
        assert!(
            !layer2.bridge_areas.is_empty(),
            "fixture precondition: overhang tab must classify as a bridge"
        );
        assert_eq!(
            layer2.internal_bridge_areas, locked_internal,
            "locked internal-bridge polygons must not be clipped or merged"
        );
        assert_eq!(
            layer2.internal_bridge_angles_deg,
            vec![42.0],
            "locked internal-bridge angles must stay aligned and unchanged"
        );
        assert!(
            !layer2.combined_sparse_infill_areas.is_empty(),
            "infill combination must engage on the same run"
        );
        for locked in &layer2.bridge_areas {
            assert!(
                intersection(
                    std::slice::from_ref(locked),
                    &layer2.combined_sparse_infill_areas
                )
                .is_empty(),
                "combined sparse area must not absorb the locked bridge carrier"
            );
            assert!(
                intersection(
                    std::slice::from_ref(locked),
                    &layer2.sparse_infill_void_areas
                )
                .is_empty(),
                "void mask must not overlap the locked bridge carrier"
            );
        }
    }

    fn box_slices_with_layer_height(layers: u32, side: f32, layer_height: f32) -> Vec<SliceIR> {
        let mut slices = flat_box_slices(layers, side);
        for slice in &mut slices {
            for region in &mut slice.regions {
                region.effective_layer_height = layer_height;
            }
        }
        slices
    }

    fn with_shell_thickness(
        mut config: ResolvedConfig,
        top: Option<f32>,
        bottom: Option<f32>,
    ) -> ResolvedConfig {
        if let Some(top) = top {
            config.extensions.insert(
                "top_shell_thickness".to_owned(),
                ConfigValue::Float(f64::from(top)),
            );
        }
        if let Some(bottom) = bottom {
            config.extensions.insert(
                "bottom_shell_thickness".to_owned(),
                ConfigValue::Float(f64::from(bottom)),
            );
        }
        config
    }

    fn top_stamped_layers(slices: &[SliceIR]) -> Vec<u32> {
        slices
            .iter()
            .filter(|slice| slice.regions[0].top_shell_index.is_some())
            .map(|slice| slice.global_layer_index)
            .collect()
    }

    fn bottom_stamped_layers(slices: &[SliceIR]) -> Vec<u32> {
        slices
            .iter()
            .filter(|slice| slice.regions[0].bottom_shell_index.is_some())
            .map(|slice| slice.global_layer_index)
            .collect()
    }

    /// AC-2: with `top_shell_layers = 1` and `bottom_shell_layers = 1` on a
    /// 6-layer 0.2 mm box, the canonical `||` thickness arm
    /// (`distance < thickness - EPSILON`) keeps the Pass-2 projection walking
    /// past the count floor: thickness 0.6 stamps three top and three bottom
    /// layers versus one each at thickness 0.0. Top and bottom extend
    /// independently (no print-z / bottom-z swap), and count 0 disables both
    /// arms even with non-zero thickness.
    ///
    /// `ensure_vertical_shell_thickness = none` selects the horizontal Pass-2
    /// scatter path under current master's default `ensure_all` mode; the
    /// vertical-projection thickness arms are asserted separately below.
    #[test]
    fn shell_thickness_extends_projection_past_count() {
        let run = |top: f32, bottom: f32| {
            commit_with_config(
                box_slices_with_layer_height(6, 20.0, 0.2),
                with_shell_thickness(
                    shell_test_config(Some("none"), 1, 1),
                    Some(top),
                    Some(bottom),
                ),
            )
            .expect("shell thickness commit")
        };

        let disabled = run(0.0, 0.0);
        let extended = run(0.6, 0.6);
        let top_only = run(0.6, 0.0);
        let bottom_only = run(0.0, 0.6);

        assert_eq!(
            top_stamped_layers(&disabled),
            vec![5],
            "thickness 0 must keep the top count floor (seed only at top_shell_layers=1)"
        );
        assert_eq!(
            bottom_stamped_layers(&disabled),
            vec![0],
            "thickness 0 must keep the bottom count floor (seed only at bottom_shell_layers=1)"
        );
        assert_eq!(
            top_stamped_layers(&extended),
            vec![3, 4, 5],
            "top thickness 0.6 on 0.2 mm layers must reach layers at 0.2/0.4 mm and stop at 0.6 mm"
        );
        assert_eq!(
            bottom_stamped_layers(&extended),
            vec![0, 1, 2],
            "bottom thickness 0.6 on 0.2 mm layers must reach layers at 0.2/0.4 mm and stop at 0.6 mm"
        );
        assert!(
            top_stamped_layers(&extended).len() > top_stamped_layers(&disabled).len(),
            "0.6 mm run must stamp strictly more top layers than the 0.0 mm run"
        );
        assert!(
            bottom_stamped_layers(&extended).len() > bottom_stamped_layers(&disabled).len(),
            "0.6 mm run must stamp strictly more bottom layers than the 0.0 mm run"
        );

        // Independent arms: a top-only override must not move bottom stamps,
        // and a bottom-only override must not move top stamps.
        assert_eq!(top_stamped_layers(&top_only), vec![3, 4, 5]);
        assert_eq!(bottom_stamped_layers(&top_only), vec![0]);
        assert_eq!(top_stamped_layers(&bottom_only), vec![5]);
        assert_eq!(bottom_stamped_layers(&bottom_only), vec![0, 1, 2]);

        // Canonical `num_solid_layers == 0` skips the whole arm: thickness
        // alone never seeds a shell.
        let zero_count = commit_with_config(
            box_slices_with_layer_height(6, 20.0, 0.2),
            with_shell_thickness(shell_test_config(Some("none"), 0, 0), Some(0.6), Some(0.6)),
        )
        .expect("zero-count commit");
        assert!(top_stamped_layers(&zero_count).is_empty());
        assert!(bottom_stamped_layers(&zero_count).is_empty());

        // Default `ensure_all` vertical-shell projection carries the same
        // thickness arms (`discover_vertical_shells`): on a sloping 8-layer
        // wedge with count floor 1, top thickness 0.6 grows the internal-solid
        // shell band even though horizontal scatter is bypassed.
        let wedge = || -> Vec<SliceIR> {
            (0..8u32)
                .map(|index| {
                    let x_max = 20.0 - index as f32;
                    let mut slice = slice_with(index, vec![rect_box(0.0, 0.0, x_max, 10.0)]);
                    slice.regions[0].effective_layer_height = 0.2;
                    slice
                })
                .collect()
        };
        let internal_total = |slices: &[SliceIR]| -> f64 {
            slices
                .iter()
                .map(|slice| area_mm2(&slice.regions[0].internal_solid_fill))
                .sum()
        };
        let vertical_disabled = commit_with_config(
            wedge(),
            with_shell_thickness(
                shell_test_config(Some("ensure_all"), 1, 1),
                Some(0.0),
                Some(0.0),
            ),
        )
        .expect("vertical shell disabled commit");
        let vertical_enabled = commit_with_config(
            wedge(),
            with_shell_thickness(
                shell_test_config(Some("ensure_all"), 1, 1),
                Some(0.6),
                Some(0.0),
            ),
        )
        .expect("vertical shell enabled commit");
        let enabled_total = internal_total(&vertical_enabled);
        let disabled_total = internal_total(&vertical_disabled);
        assert!(
            enabled_total > disabled_total + 1.0,
            "ensure_all top thickness 0.6 must grow internal_solid_fill beyond count-only \
             ({enabled_total} vs {disabled_total} mm2)"
        );
    }

    /// AC-3: with default layer counts (3 top / 3 bottom) on a 6-layer 0.2 mm
    /// box, the canonical default `top_shell_thickness = 0.6` already matches
    /// the 3 count layers exactly; the `EPSILON` margin admits no fourth layer
    /// and bottom stays disabled at `0.0`. The default run is byte-identical
    /// to the thickness-disabled baseline.
    #[test]
    fn shell_thickness_defaults_are_identity() {
        for mode in [Some("none"), None] {
            let unset = commit_with_config(
                box_slices_with_layer_height(6, 20.0, 0.2),
                shell_test_config(mode, 3, 3),
            )
            .expect("default thickness commit");
            let disabled = commit_with_config(
                box_slices_with_layer_height(6, 20.0, 0.2),
                with_shell_thickness(shell_test_config(mode, 3, 3), Some(0.0), Some(0.0)),
            )
            .expect("thickness-disabled baseline");
            assert_eq!(
                serde_json::to_vec(&unset).expect("serialize default run"),
                serde_json::to_vec(&disabled).expect("serialize baseline"),
                "mode {mode:?}: default thickness must be byte-identical to the pre-packet baseline"
            );
            if mode.is_some() {
                // Horizontal Pass-2 scatter stamps shell indices; the count
                // floor covers seed + two projected layers.
                assert_eq!(
                    top_stamped_layers(&unset).len(),
                    3,
                    "mode {mode:?}: default top shell covers exactly the 3 count layers"
                );
                assert_eq!(
                    bottom_stamped_layers(&unset).len(),
                    3,
                    "mode {mode:?}: default bottom shell covers exactly the 3 count layers"
                );
            }
            assert_eq!(
                unset
                    .iter()
                    .map(|s| area_mm2(&s.regions[0].internal_solid_fill))
                    .sum::<f64>(),
                disabled
                    .iter()
                    .map(|s| area_mm2(&s.regions[0].internal_solid_fill))
                    .sum::<f64>(),
                "mode {mode:?}: default internal-solid area must match the disabled baseline"
            );
        }
    }

    /// AC-N1 (ADR-0062/0063 conformance): locked order/infill path carriers
    /// on the sparse domain are neither clipped nor merged when
    /// `top_shell_thickness = 2.0` extends the projection onto their layer.
    /// The locked carriers are byte-identical to the thickness-disabled run's
    /// locked subset; growth only unions its shadow into `top_solid_fill`.
    #[test]
    fn shell_thickness_bypasses_locked_paths() {
        let locked_internal = vec![rect_box(2.0, 2.0, 5.0, 8.0)];
        let locked_angles = vec![42.0_f32];
        let make_fixture = || -> Vec<SliceIR> {
            let mut slices: Vec<SliceIR> = (0..8u32)
                .map(|index| {
                    let x_max = if index < 5 {
                        20.0
                    } else {
                        20.0 - 2.0 * (index - 4) as f32
                    };
                    let mut slice = slice_with(index, vec![rect_box(0.0, 0.0, x_max, 10.0)]);
                    slice.regions[0].effective_layer_height = 0.2;
                    slice
                })
                .collect();
            // Layer 3 carries the locked carriers; it is not a depth-0 top
            // seed (covered by layer 4) and thickness 2.0 is what projects
            // onto it.
            slices[3].regions[0].internal_bridge_areas = locked_internal.clone();
            slices[3].regions[0].internal_bridge_angles_deg = locked_angles.clone();
            slices
        };
        // 100% dense lower layers keep the internal-bridge gate from
        // overwriting the pre-authored carriers, isolating the thickness arm.
        let config_for = |top_thickness: f32| {
            let mut config = with_shell_thickness(
                shell_test_config(Some("none"), 1, 1),
                Some(top_thickness),
                Some(0.0),
            );
            config.sparse_infill_density = 100.0;
            config
        };

        let disabled = commit_with_config(make_fixture(), config_for(0.0))
            .expect("thickness-disabled locked-path commit");
        let enabled = commit_with_config(make_fixture(), config_for(2.0))
            .expect("thickness-grown locked-path commit");

        assert!(
            disabled[3].regions[0].top_shell_index.is_none(),
            "fixture precondition: layer 3 must lie outside the count-only top shell"
        );
        assert!(
            enabled[3].regions[0].top_shell_index.is_some()
                && !enabled[3].regions[0].top_solid_fill.is_empty(),
            "fixture precondition: top_shell_thickness=2.0 must extend the projection onto layer 3"
        );
        assert!(
            top_stamped_layers(&enabled).len() > top_stamped_layers(&disabled).len(),
            "thickness growth must stamp strictly more top layers than the count-only run"
        );

        assert_eq!(
            enabled[3].regions[0].internal_bridge_areas, locked_internal,
            "thickness growth must not clip or merge the locked internal-bridge carriers"
        );
        assert_eq!(
            enabled[3].regions[0].internal_bridge_areas, disabled[3].regions[0].internal_bridge_areas,
            "locked carrier subset must be byte-identical between thickness-on and thickness-off runs"
        );
        assert_eq!(
            enabled[3].regions[0].internal_bridge_angles_deg, locked_angles,
            "locked bridge angles must stay unchanged"
        );
        assert_eq!(
            enabled[3].regions[0].internal_bridge_angles_deg,
            disabled[3].regions[0].internal_bridge_angles_deg,
            "locked angle subset must match the locks-off-shape run"
        );
        assert_eq!(
            enabled[3].regions[0].bridge_areas, disabled[3].regions[0].bridge_areas,
            "thickness growth must not add to or remove from locked bridge footprints"
        );
    }
}

#[cfg(test)]
mod counterbore_tests {
    use std::collections::HashMap;

    use slicer_core::algos::counterbore_bridge::{
        classify_counterbore_bridges_in_slices, CounterboreHoleBridging,
    };
    use slicer_ir::{
        ConfigValue, ExPolygon, Point2, Polygon, RegionKey, RegionMapIR, RegionPlan,
        ResolvedConfig, SliceIR, SlicedRegion, CURRENT_SLICE_IR_SCHEMA_VERSION,
    };

    const OBJECT: &str = "o";

    fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x0, y0),
                    Point2::from_mm(x1, y0),
                    Point2::from_mm(x1, y1),
                    Point2::from_mm(x0, y1),
                ],
            },
            holes: Vec::new(),
        }
    }

    fn rect_with_hole(x0: f32, y0: f32, x1: f32, y1: f32, h: f32) -> ExPolygon {
        ExPolygon {
            contour: rect(x0, y0, x1, y1).contour,
            holes: vec![Polygon {
                points: vec![
                    Point2::from_mm(-h, -h),
                    Point2::from_mm(-h, h),
                    Point2::from_mm(h, h),
                    Point2::from_mm(h, -h),
                ],
            }],
        }
    }

    fn slice(index: u32, polygons: Vec<ExPolygon>) -> SliceIR {
        SliceIR {
            schema_version: CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: index,
            z: 0.2 * (index + 1) as f32,
            regions: vec![SlicedRegion {
                object_id: OBJECT.to_owned(),
                region_id: 0,
                polygons: polygons.clone(),
                infill_areas: polygons,
                effective_layer_height: 0.2,
                ..SlicedRegion::default()
            }],
        }
    }

    fn region_map(mode: Option<&str>, layers: u32) -> RegionMapIR {
        let mut config = ResolvedConfig {
            line_width: 0.4,
            top_shell_layers: 1,
            bottom_shell_layers: 1,
            ..ResolvedConfig::default()
        };
        if let Some(mode) = mode {
            config.extensions.insert(
                "counterbore_hole_bridging".to_owned(),
                ConfigValue::String(mode.to_owned()),
            );
        }
        let mut region_map = RegionMapIR::default();
        let id = region_map.intern_config(config);
        for global_layer_index in 0..layers {
            region_map.entries.insert(
                RegionKey {
                    global_layer_index,
                    object_id: OBJECT.to_owned(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                RegionPlan {
                    config: id,
                    ..RegionPlan::default()
                },
            );
        }
        region_map
    }

    fn stepped() -> Vec<SliceIR> {
        vec![
            slice(0, vec![rect_with_hole(-10.0, -10.0, 10.0, 10.0, 6.0)]),
            slice(1, vec![rect_with_hole(-10.0, -10.0, 10.0, 10.0, 3.0)]),
        ]
    }

    fn hole_free() -> Vec<SliceIR> {
        vec![
            slice(0, vec![rect(-5.0, -5.0, 5.0, 5.0)]),
            slice(1, vec![rect(-5.0, -5.0, 25.0, 5.0)]),
        ]
    }

    fn cuboid() -> Vec<SliceIR> {
        let square = vec![rect(-5.0, -5.0, 5.0, 5.0)];
        vec![slice(0, square.clone()), slice(1, square)]
    }

    /// AC-2: unset vs explicit `"none"` produce byte-identical `SliceIR` on
    /// both a plain cuboid and the stepped-hole counterbore fixture.
    #[test]
    fn counterbore_defaults_leave_regions_untouched() {
        for (name, make) in [
            ("cuboid", cuboid as fn() -> Vec<SliceIR>),
            ("stepped", stepped as fn() -> Vec<SliceIR>),
        ] {
            let layers = make();
            let mut unset = layers.clone();
            let mut explicit_none = layers.clone();
            let mut baseline = layers.clone();
            classify_counterbore_bridges_in_slices(&mut unset, Some(&region_map(None, 2)));
            classify_counterbore_bridges_in_slices(
                &mut explicit_none,
                Some(&region_map(Some("none"), 2)),
            );
            let unset_bytes = serde_json::to_vec(&unset).expect("serialize unset");
            let explicit_bytes = serde_json::to_vec(&explicit_none).expect("serialize none");
            assert_eq!(
                unset_bytes, explicit_bytes,
                "{name}: unset vs explicit none must be byte-identical SliceIR"
            );
            assert_eq!(
                unset, baseline,
                "{name}: the counterbore pass must not mutate either config"
            );
            // `baseline` is dropped only after the pass; keep it referenced.
            baseline.clear();
        }
    }

    /// AC-N1: a hole-free overhang has no counterbore bridge and produces
    /// identical `bridge_areas` across none / partiallybridge / sacrificiallayer.
    #[test]
    fn counterbore_hole_free_spans_unaffected() {
        let mut results: HashMap<&str, Vec<SliceIR>> = HashMap::new();
        for mode in ["none", "partiallybridge", "sacrificiallayer"] {
            let mut slices = hole_free();
            let map = region_map(Some(mode), 2);
            slicer_core::algos::prepass_slice::classify_unsupported_bridges_in_slices(
                &mut slices,
                Some(&map),
            );
            classify_counterbore_bridges_in_slices(&mut slices, Some(&map));
            results.insert(mode, slices);
        }
        let baseline = &results["none"];
        assert!(
            !baseline[1].regions[0].bridge_areas.is_empty(),
            "fixture precondition: the hole-free overhang must be classified as a bridge"
        );
        for mode in ["partiallybridge", "sacrificiallayer"] {
            let candidate = &results[mode];
            assert_eq!(
                candidate[1].regions[0].bridge_areas, baseline[1].regions[0].bridge_areas,
                "{mode}: hole-free bridge_areas must match none"
            );
            assert_eq!(
                candidate[1].regions[0].is_bridge, baseline[1].regions[0].is_bridge,
                "{mode}: hole-free is_bridge must match none"
            );
        }
    }

    /// AC-N2: an unrecognised spelling falls back to `none` with zero mutation.
    #[test]
    fn counterbore_unknown_spelling_rejected_or_noop() {
        assert_eq!(
            CounterboreHoleBridging::parse("invalid_mode"),
            CounterboreHoleBridging::None
        );
        assert_eq!(
            CounterboreHoleBridging::CONFIG_VALUES,
            ["none", "partiallybridge", "sacrificiallayer"]
        );

        let mut slices = stepped();
        let map = region_map(Some("invalid_mode"), 2);
        slicer_core::algos::prepass_slice::classify_unsupported_bridges_in_slices(
            &mut slices,
            Some(&map),
        );
        let before = serde_json::to_vec(&slices).expect("serialize before");
        let before_region = slices[1].regions[0].clone();
        classify_counterbore_bridges_in_slices(&mut slices, Some(&map));
        let after = serde_json::to_vec(&slices).expect("serialize after");
        assert_eq!(
            before, after,
            "unknown spelling must leave the slices byte-identical"
        );
        assert_eq!(
            slices[1].regions[0].bridge_areas, before_region.bridge_areas,
            "unknown spelling must not author new bridge areas"
        );
        assert_eq!(
            slices[1].regions[0].is_bridge, before_region.is_bridge,
            "unknown spelling must not change is_bridge"
        );
    }
}
