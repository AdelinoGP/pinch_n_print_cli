// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: FillBase.cpp::chain_or_connect_infill
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

use slicer_core::flow::line_width_to_spacing;
use slicer_core::polygon_ops::{union_ex, PreparedPolylineClip};
use slicer_ir::{
    ConfigValue, ExPolygon, ExtrusionPath3D, ExtrusionRole, InfillRegion, PaintValue, Point2,
    Point3WithWidth, Polygon,
};
use slicer_sdk::builders::InfillOutputBuilder;
use slicer_sdk::views::PerimeterRegionView;

use crate::connect::{chain_or_connect_infill, AnchorParams};
use crate::offset::{remove_short_polylines, ExPolygonWithOffset};

const WIDTH_EPSILON_MM: f32 = 0.000001;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PathBucket {
    Sparse,
    Solid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct RegionConfig {
    line_width: u32,
    density: u32,
    anchor_length: u32,
    anchor_length_max: u32,
}

/// The host-partitioned fill polygons of one region, kept per role.
///
/// ADR-0025 §2 requires the linker to re-clip against "the partitioned fill
/// polygons" — plural, one per role. Substituting their union (what
/// `PerimeterRegionView::infill_areas` returns) is a containment hole: a sparse
/// path re-clipped against the union is free to run across the top-solid or
/// bridge polygon beside it. Canonical enforces the same separation three times
/// over in `libslic3r/Fill/` — `group_fills` buckets surfaces by
/// `SurfaceFillParams` keyed on `extrusion_role`, the mutual-clipping pass
/// `diff_ex(polys, all_polygons, ApplySafetyOffset::Yes)` subtracts every other
/// bucket, and `FillGyroid::_fill_surface_single` finishes with
/// `intersection_pl(polylines, expolygon)`.
#[derive(Debug, Clone, Default)]
struct RoleBoundaries {
    sparse: Vec<ExPolygon>,
    top: Vec<ExPolygon>,
    bottom: Vec<ExPolygon>,
    /// Partitioned internal-solid fill (converted sparse islands). Empty on
    /// regions the host never partitioned, mirroring the other three.
    internal: Vec<ExPolygon>,
    bridge: Vec<ExPolygon>,
    /// `infill_areas` — the union. Only used for views the host never
    /// partitioned, and for roles that have no dedicated partition.
    union: Vec<ExPolygon>,
}

impl RoleBoundaries {
    fn from_view(view: &PerimeterRegionView) -> Self {
        Self {
            sparse: view.sparse_infill_area().to_vec(),
            top: view.top_solid_fill().to_vec(),
            bottom: view.bottom_solid_fill().to_vec(),
            internal: view.internal_solid_fill().to_vec(),
            bridge: view.bridge_areas().to_vec(),
            union: view.infill_areas().to_vec(),
        }
    }

    fn is_partitioned(&self) -> bool {
        !(self.sparse.is_empty()
            && self.top.is_empty()
            && self.bottom.is_empty()
            && self.internal.is_empty()
            && self.bridge.is_empty())
    }

    /// The boundary `role` must be confined to.
    ///
    /// `None` means no boundary is known — the caller passes those paths
    /// through untouched, which is what the linker has always done for a region
    /// whose boundary it cannot resolve. `Some(empty)` is a *different* answer:
    /// the host partitioned this region and gave `role` no area at all, so the
    /// role's paths have nowhere legal to go and clip away to nothing.
    fn for_role(&self, role: &ExtrusionRole) -> Option<Vec<ExPolygon>> {
        let partitioned = match role {
            ExtrusionRole::SparseInfill => Some(self.sparse.clone()),
            ExtrusionRole::TopSolidInfill => Some(self.top.clone()),
            ExtrusionRole::BottomSolidInfill => Some(self.bottom.clone()),
            // The host partition folds internal-bridge sites into
            // `bridge_areas`; canonical `Fill.cpp::group_fills` gives
            // `erInternalBridgeInfill` its own surface fill, so its connectors
            // must stay inside that partition rather than the whole fill area.
            ExtrusionRole::BridgeInfill | ExtrusionRole::InternalBridgeInfill => {
                Some(self.bridge.clone())
            }
            // `solid_role` in rectilinear-infill / gyroid-infill relabels a
            // top or bottom shell at depth ≥ 1 as InternalSolidInfill, so its
            // legal area is the union of the two solid-shell polygons plus
            // the partitioned internal-solid bucket (converted sparse
            // islands), which is now emitted under the same label.
            ExtrusionRole::InternalSolidInfill => Some(union_ex(
                &self
                    .top
                    .iter()
                    .chain(self.bottom.iter())
                    .chain(self.internal.iter())
                    .cloned()
                    .collect::<Vec<_>>(),
            )),
            // Roles the host does not partition (raft, custom, …) keep the
            // historical union boundary.
            _ => None,
        };
        match partitioned {
            Some(polygons) if self.is_partitioned() => Some(polygons),
            _ => (!self.union.is_empty()).then(|| self.union.clone()),
        }
    }
}

#[derive(Debug, Clone)]
struct RegionRecord {
    prior_index: usize,
    object_id: String,
    region_id: u64,
    /// Ordered `(paint_semantic_name, value)` chain of the source region this
    /// record was joined from — the third component of the full source
    /// identity `(object_id, region_id, variant_chain)`. Compared exactly
    /// (never sorted or normalized); an empty chain is a real value, never a
    /// wildcard. Populated from the prior-infill region (AC-R7).
    variant_chain: Vec<(String, PaintValue)>,
    tool_index: u32,
    wall_source_region_id: Option<u64>,
    boundaries: RoleBoundaries,
    config: RegionConfig,
    sparse_spacing_mm: f32,
    solid_spacing_mm: f32,
    sparse_anchor: AnchorParams,
    sparse_paths: Vec<ExtrusionPath3D>,
    solid_paths: Vec<ExtrusionPath3D>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum WallGroupKey {
    /// Regions borrowing another region's walls, keyed by the wall source id
    /// AND the borrower's ordered variant chain — two variants sharing one
    /// wall source but carrying different chains are distinct sources and
    /// must never be grouped into one union join (AC-R7). The chain is
    /// compared exactly (never sorted or normalized); an empty chain is a
    /// real value.
    Shared(u64, Vec<(String, PaintValue)>),
    Owned(usize),
}

#[derive(Debug, Clone, Copy)]
struct SourceSegment {
    owner: usize,
    start: Point2,
    end: Point2,
    length: f64,
}

#[derive(Debug, Clone, Copy)]
struct BoundarySegment {
    start: Point2,
    end: Point2,
}

#[derive(Debug, Clone, Default)]
struct BucketPaths {
    sparse: Vec<ExtrusionPath3D>,
    solid: Vec<ExtrusionPath3D>,
}

/// Runs non-ironing infill orchestration and emits paths into region buckets.
pub fn orchestrate_infill(
    prior_infill: &[InfillRegion],
    regions: &[PerimeterRegionView],
    infill_overlap: f32,
    default_line_width: f32,
    output: &mut InfillOutputBuilder,
) -> Result<(), String> {
    let mut records = Vec::with_capacity(prior_infill.len());
    let mut buckets = vec![BucketPaths::default(); prior_infill.len()];

    for (prior_index, region) in prior_infill.iter().enumerate() {
        // Full source identity `(object_id, region_id, ordered variant_chain)`:
        // a pair-only match would join a paint-minted variant onto the
        // perimeter view of a chain sibling. The chain is compared exactly,
        // never sorted or normalized; an empty chain is a real value.
        let Some(view) = regions.iter().find(|view| {
            view.object_id() == &region.object_id
                && view.region_id() == &region.region_id
                && view.variant_chain() == region.variant_chain.as_slice()
        }) else {
            buckets[prior_index].sparse = region.sparse_infill.clone();
            buckets[prior_index].solid = region.solid_infill.clone();
            continue;
        };

        let line_width = config_float(view.config(), "line_width")
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(default_line_width);
        // Packet 06 (AC-3): `sparse_infill_density` and `layer_height` are
        // declared in infill-linker.toml, so a bound view always holds them;
        // a missing or mistyped value is a fatal config defect, not a
        // fallback case. `sparse_infill_density` is the canonical percent
        // key (20 = 20%), resolved against base 100 and divided back to the
        // density fraction. The sanitizing filter stays for degenerate-but-
        // legal values (a 0.0 density must not reach the `sparse_spacing_mm`
        // division).
        let density = view
            .config()
            .map(|config| config.require_abs_value("sparse_infill_density", 100.0))
            .transpose()
            .map_err(|error| error.to_string())?
            .map(|percent| percent / 100.0)
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(0.2) as f32;
        let layer_height = view
            .config()
            .map(|config| config.require_float("layer_height"))
            .transpose()
            .map_err(|error| error.to_string())?
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(0.2) as f32;
        // Packet-approved deviation: flow.rs treats negative spacing as the canonical
        // throw analog (`FlowErrorNegativeSpacing`); the linker resolves the percent
        // base from user config, must not fail a slice on a non-physical width, and the formula port is exact.
        let anchor_base_mm = line_width_to_spacing(line_width, layer_height).unwrap_or(line_width);
        let mut sparse_anchor = AnchorParams::from_config(view.config(), anchor_base_mm)
            .map_err(|error| error.to_string())?;
        // Canonical `connect_infill` skips sparse arcs shorter than
        // `spacing * multiline`, and only when `multiline > 1`; at N = 1 every
        // connection survives, including an arc shorter than `s`. The solid
        // bucket keeps `0.0` and ignores N.
        let fill_multiline = view
            .config()
            .map(|config| config.require_int("fill_multiline"))
            .transpose()
            .map_err(|error| error.to_string())?
            .unwrap_or(1);
        sparse_anchor.multiline_min_arc_mm = if fill_multiline > 1 {
            fill_multiline as f32 * anchor_base_mm
        } else {
            0.0
        };

        records.push(RegionRecord {
            prior_index,
            object_id: region.object_id.clone(),
            region_id: region.region_id,
            variant_chain: region.variant_chain.clone(),
            tool_index: view.tool_index(),
            wall_source_region_id: view.wall_source_region_id().copied(),
            boundaries: RoleBoundaries::from_view(view),
            config: RegionConfig {
                line_width: line_width.to_bits(),
                density: density.to_bits(),
                anchor_length: sparse_anchor.anchor_length_mm.to_bits(),
                anchor_length_max: sparse_anchor.anchor_length_max_mm.to_bits(),
            },
            sparse_spacing_mm: (line_width / density).max(f32::EPSILON),
            // Canonical `Fill::spacing`: flow spacing, not the raw line width.
            // `for_infill_overlap` and `remove_short_polylines` both use it, so
            // raw width would clip the boundary too far in (by 0.05*(width -
            // spacing)) and filter out the outer-only corner scan lines that
            // fill the 45-degree corner triangles.
            solid_spacing_mm: line_width_to_spacing(line_width, layer_height)
                .unwrap_or(line_width)
                .max(f32::EPSILON),
            sparse_anchor,
            sparse_paths: region.sparse_infill.clone(),
            solid_paths: region.solid_infill.clone(),
        });
    }

    process_bucket(&records, PathBucket::Sparse, infill_overlap, &mut buckets);
    process_bucket(&records, PathBucket::Solid, infill_overlap, &mut buckets);

    for (index, region) in prior_infill.iter().enumerate() {
        output.begin_region(&region.object_id, region.region_id, &region.variant_chain);
        for path in buckets[index].sparse.drain(..) {
            output.push_sparse_path(path)?;
        }
        for path in buckets[index].solid.drain(..) {
            output.push_solid_path(path)?;
        }
        // ADR-0028 full re-emit contract: the narrow internal-solid polygon
        // bucket belongs to this region and must be re-emitted verbatim, even
        // when the region's paths moved to a `majority_owner` (packet 64 D6).
        // Canonical never links or clips concentric-internal loops, and the
        // bucket is the exact area `infill-gap-fill` must exclude.
        if !region.narrow_internal_solid_fill.is_empty() {
            output.push_narrow_internal_solid_fill(region.narrow_internal_solid_fill.clone())?;
        }
    }

    Ok(())
}

fn process_bucket(
    records: &[RegionRecord],
    bucket: PathBucket,
    infill_overlap: f32,
    buckets: &mut [BucketPaths],
) {
    for role in roles_for_bucket(records, bucket) {
        process_bucket_role(records, bucket, &role, infill_overlap, buckets);
    }
}

fn process_bucket_role(
    records: &[RegionRecord],
    bucket: PathBucket,
    role: &ExtrusionRole,
    infill_overlap: f32,
    buckets: &mut [BucketPaths],
) {
    for record in records {
        let locked = selected_paths(record, bucket, role)
            .into_iter()
            .filter(|path| path.order_lock.is_some())
            .cloned()
            .collect::<Vec<_>>();
        append_paths(&mut buckets[record.prior_index], bucket, locked);
    }

    let mut unlocked_records = records.to_vec();
    for record in &mut unlocked_records {
        record.sparse_paths.retain(|path| path.order_lock.is_none());
        record.solid_paths.retain(|path| path.order_lock.is_none());
    }

    // Per-role, per-region: `role`'s own partitioned polygon, never the union
    // of all four (see `RoleBoundaries::for_role`).
    let boundaries = records
        .iter()
        .map(|record| {
            record.boundaries.for_role(role).map(|boundary| {
                let locked = record
                    .sparse_paths
                    .iter()
                    .chain(&record.solid_paths)
                    .filter(|path| path.order_lock.is_some())
                    .cloned()
                    .collect::<Vec<_>>();
                let footprint = swept_footprint_polygons(&locked);
                if footprint.is_empty() {
                    boundary
                } else {
                    slicer_core::polygon_ops::difference_ex(&boundary, &footprint)
                }
            })
        })
        .collect::<Vec<_>>();
    let records = unlocked_records.as_slice();

    let active = (0..records.len())
        .filter(|&index| {
            !selected_paths(&records[index], bucket, role).is_empty() && boundaries[index].is_some()
        })
        .collect::<Vec<_>>();

    for (index, record) in records.iter().enumerate() {
        let selected = selected_paths(record, bucket, role);
        if selected.is_empty() || boundaries[index].is_none() {
            append_paths(
                &mut buckets[record.prior_index],
                bucket,
                selected.into_iter().cloned().collect(),
            );
        }
    }

    let shared_sources = records
        .iter()
        .filter_map(|record| record.wall_source_region_id)
        .collect::<Vec<_>>();
    let groups = wall_groups(records, &active, &shared_sources);

    for group in groups {
        let same_config = group
            .windows(2)
            .all(|pair| records[pair[0]].config == records[pair[1]].config);
        let compatible = group.iter().enumerate().all(|(position, &left)| {
            group[position + 1..].iter().all(|&right| {
                compatible_regions(
                    &records[left],
                    &records[right],
                    bucket,
                    role,
                    wall_group_key(&records[left], &shared_sources)
                        == wall_group_key(&records[right], &shared_sources),
                )
            })
        });

        if group.len() > 1 && same_config && compatible {
            link_union_group(
                records,
                &boundaries,
                &group,
                bucket,
                role,
                infill_overlap,
                buckets,
            );
        } else {
            link_region_group(
                records,
                &boundaries,
                &group,
                bucket,
                role,
                infill_overlap,
                buckets,
            );
        }
    }
}

fn swept_footprint_polygons(paths: &[ExtrusionPath3D]) -> Vec<ExPolygon> {
    const DISK_SEGMENTS: usize = 16;

    let mut pieces = Vec::new();
    for path in paths {
        for pair in path.points.windows(2) {
            let (start, end) = (&pair[0], &pair[1]);
            let dx = end.x - start.x;
            let dy = end.y - start.y;
            let length = (dx * dx + dy * dy).sqrt();
            if length <= f32::EPSILON {
                continue;
            }
            let nx = -dy / length;
            let ny = dx / length;
            let start_half_width = start.width.max(0.0) / 2.0;
            let end_half_width = end.width.max(0.0) / 2.0;
            pieces.push(ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2::from_mm(
                            start.x + nx * start_half_width,
                            start.y + ny * start_half_width,
                        ),
                        Point2::from_mm(end.x + nx * end_half_width, end.y + ny * end_half_width),
                        Point2::from_mm(end.x - nx * end_half_width, end.y - ny * end_half_width),
                        Point2::from_mm(
                            start.x - nx * start_half_width,
                            start.y - ny * start_half_width,
                        ),
                    ],
                },
                holes: Vec::new(),
            });
        }

        for point in &path.points {
            let radius = point.width.max(0.0) / 2.0;
            if radius <= f32::EPSILON {
                continue;
            }
            let points = (0..DISK_SEGMENTS)
                .map(|index| {
                    let angle = std::f32::consts::TAU * index as f32 / DISK_SEGMENTS as f32;
                    Point2::from_mm(
                        point.x + radius * angle.cos(),
                        point.y + radius * angle.sin(),
                    )
                })
                .collect();
            pieces.push(ExPolygon {
                contour: Polygon { points },
                holes: Vec::new(),
            });
        }
    }
    union_ex(&pieces)
}

fn roles_for_bucket(records: &[RegionRecord], bucket: PathBucket) -> Vec<ExtrusionRole> {
    let mut roles = Vec::new();
    for record in records {
        for path in all_paths(record, bucket) {
            if !roles.contains(&path.role) {
                roles.push(path.role.clone());
            }
        }
    }
    roles
}

fn wall_groups(
    records: &[RegionRecord],
    active: &[usize],
    shared_sources: &[u64],
) -> Vec<Vec<usize>> {
    let mut groups: Vec<(WallGroupKey, Vec<usize>)> = Vec::new();
    for &index in active {
        let key = wall_group_key(&records[index], shared_sources);
        // `group.0 == key` borrows both sides; `WallGroupKey` is no longer
        // `Copy` since `Shared` carries the ordered chain.
        match groups.iter().position(|group| group.0 == key) {
            Some(position) => groups[position].1.push(index),
            None => groups.push((key, vec![index])),
        }
    }
    groups.into_iter().map(|(_, members)| members).collect()
}

fn wall_group_key(record: &RegionRecord, shared_sources: &[u64]) -> WallGroupKey {
    match record.wall_source_region_id {
        Some(source) => WallGroupKey::Shared(source, record.variant_chain.clone()),
        None if shared_sources.contains(&record.region_id) => {
            WallGroupKey::Shared(record.region_id, record.variant_chain.clone())
        }
        None => WallGroupKey::Owned(record.prior_index),
    }
}

fn compatible_regions(
    first: &RegionRecord,
    second: &RegionRecord,
    bucket: PathBucket,
    role: &ExtrusionRole,
    same_group: bool,
) -> bool {
    first.object_id == second.object_id
        && first.tool_index == second.tool_index
        // Full-source identity: regions joined into one path must carry the
        // same ordered variant chain. Exact comparison — never sorted or
        // normalized; an empty chain only matches an empty chain (AC-R7).
        && first.variant_chain == second.variant_chain
        && same_group
        && selected_paths(first, bucket, role).iter().all(|left| {
            selected_paths(second, bucket, role)
                .iter()
                .all(|right| paths_compatible(left, right))
        })
}

fn paths_compatible(first: &ExtrusionPath3D, second: &ExtrusionPath3D) -> bool {
    first.role == second.role
        && first.speed_factor.to_bits() == second.speed_factor.to_bits()
        // ADR-0058: per-path authored tool is a chaining-compatibility axis.
        // Paths coloured for different tools must never merge into one path.
        && first.tool_index == second.tool_index
        && endpoint_widths_compatible(first, second)
}

fn endpoint_widths_compatible(first: &ExtrusionPath3D, second: &ExtrusionPath3D) -> bool {
    let Some(first_start) = first.points.first() else {
        return false;
    };
    let Some(first_end) = first.points.last() else {
        return false;
    };
    let Some(second_start) = second.points.first() else {
        return false;
    };
    let Some(second_end) = second.points.last() else {
        return false;
    };
    (first_start.width - second_start.width).abs() <= WIDTH_EPSILON_MM
        && (first_end.width - second_end.width).abs() <= WIDTH_EPSILON_MM
}

/// The resolved boundary for one record, or the empty slice.
///
/// Callers only reach this for records that passed the `is_some()` filter in
/// `process_bucket_role`, so the fallback is unreachable in practice.
fn boundary_for(boundaries: &[Option<Vec<ExPolygon>>], index: usize) -> &[ExPolygon] {
    boundaries[index].as_deref().unwrap_or(&[])
}

fn link_union_group(
    records: &[RegionRecord],
    boundaries: &[Option<Vec<ExPolygon>>],
    group: &[usize],
    bucket: PathBucket,
    role: &ExtrusionRole,
    infill_overlap: f32,
    buckets: &mut [BucketPaths],
) {
    // Cross-region joining (ADR-0025 Amendment 2026-07-01) is an intentional
    // PnP improvement over canonical and is preserved: the union is taken
    // across sibling regions of the wall-sharing group, but only over *this
    // role's* polygon in each of them.
    let source = group
        .iter()
        .flat_map(|&index| boundary_for(boundaries, index).iter().cloned())
        .collect::<Vec<_>>();
    let boundary = union_ex(&source);
    let spacing = spacing(records, group[0], bucket);
    let tagged = group
        .iter()
        .flat_map(|&index| {
            selected_paths(&records[index], bucket, role)
                .into_iter()
                .cloned()
                .map(move |path| (index, path))
        })
        .collect::<Vec<_>>();
    let (linked, source_segments) = link_paths(
        tagged,
        &boundary,
        spacing,
        infill_overlap,
        anchor(records, group[0], bucket),
    );
    for path in linked {
        let owner = majority_owner(&path, &source_segments, records, group);
        append_paths(&mut buckets[records[owner].prior_index], bucket, vec![path]);
    }
}

fn link_region_group(
    records: &[RegionRecord],
    boundaries: &[Option<Vec<ExPolygon>>],
    group: &[usize],
    bucket: PathBucket,
    role: &ExtrusionRole,
    infill_overlap: f32,
    buckets: &mut [BucketPaths],
) {
    for &index in group {
        let spacing_mm = spacing(records, index, bucket);
        let anchor = anchor(records, index, bucket);
        let raw = boundary_for(boundaries, index);
        let boundary = if group.len() == 1 {
            ExPolygonWithOffset::for_infill_overlap(raw, infill_overlap, spacing_mm)
                .polygons_outer()
                .to_vec()
        } else {
            mixed_boundary(boundaries, group, index, infill_overlap, spacing_mm)
        };
        let tagged = selected_paths(&records[index], bucket, role)
            .into_iter()
            .cloned()
            .map(|path| (index, path))
            .collect::<Vec<_>>();
        let (linked, _) = if group.len() == 1 {
            link_paths_against(&tagged, &boundary, raw, spacing_mm, anchor, false)
        } else {
            link_paths_without_offset(&tagged, &boundary, spacing_mm, anchor, false)
        };
        append_paths(&mut buckets[records[index].prior_index], bucket, linked);
    }
}

fn mixed_boundary(
    boundaries: &[Option<Vec<ExPolygon>>],
    group: &[usize],
    index: usize,
    infill_overlap: f32,
    spacing_mm: f32,
) -> Vec<ExPolygon> {
    let offset = ExPolygonWithOffset::for_infill_overlap(
        boundary_for(boundaries, index),
        infill_overlap,
        spacing_mm,
    );
    let shared = shared_segments(boundary_for(boundaries, index), group, index, boundaries);
    if shared.is_empty() {
        return offset.polygons_outer().to_vec();
    }
    offset
        .polygons_outer()
        .iter()
        .map(|polygon| replace_shared_arcs(polygon, &shared))
        .collect()
}

fn shared_segments(
    source: &[ExPolygon],
    group: &[usize],
    source_index: usize,
    boundaries: &[Option<Vec<ExPolygon>>],
) -> Vec<BoundarySegment> {
    let peers = group
        .iter()
        .filter(|&&index| index != source_index)
        .flat_map(|&index| boundary_segments(boundary_for(boundaries, index)))
        .collect::<Vec<_>>();
    boundary_segments(source)
        .into_iter()
        .filter(|candidate| peers.iter().any(|peer| segments_share_arc(candidate, peer)))
        .collect()
}

fn replace_shared_arcs(polygon: &ExPolygon, shared: &[BoundarySegment]) -> ExPolygon {
    ExPolygon {
        contour: replace_ring(&polygon.contour, shared),
        holes: polygon
            .holes
            .iter()
            .map(|hole| replace_ring(hole, shared))
            .collect(),
    }
}

fn replace_ring(ring: &Polygon, shared: &[BoundarySegment]) -> Polygon {
    if ring.points.is_empty() {
        return ring.clone();
    }
    let mut points = Vec::new();
    for index in 0..ring.points.len() {
        let offset_start = ring.points[index];
        let offset_end = ring.points[(index + 1) % ring.points.len()];
        let edge = BoundarySegment {
            start: offset_start,
            end: offset_end,
        };
        let (start, end) = shared
            .iter()
            .find_map(|candidate| matching_shared_edge(&edge, candidate))
            .map_or((offset_start, offset_end), |candidate| {
                (candidate.start, candidate.end)
            });
        if points.last().copied() != Some(start) {
            points.push(start);
        }
        if points.last().copied() != Some(end) {
            points.push(end);
        }
    }
    Polygon { points }
}

fn matching_shared_edge(
    offset: &BoundarySegment,
    shared: &BoundarySegment,
) -> Option<BoundarySegment> {
    let offset_dx = offset.end.x - offset.start.x;
    let offset_dy = offset.end.y - offset.start.y;
    let shared_dx = shared.end.x - shared.start.x;
    let shared_dy = shared.end.y - shared.start.y;
    let offset_len = ((offset_dx as f64).hypot(offset_dy as f64)).max(1.0);
    let shared_len = ((shared_dx as f64).hypot(shared_dy as f64)).max(1.0);
    let parallel = ((offset_dx as f64 * shared_dy as f64) - (offset_dy as f64 * shared_dx as f64))
        .abs()
        <= offset_len * shared_len * 0.000001;
    if !parallel {
        return None;
    }
    let midpoint = Point2 {
        x: (offset.start.x + offset.end.x) / 2,
        y: (offset.start.y + offset.end.y) / 2,
    };
    let distance = point_segment_distance_squared(midpoint, shared);
    let tolerance = (shared_len * 0.25).max(1.0);
    if distance > tolerance * tolerance {
        return None;
    }
    let same_direction =
        (offset_dx as i128) * (shared_dx as i128) + (offset_dy as i128) * (shared_dy as i128) >= 0;
    Some(if same_direction {
        *shared
    } else {
        BoundarySegment {
            start: shared.end,
            end: shared.start,
        }
    })
}

fn boundary_segments(boundary: &[ExPolygon]) -> Vec<BoundarySegment> {
    boundary
        .iter()
        .flat_map(|expolygon| std::iter::once(&expolygon.contour).chain(expolygon.holes.iter()))
        .flat_map(|ring| {
            (0..ring.points.len()).map(move |index| BoundarySegment {
                start: ring.points[index],
                end: ring.points[(index + 1) % ring.points.len()],
            })
        })
        .filter(|segment| segment.start != segment.end)
        .collect()
}

fn segments_share_arc(first: &BoundarySegment, second: &BoundarySegment) -> bool {
    let first_dx = first.end.x - first.start.x;
    let first_dy = first.end.y - first.start.y;
    let second_dx = second.end.x - second.start.x;
    let second_dy = second.end.y - second.start.y;
    let first_len = ((first_dx as f64).hypot(first_dy as f64)).max(1.0);
    let second_len = ((second_dx as f64).hypot(second_dy as f64)).max(1.0);
    let cross = ((first_dx as f64 * second_dy as f64) - (first_dy as f64 * second_dx as f64)).abs();
    if cross > first_len * second_len * 0.000001 {
        return false;
    }
    point_segment_distance_squared(first.start, second) < 1.0
        || point_segment_distance_squared(first.end, second) < 1.0
        || point_segment_distance_squared(second.start, first) < 1.0
        || point_segment_distance_squared(second.end, first) < 1.0
}

fn point_segment_distance_squared(point: Point2, segment: &BoundarySegment) -> f64 {
    let dx = (segment.end.x - segment.start.x) as f64;
    let dy = (segment.end.y - segment.start.y) as f64;
    let length_squared = dx * dx + dy * dy;
    let parameter = if length_squared == 0.0 {
        0.0
    } else {
        (((point.x - segment.start.x) as f64 * dx + (point.y - segment.start.y) as f64 * dy)
            / length_squared)
            .clamp(0.0, 1.0)
    };
    let projected_x = segment.start.x as f64 + parameter * dx;
    let projected_y = segment.start.y as f64 + parameter * dy;
    (point.x as f64 - projected_x).powi(2) + (point.y as f64 - projected_y).powi(2)
}

fn link_paths(
    tagged: Vec<(usize, ExtrusionPath3D)>,
    boundary: &[ExPolygon],
    spacing_mm: f32,
    infill_overlap: f32,
    anchor: AnchorParams,
) -> (Vec<ExtrusionPath3D>, Vec<SourceSegment>) {
    let offset = ExPolygonWithOffset::for_infill_overlap(boundary, infill_overlap, spacing_mm);
    link_paths_against(
        &tagged,
        offset.polygons_outer(),
        boundary,
        spacing_mm,
        anchor,
        true,
    )
}

/// Clips and links `tagged` against the overlap-offset `boundary`, falling
/// back to the raw (un-offset) boundary when the offset collapses under a
/// degenerate ribbon the emitter produced.
///
/// L45 benchy production case: `bridge_areas[8]` is a 0.0175 mm-wide ribbon
/// (two near-coincident rails ~175 units apart) while the overlap inset is
/// -0.0225 mm — wider than the ribbon — so the offset boundary vanishes and
/// the 9.45 mm scan it contains clips away to nothing. The ribbon is still
/// the emitter's legal fill domain (the scan kept its full length against
/// the raw ring), so clipping against the raw boundary recovers it.
/// Canonical never faces this choice: its emit-time scan and link-time
/// boundary are the same `ExPolygonWithOffset` object
/// (`FillRectilinear::fill_surface_by_lines`), so a collapsed offset is a
/// no-fill verdict shared by both stages; PnP's split emit/link stages must
/// re-admit the scan the emitter already produced.
fn link_paths_against(
    tagged: &[(usize, ExtrusionPath3D)],
    boundary: &[ExPolygon],
    raw_boundary: &[ExPolygon],
    spacing_mm: f32,
    anchor: AnchorParams,
    collect_source_segments: bool,
) -> (Vec<ExtrusionPath3D>, Vec<SourceSegment>) {
    let (linked, source_segments) = link_paths_without_offset(
        tagged,
        boundary,
        spacing_mm,
        anchor,
        collect_source_segments,
    );
    if !linked.is_empty() {
        return (linked, source_segments);
    }
    link_paths_without_offset(
        tagged,
        raw_boundary,
        spacing_mm,
        anchor,
        collect_source_segments,
    )
}

fn link_paths_without_offset(
    tagged: &[(usize, ExtrusionPath3D)],
    boundary: &[ExPolygon],
    spacing_mm: f32,
    anchor: AnchorParams,
    collect_source_segments: bool,
) -> (Vec<ExtrusionPath3D>, Vec<SourceSegment>) {
    let mut clipped = Vec::new();
    let mut source_segments = Vec::new();
    // Batched clip (wayfinder ticket 65 + 183): one engine + one execute per
    // invocation replaces the per-path engine round trip, with native
    // open-subject source_id tagging eliminating post-hoc re-attribution.
    let mut subject_meta: Vec<(usize, &ExtrusionPath3D)> = Vec::with_capacity(tagged.len());
    let mut polylines: Vec<Vec<Point2>> = Vec::with_capacity(tagged.len());
    for (owner, path) in tagged {
        if path.points.len() < 2 {
            continue;
        }
        let polyline = path
            .points
            .iter()
            .map(|point| Point2::from_mm(point.x, point.y))
            .collect::<Vec<_>>();
        subject_meta.push((*owner, path));
        polylines.push(polyline);
    }
    if !polylines.is_empty() {
        let batched = PreparedPolylineClip::new(boundary).clip_batched(&polylines);
        for (subject, &(owner, path)) in subject_meta.iter().enumerate() {
            let uniform_template = uniform_point_metadata(&path.points);
            for points in remove_short_polylines(&batched[subject], spacing_mm) {
                if collect_source_segments {
                    source_segments.extend(points.windows(2).filter_map(|segment| {
                        let length = ((segment[1].x - segment[0].x) as f64)
                            .hypot((segment[1].y - segment[0].y) as f64);
                        (length > 0.0).then_some(SourceSegment {
                            owner,
                            start: segment[0],
                            end: segment[1],
                            length,
                        })
                    }));
                }
                let mut clipped_path = path.clone();
                clipped_path.points = if let Some(template) = uniform_template {
                    points
                        .into_iter()
                        .map(|point| {
                            let (x, y) = point.to_mm();
                            Point3WithWidth { x, y, ..template }
                        })
                        .collect()
                } else {
                    points
                        .into_iter()
                        .map(|point| point_with_metadata(path, point))
                        .collect()
                };
                clipped.push(clipped_path);
            }
        }
    }
    (
        chain_or_connect_infill(
            clipped,
            &crate::graph::BoundaryInfillGraph::new(boundary),
            anchor,
        ),
        source_segments,
    )
}

fn majority_owner(
    path: &ExtrusionPath3D,
    source_segments: &[SourceSegment],
    records: &[RegionRecord],
    group: &[usize],
) -> usize {
    let mut lengths = group
        .iter()
        .map(|&index| (index, 0.0_f64))
        .collect::<Vec<_>>();
    for edge in path.points.windows(2) {
        let start = Point2::from_mm(edge[0].x, edge[0].y);
        let end = Point2::from_mm(edge[1].x, edge[1].y);
        let length = ((end.x - start.x) as f64).hypot((end.y - start.y) as f64);
        if length == 0.0 {
            continue;
        }
        if let Some(source) = source_segments.iter().find(|source| {
            (source.start == start && source.end == end)
                || (source.start == end && source.end == start)
        }) {
            if let Some((_, total)) = lengths.iter_mut().find(|(index, _)| *index == source.owner) {
                *total += source.length.min(length);
            }
        }
    }
    lengths.sort_by(|(left_index, left_length), (right_index, right_length)| {
        right_length
            .total_cmp(left_length)
            .then_with(|| {
                records[*left_index]
                    .region_id
                    .cmp(&records[*right_index].region_id)
            })
            .then_with(|| left_index.cmp(right_index))
    });
    lengths[0].0
}

/// Returns `Some(template)` when every point in `points` shares identical
/// non-`(x, y)` metadata (compared bitwise on floats so `-0.0`/`+0.0` or NaN
/// are never conflated), allowing `O(1)` metadata attachment instead of a
/// per-point nearest-vertex scan. Empty slices return `Some(default)` matching
/// `point_with_metadata`'s `.unwrap_or_default()`.
fn uniform_point_metadata(points: &[Point3WithWidth]) -> Option<Point3WithWidth> {
    let Some(&first) = points.first() else {
        return Some(Point3WithWidth::default());
    };
    let Point3WithWidth {
        x: _,
        y: _,
        z: z0,
        width: w0,
        flow_factor: ff0,
        overhang_quartile: oq0,
        dist_to_top_mm: dt0,
        overhang_distance_mm: od0,
    } = first;
    let uniform = points[1..].iter().all(|pt| {
        let Point3WithWidth {
            x: _,
            y: _,
            z,
            width,
            flow_factor,
            overhang_quartile,
            dist_to_top_mm,
            overhang_distance_mm,
        } = *pt;
        z.to_bits() == z0.to_bits()
            && width.to_bits() == w0.to_bits()
            && flow_factor.to_bits() == ff0.to_bits()
            && overhang_quartile == oq0
            && dist_to_top_mm.to_bits() == dt0.to_bits()
            && overhang_distance_mm.map(f32::to_bits) == od0.map(f32::to_bits)
    });
    uniform.then_some(first)
}

fn point_with_metadata(path: &ExtrusionPath3D, point: Point2) -> Point3WithWidth {
    let (x, y) = point.to_mm();
    let source = path
        .points
        .iter()
        .min_by_key(|candidate| {
            let candidate_point = Point2::from_mm(candidate.x, candidate.y);
            let dx = candidate_point.x - point.x;
            let dy = candidate_point.y - point.y;
            dx.saturating_mul(dx) + dy.saturating_mul(dy)
        })
        .cloned()
        .unwrap_or_default();
    Point3WithWidth { x, y, ..source }
}

fn append_paths(bucket: &mut BucketPaths, kind: PathBucket, paths_to_append: Vec<ExtrusionPath3D>) {
    match kind {
        PathBucket::Sparse => bucket.sparse.extend(paths_to_append),
        PathBucket::Solid => bucket.solid.extend(paths_to_append),
    }
}

fn all_paths(record: &RegionRecord, bucket: PathBucket) -> &[ExtrusionPath3D] {
    match bucket {
        PathBucket::Sparse => &record.sparse_paths,
        PathBucket::Solid => &record.solid_paths,
    }
}

fn selected_paths<'a>(
    record: &'a RegionRecord,
    bucket: PathBucket,
    role: &ExtrusionRole,
) -> Vec<&'a ExtrusionPath3D> {
    all_paths(record, bucket)
        .iter()
        .filter(|path| &path.role == role)
        .collect()
}

fn spacing(records: &[RegionRecord], index: usize, bucket: PathBucket) -> f32 {
    match bucket {
        PathBucket::Sparse => records[index].sparse_spacing_mm,
        PathBucket::Solid => records[index].solid_spacing_mm,
    }
}

fn anchor(records: &[RegionRecord], index: usize, bucket: PathBucket) -> AnchorParams {
    match bucket {
        PathBucket::Sparse => records[index].sparse_anchor,
        PathBucket::Solid => AnchorParams::solid(),
    }
}

fn config_float(config: Option<&slicer_ir::ConfigView>, key: &str) -> Option<f32> {
    config.and_then(|config| match config.get(key) {
        Some(ConfigValue::Float(value)) => Some(*value as f32),
        Some(ConfigValue::Int(value)) => Some(*value as f32),
        _ => None,
    })
}

#[cfg(test)]
mod metadata_tests {
    use super::*;

    fn pt(
        x: f32,
        y: f32,
        width: f32,
        flow_factor: f32,
        overhang_quartile: Option<u8>,
    ) -> Point3WithWidth {
        Point3WithWidth {
            x,
            y,
            z: 0.4,
            width,
            flow_factor,
            overhang_quartile,
            ..Default::default()
        }
    }

    #[test]
    fn uniform_metadata_fast_path_matches_point_with_metadata() {
        let path = ExtrusionPath3D {
            points: vec![
                pt(0.0, 0.0, 0.42, 1.0, Some(1)),
                pt(5.0, 0.0, 0.42, 1.0, Some(1)),
                pt(10.0, 0.0, 0.42, 1.0, Some(1)),
            ],
            role: ExtrusionRole::SparseInfill,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };
        let template =
            uniform_point_metadata(&path.points).expect("uniform points must take O(1) path");
        for query in [
            Point2::from_mm(0.5, 0.0),
            Point2::from_mm(4.9, 0.0),
            Point2::from_mm(9.5, 0.0),
        ] {
            let (x, y) = query.to_mm();
            let fast = Point3WithWidth { x, y, ..template };
            let exact = point_with_metadata(&path, query);
            assert_eq!(fast, exact);
        }
    }

    #[test]
    fn non_uniform_metadata_falls_back_to_exact_nearest_point() {
        // Varying width, flow_factor, and overhang_quartile along one path MUST
        // reject the uniform fast path and preserve per-point nearest metadata.
        let boundary = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(0.0, 0.0),
                    Point2::from_mm(20.0, 0.0),
                    Point2::from_mm(20.0, 10.0),
                    Point2::from_mm(0.0, 10.0),
                ],
            },
            holes: Vec::new(),
        }];
        let varying_path = ExtrusionPath3D {
            points: vec![
                pt(1.0, 5.0, 0.35, 0.9, Some(0)),
                pt(10.0, 5.0, 0.55, 1.15, Some(2)),
                pt(19.0, 5.0, 0.65, 1.25, Some(3)),
            ],
            role: ExtrusionRole::TopSolidInfill,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        };
        assert!(
            uniform_point_metadata(&varying_path.points).is_none(),
            "varying metadata must not take uniform fast path"
        );

        // Also test each individual metadata axis independently.
        assert!(uniform_point_metadata(&[
            pt(0.0, 0.0, 0.4, 1.0, None),
            pt(1.0, 0.0, 0.45, 1.0, None),
        ])
        .is_none());
        assert!(uniform_point_metadata(&[
            pt(0.0, 0.0, 0.4, 1.0, None),
            pt(1.0, 0.0, 0.4, 1.05, None),
        ])
        .is_none());
        assert!(uniform_point_metadata(&[
            pt(0.0, 0.0, 0.4, 1.0, Some(1)),
            pt(1.0, 0.0, 0.4, 1.0, Some(2)),
        ])
        .is_none());

        // End-to-end through `link_paths_without_offset`: clipped points must match
        // exact nearest-point metadata from the varying source path.
        let (linked, segs) = link_paths_without_offset(
            &[(0, varying_path.clone())],
            &boundary,
            0.4,
            AnchorParams {
                anchor_length_mm: 0.0,
                anchor_length_max_mm: 0.0,
                multiline_min_arc_mm: 0.0,
            },
            false,
        );
        assert!(
            segs.is_empty(),
            "collect_source_segments=false must skip building source_segments"
        );
        assert_eq!(linked.len(), 1);
        assert_eq!(linked[0].points.len(), 3);
        for p in &linked[0].points {
            let expected = point_with_metadata(&varying_path, Point2::from_mm(p.x, p.y));
            assert_eq!(p.width, expected.width);
            assert_eq!(p.flow_factor, expected.flow_factor);
            assert_eq!(p.overhang_quartile, expected.overhang_quartile);
        }
    }
}
