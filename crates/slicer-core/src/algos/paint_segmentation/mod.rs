// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/MultiMaterialSegmentation.cpp
// (merge_segmented_layers) and src/libslic3r/PrintObjectSlice.cpp
// (apply_mm_segmentation, apply_fuzzy_skin_segmentation).
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
/// Paint-segmentation algorithm modules (ported from OrcaSlicer).
///
/// Coordinate constants divided by 100 (OrcaSlicer: 1 nm, Pinch 'n Print: 100 nm).
/// Spatial cell index for 2D line segments.
pub mod colorize;
/// Phase 7 — variant-chain composition: compose per-semantic outputs into disjoint chains per layer.
pub mod compose_variants;
/// Spatial grid for fast line-segment lookup and intersection queries.
pub mod edge_grid;
/// Phase 4f — walk the pruned graph and emit colored segments.
pub mod extract_segments;
/// Step 10 / AC-13 / D14 — slice modifier volumes and route to BASE segment_annotations.
pub mod modifier_volumes;
/// Painted line with semantic value and spatial cell membership.
pub mod painted_line;
/// Collects painted lines by intersecting painted triangles with the layer
/// Z plane and projecting them onto the layer's contour edges.
pub mod painted_line_collection;
/// Phase 1 preprocess — extracts per-layer paint data from mesh objects.
pub mod preprocess;
/// Stamps seam-paint annotations onto every emitted region.
mod seam_annotations;
/// Phase 6 — top/bottom surface propagation across layers.
pub mod top_bottom;
/// Z-plane intersection for triangles.
pub mod triangle_intersect;
/// Voronoi graph construction for MMU segmentation (boostvoronoi wrapper, H561 typed vertices).
pub mod voronoi_graph;
/// Phase 4d/4e — prune redundant arcs and dangling nodes from the MMU graph.
pub mod voronoi_prune;
/// Phase 5 — width limiting and interlocking kernel (`cut_segmented_layers`).
pub mod width_limit;

// ---------------------------------------------------------------------------
// Step 9 — execute_paint_segmentation driver (AC-12)
// ---------------------------------------------------------------------------

use std::sync::Arc;

/// Canonical `EPSILON` (`libslic3r.h`), in millimetres. `scaled<float>(k * EPSILON)`
/// in the C++ is `k * ORCA_EPSILON_MM` mm here; `SCALED_EPSILON` is
/// `ORCA_EPSILON_MM` (1 PnP unit).
const ORCA_EPSILON_MM: f64 = 1e-4;

/// Canonical unprintable-remainder filter for the region left after painted
/// regions are subtracted from it (#7109).
///
/// `apply_mm_segmentation` and `apply_fuzzy_skin_segmentation`
/// (`PrintObjectSlice.cpp`) both trim a parent region by the painted
/// segmentation and then run
/// `opening(union_ex(remaining), scaled(5 * EPSILON), scaled(5 * EPSILON))`.
/// The segmentation output does not match the region outline exactly (it is
/// built from independently preprocessed and offset input), so the subtraction
/// leaves sub-resolution needles along shared boundaries. Opening by 0.0005 mm
/// removes every feature narrower than 0.001 mm (10 PnP units) and leaves
/// printable geometry in place. Canonical's default `jtMiter` / miter limit 3
/// is [`crate::polygon_ops::OffsetJoinType::Miter`] here.
fn filter_unprintable_base_remainder(
    polygons: &[slicer_ir::ExPolygon],
) -> Vec<slicer_ir::ExPolygon> {
    if polygons.is_empty() {
        return Vec::new();
    }
    crate::polygon_ops::opening(
        &crate::polygon_ops::union_ex(polygons),
        5.0 * ORCA_EPSILON_MM,
        crate::polygon_ops::OffsetJoinType::Miter,
    )
}

/// Canonical dimple removal after a top/bottom paint projection is appended to
/// an existing side-segmented colour region (#7235).
///
/// `merge_segmented_layers` (`MultiMaterialSegmentation.cpp`) runs
/// `offset2_ex(union_ex(merged), SCALED_EPSILON, -SCALED_EPSILON)` only when
/// that colour's side segmentation was non-empty before the append; canonical
/// `closing_ex(d)` is exactly `offset2_ex(+d, -d)`.
fn remove_top_bottom_merge_dimples(polygons: &[slicer_ir::ExPolygon]) -> Vec<slicer_ir::ExPolygon> {
    crate::polygon_ops::closing_ex(
        &crate::polygon_ops::union_ex(polygons),
        ORCA_EPSILON_MM,
        crate::polygon_ops::OffsetJoinType::Miter,
    )
}

// Canonical's third guard, `closing_ex(.., scaled(10 * EPSILON))` on a region
// whose `ByRegion::needs_merge` is set (`apply_mm_segmentation` /
// `apply_fuzzy_skin_segmentation`), has no PnP call site: it fires only when two
// parent LayerRegions write into the same PrintRegion id. A painted PnP region's
// id is minted per parent (`try_paint_variant_region_id`) and
// `register_paint_variant_region_id` rejects cross-chain collisions, so no
// region is ever assembled from two parents.

/// Errors from `execute_paint_segmentation`.
#[derive(Debug)]
pub enum PaintSegmentationError {
    /// boostvoronoi / MMU graph error during Voronoi propagation.
    Voronoi(voronoi_graph::MmuGraphError),
    /// An unexpected empty input was detected after the short-circuit checks passed.
    EmptyInputUnexpected(String),
    /// Catch-all for other errors.
    Other(String),
    /// A Phase 5 config parameter had an out-of-range value (e.g. negative).
    InvalidPhase5Config {
        /// The config key that was invalid (e.g. `"mmu_segmented_region_max_width"`).
        key: String,
        /// The rejected value.
        value: i64,
    },
    /// The configured extrusion width is too small for the layer height —
    /// the flow formula produced a non-positive spacing (the non-positive flow spacing slice-fatal contract). Slice-fatal,
    /// mirroring canonical `MultiMaterialSegmentation.cpp`'s uncaught
    /// `FlowErrorNegativeSpacing` throw from `layer_color_stat`.
    NegativeSpacing(crate::flow::NegativeSpacingError),
    /// A painted variant id would leave the non-modifier namespace. Minting it
    /// would alias the chain onto a modifier or reserved id, so the
    /// segmentation is rejected instead of panicking.
    PaintVariantRegionIdOutOfRange {
        /// Object whose painted chain was minted.
        object_id: String,
        /// Base region id the chain was minted from.
        base_region_id: u64,
        /// Chain whose synthesized id does not fit.
        variant_chain: Vec<(String, slicer_ir::PaintValue)>,
    },
    /// Two distinct painted variant chains mapped to the same synthesized
    /// region id. Continuing would collapse their perimeter and dispatch
    /// identities, so the segmentation is rejected instead.
    PaintVariantRegionIdCollision {
        /// Object whose painted chains collided.
        object_id: String,
        /// Synthesized id shared by the chains.
        region_id: u64,
        /// First chain registered for the id.
        first_chain: Vec<(String, slicer_ir::PaintValue)>,
        /// Distinct chain that attempted to reuse the id.
        second_chain: Vec<(String, slicer_ir::PaintValue)>,
    },
}

impl std::fmt::Display for PaintSegmentationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Voronoi(e) => write!(f, "voronoi error: {e}"),
            Self::EmptyInputUnexpected(s) => write!(f, "unexpected empty input: {s}"),
            Self::Other(s) => write!(f, "paint segmentation v2 error: {s}"),
            Self::InvalidPhase5Config { key, value } => {
                write!(f, "invalid Phase 5 config: {key} = {value}")
            }
            Self::NegativeSpacing(e) => write!(f, "{e}"),
            Self::PaintVariantRegionIdOutOfRange {
                object_id,
                base_region_id,
                variant_chain,
            } => write!(
                f,
                "painted variant region id for object '{object_id}' base region \
                 {base_region_id} chain {variant_chain:?} exceeds the non-modifier namespace"
            ),
            Self::PaintVariantRegionIdCollision {
                object_id,
                region_id,
                first_chain,
                second_chain,
            } => write!(
                f,
                "painted variant region id collision for object '{object_id}' at id {region_id}: \
                 {first_chain:?} conflicts with {second_chain:?}"
            ),
        }
    }
}

impl std::error::Error for PaintSegmentationError {}

impl From<voronoi_graph::MmuGraphError> for PaintSegmentationError {
    fn from(e: voronoi_graph::MmuGraphError) -> Self {
        Self::Voronoi(e)
    }
}

/// Multiplier used to stride synthesized painted-chain `region_id`s above any
/// base region_id observed in production. Base region_ids are typically 0..a
/// few-hundred; striding by 1_000_000 keeps all painted-chain synthesized ids
/// well above that floor while leaving room for the per-variant hash.
///
/// Wired into `paint_variant_region_id`. See Fix 1 in
/// `docs/spec_packets/_OLD/95_paint-segmentation-orca-port.md`
/// (Step 19 dispatch wiring).
pub const PAINT_VARIANT_REGION_ID_STRIDE: u64 = 1_000_000;

/// Default nozzle diameter used when a width config carries the auto sentinel.
const DEFAULT_NOZZLE_DIAMETER_MM: f32 = 0.4;

/// Deterministic content hash of a single `(semantic, value)` chain
/// entry, used to synthesize a deterministic `region_id` per painted variant chain in
/// `execute_paint_segmentation`.
///
/// The scheme is deliberately simple and stable (no `DefaultHasher` — its seed
/// is per-process random). For `Material/ToolIndex(N)` it returns `N + 1` so
/// the four-color cube fixture lands on tidy 1..=4 hashes (multiplied by the
/// stride to keep them comfortably above base-region floor). For other
/// variants it XOR-folds the semantic-name bytes with a value-discriminant
/// prime and the value payload bits. `paint_variant_region_id` bounds the
/// result to the stride payload so painted ids cannot enter the modifier
/// namespace.
fn paint_variant_hash(chain_key: &[(String, slicer_ir::PaintValue)]) -> u64 {
    // BASE chain (no variants) hashes to 0 by definition.
    if chain_key.is_empty() {
        return 0;
    }

    // Per Option B′: cube_4color paints exactly one `Material/ToolIndex` entry
    // per chain. Fast-path the common case so it's trivially auditable: the
    // synthesized region_id is `base * STRIDE + (N + 1)` where N is the tool
    // index. Other variants fall through to the deterministic XOR-fold.
    if chain_key.len() == 1 {
        let (sem_name, value) = &chain_key[0];
        if sem_name == "material" {
            if let slicer_ir::PaintValue::ToolIndex(n) = value {
                return (*n as u64) + 1;
            }
        }
    }

    // Deterministic XOR-fold for arbitrary chains. Primes per discriminant
    // keep distinct value variants from collapsing onto each other.
    let mut h: u64 = 0xCBF2_9CE4_8422_2325; // FNV-64 offset basis
    for (sem_name, value) in chain_key {
        for chunk in sem_name.as_bytes().chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            h ^= u64::from_le_bytes(buf);
            h = h.wrapping_mul(0x100_0000_01B3); // FNV-64 prime
        }
        let (disc_prime, payload): (u64, u64) = match value {
            slicer_ir::PaintValue::Flag(b) => (0x9E37_79B9_7F4A_7C15, *b as u64),
            slicer_ir::PaintValue::Scalar(f) => (0xBF58_476D_1CE4_E5B9, (*f).to_bits() as u64),
            slicer_ir::PaintValue::ToolIndex(n) => (0x94D0_49BB_1331_11EB, *n as u64),
            slicer_ir::PaintValue::Custom(s) => {
                let mut fold: u64 = 0;
                for chunk in s.as_bytes().chunks(8) {
                    let mut buf = [0u8; 8];
                    buf[..chunk.len()].copy_from_slice(chunk);
                    fold ^= u64::from_le_bytes(buf);
                    fold = fold.wrapping_mul(0x100_0000_01B3);
                }
                (0x0A0B_0C0D_0E0F_0101, fold)
            }
        };
        h = h
            .wrapping_add(disc_prime)
            .wrapping_mul(0x9E37_79B9_7F4A_7C15);
        h ^= payload;
    }
    // Ensure non-zero (0 is reserved for BASE).
    if h == 0 {
        1
    } else {
        h
    }
}

/// Compute the synthesized `region_id` for a painted variant chain rooted at
/// `base_region_id`. For the BASE chain (`chain_key.is_empty()`) returns
/// `base_region_id` unchanged so D14 modifier-volume annotation routing and
/// downstream consumers that key off the source region's id keep working.
pub fn paint_variant_region_id(
    base_region_id: u64,
    chain_key: &[(String, slicer_ir::PaintValue)],
) -> u64 {
    try_paint_variant_region_id(base_region_id, chain_key)
        .expect("painted variant region id exceeds the non-modifier namespace")
}

/// The synthesized painted id would leave the non-modifier namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PaintedRegionIdOutOfRange {
    /// Base region id the chain was minted from.
    pub base_region_id: u64,
}

impl std::fmt::Display for PaintedRegionIdOutOfRange {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "painted variant region id from base {} exceeds the non-modifier namespace",
            self.base_region_id
        )
    }
}

impl std::error::Error for PaintedRegionIdOutOfRange {}

/// Checked form of [`paint_variant_region_id`].
///
/// Paths that mint from input IR use this form. The panicking wrapper remains
/// for call sites where a preceding guard proves the base fits (the
/// region-mapping modifier guard) and for tests that pin historical values.
pub fn try_paint_variant_region_id(
    base_region_id: u64,
    chain_key: &[(String, slicer_ir::PaintValue)],
) -> Result<u64, PaintedRegionIdOutOfRange> {
    if chain_key.is_empty() {
        return Ok(base_region_id);
    }
    // Keep the historical values for the common material fast path (for
    // example, ToolIndex(1) remains payload 2) while bounding arbitrary hash
    // values below the paint stride. The payload is deliberately finite, so
    // distinct chains *can* share an id: `ToolIndex(0)` and `ToolIndex(999_999)`
    // both yield payload 1. The two callers handle that differently and neither
    // gives hash injectivity. `RegionMapping` keys entries by the full chain, so
    // both chains coexist as distinct `RegionKey`s. `execute_paint_segmentation`
    // is the caller that rejects a same-object collision, through
    // `register_paint_variant_region_id`. Do not restate this as a region-map
    // rejection; `prepass_regionmap_rejection_controls` pins both behaviours.
    let hash = ((paint_variant_hash(chain_key) - 1) % (PAINT_VARIANT_REGION_ID_STRIDE - 1)) + 1;
    base_region_id
        .checked_mul(PAINT_VARIANT_REGION_ID_STRIDE)
        .and_then(|payload| payload.checked_add(hash))
        .filter(|id| *id < (1u64 << 63) && *id != u64::MAX)
        .ok_or(PaintedRegionIdOutOfRange { base_region_id })
}

/// Reject a synthesized painted id that is already owned by another chain for
/// the same object. The bounded hash has a finite payload by design; detecting
/// a collision here is safer than allowing perimeter bucketing to merge two
/// distinct painted regions.
fn register_paint_variant_region_id(
    seen: &mut std::collections::HashMap<(String, u64), Vec<(String, slicer_ir::PaintValue)>>,
    object_id: &str,
    region_id: u64,
    chain: &[(String, slicer_ir::PaintValue)],
) -> Result<(), PaintSegmentationError> {
    let key = (object_id.to_string(), region_id);
    if let Some(first_chain) = seen.get(&key) {
        if first_chain != chain {
            return Err(PaintSegmentationError::PaintVariantRegionIdCollision {
                object_id: object_id.to_string(),
                region_id,
                first_chain: first_chain.clone(),
                second_chain: chain.to_vec(),
            });
        }
        return Ok(());
    }
    seen.insert(key, chain.to_vec());
    Ok(())
}

/// Returns `true` if any object in `mesh` has at least one painted facet, stroke,
/// or a non-empty support-semantic modifier-volume.  Modifier volumes (D14) are
/// paint sources for the BASE-chain `segment_annotations`, so the short-circuit
/// MUST NOT skip them when the mesh has no facet/stroke paint.
/// True for the seam-painting semantics, which must NOT drive region splitting.
///
/// Canonical keeps the two channels strictly apart —
/// `multi_material_segmentation_by_painting` (`MultiMaterialSegmentation.cpp`)
/// partitions regions from `mmu_segmentation_facets` only, while seam paint is
/// consumed by `gather_enforcers_blockers` (`SeamPlacer.cpp`) as a per-candidate
/// Enforced/Blocked score that never partitions anything. PnP's 3MF loader
/// decodes `paint_seam` into `PaintSemantic::Custom("seam_enforcer" /
/// "seam_blocker")`, so without this filter every seam-painted mesh minted a
/// spurious variant region with its own walls and notched the matching geometry
/// out of BASE.
///
/// This predicate governs *region splitting only*. Seam paint still reaches the
/// seam placer through `SlicedRegion.segment_annotations` (consumed by
/// `apply_seam_paint_bias` and by `seam-planner-default`'s
/// `paint_annotation_type`); this function does not touch that path.
fn is_seam_paint_semantic(semantic: &slicer_ir::PaintSemantic) -> bool {
    matches!(
        semantic,
        slicer_ir::PaintSemantic::Custom(name)
            if name == "seam_enforcer" || name == "seam_blocker"
    )
}

/// Support paint (`SupportEnforcer` / `SupportBlocker` brush strokes and facet
/// values) is a support-planner hint, not a region-splitting axis.
///
/// `region_mapping` keeps support semantics out of `aggregated_region_split`
/// (only region-split semantics declared by loaded modules are registered;
/// material/fuzzy_skin), so no `RegionMapIR` entry can exist for a
/// `("support_enforcer" | "support_blocker", _)` variant chain. Minting one
/// therefore cannot resolve configuration and only produces a
/// `MissingModelConfig` fatal under the strict late-bind
/// (`selection.rs::config_for`). The live support signal flows through paint
/// layers (read by the support planner on the WIT side) and through modifier
/// volumes (D14 → `segment_annotations`), never through `variant_chain`.
///
/// This predicate governs *region splitting only* (like `is_seam_paint_semantic`)
/// and must be applied BEFORE the MMU cell decomposition: the AC-12 rebuild is
/// keyed by paint value alone, so a raw support `Flag(true)` cell is
/// indistinguishable from a fuzzy-skin one there. Excluding support lines
/// pre-decomposition keeps the painted support area in its base region.
fn is_support_paint_semantic(semantic: &slicer_ir::PaintSemantic) -> bool {
    matches!(
        semantic,
        slicer_ir::PaintSemantic::SupportEnforcer | slicer_ir::PaintSemantic::SupportBlocker
    )
}

fn mesh_has_any_paint(mesh: &slicer_ir::MeshIR) -> bool {
    for obj in &mesh.objects {
        if let Some(pd) = &obj.paint_data {
            for layer in &pd.layers {
                // Seam paint must not admit a mesh into the MMU cell
                // decomposition. Admitting one was a shipped defect — for
                // `resources/cube_cilindrical_modifier.3mf` the lowest painted
                // seam facet sits at z in (0.4, 0.5], so the kernel ran on every
                // layer and the layers below it were emitted geometry-less.
                // Support paint is excluded from admission for the same reason:
                // it never partitions regions, so admitting a support-only mesh
                // would only risk carving the painted area out of its base
                // region (the D14 modifier-volume branch below still admits a
                // mesh whose support comes from modifier volumes).
                if is_seam_paint_semantic(&layer.semantic)
                    || is_support_paint_semantic(&layer.semantic)
                {
                    continue;
                }
                if layer.facet_values.iter().any(|v| v.is_some()) {
                    return true;
                }
                if layer.strokes.iter().any(|s| {
                    !is_seam_paint_semantic(&s.semantic) && !is_support_paint_semantic(&s.semantic)
                }) {
                    return true;
                }
            }
        }
        // D14: modifier-volume paint sources.
        for mv in &obj.modifier_volumes {
            let is_support_semantic = match mv.kind() {
                slicer_ir::ModifierKind::ParameterModifier => false,
                slicer_ir::ModifierKind::NegativePart => false,
                slicer_ir::ModifierKind::SupportEnforcer => true,
                slicer_ir::ModifierKind::SupportBlocker => true,
            };
            if is_support_semantic && !mv.mesh.vertices.is_empty() && !mv.mesh.indices.is_empty() {
                return true;
            }
        }
    }
    false
}

/// Phase 2–4f pipeline for one layer: build contours, build EdgeGrid, collect
/// painted lines, colorize, build MMU graph, prune, extract segments.
///
/// Returns `Vec<(poly_idx, Option<PaintValue>)>` — one entry per ColoredSegment —
/// ready for conversion to ExPolygons.
///
/// Retained for reference; superseded by the B-4 cell-decomposition path in
/// `execute_paint_segmentation` (which calls `cells_to_expolygons_by_color` directly).
#[cfg(feature = "host-algos")]
#[allow(dead_code)]
fn run_kernel_for_layer(
    layer_slice: &slicer_ir::SliceIR,
    mesh: &slicer_ir::MeshIR,
    num_color_states: usize,
) -> Result<Vec<extract_segments::ColoredSegment>, PaintSegmentationError> {
    use colorize::Contour;
    use triangle_intersect::Line;

    // Build per-region contours from polygons.
    let mut contours: Vec<Contour> = Vec::new();
    for region in &layer_slice.regions {
        for exp in &region.polygons {
            let pts = &exp.contour.points;
            if pts.len() < 2 {
                continue;
            }
            let edges: Vec<Line> = pts
                .windows(2)
                .map(|w| Line {
                    start: w[0],
                    end: w[1],
                })
                .chain(std::iter::once(Line {
                    start: *pts.last().unwrap(),
                    end: pts[0],
                }))
                .collect();
            if !edges.is_empty() {
                contours.push(Contour { edges });
            }
        }
    }

    if contours.is_empty() {
        return Ok(Vec::new());
    }

    // Phase 3 — collect painted lines.
    let painted_lines =
        painted_line_collection::collect_painted_lines(layer_slice, mesh, &contours);
    if painted_lines.is_empty() {
        return Ok(Vec::new());
    }

    // Phase 4a — post-process.
    let filtered = colorize::post_process_painted_lines(&contours, painted_lines);

    // Phase 4b — colorize contours.
    let colored_per_contour = colorize::colorize_contours(&contours, &filtered);

    // Flatten to one Vec<ColoredLine>.
    let colored_lines: Vec<colorize::ColoredLine> =
        colored_per_contour.iter().flatten().cloned().collect();

    if colored_lines.is_empty() {
        return Ok(Vec::new());
    }

    // Phase 4c — build MMU graph.
    let mut graph = voronoi_graph::MMU_Graph::from_colored_lines(&colored_lines)?;

    // Phase 4d/4e — prune.
    // remove_multiple_edges_in_vertices expects &[Vec<ColoredLine>] (colored_per_contour).
    if std::env::var("PNP_PAINTSEG_NOPRUNE").is_err() {
        voronoi_prune::remove_multiple_edges_in_vertices(&mut graph, &colored_per_contour);
        voronoi_prune::remove_nodes_with_one_arc(&mut graph);
    }

    // Phase 4f — extract segments.
    let segments = extract_segments::extract_colored_segments(&graph, num_color_states);

    Ok(segments)
}

/// Convert colored segments for one layer into ExPolygons keyed by paint value.
///
/// Emits exactly ONE `ExPolygon` per walk under the walk's SEED colour.
/// The seed colour is the colour of the BORDER arc that seeded the walk
/// (i.e., `seg.color` of the first `ColoredSegment` in each `poly_idx` group,
/// which is always the seeding Border arc). This faithfully mirrors
/// `MultiMaterialSegmentation.cpp`'s `expolygons_segments[seed_arc.color]` push.
///
/// Walks whose seed BORDER arc has no colour (`None`) are emitted under `None`
/// (unpainted / BASE residual) so the compose stage sees them.
fn segments_to_expolygons_by_color(
    segments: &[extract_segments::ColoredSegment],
) -> std::collections::BTreeMap<Option<slicer_ir::PaintValue>, Vec<slicer_ir::ExPolygon>> {
    use slicer_ir::{ExPolygon, Polygon};
    use std::collections::BTreeMap;

    let mut result: BTreeMap<Option<slicer_ir::PaintValue>, Vec<ExPolygon>> = BTreeMap::new();

    if segments.is_empty() {
        return result;
    }

    // Per-walk point list; seed colour recorded from the FIRST segment of each walk.
    let mut walk_pts: BTreeMap<usize, Vec<slicer_ir::Point2>> = BTreeMap::new();
    let mut walk_seed_color: BTreeMap<usize, Option<slicer_ir::PaintValue>> = BTreeMap::new();
    for seg in segments {
        walk_pts
            .entry(seg.poly_idx)
            .or_default()
            .push(seg.line.start);
        // Seed colour = colour of the FIRST segment of this walk (the seeding Border arc).
        walk_seed_color
            .entry(seg.poly_idx)
            .or_insert_with(|| seg.color.clone());
    }

    // Signed area (shoelace) over an open point ring (first != last assumed).
    // Positive = counter-clockwise in this coordinate system.
    fn signed_area(pts: &[slicer_ir::Point2]) -> f64 {
        let n = pts.len();
        if n < 3 {
            return 0.0;
        }
        let mut a = 0.0_f64;
        for i in 0..n {
            let p = pts[i];
            let q = pts[(i + 1) % n];
            a += (p.x as f64) * (q.y as f64) - (q.x as f64) * (p.y as f64);
        }
        a * 0.5
    }

    // Collapse consecutive near-duplicate and collinear vertices on an OPEN ring.
    //
    // The arc-walk emits a cluster of near-coincident points at each region corner
    // (the corner attachment arc plus tiny medial steps). Left in place these form
    // degenerate zero-length edges that (a) are invalid polygon geometry and (b)
    // make a region's *shared corner vertex* read as an EDGE running along a
    // neighbouring face — a false cross-colour "bleed" under the confinement
    // predicate (`regions_with_edge_on_face`, which only permits a single shared
    // corner). Collapsing the clusters yields the clean face-quadrant whose only
    // contact with a neighbour's face is the permitted single corner vertex.
    fn clean_ring(pts: &[slicer_ir::Point2]) -> Vec<slicer_ir::Point2> {
        // 0.1 mm — below one extrusion width, so this only merges true corner
        // clusters, never a real geometric feature.
        const EPS: i64 = 1000;
        let near = |a: &slicer_ir::Point2, b: &slicer_ir::Point2| -> bool {
            (a.x - b.x).abs() <= EPS && (a.y - b.y).abs() <= EPS
        };
        // 1. Drop consecutive near-duplicates (compare against the last kept point
        //    so a whole tight cluster collapses to its first member).
        let mut out: Vec<slicer_ir::Point2> = Vec::with_capacity(pts.len());
        for &p in pts {
            if !out.last().is_some_and(|q| near(q, &p)) {
                out.push(p);
            }
        }
        while out.len() >= 2 && near(&out[0], out.last().unwrap()) {
            out.pop();
        }
        if out.len() < 3 {
            return out;
        }
        // 2. Drop exactly-collinear midpoints (i128 cross == 0). A point is removed
        //    iff it is collinear with its two original neighbours, which correctly
        //    strips an entire straight run down to its endpoints.
        let m = out.len();
        let mut simp: Vec<slicer_ir::Point2> = Vec::with_capacity(m);
        for i in 0..m {
            let a = out[(i + m - 1) % m];
            let b = out[i];
            let c = out[(i + 1) % m];
            let cross = (b.x as i128 - a.x as i128) * (c.y as i128 - b.y as i128)
                - (b.y as i128 - a.y as i128) * (c.x as i128 - b.x as i128);
            if cross != 0 {
                simp.push(b);
            }
        }
        if simp.len() < 3 {
            out
        } else {
            simp
        }
    }

    // Emit exactly ONE ExPolygon per walk under the walk's seed colour.
    for (poly_idx, pts_raw) in walk_pts {
        // The walk point list is an OPEN ring (one point per segment start);
        // clean corner clusters / collinear runs before the winding test so a
        // shared corner is a single vertex, not a degenerate edge.
        let mut pts = clean_ring(&pts_raw);
        if pts.len() < 3 {
            continue;
        }
        // Normalise winding to CCW: a walk traversed in the reverse sense yields a
        // clockwise (negative-area) polygon which cancels against its neighbours in
        // the downstream union, leaving the layer ~half-covered. Reverse such walks
        // so every emitted region carries positive area. Drop near-zero slivers
        // (degenerate walks closed only by the synthetic repair chord) — they
        // contribute no area and only seed cross-colour bleed.
        let area = signed_area(&pts);
        if area.abs() < 1.0e6 {
            continue;
        }
        if area < 0.0 {
            pts.reverse();
        }
        // Emit an OPEN contour ring (no explicit closing duplicate), matching the
        // pipeline convention established by `slice_mesh_ex` (a square slice has 4
        // points, not 5) and consumed everywhere downstream. An explicit closing
        // duplicate would also make a region's start vertex read as a degenerate
        // edge under `regions_with_edge_on_face`, falsely flagging a shared corner
        // that sits on a neighbouring face as cross-colour bleed.
        let seed_color = walk_seed_color.get(&poly_idx).cloned().unwrap_or(None);
        result.entry(seed_color).or_default().push(ExPolygon {
            contour: Polygon { points: pts },
            holes: Vec::new(),
        });
    }

    result
}

/// Legacy single-color variant: returns all painted polygons as one flat Vec.
/// Used only by the `#[cfg(not(feature = "host-algos"))]` stub path.
#[allow(dead_code)]
fn segments_to_expolygons(
    segments: &[extract_segments::ColoredSegment],
) -> Vec<slicer_ir::ExPolygon> {
    use slicer_ir::{ExPolygon, Point2, Polygon};
    use std::collections::BTreeMap;

    if segments.is_empty() {
        return Vec::new();
    }

    // Group by poly_idx.
    let mut by_poly: BTreeMap<usize, Vec<Point2>> = BTreeMap::new();
    for seg in segments {
        let pts = by_poly.entry(seg.poly_idx).or_default();
        pts.push(seg.line.start);
    }
    // Close each polygon.
    for (poly_idx, pts) in &mut by_poly {
        let _ = poly_idx; // suppress unused warning
        if let Some(&first) = pts.first() {
            pts.push(first);
        }
    }

    by_poly
        .into_values()
        .filter(|pts| pts.len() >= 3)
        .map(|points| ExPolygon {
            contour: Polygon { points },
            holes: Vec::new(),
        })
        .collect()
}

/// Ordered semantic axis names for every pre-paint parent, keyed by
/// `(global layer index, object id)`.
///
/// The committed `RegionMapIR` is the authority for chain identity. For a real
/// `RegionMapping` cross-product every maximal-length non-modifier chain under
/// one object carries the same semantic sequence, in `(region-split priority,
/// semantic name)` order, so one object-level order serves all of that object's
/// parents without borrowing another object's axes — and without rescanning the
/// map inside the per-region loop (which would be `O(regions × entries)` on a
/// production-sized map).
///
/// Chains are visited longest-first with a deterministic tie-break on the chain
/// vector, so the recovered order never depends on `HashMap` iteration. Shorter
/// chains follow, which keeps every declared axis the map knows about
/// observable. An object with no committed chain has no entry, and the caller
/// falls back to its own deterministic discovery order; a valid production map
/// always names the axes.
fn parent_axis_orders(
    region_map: &slicer_ir::RegionMapIR,
) -> std::collections::HashMap<(u32, String), Vec<String>> {
    let mut grouped: std::collections::HashMap<
        (u32, String),
        Vec<&Vec<(String, slicer_ir::PaintValue)>>,
    > = std::collections::HashMap::new();
    for key in region_map.entries.keys() {
        if key.variant_chain.is_empty() || slicer_ir::is_modifier_namespace_id(key.region_id) {
            continue;
        }
        grouped
            .entry((key.global_layer_index, key.object_id.clone()))
            .or_default()
            .push(&key.variant_chain);
    }
    grouped
        .into_iter()
        .map(|(identity, mut chains)| {
            chains.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
            let mut order: Vec<String> = Vec::new();
            for chain in chains {
                for (name, _) in chain {
                    if !order.iter().any(|existing| existing == name) {
                        order.push(name.clone());
                    }
                }
            }
            (identity, order)
        })
        .collect()
}

/// Execute the full paint-segmentation v2 pipeline.
///
/// # Short-circuit rules (AC-N2)
/// - Empty mesh → return input slice_ir unchanged.
/// - No painted facets or strokes → return input slice_ir unchanged.
/// - Empty region_map → return input slice_ir unchanged.
///
/// # Pipeline (AC-12)
/// For each layer: Phase 3 → Phase 4a/4b/4c/4d/4e/4f → Phase 7 compose →
/// rebuild SlicedRegions per (RegionKey × variant_chain) tuple.
pub fn execute_paint_segmentation(
    mesh: Arc<slicer_ir::MeshIR>,
    slice_ir: Arc<Vec<slicer_ir::SliceIR>>,
    region_map: Arc<slicer_ir::RegionMapIR>,
) -> Result<Arc<Vec<slicer_ir::SliceIR>>, PaintSegmentationError> {
    let partitioned = partition_painted_regions(mesh, Arc::clone(&slice_ir), region_map)?;
    // Packet 60 (D2): the split rebuilds regions from defaults, which would
    // drop `uncompensated_polygons`. Re-attach each object's pre-split
    // reference footprint so `PrePass::SupportAnalysis` (which runs after this
    // stage) still diffs against canonical's `lslices`.
    if !slice_ir
        .iter()
        .flat_map(|slice| &slice.regions)
        .any(|region| region.uncompensated_polygons.is_some())
    {
        return Ok(partitioned);
    }
    let mut carried = partitioned.as_ref().clone();
    for slice in &mut carried {
        if let Some(before) = slice_ir
            .iter()
            .find(|before| before.global_layer_index == slice.global_layer_index)
        {
            slice.carry_reference_footprint_from(before);
        }
    }
    Ok(Arc::new(carried))
}

/// The paint-segmentation partition itself; see [`execute_paint_segmentation`].
fn partition_painted_regions(
    mesh: Arc<slicer_ir::MeshIR>,
    slice_ir: Arc<Vec<slicer_ir::SliceIR>>,
    region_map: Arc<slicer_ir::RegionMapIR>,
) -> Result<Arc<Vec<slicer_ir::SliceIR>>, PaintSegmentationError> {
    // ---- AC-N2: short-circuit checks ----------------------------------------
    if mesh.objects.is_empty() {
        return Ok(slice_ir.clone());
    }

    let seam_only_passthrough = || {
        if !seam_annotations::mesh_has_seam_paint(&mesh) {
            return slice_ir.clone();
        }
        let mut working = Vec::from_iter(slice_ir.iter().cloned());
        seam_annotations::stamp_seam_paint_annotations(&mesh, &mut working);
        Arc::new(working)
    };

    if !mesh_has_any_paint(&mesh) {
        return Ok(seam_only_passthrough());
    }
    if region_map.entries.is_empty() {
        return Ok(seam_only_passthrough());
    }

    // RegionMapping has already applied the loaded modules' region-split
    // declarations. Its chains, not a semantic-name exclusion list, authorize
    // which paint layers may partition each object.
    let mut declared_by_object: std::collections::BTreeMap<
        String,
        std::collections::BTreeSet<String>,
    > = std::collections::BTreeMap::new();
    for key in region_map.entries.keys() {
        if !slicer_ir::is_modifier_namespace_id(key.region_id) {
            declared_by_object
                .entry(key.object_id.clone())
                .or_default()
                .extend(key.variant_chain.iter().map(|(name, _)| name.clone()));
        }
    }
    let mut region_split_mesh = mesh.as_ref().clone();
    let mut semantic_axes = std::collections::BTreeMap::new();
    for object in &mut region_split_mesh.objects {
        if let Some(paint) = &mut object.paint_data {
            paint.layers.retain(|layer| {
                let name = compose_variants::semantic_name(&layer.semantic);
                let declared = declared_by_object
                    .get(&object.id)
                    .is_some_and(|names| names.contains(&name));
                if declared {
                    semantic_axes.insert(name, layer.semantic.clone());
                }
                declared
            });
        }
    }

    // ---- Working copy --------------------------------------------------------
    let mut working: Vec<slicer_ir::SliceIR> = Vec::from_iter(slice_ir.iter().cloned());
    let mut seen_variant_ids: std::collections::HashMap<
        (String, u64),
        Vec<(String, slicer_ir::PaintValue)>,
    > = std::collections::HashMap::new();

    // ---- Step 10 / AC-13 / D14: slice modifier volumes once for all layers ----
    // Produces per-layer per-semantic polygon lists; routed onto BASE chains only.
    // Sample modifier volumes on each layer's canonical band midpoint, the
    // same plane `PrePass::Slice` used for the object cross-section.
    let layer_zs: Vec<f32> = working
        .iter()
        .map(|slice| {
            let band = slice
                .regions
                .iter()
                .map(|region| region.effective_layer_height)
                .fold(0.0_f32, f32::max);
            crate::algos::prepass_slice::layer_sample_plane_z(slice.z, band)
        })
        .collect();
    let modifier_vol_per_layer = modifier_volumes::slice_modifier_volumes(&mesh, &layer_zs);

    if semantic_axes.len() > 1 {
        // Complete each semantic's existing Voronoi/width/shell pipeline in
        // isolation before composing. In particular, a later top/bottom merge
        // must not replace an overlap chain with that face's singleton chain.
        let mut semantic_runs = Vec::new();
        for (name, semantic) in &semantic_axes {
            let mut semantic_mesh = region_split_mesh.clone();
            for object in &mut semantic_mesh.objects {
                if let Some(paint) = &mut object.paint_data {
                    paint.layers.retain(|layer| &layer.semantic == semantic);
                }
            }
            let mut semantic_map = region_map.as_ref().clone();
            semantic_map.entries.retain(|key, _| {
                key.variant_chain.len() <= 1
                    && key.variant_chain.iter().all(|(axis, _)| axis == name)
            });
            let output = execute_paint_segmentation(
                Arc::new(semantic_mesh),
                slice_ir.clone(),
                Arc::new(semantic_map),
            )?;
            semantic_runs.push((semantic.clone(), output));
        }

        // Recover each object's canonical axis sequence once, before the
        // per-region loop, so the join is `O(entries)` rather than
        // `O(regions x entries)`.
        let axis_orders = parent_axis_orders(&region_map);

        for (i, layer) in working.iter_mut().enumerate() {
            let mut regions = Vec::new();
            for original in &layer.regions {
                let mut inputs = Vec::new();
                let axis_order = axis_orders
                    .get(&(layer.global_layer_index, original.object_id.clone()))
                    .cloned()
                    .unwrap_or_default();
                // Project the parent's canonical axis sequence onto the
                // semantic outputs this parent actually carries. Semantics the
                // order does not name (a non-production map) follow in the
                // deterministic per-semantic discovery order.
                let mut ordered: Vec<usize> = Vec::new();
                for name in &axis_order {
                    if let Some(index) = semantic_runs.iter().position(|(semantic, _)| {
                        compose_variants::semantic_name(semantic) == *name
                    }) {
                        if !ordered.contains(&index) {
                            ordered.push(index);
                        }
                    }
                }
                for index in 0..semantic_runs.len() {
                    if !ordered.contains(&index) {
                        ordered.push(index);
                    }
                }
                for index in ordered {
                    let (semantic, output) = &semantic_runs[index];
                    let name = compose_variants::semantic_name(semantic);
                    let mut by_value: std::collections::BTreeMap<_, Vec<_>> =
                        std::collections::BTreeMap::new();
                    for region in &output[i].regions {
                        if region.object_id != original.object_id {
                            continue;
                        }
                        if let [(axis, value)] = region.variant_chain.as_slice() {
                            if *axis == name {
                                by_value.entry(value.clone()).or_default().extend(
                                    crate::polygon_ops::intersection_ex(
                                        &region.polygons,
                                        &original.polygons,
                                    ),
                                );
                            }
                        }
                    }
                    for (value, polygons) in by_value {
                        inputs.push(compose_variants::SemanticOutput {
                            semantic: semantic.clone(),
                            value,
                            per_layer: vec![polygons],
                        });
                    }
                }
                let composed = compose_variants::compose_variants(
                    std::slice::from_ref(&original.polygons),
                    &inputs,
                );
                // Canonical #7109: the BASE chain is `original - claimed`, the
                // same subtraction `apply_mm_segmentation` /
                // `apply_fuzzy_skin_segmentation` open by 5 * EPSILON.
                let split_by_paint = composed[0]
                    .iter()
                    .any(|(chain, polygons)| !chain.is_empty() && !polygons.is_empty());
                for (chain, composed_polygons) in &composed[0] {
                    if !chain.is_empty() && composed_polygons.is_empty() {
                        continue;
                    }
                    let filtered;
                    let polygons = if chain.is_empty() && split_by_paint {
                        filtered = filter_unprintable_base_remainder(composed_polygons);
                        &filtered
                    } else {
                        composed_polygons
                    };
                    let mut region = original.clone();
                    region.variant_chain = chain.clone();
                    region.polygons = polygons.clone();
                    region.segment_annotations.clear();
                    if chain.is_empty() {
                        region.segment_annotations = build_modifier_segment_annotations(
                            i,
                            polygons,
                            &modifier_vol_per_layer,
                        );
                    } else {
                        region.region_id = try_paint_variant_region_id(original.region_id, chain)
                            .map_err(|_| {
                            PaintSegmentationError::PaintVariantRegionIdOutOfRange {
                                object_id: original.object_id.clone(),
                                base_region_id: original.region_id,
                                variant_chain: chain.clone(),
                            }
                        })?;
                        register_paint_variant_region_id(
                            &mut seen_variant_ids,
                            &region.object_id,
                            region.region_id,
                            chain,
                        )?;
                    }
                    region.top_solid_fill =
                        crate::polygon_ops::intersection_ex(&original.top_solid_fill, polygons);
                    region.bottom_solid_fill =
                        crate::polygon_ops::intersection_ex(&original.bottom_solid_fill, polygons);
                    region.bridge_areas =
                        crate::polygon_ops::intersection_ex(&original.bridge_areas, polygons);
                    regions.push(region);
                }
            }
            layer.regions = regions;
        }
        if seam_annotations::mesh_has_seam_paint(&mesh) {
            seam_annotations::stamp_seam_paint_annotations(&mesh, &mut working);
        }
        return Ok(Arc::new(working));
    }

    // The remaining path has at most one declared semantic, so every painted
    // value retains the existing singleton geometry without compositor rewrites.
    let single_semantic = semantic_axes
        .into_values()
        .next()
        .unwrap_or(slicer_ir::PaintSemantic::Material);

    for i in 0..working.len() {
        let layer_slice = &working[i];

        if layer_slice.regions.is_empty() {
            continue;
        }

        let global_layer_index = layer_slice.global_layer_index;

        // Collect layer-total contours (BASE chain polygons and reference for per-color regions).
        let layer_total_contours: Vec<slicer_ir::ExPolygon> = layer_slice
            .regions
            .iter()
            .flat_map(|r| r.polygons.iter().cloned())
            .collect();

        // Per-object cross-sections for this layer.
        //
        // `layer_total_contours` is the WHOLE-LAYER, ALL-OBJECTS contour set. It
        // is the correct input for the kernel (the Voronoi decomposition runs
        // over every contour on the layer) and for the layer-wide cell-tiling
        // diagnostic, but it must NOT become a per-`RegionKey` region's
        // `polygons`: emitting it once per matching key handed every object
        // every other object's cross-section, and every toolpath downstream was
        // then emitted once per object on the plate.
        let mut per_object_contours: std::collections::BTreeMap<
            slicer_ir::ObjectId,
            Vec<slicer_ir::ExPolygon>,
        > = std::collections::BTreeMap::new();
        for r in &layer_slice.regions {
            per_object_contours
                .entry(r.object_id.clone())
                .or_default()
                .extend(r.polygons.iter().cloned());
        }
        // Single-object layers keep the original whole-layer path bit-for-bit:
        // with one object the per-object contour set IS the layer set, and
        // routing it through the clipper below would needlessly re-emit
        // identical geometry with different vertex ordering.
        let multi_object = per_object_contours.len() > 1;

        // Determine num_color_states from PaintLayer facet values.
        // Passed to extract_colored_segments (API parity with OrcaSlicer).
        let num_color_states: usize = {
            let mut max_tool: usize = 0;
            for obj in &mesh.objects {
                let Some(pd) = &obj.paint_data else { continue };
                for layer in &pd.layers {
                    for fv in &layer.facet_values {
                        if let Some(slicer_ir::PaintValue::ToolIndex(t)) = fv {
                            max_tool = max_tool.max(*t as usize + 1);
                        }
                    }
                }
            }
            max_tool.max(2)
        };

        // Run kernel (feature-gated).
        #[cfg(feature = "host-algos")]
        let polys_by_color = {
            // Build contours → colored lines → MMU graph → arc-walk decomposition.
            use colorize::Contour;
            use triangle_intersect::Line;

            let mut contours: Vec<Contour> = Vec::new();
            for region in &working[i].regions {
                for exp in &region.polygons {
                    let pts = &exp.contour.points;
                    if pts.len() < 2 {
                        continue;
                    }
                    let edges: Vec<Line> = pts
                        .windows(2)
                        .map(|w| Line {
                            start: w[0],
                            end: w[1],
                        })
                        .chain(std::iter::once(Line {
                            start: *pts.last().unwrap(),
                            end: pts[0],
                        }))
                        .collect();
                    if !edges.is_empty() {
                        contours.push(Contour { edges });
                    }
                }
            }

            if contours.is_empty() {
                std::collections::BTreeMap::new()
            } else {
                let painted_lines = painted_line_collection::collect_painted_lines(
                    &working[i],
                    &region_split_mesh,
                    &contours,
                );
                if painted_lines.is_empty() {
                    std::collections::BTreeMap::new()
                } else {
                    let filtered = colorize::post_process_painted_lines(&contours, painted_lines);
                    let colored_per_contour = colorize::colorize_contours(&contours, &filtered);
                    let colored_lines: Vec<colorize::ColoredLine> =
                        colored_per_contour.iter().flatten().cloned().collect();

                    if colored_lines.is_empty() {
                        std::collections::BTreeMap::new()
                    } else {
                        match voronoi_graph::MMU_Graph::from_colored_lines(&colored_lines) {
                            Err(e) => return Err(PaintSegmentationError::from(e)),
                            Ok(mut graph) => {
                                if std::env::var("PNP_PAINTSEG_NOPRUNE").is_err() {
                                    voronoi_prune::remove_multiple_edges_in_vertices(
                                        &mut graph,
                                        &colored_per_contour,
                                    );
                                    voronoi_prune::remove_nodes_with_one_arc(&mut graph);
                                }
                                // Faithful arc-walk decomposition (Orca parity).
                                let segments = extract_segments::extract_colored_segments(
                                    &graph,
                                    num_color_states,
                                );
                                segments_to_expolygons_by_color(&segments)
                            }
                        }
                    }
                }
            }
        };
        #[cfg(not(feature = "host-algos"))]
        let polys_by_color: std::collections::BTreeMap<
            Option<slicer_ir::PaintValue>,
            Vec<slicer_ir::ExPolygon>,
        > = std::collections::BTreeMap::new();

        // AC-12 (d): rebuild SlicedRegions.
        //
        // For multi-value same-semantic paint (the common case for MMU: multiple
        // ToolIndex values of the Material semantic), each color is independent —
        // there is no cross-product intersection to compute. We therefore bypass
        // compose_variants (used above for declared multi-semantic fan-out) and
        // emit one SlicedRegion per (color, polys) pair directly.
        //
        // The BASE chain (variant_chain = []) uses the full layer contours and
        // carries modifier-volume annotations (D14 invariant).
        {
            // Helper: produce a chain key `[(semantic_name, value)]` for one color.
            let sem_name: String = match &single_semantic {
                slicer_ir::PaintSemantic::Material => "material".to_owned(),
                slicer_ir::PaintSemantic::FuzzySkin => "fuzzy_skin".to_owned(),
                slicer_ir::PaintSemantic::SupportEnforcer => "support_enforcer".to_owned(),
                slicer_ir::PaintSemantic::SupportBlocker => "support_blocker".to_owned(),
                slicer_ir::PaintSemantic::Custom(name) => name.clone(),
            };

            let mut new_regions: Vec<slicer_ir::SlicedRegion> = Vec::new();

            // BASE chain — empty variant_chain; carries modifier-volume annotations.
            //
            // Fix 4 (Step 19 / Option B′ residual): the BASE chain's polygons
            // must NOT be the full layer contour when there are also painted
            // chains, because classic-perimeters / arachne-perimeters would
            // emit a SECOND set of outer-wall extrusions on top of the
            // per-color painted chains, doubling the per-layer outer-wall
            // count (AC-22 Test 2 failure). Instead:
            //
            //  * If BASE has modifier-volume `segment_annotations`, we keep
            //    BASE with the FULL layer-contour polygons so the annotation
            //    routing continues to work (modifier-volume fixtures take a
            //    slower but correct dual-emit path).
            //
            //  * Otherwise BASE acts as the RESIDUAL carrier: its polygons
            //    are the unpainted-area cells emitted by the Voronoi cell
            //    decomposition (`color_opt == None` entry in
            //    `polys_by_color`). This preserves the v2 contract that the
            //    unpainted portion of a partly-painted face appears as a
            //    region with empty `variant_chain` (see
            //    `cube_4color_bottom_face_painted_and_unpainted_requires_projection_coverage`)
            //    while keeping the per-layer outer-wall count close to the
            //    unpainted baseline.
            //
            //  * If neither modifier annotations nor residual cells exist for
            //    the layer (i.e. the whole layer is covered by painted
            //    chains), we drop BASE entirely so classic-perimeters'
            //    `polygons.is_empty()` early-return skips it.
            let base_segment_annotations = build_modifier_segment_annotations(
                i,
                &layer_total_contours,
                &modifier_vol_per_layer,
            );
            let base_has_modifier_annotations = !base_segment_annotations.is_empty();
            let base_chain_key: Vec<(String, slicer_ir::PaintValue)> = vec![];

            // Residual polygons for the BASE chain when no modifier annotations exist.
            // Sourced from the `None`-keyed entry in `polys_by_color` (the Voronoi
            // cell decomposition emits a `None` entry whenever there are unpainted
            // cells in the layer).
            let residual_polys: Vec<slicer_ir::ExPolygon> =
                polys_by_color.get(&None).cloned().unwrap_or_default();

            // Whether the cell decomposition produced any painted geometry at
            // all on this layer.
            let has_painted_geometry = polys_by_color
                .iter()
                .any(|(color, polys)| color.is_some() && !polys.is_empty());

            // Every painted cell on this layer, used only on multi-object
            // layers to decide per object whether ANY paint landed on it. The
            // layer-wide `has_painted_geometry` is the wrong question there: on
            // a plate holding one painted and one unpainted object it is true
            // for both, which would send the unpainted object down the residual
            // branch and hand it whatever the clipper left of another object's
            // decomposition.
            let painted_polys_all: Vec<slicer_ir::ExPolygon> = if multi_object {
                polys_by_color
                    .iter()
                    .filter(|(color, _)| color.is_some())
                    .flat_map(|(_, polys)| polys.iter().cloned())
                    .collect()
            } else {
                Vec::new()
            };

            let base_polygons: Vec<slicer_ir::ExPolygon> = if base_has_modifier_annotations {
                layer_total_contours.clone()
            } else if has_painted_geometry {
                residual_polys.clone()
            } else {
                // No painted chain on this layer, so there is no partition to
                // take a residual of — BASE is the whole cross-section.
                //
                // Taking `residual_polys` here destroyed the layer. The `None`
                // key is only populated when the Voronoi/MMU decomposition
                // emits unpainted cells; on a layer the kernel declined to
                // decompose at all, `polys_by_color` is empty, `residual_polys`
                // is `[]`, and the empty region set then replaced the real
                // cross-section below. Every layer beneath the lowest painted
                // facet was lost — silently, since a region with no polygons is
                // a legal shape that perimeter generators simply skip.
                //
                // This is why `resources/cube_cilindrical_modifier.3mf` printed
                // nothing at z=0.2 or z=0.4: the cube carries `paint_seam` data
                // whose lowest painted facet sits at z in (0.4, 0.5], so
                // `mesh_has_any_paint` admitted it and the layers below died.
                // The onset is geometric, not a fixed layer index — at 0.1mm
                // layers the first surviving layer is index 4 rather than 2.
                //
                // Falling back to the full contour cannot reintroduce the
                // doubled-outer-wall regression that the `residual_polys`
                // branch exists to prevent: that requires painted chains for
                // BASE to double against, and this branch fires only when there
                // are none.
                layer_total_contours.clone()
            };

            // Always emit BASE so the v2 contract holds: every painted layer
            // has at least one SlicedRegion with empty `variant_chain` (see
            // `cube_4color_bottom_face_painted_and_unpainted_requires_projection_coverage`).
            // When BASE has neither modifier annotations nor residual cells,
            // its `polygons` is empty and perimeter generators short-circuit
            // via `if polygons.is_empty() { continue; }`.
            {
                let matching_base: Vec<&slicer_ir::RegionKey> = region_map
                    .entries
                    .keys()
                    .filter(|rk| {
                        rk.global_layer_index == global_layer_index
                            && !slicer_ir::is_modifier_namespace_id(rk.region_id)
                            && rk.variant_chain == base_chain_key
                    })
                    .collect();
                if matching_base.is_empty() {
                    if let Some(existing) = working[i].regions.first() {
                        let polygons = if multi_object {
                            per_object_contours
                                .get(&existing.object_id)
                                .cloned()
                                .unwrap_or_default()
                        } else {
                            base_polygons.clone()
                        };
                        new_regions.push(slicer_ir::SlicedRegion {
                            object_id: existing.object_id.clone(),
                            region_id: existing.region_id,
                            polygons,
                            variant_chain: base_chain_key.clone(),
                            segment_annotations: base_segment_annotations,
                            ..Default::default()
                        });
                    }
                } else {
                    for rk in matching_base {
                        // Cross-object isolation: a BASE region must be derived
                        // from ITS OWN object's contours. The three-way branch
                        // below mirrors the layer-wide `base_polygons` decision
                        // exactly, but scoped to this key's object; the modifier
                        // annotations are recomputed against the same polygon
                        // list because `build_modifier_segment_annotations`
                        // indexes its "perimeters" positionally against the
                        // polygons it was given.
                        let (polygons, segment_annotations) = if multi_object {
                            let own = per_object_contours
                                .get(&rk.object_id)
                                .cloned()
                                .unwrap_or_default();
                            let own_annotations = build_modifier_segment_annotations(
                                i,
                                &own,
                                &modifier_vol_per_layer,
                            );
                            let painted_overlaps_own = !painted_polys_all.is_empty()
                                && !crate::polygon_ops::intersection_ex(&painted_polys_all, &own)
                                    .is_empty();
                            let own_polygons = if !own_annotations.is_empty() {
                                own
                            } else if painted_overlaps_own {
                                crate::polygon_ops::intersection_ex(&residual_polys, &own)
                            } else {
                                // No paint landed on this object, so there is no
                                // partition to take a residual of — its BASE is
                                // its whole cross-section.
                                own
                            };
                            (own_polygons, own_annotations)
                        } else {
                            (base_polygons.clone(), base_segment_annotations.clone())
                        };
                        new_regions.push(slicer_ir::SlicedRegion {
                            object_id: rk.object_id.clone(),
                            region_id: rk.region_id,
                            polygons,
                            variant_chain: base_chain_key.clone(),
                            segment_annotations,
                            ..Default::default()
                        });
                    }
                }
            }

            // One painted chain per distinct (semantic, value) color.
            // The `None` entry was consumed above as BASE residual polygons;
            // here we only iterate `Some(value)` colors.
            for (color_opt, polys) in &polys_by_color {
                let Some(value) = color_opt else { continue }; // residual consumed by BASE
                if polys.is_empty() {
                    continue;
                }
                let chain_key: Vec<(String, slicer_ir::PaintValue)> =
                    vec![(sem_name.clone(), value.clone())];

                let matching_keys: Vec<&slicer_ir::RegionKey> = region_map
                    .entries
                    .keys()
                    .filter(|rk| {
                        rk.global_layer_index == global_layer_index
                            && !slicer_ir::is_modifier_namespace_id(rk.region_id)
                            && rk.variant_chain == chain_key
                    })
                    .collect();

                // Fix 1 (Step 19 / Option B′): synthesize a unique region_id
                // per painted variant chain so the host's PerimeterRegionOrigin
                // = (object_id, region_id) bucketing emits one perimeter region
                // per color rather than collapsing all painted chains onto the
                // BASE region_id.
                //
                // FuzzySkin routing (D14): the painted FuzzySkin signal travels
                // on `variant_chain` (`("fuzzy_skin", Flag(true))`, set below),
                // NOT in `segment_annotations` — that field is reserved for
                // modifier-volume semantics (SupportEnforcer/SupportBlocker).
                // The host projects the fuzzy flag from `variant_chain` onto the
                // guest's `slice-region-view` so `build_wall_flags` can enable
                // per-vertex jitter without conflating the two channels.

                if matching_keys.is_empty() {
                    if let Some(existing) = working[i].regions.first() {
                        let region_id = try_paint_variant_region_id(existing.region_id, &chain_key)
                            .map_err(|_| {
                                PaintSegmentationError::PaintVariantRegionIdOutOfRange {
                                    object_id: existing.object_id.clone(),
                                    base_region_id: existing.region_id,
                                    variant_chain: chain_key.clone(),
                                }
                            })?;
                        register_paint_variant_region_id(
                            &mut seen_variant_ids,
                            &existing.object_id,
                            region_id,
                            &chain_key,
                        )?;
                        new_regions.push(slicer_ir::SlicedRegion {
                            object_id: existing.object_id.clone(),
                            region_id,
                            polygons: polys.clone(),
                            variant_chain: chain_key.clone(),
                            // segment_annotations stays empty (D14): FuzzySkin
                            // travels on variant_chain, not here.
                            ..Default::default()
                        });
                    }
                } else {
                    for rk in matching_keys {
                        // Same cross-object isolation as BASE: `polys` comes
                        // from the whole-layer cell decomposition, so clip it to
                        // this key's own object before handing it over.
                        let own_polys = if multi_object {
                            match per_object_contours.get(&rk.object_id) {
                                Some(own) => crate::polygon_ops::intersection_ex(polys, own),
                                None => Vec::new(),
                            }
                        } else {
                            polys.clone()
                        };
                        if own_polys.is_empty() {
                            continue;
                        }
                        let region_id = try_paint_variant_region_id(rk.region_id, &chain_key)
                            .map_err(|_| {
                                PaintSegmentationError::PaintVariantRegionIdOutOfRange {
                                    object_id: rk.object_id.clone(),
                                    base_region_id: rk.region_id,
                                    variant_chain: chain_key.clone(),
                                }
                            })?;
                        register_paint_variant_region_id(
                            &mut seen_variant_ids,
                            &rk.object_id,
                            region_id,
                            &chain_key,
                        )?;
                        new_regions.push(slicer_ir::SlicedRegion {
                            object_id: rk.object_id.clone(),
                            region_id,
                            polygons: own_polys,
                            variant_chain: chain_key.clone(),
                            // segment_annotations stays empty (D14): FuzzySkin
                            // travels on variant_chain, not here.
                            ..Default::default()
                        });
                    }
                }
            }

            // Fix (diagnose 2026-06-24, gap #1): `PrePass::ShellClassification`
            // runs BEFORE `PrePass::PaintSegmentation` and writes top/bottom solid
            // fill into the pre-segmentation BASE region. The wholesale
            // `working[i].regions = new_regions` replacement below discards it, and
            // every new per-color region is built with `..Default::default()`
            // (empty `top_solid_fill`/`bottom_solid_fill`). The net effect was that
            // PAINTED models emitted ZERO top/bottom/internal-solid infill (open
            // tops, 4x extrusion deficit vs OrcaSlicer) while unpainted models were
            // fine. Propagate the classified fill into each new region, clipped to
            // that region's own polygon area so each per-color cell gets exactly
            // its share (mirrors region_partition::sync_perimeter_infill_areas_into_slice,
            // which re-clips to perimeter.infill_areas downstream).
            // INVARIANT: shell depths are per-object; cross-object regions on
            // a layer are NOT required to agree.  Any new SlicedRegion
            // construction post-propagation must source its depths from the
            // per-object accumulator by object_id.  The four Phase 5 sites
            // at mod.rs:724-802 are pre-propagation and harmonised by this
            // block.
            //
            // INVARIANT: shell-depth propagation is scoped per object.  The
            // `saved_top_idx` / `saved_bottom_idx` accumulators are keyed by
            // `object_id`, and each newly-created region receives the shell
            // index recorded for *its own* object.  Cross-object shell-index
            // disagreement is legal — different objects may have different
            // shell thicknesses or different exposure on this layer.
            {
                use crate::polygon_ops::intersection_ex;
                let mut saved_top: Vec<slicer_ir::ExPolygon> = Vec::new();
                let mut saved_bottom: Vec<slicer_ir::ExPolygon> = Vec::new();
                let mut saved_bridge: Vec<slicer_ir::ExPolygon> = Vec::new();
                let mut saved_top_idx: std::collections::BTreeMap<slicer_ir::ObjectId, Option<u8>> =
                    std::collections::BTreeMap::new();
                let mut saved_bottom_idx: std::collections::BTreeMap<
                    slicer_ir::ObjectId,
                    Option<u8>,
                > = std::collections::BTreeMap::new();
                for r in &working[i].regions {
                    saved_top.extend(r.top_solid_fill.iter().cloned());
                    saved_bottom.extend(r.bottom_solid_fill.iter().cloned());
                    saved_bridge.extend(r.bridge_areas.iter().cloned());
                    let top_entry = saved_top_idx.entry(r.object_id.clone()).or_insert(None);
                    *top_entry = top_entry.or(r.top_shell_index);
                    let bottom_entry = saved_bottom_idx.entry(r.object_id.clone()).or_insert(None);
                    *bottom_entry = bottom_entry.or(r.bottom_shell_index);
                }
                if !saved_top.is_empty() || !saved_bottom.is_empty() || !saved_bridge.is_empty() {
                    for r in &mut new_regions {
                        if !saved_top.is_empty() {
                            r.top_solid_fill = intersection_ex(&saved_top, &r.polygons);
                        }
                        if !saved_bottom.is_empty() {
                            r.bottom_solid_fill = intersection_ex(&saved_bottom, &r.polygons);
                        }
                        if !saved_bridge.is_empty() {
                            r.bridge_areas = intersection_ex(&saved_bridge, &r.polygons);
                        }
                        // Per-object lookup: depth accumulators are keyed by
                        // `object_id`, so a region receives the shell index from
                        // its own object only.
                        r.top_shell_index = saved_top_idx.get(&r.object_id).copied().flatten();
                        r.bottom_shell_index =
                            saved_bottom_idx.get(&r.object_id).copied().flatten();
                    }
                }
            }

            // Invariant backstop: segmentation PARTITIONS area, it never
            // removes it. A replacement set carrying zero total area on a layer
            // that had area is a kernel no-op, never a legitimate result, so
            // keep the original slice rather than commit an empty layer.
            //
            // The old guard only checked that `new_regions` was non-empty,
            // which a set of geometry-less regions satisfies — that is how a
            // layer could be silently emptied (see the `base_polygons` fallback
            // above).
            let replacement_has_geometry = new_regions.iter().any(|r| !r.polygons.is_empty());
            let original_had_geometry = working[i].regions.iter().any(|r| !r.polygons.is_empty());
            if !new_regions.is_empty() && (replacement_has_geometry || !original_had_geometry) {
                working[i].regions = new_regions;
            }
        }
    }

    // ---- Phase 5 — width limiting / interlocking (OrcaSlicer parity) ----------
    //
    // OrcaSlicer: `cut_segmented_layers` (MultiMaterialSegmentation.cpp:1294).
    // Guarded by `!interlocking_beam` inside `run_phase5_width_limit`.
    #[cfg(feature = "host-algos")]
    {
        run_phase5_width_limit(&mut working, &region_map)?;
    }

    // ---- Phase 6 — top/bottom propagation (OrcaSlicer parity) ----------------
    //
    // OrcaSlicer order (MultiMaterialSegmentation.cpp:1331-1419,
    // PrintObjectSlice.cpp:924-1081, MultiMaterialSegmentation.cpp:2053-2092):
    //   Phase 4 (colorize + cell decomposition) →
    //   Phase 6 (top/bottom propagation, NEW outputs per extruder) →
    //   Phase 7 merge (diff_ex BASE − phase6 + append/union into per-color regions).
    //
    // Shell-window propagation: a top-painted facet propagates DOWN by
    // `top_shell_layers` layers; a bottom-painted facet propagates UP by
    // `bottom_shell_layers` layers. At shells = 0 both windows collapse to the
    // single layer slab — i.e. intersection(top_proj[l] ∪ bot_proj[l],
    // layer_input_polygons[l]) — preserving the first-cut behaviour. Shell
    // counts are read from the BASE ResolvedConfig (configs[0]); if absent the
    // ResolvedConfig defaults (top=3, bottom=3, matching OrcaSlicer) apply.
    #[cfg(feature = "host-algos")]
    {
        use crate::polygon_ops::{difference_ex, intersection_ex, union_ex};
        use std::collections::{BTreeMap, BTreeSet};

        // Collect distinct (semantic, value) pairs present in the mesh. For
        // each pair build a painted-only IndexedTriangleSet that carries both
        // facet-painted triangles (vertex indices into the object's mesh) AND
        // stroke triangles (whose raw vertex coordinates are appended to the
        // subset's vertex pool with fresh contiguous indices).  Also track the
        // SET of source object_ids so the Phase 6/7 None arm can stamp the
        // correct object_id on a newly-created region (packet 128 invariant).
        let mut painted_subsets: BTreeMap<
            (String, String, slicer_ir::PaintValue),
            (
                slicer_ir::PaintSemantic,
                slicer_ir::IndexedTriangleSet,
                BTreeSet<String>,
            ),
        > = BTreeMap::new();

        let sem_name = |s: &slicer_ir::PaintSemantic| -> String {
            match s {
                slicer_ir::PaintSemantic::Material => "material".to_owned(),
                slicer_ir::PaintSemantic::FuzzySkin => "fuzzy_skin".to_owned(),
                slicer_ir::PaintSemantic::SupportEnforcer => "support_enforcer".to_owned(),
                slicer_ir::PaintSemantic::SupportBlocker => "support_blocker".to_owned(),
                slicer_ir::PaintSemantic::Custom(name) => name.clone(),
            }
        };

        // The Phase 6 slab projection runs in WORLD space (it is intersected with
        // the world-space layer contours and sliced against world `layer_zs`), so
        // each subset stores world-transformed triangle vertices. The mesh and the
        // stroke geometry are in object-LOCAL space, so apply the object transform.
        for obj in &region_split_mesh.objects {
            let Some(pd) = &obj.paint_data else { continue };
            let m = &obj.transform.matrix;
            let push_tri = |entry: &mut slicer_ir::IndexedTriangleSet,
                            a: slicer_ir::Point3,
                            b: slicer_ir::Point3,
                            c: slicer_ir::Point3| {
                let base = entry.vertices.len() as u32;
                entry.vertices.push(crate::transform_point3(m, a));
                entry.vertices.push(crate::transform_point3(m, b));
                entry.vertices.push(crate::transform_point3(m, c));
                entry.indices.push(base);
                entry.indices.push(base + 1);
                entry.indices.push(base + 2);
            };
            let new_set = || slicer_ir::IndexedTriangleSet {
                vertices: Vec::new(),
                indices: Vec::new(),
            };
            for layer in &pd.layers {
                // Facet paint: emit each painted facet's three world vertices.
                for (facet_idx, fv) in layer.facet_values.iter().enumerate() {
                    // None contributes no painted value for any semantic. Its
                    // unpainted area keeps BASE identity and object/base config;
                    // stroke-covered area is supplied by the strokes below.
                    let Some(value) = fv else { continue };
                    let base = facet_idx * 3;
                    if base + 2 >= obj.mesh.indices.len() {
                        continue;
                    }
                    let (i0, i1, i2) = (
                        obj.mesh.indices[base] as usize,
                        obj.mesh.indices[base + 1] as usize,
                        obj.mesh.indices[base + 2] as usize,
                    );
                    if i0 >= obj.mesh.vertices.len()
                        || i1 >= obj.mesh.vertices.len()
                        || i2 >= obj.mesh.vertices.len()
                    {
                        continue;
                    }
                    let key = (obj.id.clone(), sem_name(&layer.semantic), value.clone());
                    let entry = painted_subsets
                        .entry(key)
                        .or_insert_with(|| (layer.semantic.clone(), new_set(), BTreeSet::new()));
                    push_tri(
                        &mut entry.1,
                        obj.mesh.vertices[i0],
                        obj.mesh.vertices[i1],
                        obj.mesh.vertices[i2],
                    );
                    entry.2.insert(obj.id.clone());
                }
                // Stroke paint: world-transform each stroke triangle. Strokes carry
                // their own semantic/value (overriding the layer semantic when they
                // differ, matching `extract_stroke_data` in painted_line_collection prep).
                for stroke in &layer.strokes {
                    // Seam and support paint never partition regions.
                    if is_seam_paint_semantic(&stroke.semantic)
                        || is_support_paint_semantic(&stroke.semantic)
                    {
                        continue;
                    }
                    let key = (
                        obj.id.clone(),
                        sem_name(&stroke.semantic),
                        stroke.value.clone(),
                    );
                    let entry = painted_subsets
                        .entry(key)
                        .or_insert_with(|| (stroke.semantic.clone(), new_set(), BTreeSet::new()));
                    for tri in &stroke.triangles {
                        push_tri(&mut entry.1, tri[0], tri[1], tri[2]);
                    }
                    entry.2.insert(obj.id.clone());
                }
            }
        }

        if !painted_subsets.is_empty() && !working.is_empty() {
            // layer_zs already computed above for modifier volumes.
            // Per-layer BASE contours come from each layer's current BASE
            // SlicedRegion (the empty-variant_chain region produced by Phase 4
            // above). Fall back to a union over all regions if BASE is missing.
            // Full layer cross-section = union of ALL regions (BASE + painted).
            // Using only the BASE region is wrong here: Phase 4 progressively
            // diffs painted colours OUT of BASE, so at layers fully covered by
            // paint (e.g. the top cap) BASE is empty — which would collapse the
            // top/bottom shell propagation's running intersection to nothing.
            let layer_input_polygons: Vec<Vec<slicer_ir::ExPolygon>> = working
                .iter()
                .map(|s| {
                    let all: Vec<slicer_ir::ExPolygon> = s
                        .regions
                        .iter()
                        .flat_map(|r| r.polygons.iter().cloned())
                        .collect();
                    if all.is_empty() {
                        all
                    } else {
                        union_ex(&all)
                    }
                })
                .collect();

            // Which painted chains actually project onto a top or bottom face on
            // each layer. Pre-Phase-6 distributes the shell solid fill to every
            // painted region so the projection can harvest it; after the harvest,
            // a painted region with no projection on that layer owns no shell fill.
            let mut face_values_by_layer: Vec<
                std::collections::BTreeSet<Vec<(String, slicer_ir::PaintValue)>>,
            > = vec![std::collections::BTreeSet::new(); working.len()];

            // Run Phase 6 for each (object, semantic, value) and merge into working.
            for ((object_id, sname, value), (semantic, painted_mesh, source_objects)) in
                &painted_subsets
            {
                if painted_mesh.indices.is_empty() {
                    continue;
                }
                let chain_key: Vec<(String, slicer_ir::PaintValue)> =
                    vec![(sname.clone(), value.clone())];
                let params = resolve_shell_params(&region_map, object_id, &chain_key);
                let phase6 = top_bottom::propagate_top_bottom(
                    painted_mesh,
                    semantic.clone(),
                    value.clone(),
                    &layer_zs,
                    &layer_input_polygons,
                    params.top,
                    params.bottom,
                    params.width_mm,
                    params.layer_height_mm,
                )?;

                for (l, polys) in phase6.per_layer.iter().enumerate() {
                    if polys.is_empty() || l >= working.len() {
                        continue;
                    }
                    face_values_by_layer[l].insert(chain_key.clone());
                    // Phase 7 merge:
                    //  (1) The top/bottom-face projection wins WITHIN its area over
                    //      every other region. Remove `polys` from each region that
                    //      is not the target colour (BASE and the vertical-side
                    //      colours) so the spatial tool lookup returns this colour
                    //      for the projected top/bottom solid surface. At the contact
                    //      (cap) layer the projection is full-area → side walls there
                    //      also take the face colour; at shell layers it is inset →
                    //      side walls keep their colour, only the inner solid fill flips.
                    //  (2) Harvest the top/bottom SOLID FILL that falls under the
                    //      projection from EVERY overlapping region — BASE *and* the
                    //      vertical-side colours — and hand it to the painted region.
                    //      OrcaSlicer's merge_segmented_layers gives the projected
                    //      top/bottom region the whole area (walls + solid fill); the
                    //      pre-Phase-6 step distributes the shell solid fill to the
                    //      side-face regions, so a BASE-only harvest left the top/bottom
                    //      shell INFILL coloured by the side faces while only the WALLS
                    //      flipped to the face colour — a visible mismatch (and ironing
                    //      followed the wrong infill colour on the top surface).
                    //      Accumulate across regions; the projection owns the union.
                    let mut top_clip: Vec<slicer_ir::ExPolygon> = Vec::new();
                    let mut bot_clip: Vec<slicer_ir::ExPolygon> = Vec::new();
                    for region in working[l].regions.iter_mut() {
                        if region.object_id != *object_id {
                            continue;
                        }
                        if region.variant_chain == chain_key {
                            continue;
                        }
                        if !region.top_solid_fill.is_empty() {
                            top_clip.extend(intersection_ex(&region.top_solid_fill, polys));
                            region.top_solid_fill = difference_ex(&region.top_solid_fill, polys);
                        }
                        if !region.bottom_solid_fill.is_empty() {
                            bot_clip.extend(intersection_ex(&region.bottom_solid_fill, polys));
                            region.bottom_solid_fill =
                                difference_ex(&region.bottom_solid_fill, polys);
                        }
                        region.polygons = difference_ex(&region.polygons, polys);
                    }

                    // (3) Append/union the projection into the per-colour SlicedRegion,
                    // carrying the harvested solid fill. Create one cloning the BASE's
                    // object_id / region_id if this colour has no region on the layer.
                    let existing_idx = working[l]
                        .regions
                        .iter()
                        .position(|r| r.object_id == *object_id && r.variant_chain == chain_key);
                    match existing_idx {
                        Some(idx) => {
                            let region = &mut working[l].regions[idx];
                            // Canonical `merge_segmented_layers` closes the merged
                            // colour by `SCALED_EPSILON` only when its side
                            // segmentation was non-empty before the append (#7235).
                            let side_was_empty = region.polygons.is_empty();
                            let mut combined = region.polygons.clone();
                            combined.extend(polys.iter().cloned());
                            region.polygons = if side_was_empty {
                                union_ex(&combined)
                            } else {
                                remove_top_bottom_merge_dimples(&combined)
                            };
                            if !top_clip.is_empty() {
                                let mut t = region.top_solid_fill.clone();
                                t.extend(top_clip);
                                region.top_solid_fill = union_ex(&t);
                            }
                            if !bot_clip.is_empty() {
                                let mut b = region.bottom_solid_fill.clone();
                                b.extend(bot_clip);
                                region.bottom_solid_fill = union_ex(&b);
                            }
                        }
                        None => {
                            let source_object_id = source_objects.iter().next().cloned();
                            if let Some(object_id) = source_object_id {
                                // Find a same-object region on this layer to
                                // inherit region_id + shell indices; fall back
                                // to defaults if no same-object region exists.
                                let same_object_region =
                                    working[l].regions.iter().find(|r| r.object_id == object_id);
                                let (region_id, top_shell_index, bottom_shell_index) =
                                    match same_object_region {
                                        Some(r) => {
                                            (r.region_id, r.top_shell_index, r.bottom_shell_index)
                                        }
                                        None => (0u64, None, None),
                                    };
                                working[l].regions.push(slicer_ir::SlicedRegion {
                                    object_id,
                                    region_id,
                                    polygons: polys.clone(),
                                    variant_chain: chain_key.clone(),
                                    segment_annotations: std::collections::HashMap::new(),
                                    top_solid_fill: top_clip,
                                    bottom_solid_fill: bot_clip,
                                    top_shell_index,
                                    bottom_shell_index,
                                    ..Default::default()
                                });
                            }
                        }
                    }
                }
            }

            for (l, layer) in working.iter_mut().enumerate() {
                for region in &mut layer.regions {
                    if region.variant_chain.is_empty()
                        || face_values_by_layer[l].contains(&region.variant_chain)
                    {
                        continue;
                    }
                    region.top_solid_fill.clear();
                    region.bottom_solid_fill.clear();
                }
            }
        }
    }

    // -----------------------------------------------------------------------
    // Canonical #7109: the BASE remainder of an object whose layer was split
    // by paint (Voronoi residual cells, then trimmed by the Phase 6/7
    // top/bottom projections) is opened by 5 * EPSILON so the sub-resolution
    // needles the subtraction leaves along shared boundaries do not survive.
    // See `filter_unprintable_base_remainder`.
    // -----------------------------------------------------------------------
    for s in working.iter_mut() {
        let painted_objects: std::collections::BTreeSet<slicer_ir::ObjectId> = s
            .regions
            .iter()
            .filter(|region| !region.variant_chain.is_empty() && !region.polygons.is_empty())
            .map(|region| region.object_id.clone())
            .collect();
        if painted_objects.is_empty() {
            continue;
        }
        for region in &mut s.regions {
            if region.variant_chain.is_empty() && painted_objects.contains(&region.object_id) {
                region.polygons = filter_unprintable_base_remainder(&region.polygons);
            }
        }
    }

    // -----------------------------------------------------------------------
    // Drop sub-extrusion painted regions that leak onto adjacent layers
    // (e.g. side-face green/blue slivers on the top CONTACT layer).
    // OrcaSlicer `small_region_threshold` parity
    // (MultiMaterialSegmentation.cpp).
    // -----------------------------------------------------------------------
    // 1 unit = 100 nm, so 1 unit² = 10⁻⁸ mm².
    // MIN_REGION_AREA = 20_000_000 units² = 0.2 mm²
    // (slivers are ~7M units² / 0.07 mm²; synthetic test regions are ~50M+)
    // MIN_HOLE_AREA   =  2_000_000 units² = 0.02 mm²
    const MIN_REGION_AREA: f64 = 20_000_000.0;
    const MIN_HOLE_AREA: f64 = 2_000_000.0;

    for s in working.iter_mut() {
        s.regions.retain_mut(|region| {
            if region.variant_chain.is_empty() {
                return true;
            }
            crate::polygon_ops::remove_small_and_small_holes(
                &mut region.polygons,
                MIN_REGION_AREA,
                MIN_HOLE_AREA,
            );
            !region.polygons.is_empty()
        });
    }

    #[cfg(debug_assertions)]
    for s in working.iter() {
        assert_per_object_shell_index_invariant(s);
    }

    if seam_annotations::mesh_has_seam_paint(&mesh) {
        seam_annotations::stamp_seam_paint_annotations(&mesh, &mut working);
    }

    Ok(Arc::new(working))
}

/// Assert that, within each layer, every `SlicedRegion` belonging to the same
/// object agrees on `top_shell_index` and `bottom_shell_index`.  Cross-object
/// disagreement is legal because shell-depth propagation is scoped by
/// `object_id`.
#[cfg(debug_assertions)]
fn assert_per_object_shell_index_invariant(slice: &slicer_ir::SliceIR) {
    let mut by_object: std::collections::HashMap<&slicer_ir::ObjectId, (Option<u8>, Option<u8>)> =
        std::collections::HashMap::new();
    for region in &slice.regions {
        let entry = by_object.entry(&region.object_id).or_insert((None, None));
        if let Some(idx) = region.top_shell_index {
            if let Some(existing) = entry.0 {
                debug_assert_eq!(
                    existing, idx,
                    "layer {}: object {} disagrees on top_shell_index",
                    slice.global_layer_index, region.object_id
                );
            } else {
                entry.0 = Some(idx);
            }
        }
        if let Some(idx) = region.bottom_shell_index {
            if let Some(existing) = entry.1 {
                debug_assert_eq!(
                    existing, idx,
                    "layer {}: object {} disagrees on bottom_shell_index",
                    slice.global_layer_index, region.object_id
                );
            } else {
                entry.1 = Some(idx);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Step 10 helpers
// ---------------------------------------------------------------------------

/// Build `segment_annotations` for a BASE-chain `SlicedRegion` from the
/// pre-sliced modifier-volume polygons for this layer.
///
/// For each modifier-volume semantic present at this layer, we emit one
/// "perimeter" (outer Vec entry) with one segment per point-pair midpoint in
/// `chain_polygons`.  Each segment gets `Some(PaintValue::Flag(true))` when
/// its midpoint falls inside at least one modifier-volume polygon.
///
/// D14 invariant: callers MUST only call this for BASE chains
/// (`chain_key.is_empty() == true`).
fn build_modifier_segment_annotations(
    layer_idx: usize,
    chain_polygons: &[slicer_ir::ExPolygon],
    modifier_vol_per_layer: &[Vec<modifier_volumes::ModifierVolumeLayer>],
) -> std::collections::HashMap<slicer_ir::PaintSemantic, Vec<Vec<Option<slicer_ir::PaintValue>>>> {
    let mut annotations: std::collections::HashMap<
        slicer_ir::PaintSemantic,
        Vec<Vec<Option<slicer_ir::PaintValue>>>,
    > = std::collections::HashMap::new();

    let Some(mv_layers) = modifier_vol_per_layer.get(layer_idx) else {
        return annotations;
    };

    if mv_layers.is_empty() || chain_polygons.is_empty() {
        return annotations;
    }

    for mv_layer in mv_layers {
        // One "perimeter" per ExPolygon in the chain.
        let mut perimeters: Vec<Vec<Option<slicer_ir::PaintValue>>> = Vec::new();

        for exp in chain_polygons {
            let pts = &exp.contour.points;
            if pts.len() < 2 {
                perimeters.push(Vec::new());
                continue;
            }
            // One segment per edge; use the midpoint for classification.
            let n = pts.len();
            let mut segs: Vec<Option<slicer_ir::PaintValue>> = Vec::with_capacity(n);
            for k in 0..n {
                let a = pts[k];
                let b = pts[(k + 1) % n];
                let mid = slicer_ir::Point2 {
                    x: (a.x + b.x) / 2,
                    y: (a.y + b.y) / 2,
                };
                let inside =
                    modifier_volumes::any_expolygon_contains_point(&mv_layer.polygons, mid);
                segs.push(if inside {
                    Some(slicer_ir::PaintValue::Flag(true))
                } else {
                    None
                });
            }
            perimeters.push(segs);
        }

        annotations
            .entry(mv_layer.semantic.clone())
            .or_default()
            .extend(perimeters);
    }

    annotations
}

// ---------------------------------------------------------------------------
// Step 3 (WI-3): painted-chain annotation propagation
// ---------------------------------------------------------------------------

// ---------------------------------------------------------------------------
// Phase 5 width-limit integration helper
// ---------------------------------------------------------------------------

/// Pre-Phase-5 painted footprint of one BASE region, keyed by
/// `(object_id, base_region_id)`.
///
/// Painted regions are minted as
/// `base_region_id * PAINT_VARIANT_REGION_ID_STRIDE + hash`
/// (`try_paint_variant_region_id`), so integer division recovers the owning
/// base. The captured footprint lets the driver return exactly the area the
/// kernel eroded out of that base's painted chains; it is never the whole
/// layer union, which would duplicate polygons on multi-base objects.
#[cfg(feature = "host-algos")]
struct Phase5BaseFootprint {
    /// BASE is on the full layer contours because modifier-volume annotations
    /// address it positionally (`build_modifier_segment_annotations`). Such a
    /// BASE already covers the erased interior and must not grow a copy.
    annotated: bool,
    /// Union of this base's painted polygons before the kernel runs.
    painted_before: Vec<slicer_ir::ExPolygon>,
}

/// Recover the owning base region id from a painted variant region id.
#[cfg(feature = "host-algos")]
fn phase5_base_id(region_id: u64) -> u64 {
    region_id / PAINT_VARIANT_REGION_ID_STRIDE
}

/// Read Phase 5 config from `region_map`, guard on `!interlocking_beam`, build
/// adapter slices, invoke [`width_limit::cut_segmented_layers`], and write the
/// eroded polygons back into `working`.
///
/// Canonical `apply_mm_segmentation` (`PrintObjectSlice.cpp`) keeps a parent
/// `LayerRegion` covering the whole slice and prints whatever no extruder
/// claims. This port's regions are a partition, so the equivalent fallback is
/// BASE absorbing the interior the kernel erodes out of each painted chain.
/// Without that step the eroded area belongs to no region and vanishes
/// (ticket 150).
///
/// Returns `true` if the kernel was invoked, `false` if the beam guard or
/// zero-default short-circuit applied. The boolean is used only by AC-N3.
#[cfg(feature = "host-algos")]
fn run_phase5_width_limit(
    working: &mut [slicer_ir::SliceIR],
    region_map: &slicer_ir::RegionMapIR,
) -> Result<bool, PaintSegmentationError> {
    // Read MMU Phase 5 config from the first available RegionKey.
    // These parameters are global, not per-region. The map-empty case is
    // defensive — the driver already short-circuits on an empty map.
    let (width_units, depth_units, interlocking_beam) = match region_map.entries.keys().next() {
        Some(key) => {
            let cfg = region_map.config_for(key);
            (
                slicer_ir::mm_to_units(cfg.mmu_segmented_region_max_width),
                slicer_ir::mm_to_units(cfg.mmu_segmented_region_interlocking_depth),
                cfg.mmu_segmented_region_interlocking_beam,
            )
        }
        None => (0, 0, false),
    };

    // AC-2 / OrcaSlicer parity: beam=true skips Phase 5 entirely.
    if interlocking_beam {
        return Ok(false);
    }

    // AC-8: zero defaults — skip adapter work entirely (no mutation).
    if width_units == 0 && depth_units == 0 {
        return Ok(false);
    }

    // Capture the pre-erosion painted footprint per BASE region before the
    // kernel mutates the adapter map. `painted_before` is a union because one
    // base can own several painted chains (one per semantic/value pair).
    let base_footprints: Vec<std::collections::BTreeMap<(String, u64), Phase5BaseFootprint>> =
        working
            .iter()
            .map(|layer| {
                let mut footprints: std::collections::BTreeMap<(String, u64), Phase5BaseFootprint> =
                    std::collections::BTreeMap::new();
                // Seed every BASE region, including one with no painted chains.
                for region in &layer.regions {
                    if region.variant_chain.is_empty() {
                        footprints
                            .entry((region.object_id.clone(), region.region_id))
                            .or_insert_with(|| Phase5BaseFootprint {
                                annotated: !region.segment_annotations.is_empty(),
                                painted_before: Vec::new(),
                            });
                    }
                }
                for region in &layer.regions {
                    if region.variant_chain.is_empty() {
                        continue;
                    }
                    let base_id = phase5_base_id(region.region_id);
                    footprints
                        .entry((region.object_id.clone(), base_id))
                        .or_insert_with(|| Phase5BaseFootprint {
                            annotated: false,
                            painted_before: Vec::new(),
                        })
                        .painted_before
                        .extend(region.polygons.iter().cloned());
                }
                for footprint in footprints.values_mut() {
                    footprint.painted_before =
                        crate::polygon_ops::union_ex(&footprint.painted_before);
                }
                footprints
            })
            .collect();

    // Debug-only area-conservation reference: the whole region set per object
    // before Phase 5. The post-Phase-5 union must match it; that assertion is
    // what would have caught the ticket-150 area loss.
    #[cfg(debug_assertions)]
    let phase5_layer_totals: Vec<
        std::collections::BTreeMap<String, Vec<slicer_ir::ExPolygon>>,
    > = working
        .iter()
        .map(|layer| {
            let mut per_object: std::collections::BTreeMap<String, Vec<slicer_ir::ExPolygon>> =
                std::collections::BTreeMap::new();
            for region in &layer.regions {
                per_object
                    .entry(region.object_id.clone())
                    .or_default()
                    .extend(region.polygons.iter().cloned());
            }
            per_object
                .into_iter()
                .map(|(object_id, polygons)| (object_id, crate::polygon_ops::union_ex(&polygons)))
                .collect()
        })
        .collect();

    // Build per-layer variant maps (painted chains only).
    let mut variants_per_layer = working
        .iter()
        .map(|s| {
            let mut map = std::collections::BTreeMap::new();
            for r in &s.regions {
                if r.variant_chain.is_empty() {
                    continue;
                }
                map.insert(r.variant_chain.clone(), r.polygons.clone());
            }
            map
        })
        .collect::<Vec<_>>();

    // Input geometry per layer: the full layer cross-section, unioned. The
    // kernel offsets this set as one region; passing the partition's disjoint
    // BASE cells and painted cells as a flat list would offset each hole
    // independently and leave the painted interior inside the enlarged hole
    // un-eroded (ticket 150's second half).
    let input_expolygons_per_layer = working
        .iter()
        .map(|s| {
            let all: Vec<slicer_ir::ExPolygon> = s
                .regions
                .iter()
                .flat_map(|r| r.polygons.iter().cloned())
                .collect();
            crate::polygon_ops::union_ex(&all)
        })
        .collect::<Vec<_>>();

    // Invoke Phase 5 kernel (AC-4: all three config keys read above).
    width_limit::cut_segmented_layers(
        &mut variants_per_layer,
        &input_expolygons_per_layer,
        width_units,
        depth_units,
    )?;

    // Write-back: update painted region polygons (D15: empty result persists).
    for (i, layer_map) in variants_per_layer.iter().enumerate() {
        if i >= working.len() {
            break;
        }
        for region in &mut working[i].regions {
            if region.variant_chain.is_empty() {
                continue;
            }
            if let Some(polys) = layer_map.get(&region.variant_chain) {
                region.polygons = polys.clone();
            }
        }
    }

    // Return the eroded interior to its owning BASE region. For every base,
    // `painted_before - painted_after` is exactly the area the kernel removed
    // from that base's chains; adding it keeps the partition complete and
    // lets the unpainted/interior area print with the object's default
    // filament, matching canonical's parent-region fallback.
    for (layer_index, footprints) in base_footprints.iter().enumerate() {
        let Some(layer) = working.get_mut(layer_index) else {
            break;
        };
        let mut painted_after: std::collections::BTreeMap<
            (String, u64),
            Vec<slicer_ir::ExPolygon>,
        > = std::collections::BTreeMap::new();
        for region in &layer.regions {
            if region.variant_chain.is_empty() {
                continue;
            }
            painted_after
                .entry((region.object_id.clone(), phase5_base_id(region.region_id)))
                .or_default()
                .extend(region.polygons.iter().cloned());
        }
        for ((object_id, base_id), footprint) in footprints {
            if footprint.annotated {
                // Modifier-volume layers keep BASE on the full contours so
                // annotations remain addressable. BASE already covers the
                // erased interior; growing it would double the geometry.
                continue;
            }
            let Some(base_region) = layer.regions.iter_mut().find(|region| {
                region.variant_chain.is_empty()
                    && region.region_id == *base_id
                    && region.object_id == *object_id
            }) else {
                continue;
            };
            let after = painted_after
                .get(&(object_id.clone(), *base_id))
                .cloned()
                .unwrap_or_default();
            let after = crate::polygon_ops::union_ex(&after);
            let returned = crate::polygon_ops::difference_ex(&footprint.painted_before, &after);
            if returned.is_empty() {
                continue;
            }
            let mut grown = base_region.polygons.clone();
            grown.extend(returned);
            base_region.polygons = crate::polygon_ops::union_ex(&grown);
        }
    }

    // Debug-only invariant: Phase 5 partitions area, it never removes it.
    // The ticket-150 defect left the eroded interior unowned, so this would
    // have failed on the real slice, not just on a synthetic fixture.
    #[cfg(debug_assertions)]
    for (layer_index, totals) in phase5_layer_totals.iter().enumerate() {
        let Some(layer) = working.get(layer_index) else {
            break;
        };
        for (object_id, total) in totals {
            let after: Vec<slicer_ir::ExPolygon> = layer
                .regions
                .iter()
                .filter(|region| region.object_id == *object_id)
                .flat_map(|region| region.polygons.iter().cloned())
                .collect();
            let after = crate::polygon_ops::union_ex(&after);
            let total_area: f64 = total.iter().map(crate::polygon_ops::expolygon_area).sum();
            let after_area: f64 = after.iter().map(crate::polygon_ops::expolygon_area).sum();
            let tolerance = (total_area.abs() * 1e-3).max(1.0);
            debug_assert!(
                (total_area - after_area).abs() <= tolerance,
                "Phase 5 area conservation failed on layer {layer_index} object {object_id}: \
                 before {total_area} units^2, after {after_area} units^2"
            );
        }
    }

    Ok(true)
}

// ---------------------------------------------------------------------------
// Per-variant-chain shell-config resolution (packet 207)
// ---------------------------------------------------------------------------
//
// Placeholder-behaviour stubs (Step 1 / TDD RED). These reproduce today's
// behaviour so the crate compiles while the six unit ACs fail on an assertion.
// Step 2 replaces the bodies with the real per-`variant_chain` resolution.

/// Resolved shell parameters for one painted variant chain.
#[allow(dead_code)]
struct ShellParams {
    top: usize,
    bottom: usize,
    width_mm: f32,
    layer_height_mm: f32,
}

/// Find the `RegionKey` whose `object_id` matches and whose `variant_chain`
/// equals `chain_key`. `entries` is a `HashMap`, so the selection is an
/// explicit `min_by_key` on `(global_layer_index, region_id)` — never a
/// first-iteration pick (which would be non-deterministic).
#[allow(dead_code)]
fn region_key_for_chain(
    region_map: &slicer_ir::RegionMapIR,
    object_id: &str,
    chain_key: &[(String, slicer_ir::PaintValue)],
) -> Option<slicer_ir::RegionKey> {
    region_map
        .entries
        .keys()
        .filter(|k| k.object_id == object_id && k.variant_chain == chain_key)
        .min_by_key(|k| (k.global_layer_index, k.region_id))
        .cloned()
}

/// Resolve an extension width value to absolute millimetres, mirroring
/// [`slicer_ir::ConfigView::get_abs_value`] clause for clause over the seven
/// `ConfigValue` variants. `Percent` and percent-form `FloatOrPercent` resolve
/// against `base` only when `base > 0.0`; `Float` and literal-form
/// `FloatOrPercent` are already absolute. `Bool`/`Int`/`String`/`List` and a
/// missing key yield `None` (canonical `get_abs_value` deliberately does not
/// coerce `Int`). Result is cast to `f32` at the boundary.
#[allow(dead_code)]
fn ext_abs_mm(cfg: &slicer_ir::ResolvedConfig, key: &str, base: f32) -> Option<f32> {
    let base = base as f64;
    // Per-filament envelope (canonical `coFloats` wire): `ConfigView::get_abs_value`
    // resolves a `List` through its first element; mirror that clause here.
    let value = match cfg.extensions.get(key)? {
        slicer_ir::ConfigValue::List(items) => items.first()?,
        other => other,
    };
    match value {
        slicer_ir::ConfigValue::Percent(p) => {
            if base > 0.0 {
                Some((p / 100.0 * base) as f32)
            } else {
                None
            }
        }
        slicer_ir::ConfigValue::FloatOrPercent { value, is_percent } => {
            if *is_percent {
                if base > 0.0 {
                    Some((value / 100.0 * base) as f32)
                } else {
                    None
                }
            } else {
                Some(*value as f32)
            }
        }
        slicer_ir::ConfigValue::Float(f) => Some(*f as f32),
        _ => None,
    }
}

/// Derive shell parameters from a single `ResolvedConfig`.
#[allow(dead_code)]
fn shell_params_from_config(cfg: &slicer_ir::ResolvedConfig) -> ShellParams {
    // Nozzle diameter: read from the extension bucket, falling back to the
    // file-local machine default when absent or non-positive (preserving
    // today's behaviour rather than silently substituting `0.0`).
    let nozzle_diameter = ext_abs_mm(cfg, "nozzle_diameter", 0.0)
        .filter(|v| *v > 0.0)
        .unwrap_or(DEFAULT_NOZZLE_DIAMETER_MM);
    // `line_width`'s zero auto sentinel expands to canonical
    // `Flow::auto_extrusion_width` (`Flow.cpp`): `1.125 * nozzle_diameter`.
    // `RoleWidthContext::line_width` must hold the already-expanded base
    // width (see `resolve_role_width`'s zero-role-width fall-through).
    let line_width = if cfg.line_width > 0.0 {
        cfg.line_width as f32
    } else {
        1.125 * nozzle_diameter
    };
    let ctx = crate::flow::RoleWidthContext {
        line_width,
        nozzle_diameter,
        initial_layer_line_width: slicer_ir::resolved_config::resolve_initial_layer_line_width_mm(
            cfg.initial_layer_line_width,
            nozzle_diameter,
        ),
        outer_wall_line_width: ext_abs_mm(cfg, "outer_wall_line_width", nozzle_diameter)
            .unwrap_or(0.0),
        inner_wall_line_width: ext_abs_mm(cfg, "inner_wall_line_width", nozzle_diameter)
            .unwrap_or(0.0),
        bridge_line_width: ext_abs_mm(cfg, "bridge_line_width", nozzle_diameter).unwrap_or(0.0),
        ..Default::default()
    };
    let width_mm =
        crate::flow::resolve_role_width(slicer_ir::ExtrusionRole::OuterWall, false, false, &ctx);
    ShellParams {
        top: cfg.top_shell_layers as usize,
        bottom: cfg.bottom_shell_layers as usize,
        width_mm,
        // `cfg.layer_height` is `f64` (Z-formula precision); cast to `f32`
        // here — shell-window math uses it as a thickness, not as a Z-plane
        // coordinate, so f32 precision is sufficient.
        layer_height_mm: cfg.layer_height as f32,
    }
}

/// Resolve shell parameters for a painted variant chain. Ladder: the painted
/// chain's interned config → the object's BASE chain (`&[]`) → the terminal
/// `ResolvedConfig::default()` (top=3, bottom=3, width=1.125*0.4=0.45,
/// layer_height=0.2). Both lookup tiers go through `region_key_for_chain`.
#[allow(dead_code)]
fn resolve_shell_params(
    region_map: &slicer_ir::RegionMapIR,
    object_id: &str,
    chain_key: &[(String, slicer_ir::PaintValue)],
) -> ShellParams {
    region_key_for_chain(region_map, object_id, chain_key)
        .or_else(|| region_key_for_chain(region_map, object_id, &[]))
        .map(|k| shell_params_from_config(region_map.config_for(&k)))
        .unwrap_or_else(|| shell_params_from_config(&slicer_ir::ResolvedConfig::default()))
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod driver_v2_tests {
    use super::*;
    use slicer_ir::{
        BoundingBox3, ConfigDelta, ConfigValue, ExPolygon, FacetPaintData, IndexedTriangleSet,
        ModifierVolume, ObjectConfig, ObjectMesh, PaintLayer, PaintSemantic, PaintStroke,
        PaintValue, Point2, Point3, Polygon, RegionKey, RegionMapIR, RegionPlan, SliceIR,
        SlicedRegion, Transform3d, CURRENT_MESH_IR_SCHEMA_VERSION,
        CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
    };
    use std::sync::Arc;

    fn identity_transform() -> Transform3d {
        Transform3d {
            matrix: [
                1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        }
    }

    fn default_build_volume() -> BoundingBox3 {
        BoundingBox3 {
            min: Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            max: Point3 {
                x: 250.0,
                y: 210.0,
                z: 220.0,
            },
        }
    }

    fn empty_mesh() -> slicer_ir::MeshIR {
        slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: Vec::new(),
            build_volume: default_build_volume(),
        }
    }

    fn mesh_with_no_paint() -> slicer_ir::MeshIR {
        slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: slicer_ir::IndexedTriangleSet {
                    vertices: vec![
                        Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 1.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 0.5,
                            y: 1.0,
                            z: 0.0,
                        },
                    ],
                    indices: vec![0, 1, 2],
                },
                transform: identity_transform(),
                config: ObjectConfig {
                    data: std::collections::HashMap::new(),
                },
                modifier_volumes: Vec::new(),
                paint_data: None,
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        }
    }

    fn mesh_with_paint(value: PaintValue) -> slicer_ir::MeshIR {
        slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: slicer_ir::IndexedTriangleSet {
                    vertices: vec![
                        Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 1.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 0.5,
                            y: 1.0,
                            z: 1.0,
                        },
                    ],
                    indices: vec![0, 1, 2],
                },
                transform: identity_transform(),
                config: ObjectConfig {
                    data: std::collections::HashMap::new(),
                },
                modifier_volumes: Vec::new(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        facet_values: vec![Some(value)],
                        strokes: Vec::new(),
                    }],
                }),
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        }
    }

    fn one_layer_slice_ir() -> Vec<SliceIR> {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };
        let region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 {
                            x: u(0.0),
                            y: u(0.0),
                        },
                        Point2 {
                            x: u(1.0),
                            y: u(0.0),
                        },
                        Point2 {
                            x: u(1.0),
                            y: u(1.0),
                        },
                        Point2 {
                            x: u(0.0),
                            y: u(1.0),
                        },
                    ],
                },
                holes: Vec::new(),
            }],
            ..Default::default()
        };
        vec![SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![region],
        }]
    }

    fn empty_region_map() -> RegionMapIR {
        RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries: std::collections::HashMap::new(),
            configs: Vec::new(),
        }
    }

    fn region_map_with_base_entry() -> RegionMapIR {
        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj1".to_string(),
                region_id: 0u64,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj1".to_string(),
                region_id: 0u64,
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
            },
            RegionPlan::default(),
        );
        RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![slicer_ir::ResolvedConfig::default()],
        }
    }

    // ---- AC-N2 short-circuit tests ----------------------------------------

    /// AC-N2 (1): empty mesh → return input slice_ir unchanged.
    #[test]
    fn driver_v2_empty_mesh_returns_input_slice_ir() {
        let mesh = Arc::new(empty_mesh());
        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        assert!(
            mesh.objects.is_empty(),
            "fixture must exercise the empty-mesh branch"
        );
        assert_eq!(slice.len(), 1, "fixture must contain one layer");
        assert!(
            !slice[0].regions.is_empty(),
            "fixture must contain a region"
        );
        assert!(
            !slice[0].regions[0].polygons.is_empty(),
            "fixture must contain a polygon"
        );

        let result = execute_paint_segmentation(mesh, slice.clone(), rmap).unwrap();
        // Must be pointer-equal (same Arc content) or structurally equal.
        assert_eq!(
            result.len(),
            slice.len(),
            "short-circuit: length must match input"
        );
        assert_eq!(result[0].global_layer_index, 0);
        assert_eq!(result[0].regions.len(), slice[0].regions.len());
        assert_eq!(result[0].regions[0].polygons, slice[0].regions[0].polygons);
    }

    /// AC-N2 (2): mesh has objects but no PaintLayer has any Some/strokes → short-circuit.
    #[test]
    fn driver_v2_no_paint_data_short_circuits() {
        let mesh = Arc::new(mesh_with_no_paint());
        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        assert_eq!(mesh.objects.len(), 1, "fixture must contain one object");
        assert!(
            mesh.objects[0].paint_data.is_none(),
            "fixture must contain no paint data"
        );
        assert_eq!(slice.len(), 1, "fixture must contain one layer");
        assert!(
            !slice[0].regions.is_empty(),
            "fixture must contain a region"
        );
        assert!(
            !slice[0].regions[0].polygons.is_empty(),
            "fixture must contain a polygon"
        );

        let result = execute_paint_segmentation(mesh, slice.clone(), rmap).unwrap();
        assert_eq!(result.len(), slice.len());
        // Regions must be unchanged (short-circuit path, no mutation).
        assert_eq!(result[0].regions.len(), slice[0].regions.len());
        assert_eq!(result[0].regions[0].polygons, slice[0].regions[0].polygons);
    }

    /// AC-N2 (3): region_map.entries is empty → short-circuit.
    #[test]
    fn driver_v2_empty_region_map_short_circuits() {
        let mesh = Arc::new(mesh_with_paint(PaintValue::ToolIndex(1)));
        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(empty_region_map());

        assert_eq!(mesh.objects.len(), 1, "fixture must contain one object");
        assert!(
            mesh.objects[0].paint_data.is_some(),
            "fixture must contain paint data"
        );
        assert!(
            rmap.entries.is_empty(),
            "fixture must contain no region entries"
        );
        assert_eq!(slice.len(), 1, "fixture must contain one layer");
        assert!(
            !slice[0].regions.is_empty(),
            "fixture must contain a region"
        );
        assert!(
            !slice[0].regions[0].polygons.is_empty(),
            "fixture must contain a polygon"
        );

        let result = execute_paint_segmentation(mesh, slice.clone(), rmap).unwrap();
        assert_eq!(result.len(), slice.len());
        assert_eq!(result[0].regions.len(), slice[0].regions.len());
        assert_eq!(result[0].regions[0].polygons, slice[0].regions[0].polygons);
    }

    /// AC-11: five disjoint squares make the intersection/subtraction oracle
    /// literal: A=M1+F, B=M1, C=M2+F, D=F, E=BASE. No compositor is used here.
    #[test]
    #[cfg(feature = "host-algos")]
    fn declared_region_split_composition_preserves_ordered_chains() {
        use std::collections::BTreeMap;

        let square = |x: f32| ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2::from_mm(x, 0.0),
                    Point2::from_mm(x + 2.0, 0.0),
                    Point2::from_mm(x + 2.0, 2.0),
                    Point2::from_mm(x, 2.0),
                ],
            },
            holes: vec![],
        };
        let squares: Vec<_> = [0.0, 4.0, 8.0, 12.0, 16.0]
            .into_iter()
            .map(square)
            .collect();
        let material = |tool| vec![("material".to_owned(), PaintValue::ToolIndex(tool))];
        let fuzzy = vec![("fuzzy_skin".to_owned(), PaintValue::Flag(true))];
        // Approved shared identity: a chain is ordered by
        // `(region-split priority, semantic name)`, so `material` (100) comes
        // before `fuzzy_skin` (200) even though "fuzzy_skin" sorts first by
        // name. See ADR-0018 § Shared priority/name chain identity.
        let overlap = |tool| {
            vec![
                ("material".to_owned(), PaintValue::ToolIndex(tool)),
                ("fuzzy_skin".to_owned(), PaintValue::Flag(true)),
            ]
        };
        let expected_mixed = BTreeMap::from([
            (vec![], vec![squares[4].clone()]),
            (fuzzy.clone(), vec![squares[3].clone()]),
            (material(1), vec![squares[1].clone()]),
            (overlap(1), vec![squares[0].clone()]),
            (overlap(2), vec![squares[2].clone()]),
        ]);
        let expected_material = BTreeMap::from([
            (vec![], vec![squares[3].clone(), squares[4].clone()]),
            (material(1), vec![squares[0].clone(), squares[1].clone()]),
            (material(2), vec![squares[2].clone()]),
        ]);
        let expected_fuzzy = BTreeMap::from([
            (vec![], vec![squares[1].clone(), squares[4].clone()]),
            (
                fuzzy.clone(),
                vec![squares[0].clone(), squares[2].clone(), squares[3].clone()],
            ),
        ]);

        // Open vertical walls avoid top/bottom default-tool projection. Every
        // wall of a square has the same value, so its Voronoi output is square.
        let mut walls = IndexedTriangleSet::default();
        for x in [0.0_f32, 4.0, 8.0, 12.0, 16.0] {
            let base = walls.vertices.len() as u32;
            for z in [0.0, 1.0] {
                for (dx, y) in [(0.0, 0.0), (2.0, 0.0), (2.0, 2.0), (0.0, 2.0)] {
                    walls.vertices.push(Point3 { x: x + dx, y, z });
                }
            }
            for k in 0..4 {
                let a = base + k;
                let b = base + (k + 1) % 4;
                walls.indices.extend([a, b, b + 4, a, b + 4, a + 4]);
            }
        }
        let layer = |semantic, values: [Option<PaintValue>; 5]| PaintLayer {
            semantic,
            facet_values: values
                .into_iter()
                .flat_map(|value| std::iter::repeat_n(value, 8))
                .collect(),
            strokes: vec![],
        };
        let material_layer = layer(
            PaintSemantic::Material,
            [
                Some(PaintValue::ToolIndex(1)),
                Some(PaintValue::ToolIndex(1)),
                Some(PaintValue::ToolIndex(2)),
                None,
                None,
            ],
        );
        let fuzzy_layer = layer(
            PaintSemantic::FuzzySkin,
            [
                Some(PaintValue::Flag(true)),
                None,
                Some(PaintValue::Flag(true)),
                Some(PaintValue::Flag(true)),
                None,
            ],
        );
        let annotation_values = [None, None, None, None, Some(PaintValue::Flag(true))];
        let support_layer = layer(PaintSemantic::SupportEnforcer, annotation_values.clone());
        let seam_semantic = PaintSemantic::Custom("seam_enforcer".to_owned());
        let seam_layer = layer(seam_semantic.clone(), annotation_values);
        let undeclared_layer = layer(
            PaintSemantic::Custom("undeclared_axis".to_owned()),
            std::array::from_fn(|_| Some(PaintValue::ToolIndex(9))),
        );
        let mut modifier_mesh = IndexedTriangleSet {
            vertices: walls.vertices[32..40].to_vec(),
            indices: walls.indices[96..120].iter().map(|i| i - 32).collect(),
        };
        modifier_mesh
            .indices
            .extend([0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7]);

        let slice = Arc::new(vec![SliceIR {
            regions: vec![SlicedRegion {
                object_id: "obj1".to_owned(),
                polygons: squares.clone(),
                ..Default::default()
            }],
            ..one_layer_slice_ir().remove(0)
        }]);
        // Ignore only vertex starting index and redundant collinear points;
        // polygon coordinates, components, winding, and holes remain observable.
        let canonical_ring = |polygon: &Polygon| {
            let points = &polygon.points;
            let mut ring: Vec<_> = (0..points.len())
                .filter_map(|i| {
                    let a = points[(i + points.len() - 1) % points.len()];
                    let b = points[i];
                    let c = points[(i + 1) % points.len()];
                    let cross = (b.x - a.x) as i128 * (c.y - b.y) as i128
                        - (b.y - a.y) as i128 * (c.x - b.x) as i128;
                    (cross != 0).then_some((b.x, b.y))
                })
                .collect();
            if let Some((start, _)) = ring.iter().enumerate().min_by_key(|(_, p)| **p) {
                ring.rotate_left(start);
            }
            ring
        };
        let canonical_polys = |polys: &[ExPolygon]| {
            let mut result: Vec<_> = polys
                .iter()
                .map(|poly| {
                    let mut holes: Vec<_> = poly.holes.iter().map(&canonical_ring).collect();
                    holes.sort();
                    (canonical_ring(&poly.contour), holes)
                })
                .collect();
            result.sort();
            result
        };

        for (paint_layers, expected, annotations) in [
            (vec![material_layer.clone()], expected_material, false),
            (vec![fuzzy_layer.clone()], expected_fuzzy, false),
            (
                vec![material_layer.clone(), fuzzy_layer.clone()],
                expected_mixed.clone(),
                false,
            ),
            (
                vec![
                    undeclared_layer,
                    support_layer,
                    seam_layer,
                    material_layer,
                    fuzzy_layer,
                ],
                expected_mixed,
                true,
            ),
        ] {
            let mut mesh = mesh_with_no_paint();
            let object = &mut mesh.objects[0];
            object.mesh = walls.clone();
            object.paint_data = Some(FacetPaintData {
                layers: paint_layers,
            });
            if annotations {
                object.modifier_volumes.push(ModifierVolume::new(
                    "support-on-residual".to_owned(),
                    modifier_mesh.clone(),
                    ConfigDelta {
                        fields: Default::default(),
                    },
                    0,
                    slicer_ir::ModifierKind::SupportEnforcer,
                ));
            }
            let mut rmap = empty_region_map();
            rmap.configs.push(slicer_ir::ResolvedConfig::default());
            // These literal RegionMapping outputs are the declaration authority;
            // annotation-only and undeclared paint have deliberately no keys.
            for chain in [
                vec![],
                fuzzy.clone(),
                material(1),
                material(2),
                overlap(1),
                overlap(2),
            ] {
                rmap.entries.insert(
                    RegionKey {
                        object_id: "obj1".to_owned(),
                        variant_chain: chain,
                        ..Default::default()
                    },
                    RegionPlan::default(),
                );
            }
            let result = execute_paint_segmentation(Arc::new(mesh), slice.clone(), Arc::new(rmap))
                .expect("declared paint segmentation");
            assert_eq!(result.len(), 1);
            let actual: BTreeMap<_, _> = result[0]
                .regions
                .iter()
                .map(|region| {
                    (
                        region.variant_chain.clone(),
                        canonical_polys(&region.polygons),
                    )
                })
                .collect();
            let expected: BTreeMap<_, _> = expected
                .iter()
                .map(|(chain, polys)| (chain.clone(), canonical_polys(polys)))
                .collect();
            assert_eq!(
                actual, expected,
                "literal partition; annotations={annotations}"
            );
            assert_eq!(
                result[0].regions.len(),
                expected.len(),
                "no duplicate chains"
            );
            for region in &result[0].regions {
                // Independently declared `(priority, name)` roster: chain pairs
                // must ascend by that order, never by raw name.
                let rank = |name: &str| match name {
                    "material" => 100_u32,
                    "fuzzy_skin" => 200,
                    other => panic!("undeclared axis {other}"),
                };
                assert!(region
                    .variant_chain
                    .windows(2)
                    .all(|pair| rank(&pair[0].0) < rank(&pair[1].0)));
                if annotations && region.variant_chain.is_empty() {
                    for semantic in [PaintSemantic::SupportEnforcer, seam_semantic.clone()] {
                        assert_eq!(
                            region.segment_annotations.get(&semantic),
                            Some(&vec![vec![Some(PaintValue::Flag(true)); 4]]),
                            "annotation stays on BASE: {semantic:?}"
                        );
                    }
                } else if annotations {
                    // Seam routing records unpainted edges explicitly; only E
                    // carries seam paint. Support remains BASE-only.
                    assert_eq!(
                        region.segment_annotations,
                        std::collections::HashMap::from([(
                            seam_semantic.clone(),
                            vec![vec![None; 4]],
                        )]),
                        "painted squares have no support or seam-painted edges"
                    );
                } else {
                    assert!(region.segment_annotations.is_empty());
                }
            }
        }
    }

    // ---- Full-pipeline tests (require kernel; #[ignore] for AC-12 stubs) ---

    /// AC-12 (b)(d): synthetic 1-layer SliceIR + 1-object MeshIR with 1 painted facet.
    /// Expected: result has ≥ 1 SlicedRegion; painted variant_chain entry is present.
    ///
    /// TODO: setting up a valid MMU_Graph from a single painted triangle that produces
    /// non-degenerate Voronoi regions requires carefully constructed geometry.
    /// Stubbed until the Step 11 prepass wiring validates end-to-end geometry.
    #[test]
    #[ignore = "TODO(step 11): requires non-degenerate painted triangle geometry for MMU_Graph"]
    fn driver_v2_synthetic_painted_facet_emits_sliced_region() {
        let mesh = Arc::new(mesh_with_paint(PaintValue::ToolIndex(1)));
        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).unwrap();
        assert_eq!(result.len(), 1);
        // AC-12(d): count == |base_regions| * |variant_chains| = 1 * 2 = 2.
        assert_eq!(
            result[0].regions.len(),
            2,
            "expected 2 regions: BASE + painted variant"
        );
        // AC-12(b): painted chain polygons must be non-empty.
        let painted = result[0]
            .regions
            .iter()
            .find(|r| r.variant_chain == vec![("material".to_string(), PaintValue::ToolIndex(1))]);
        assert!(painted.is_some(), "painted variant region must be present");
        assert!(
            !painted.unwrap().polygons.is_empty(),
            "painted variant polygons must not be empty"
        );
    }

    /// AC-12 (e): two variant chains should have disjoint polygon sets.
    ///
    /// TODO: requires same geometry fix as above.
    #[test]
    #[ignore = "TODO(step 11): requires non-degenerate painted geometry for disjointness check"]
    fn driver_v2_disjoint_variant_polygons() {
        use crate::polygon_ops::intersection_ex;

        let mesh = Arc::new(mesh_with_paint(PaintValue::ToolIndex(1)));
        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).unwrap();
        assert!(result[0].regions.len() >= 2);

        // All pairs of regions must have disjoint polygon sets.
        let regions = &result[0].regions;
        for i in 0..regions.len() {
            for j in (i + 1)..regions.len() {
                let overlap = intersection_ex(&regions[i].polygons, &regions[j].polygons);
                assert!(
                    overlap.is_empty(),
                    "regions[{i}] and regions[{j}] have overlapping polygons"
                );
            }
        }
    }

    // ---- Step 10 / D14 invariant test ----------------------------------------

    /// D14 invariant: modifier-volume SupportEnforcer annotations go to the BASE
    /// chain's `segment_annotations` only, NOT to painted variant chains.
    ///
    /// Geometry setup is non-trivial (requires a mesh that survives the Voronoi
    /// pipeline to produce both a BASE and a painted chain). Ignored until the
    /// Step 14 cube exercise provides concrete sliceable geometry.
    ///
    /// TODO(step 14): replace ignore with a real 1mm cube + SupportEnforcer modifier
    /// that produces both a BASE chain and a ToolIndex(1) chain, then assert
    /// base.segment_annotations[SupportEnforcer].is_non_empty() and
    /// painted.segment_annotations[SupportEnforcer].is_empty().
    #[test]
    #[ignore = "TODO(step 14): cube exercise needed for non-degenerate BASE+painted chain geometry"]
    fn driver_v2_routes_modifier_volume_to_base_segment_annotations_only() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };

        // Build a 1×1×1 mm SupportEnforcer cube modifier volume.
        let mv_mesh = IndexedTriangleSet {
            vertices: vec![
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 0.0,
                },
                Point3 {
                    x: 1.0,
                    y: 1.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 0.0,
                },
                Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 1.0,
                },
                Point3 {
                    x: 1.0,
                    y: 0.0,
                    z: 1.0,
                },
                Point3 {
                    x: 1.0,
                    y: 1.0,
                    z: 1.0,
                },
                Point3 {
                    x: 0.0,
                    y: 1.0,
                    z: 1.0,
                },
            ],
            indices: vec![
                0, 2, 1, 0, 3, 2, 4, 5, 6, 4, 6, 7, 0, 1, 5, 0, 5, 4, 2, 3, 7, 2, 7, 6, 0, 4, 7, 0,
                7, 3, 1, 2, 6, 1, 6, 5,
            ],
        };
        // Keep the fixture on the typed ModifierVolume construction path.
        let mv = ModifierVolume::new(
            "mv1".to_string(),
            mv_mesh,
            ConfigDelta {
                fields: std::collections::HashMap::new(),
            },
            0,
            slicer_ir::ModifierKind::SupportEnforcer,
        );

        // Build a mesh with the modifier volume AND a painted facet (ToolIndex(1)).
        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: IndexedTriangleSet {
                    vertices: vec![
                        Point3 {
                            x: 0.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 1.0,
                            y: 0.0,
                            z: 0.0,
                        },
                        Point3 {
                            x: 0.5,
                            y: 1.0,
                            z: 1.0,
                        },
                    ],
                    indices: vec![0, 1, 2],
                },
                transform: Transform3d {
                    matrix: [
                        1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0,
                        1.0,
                    ],
                },
                config: ObjectConfig {
                    data: std::collections::HashMap::new(),
                },
                modifier_volumes: vec![mv],
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        facet_values: vec![Some(PaintValue::ToolIndex(1))],
                        strokes: Vec::new(),
                    }],
                }),
                ..Default::default()
            }],
            build_volume: BoundingBox3 {
                min: Point3 {
                    x: 0.0,
                    y: 0.0,
                    z: 0.0,
                },
                max: Point3 {
                    x: 250.0,
                    y: 210.0,
                    z: 220.0,
                },
            },
        });

        // SliceIR: one layer at z=0.5 with a BASE region and a painted variant region.
        let base_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 {
                            x: u(0.0),
                            y: u(0.0),
                        },
                        Point2 {
                            x: u(1.0),
                            y: u(0.0),
                        },
                        Point2 {
                            x: u(1.0),
                            y: u(1.0),
                        },
                        Point2 {
                            x: u(0.0),
                            y: u(1.0),
                        },
                    ],
                },
                holes: Vec::new(),
            }],
            variant_chain: vec![],
            ..Default::default()
        };
        let painted_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: vec![ExPolygon {
                contour: Polygon {
                    points: vec![
                        Point2 {
                            x: u(0.2),
                            y: u(0.2),
                        },
                        Point2 {
                            x: u(0.8),
                            y: u(0.2),
                        },
                        Point2 {
                            x: u(0.8),
                            y: u(0.8),
                        },
                        Point2 {
                            x: u(0.2),
                            y: u(0.8),
                        },
                    ],
                },
                holes: Vec::new(),
            }],
            variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
            ..Default::default()
        };
        let slice = Arc::new(vec![SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![base_region, painted_region],
        }]);

        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).unwrap();
        assert_eq!(result.len(), 1);

        // Find BASE and painted regions in the result.
        let base = result[0]
            .regions
            .iter()
            .find(|r| r.variant_chain.is_empty());
        let painted = result[0]
            .regions
            .iter()
            .find(|r| !r.variant_chain.is_empty());

        assert!(base.is_some(), "BASE chain region must exist");
        assert!(painted.is_some(), "painted chain region must exist");

        let base = base.unwrap();
        let painted = painted.unwrap();

        // D14 (a): BASE chain must have SupportEnforcer annotations (modifier-volume overlaps layer).
        let base_ann = base
            .segment_annotations
            .get(&PaintSemantic::SupportEnforcer);
        assert!(
            base_ann.is_some()
                && base_ann
                    .unwrap()
                    .iter()
                    .any(|p| p.iter().any(|s| s.is_some())),
            "BASE chain must have non-empty SupportEnforcer segment_annotations"
        );

        // D14 (b): painted chain must NOT have SupportEnforcer annotations.
        let painted_ann = painted
            .segment_annotations
            .get(&PaintSemantic::SupportEnforcer);
        assert!(
            painted_ann.is_none()
                || painted_ann
                    .unwrap()
                    .iter()
                    .all(|p| p.iter().all(|s| s.is_none())),
            "painted chain must NOT receive modifier-volume SupportEnforcer annotations (D14)"
        );
    }

    // ---- Phase 5 driver-level test (AC-N3) -----------------------------------

    /// AC-N3: `interlocking_beam = true` with nonzero width/depth → Phase 5 skipped.
    ///
    /// Proves that `run_phase5_width_limit` returns `Ok(false)` and leaves
    /// `working` unchanged when `mmu_segmented_region_interlocking_beam = true`.
    #[test]
    #[cfg(feature = "host-algos")]
    fn interlocking_beam_true_skips_phase5_driver() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };

        // ResolvedConfig with beam=true and nonzero width/depth.
        let cfg = slicer_ir::ResolvedConfig {
            mmu_segmented_region_max_width: 2.0,
            mmu_segmented_region_interlocking_depth: 0.5,
            mmu_segmented_region_interlocking_beam: true,
            ..slicer_ir::ResolvedConfig::default()
        };

        // RegionMapIR with one painted-chain entry using the custom config.
        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj1".to_string(),
                region_id: 0u64,
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
            },
            RegionPlan::default(), // ConfigId(0) resolves to `cfg` above
        );
        let region_map = slicer_ir::RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![cfg],
        };

        // One layer with one painted region.
        let painted_polys = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(1.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(1.0),
                        y: u(1.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(1.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];
        let mut working = vec![SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![SlicedRegion {
                object_id: "obj1".to_string(),
                region_id: 1u64,
                polygons: painted_polys.clone(),
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
                ..Default::default()
            }],
        }];
        let working_snapshot = working.clone();

        // Phase 5 must be skipped when beam=true.
        let invoked = super::run_phase5_width_limit(&mut working, &region_map)
            .expect("run_phase5_width_limit must not error");
        assert!(!invoked, "beam=true must skip Phase 5 (return false)");

        // working must be byte-for-byte identical to the pre-call snapshot.
        assert_eq!(
            working, working_snapshot,
            "beam=true must leave working unmodified"
        );
    }

    /// Ticket 150: Phase 5 must return the eroded interior to BASE instead of
    /// letting it belong to no region.
    ///
    /// Geometry: a 10 mm layer partitioned into a BASE ring and a centered
    /// 2 mm painted square. A 2 mm width limit erodes the painted square to
    /// empty; the fix grows BASE back to the full 10 mm contour (canonical's
    /// parent-region fallback) and keeps the per-object area conserved.
    #[test]
    #[cfg(feature = "host-algos")]
    fn width_limit_returns_eroded_interior_to_base() {
        let square = |x0: i64, y0: i64, x1: i64, y1: i64| ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: x0, y: y0 },
                    Point2 { x: x1, y: y0 },
                    Point2 { x: x1, y: y1 },
                    Point2 { x: x0, y: y1 },
                ],
            },
            holes: Vec::new(),
        };

        let full = square(0, 0, 100_000, 100_000);
        let painted = square(40_000, 40_000, 60_000, 60_000);
        let base_ring = crate::polygon_ops::difference_ex(&[full.clone()], &[painted.clone()]);
        let chain = vec![("material".to_string(), PaintValue::ToolIndex(1))];
        let painted_region_id = super::paint_variant_region_id(0, &chain);

        let mut working = vec![SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![
                SlicedRegion {
                    object_id: "obj1".to_string(),
                    region_id: 0u64,
                    polygons: base_ring,
                    variant_chain: vec![],
                    ..Default::default()
                },
                SlicedRegion {
                    object_id: "obj1".to_string(),
                    region_id: painted_region_id,
                    polygons: vec![painted],
                    variant_chain: chain.clone(),
                    ..Default::default()
                },
            ],
        }];

        let cfg = slicer_ir::ResolvedConfig {
            mmu_segmented_region_max_width: 2.0,
            ..slicer_ir::ResolvedConfig::default()
        };
        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj1".to_string(),
                region_id: 0u64,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj1".to_string(),
                region_id: painted_region_id,
                variant_chain: chain,
            },
            RegionPlan::default(),
        );
        let region_map = slicer_ir::RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![cfg],
        };

        let invoked = super::run_phase5_width_limit(&mut working, &region_map)
            .expect("run_phase5_width_limit must not error");
        assert!(invoked, "nonzero width must invoke Phase 5");

        let painted_after = working[0]
            .regions
            .iter()
            .find(|region| !region.variant_chain.is_empty())
            .expect("painted region must persist");
        assert!(
            painted_after.polygons.is_empty(),
            "the centered 2 mm paint is inside the 2 mm erosion and must be emptied"
        );

        let base_after = working[0]
            .regions
            .iter()
            .find(|region| region.variant_chain.is_empty())
            .expect("BASE region must persist");
        let base_area: f64 = base_after
            .polygons
            .iter()
            .map(crate::polygon_ops::expolygon_area)
            .sum();
        let full_area: f64 = crate::polygon_ops::expolygon_area(&full);
        let tolerance = full_area * 1e-6;
        assert!(
            (base_area - full_area).abs() <= tolerance,
            "BASE must absorb the eroded painted area: expected ~{full_area}, got {base_area}"
        );

        let layer_area: f64 = working[0]
            .regions
            .iter()
            .flat_map(|region| region.polygons.iter())
            .map(crate::polygon_ops::expolygon_area)
            .sum();
        assert!(
            (layer_area - full_area).abs() <= tolerance,
            "Phase 5 must conserve layer area: expected ~{full_area}, got {layer_area}"
        );
    }

    /// Two objects can share base id `0`; their eroded footprints must stay
    /// separate. The driver keys the capture by `(object_id, base_region_id)`,
    /// so each BASE absorbs only its own object's removed paint. A base-id-only
    /// key would add both squares to both BASE regions (and the debug area
    /// assertion would see 104 mm² on a 100 mm² layer).
    #[test]
    #[cfg(feature = "host-algos")]
    fn width_limit_returns_interior_to_each_objects_base() {
        let square = |x0: i64, y0: i64, x1: i64, y1: i64| ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 { x: x0, y: y0 },
                    Point2 { x: x1, y: y0 },
                    Point2 { x: x1, y: y1 },
                    Point2 { x: x0, y: y1 },
                ],
            },
            holes: Vec::new(),
        };
        let chain = vec![("material".to_string(), PaintValue::ToolIndex(1))];
        let painted_region_id = super::paint_variant_region_id(0, &chain);
        let object_regions = |object_id: &str, x_offset: i64| {
            let full = square(x_offset, 0, x_offset + 100_000, 100_000);
            let painted = square(x_offset + 40_000, 40_000, x_offset + 60_000, 60_000);
            vec![
                SlicedRegion {
                    object_id: object_id.to_string(),
                    region_id: 0u64,
                    polygons: crate::polygon_ops::difference_ex(
                        &[full.clone()],
                        &[painted.clone()],
                    ),
                    variant_chain: vec![],
                    ..Default::default()
                },
                SlicedRegion {
                    object_id: object_id.to_string(),
                    region_id: painted_region_id,
                    polygons: vec![painted],
                    variant_chain: chain.clone(),
                    ..Default::default()
                },
            ]
        };
        let mut working = vec![SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: [object_regions("obj_a", 0), object_regions("obj_b", 200_000)].concat(),
        }];

        let cfg = slicer_ir::ResolvedConfig {
            mmu_segmented_region_max_width: 2.0,
            ..slicer_ir::ResolvedConfig::default()
        };
        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj_a".to_string(),
                region_id: 0u64,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        let region_map = slicer_ir::RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![cfg],
        };

        super::run_phase5_width_limit(&mut working, &region_map)
            .expect("run_phase5_width_limit must not error");

        let full_area = crate::polygon_ops::expolygon_area(&square(0, 0, 100_000, 100_000));
        let tolerance = full_area * 1e-6;
        for object_id in ["obj_a", "obj_b"] {
            let base = working[0]
                .regions
                .iter()
                .find(|region| region.variant_chain.is_empty() && region.object_id == object_id)
                .expect("each object keeps its BASE region");
            let area: f64 = base
                .polygons
                .iter()
                .map(crate::polygon_ops::expolygon_area)
                .sum();
            assert!(
                (area - full_area).abs() <= tolerance,
                "{object_id} BASE must grow only by its own eroded paint: \
                 expected ~{full_area}, got {area}"
            );
        }
    }

    // ---- None facets retain BASE identity with a nondefault extruder ---------

    /// docs/01_system_architecture.md's Variant-Chain Region Splitting contract:
    /// a genuinely-unpainted facet contributes no painted value, even when the
    /// object's base extruder is nonzero. The former AC-G7 synthetic tool-chain
    /// expectation predated Step 14 and contradicted this BASE identity contract.
    ///
    /// Geometry: two horizontal triangles at opposite ends of the Z axis so that
    /// both are captured in the single slab built around layer z=0.5 mm.
    ///  - Triangle 0 (indices 0–2): top face at z=1 mm, explicitly painted ToolIndex(1).
    ///    Ensures `mesh_has_any_paint` does NOT short-circuit.
    ///  - Triangle 1 (indices 3–5): bottom face at z=0 mm, facet_values=None.
    ///    Remains BASE despite extruder 3 (stored as 0-indexed 2 in object config).
    ///
    /// After execute_paint_segmentation + Phase 6 slab projection the output must
    /// contain BASE residual geometry and the explicitly painted ToolIndex(1),
    /// with neither a synthetic ToolIndex(2) nor a hardcoded ToolIndex(0) chain.
    #[test]
    #[cfg(feature = "host-algos")]
    fn unpainted_facets_keep_base_identity_with_nondefault_extruder() {
        // --- mesh ----------------------------------------------------------------
        // Top face (z=1 mm): CCW from above → normal.z > 0 (top-facing).
        // nz = (v1.x-v0.x)*(v2.y-v0.y) - (v1.y-v0.y)*(v2.x-v0.x)
        //    = (1-0)*(1-0) - (0-0)*(0-0) = 1 > 0 ✓
        let top_v0 = Point3 {
            x: 0.0,
            y: 0.0,
            z: 1.0,
        };
        let top_v1 = Point3 {
            x: 1.0,
            y: 0.0,
            z: 1.0,
        };
        let top_v2 = Point3 {
            x: 0.0,
            y: 1.0,
            z: 1.0,
        };

        // Bottom face (z=0 mm): CW from above → normal.z < 0 (bottom-facing).
        // nz = (0-0)*(0-0) - (1-0)*(1-0) = -1 < 0 ✓
        let bot_v0 = Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let bot_v1 = Point3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
        let bot_v2 = Point3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        };

        let mut config_data = std::collections::HashMap::new();
        // OrcaSlicer base extruder 3 → loader stores 0-indexed Int(2).
        config_data.insert("extruder".to_string(), ConfigValue::Int(2));

        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: IndexedTriangleSet {
                    vertices: vec![top_v0, top_v1, top_v2, bot_v0, bot_v1, bot_v2],
                    indices: vec![0, 1, 2, 3, 4, 5],
                },
                transform: identity_transform(),
                config: ObjectConfig { data: config_data },
                modifier_volumes: Vec::new(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        // Triangle 0 explicitly painted as tool 1 (avoids short-circuit).
                        // Triangle 1 unpainted (None) → BASE, not a ToolIndex(2) chain.
                        facet_values: vec![Some(PaintValue::ToolIndex(1)), None],
                        strokes: Vec::new(),
                    }],
                }),
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        });

        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).unwrap();
        assert_eq!(result.len(), 1);

        let chains: Vec<&Vec<(String, PaintValue)>> =
            result[0].regions.iter().map(|r| &r.variant_chain).collect();

        let expected = std::collections::BTreeSet::from([
            vec![],
            vec![("material".to_string(), PaintValue::ToolIndex(1))],
        ]);
        assert_eq!(
            chains
                .into_iter()
                .cloned()
                .collect::<std::collections::BTreeSet<_>>(),
            expected,
            "None facets must not synthesize painted chains from the object extruder"
        );
        let base = result[0]
            .regions
            .iter()
            .find(|r| r.variant_chain.is_empty())
            .expect("unpainted geometry must retain BASE identity");
        assert!(
            !base.polygons.is_empty(),
            "BASE must retain residual geometry"
        );
    }

    // ---- AC-G8: stroke-covered None facet skips tool-0 default flood ----------

    /// AC-G8: A horizontal facet with facet_values=None that is covered by stroke
    /// triangles (stroke-subdivided) must NOT be added to the default-extruder
    /// painted subset.  Its colour comes from the strokes loop, not the default fill.
    ///
    /// Geometry: one horizontal bottom-face triangle at z=0 mm with facet_values=None
    /// and a PaintStroke whose triangle vertices EXACTLY match the facet vertices
    /// (simulating the subdivided-facet data produced by the 3MF loader).  The
    /// object has no "extruder" config key → base extruder defaults to ToolIndex(0).
    ///
    /// After execute_paint_segmentation the output must NOT have a ToolIndex(0) region
    /// (the default fill was correctly skipped) and MUST have a ToolIndex(1) region
    /// (supplied by the stroke).
    #[test]
    #[cfg(feature = "host-algos")]
    fn subdivided_horizontal_face_skips_default_tool0_projection() {
        // Bottom-facing triangle at z=0 mm.
        // nz = (0-0)*(0-0) - (1-0)*(1-0) = -1 < 0 → bottom-facing ✓
        let v0 = Point3 {
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let v1 = Point3 {
            x: 0.0,
            y: 1.0,
            z: 0.0,
        };
        let v2 = Point3 {
            x: 1.0,
            y: 0.0,
            z: 0.0,
        };

        // Stroke triangle exactly covering the facet. The None facet contributes
        // no painted value; this stroke alone supplies the painted projection.
        let stroke_tri = [v0, v1, v2];

        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: IndexedTriangleSet {
                    vertices: vec![v0, v1, v2],
                    indices: vec![0, 1, 2],
                },
                transform: identity_transform(),
                config: ObjectConfig {
                    data: std::collections::HashMap::new(), // no extruder key → ToolIndex(0)
                },
                modifier_volumes: Vec::new(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        // None: the facet is stroke-subdivided, not genuinely unpainted.
                        facet_values: vec![None],
                        // Stroke covers the whole facet with ToolIndex(1).
                        strokes: vec![PaintStroke {
                            triangles: vec![stroke_tri],
                            semantic: PaintSemantic::Material,
                            value: PaintValue::ToolIndex(1),
                        }],
                    }],
                }),
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        });

        let slice = Arc::new(one_layer_slice_ir());
        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).unwrap();
        assert_eq!(result.len(), 1);

        let chains: Vec<&Vec<(String, PaintValue)>> =
            result[0].regions.iter().map(|r| &r.variant_chain).collect();

        // AC-G8: the default tool-0 flood must be SKIPPED for the stroke-covered facet.
        assert!(
            !chains
                .iter()
                .any(|c| *c == &vec![("material".to_string(), PaintValue::ToolIndex(0))]),
            "AC-G8 FAIL: found unwanted ToolIndex(0) default-fill region; \
             stroke-covered None facets must be skipped; chains = {:?}",
            chains
        );
        // The stroke itself must supply ToolIndex(1).
        assert!(
            chains
                .iter()
                .any(|c| *c == &vec![("material".to_string(), PaintValue::ToolIndex(1))]),
            "AC-G8 FAIL: ToolIndex(1) region from stroke is missing; chains = {:?}",
            chains
        );
    }

    // ---- AC-Ironing: Phase 6/7 None arm stamps shell indices ------------------

    /// AC-Ironing (packet 128): when `PrePass::PaintSegmentation` runs, its
    /// Phase 6/7 top/bottom merge sometimes needs to create a NEW
    /// `SlicedRegion` for a colour that did not exist on this layer yet
    /// (the missing-region arm of `execute_paint_segmentation` in
    /// `crates/slicer-core/src/algos/paint_segmentation/mod.rs`). The
    /// fresh region receives a harvested `top_solid_fill` from the
    /// existing BASE region (correct: that is the projected top face
    /// area) but `..Default::default()` would leave its
    /// `top_shell_index = None` (wrong: it IS an exposed top surface).
    /// Downstream surface-treatment stages — the ironing module's gate
    /// in `TopSurfaceIroning` (`modules/core-modules/top-surface-ironing/src/lib.rs`)
    /// requires `top_shell_index() == Some(0)` — silently skip the
    /// region. On `resources/cube_4color.3mf` (a 25mm cube with orange
    /// and red on the top face) the symptom was that only the red
    /// top-surface colour was ironed, not the orange one.
    ///
    /// This test pins the fix: build a minimal two-layer slice where the
    /// top layer's BASE region has `top_solid_fill` non-empty and
    /// `top_shell_index = Some(0)` (simulating the post-prepass state the
    /// production pipeline produces); explicitly paint ToolIndex(1) on half
    /// the top face; run `execute_paint_segmentation`; and assert that both
    /// the new painted region and unpainted BASE retain non-empty solid fill
    /// and `top_shell_index = Some(0)`. The former synthetic T0 expectation
    /// predated Step 14 and is now BASE under docs/01's empty-chain contract.
    #[test]
    #[cfg(feature = "host-algos")]
    fn phase6_7_none_arm_stamps_shell_index_on_new_region() {
        // Geometry: a 2x2x2 cube. The TOP face is split into TWO triangles
        // (the standard triangulation of a 2-triangle quad face). The
        // FIRST top-face triangle is explicitly painted ToolIndex(1); the
        // SECOND top-face triangle and the 5 other faces are unpainted
        // and remain BASE (with the object/base config). This mirrors
        // the cube_4color.3mf pattern where the top face is split between
        // a painted colour and the unpainted base colour.
        //
        // Vertex layout (8 cube corners, CCW from outside):
        //   0:(0,0,0) 1:(2,0,0) 2:(2,2,0) 3:(0,2,0)  — bottom (z=0)
        //   4:(0,0,2) 5:(2,0,2) 6:(2,2,2) 7:(0,2,2)  — top    (z=2)
        // Triangles (12 total, 2 per face, CCW when viewed from outside):
        //   Bottom (z=0, normal -z):  0,2,1 and 0,3,2
        //   Top    (z=2, normal +z):  4,5,6 and 4,6,7
        //   Front  (y=0, normal -y):  0,1,5 and 0,5,4
        //   Back   (y=2, normal +y):  2,3,7 and 2,7,6
        //   Left   (x=0, normal -x):  0,4,7 and 0,7,3
        //   Right  (x=2, normal +x):  1,2,6 and 1,6,5
        // The painted T1 is triangle index 2 (top, first half). The
        // unpainted BASE includes triangle 3 (top, second half).
        let vertices = vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            }, // 0
            Point3 {
                x: 2.0,
                y: 0.0,
                z: 0.0,
            }, // 1
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 0.0,
            }, // 2
            Point3 {
                x: 0.0,
                y: 2.0,
                z: 0.0,
            }, // 3
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 2.0,
            }, // 4
            Point3 {
                x: 2.0,
                y: 0.0,
                z: 2.0,
            }, // 5
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 2.0,
            }, // 6
            Point3 {
                x: 0.0,
                y: 2.0,
                z: 2.0,
            }, // 7
        ];
        let indices: Vec<u32> = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            2, 3, 7, 2, 7, 6, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];
        let mut facet_values: Vec<Option<PaintValue>> = (0..12).map(|_| None).collect();
        facet_values[2] = Some(PaintValue::ToolIndex(1)); // First top-face triangle
                                                          // Triangles 3 (top second half) + 0,1,4..11 (other 5 faces) stay None → BASE.
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };
        let mut config_data = std::collections::HashMap::new();
        // Base extruder = 1 → tool 0 in object/base config, not a painted chain.
        config_data.insert("extruder".to_string(), ConfigValue::Int(0));
        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: IndexedTriangleSet { vertices, indices },
                transform: identity_transform(),
                config: ObjectConfig { data: config_data },
                modifier_volumes: Vec::new(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        facet_values,
                        strokes: Vec::new(),
                    }],
                }),
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        });

        // --- slice_ir: two layers, with the top layer's BASE region
        // carrying `top_solid_fill` non-empty AND `top_shell_index = Some(0)`
        // (mimicking the post-prepass state `PrePass::ShellClassification`
        // produces in production). The mid layer carries no fill (the
        // test only needs the top layer to exercise Phase 6/7).
        let base_polys = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(2.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(2.0),
                        y: u(2.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(2.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];
        let mid_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: base_polys.clone(),
            ..Default::default()
        };
        let top_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: base_polys.clone(),
            top_solid_fill: base_polys.clone(),
            top_shell_index: Some(0),
            ..Default::default()
        };
        let slice = Arc::new(vec![
            SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: 0,
                z: 1.0,
                regions: vec![mid_region],
            },
            SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: 1,
                z: 1.5,
                regions: vec![top_region],
            },
        ]);
        let rmap = Arc::new(region_map_with_base_entry());

        let result = execute_paint_segmentation(mesh, slice, rmap).expect("paint segmentation");
        assert_eq!(result.len(), 2);

        // Horizontal-only paint creates T1 in Phase 6/7's missing-region arm.
        // It must inherit the shell index and fill, while the unpainted half
        // keeps BASE identity rather than synthesizing a painted T0 region.
        let top_layer = &result[1];
        let base_region = top_layer
            .regions
            .iter()
            .find(|r| r.variant_chain.is_empty())
            .expect("unpainted top-face area must retain BASE identity");
        let painted_region = top_layer
            .regions
            .iter()
            .find(|r| r.variant_chain == vec![("material".to_string(), PaintValue::ToolIndex(1))])
            .expect("Phase 6/7 must create the explicitly painted T1 region");
        assert!(!base_region.polygons.is_empty());
        assert!(!base_region.top_solid_fill.is_empty());
        assert_eq!(base_region.top_shell_index, Some(0));
        assert!(!painted_region.top_solid_fill.is_empty());
        assert_eq!(
            painted_region.top_shell_index,
            Some(0),
            "a newly-created painted region must inherit its object's exposed-top \
             shell index so ironing does not skip it"
        );
        assert!(top_layer.regions.iter().all(|r| r.variant_chain.is_empty()
            || r.variant_chain == vec![("material".to_string(), PaintValue::ToolIndex(1))]));
    }

    // ---- AC-Ironing packet 128 Step 2: per-object shell index invariant ----

    /// When Phase 6/7 hoists shell indices it must do so per-object.
    /// A short object's top layer (object A, region `top_shell_index = Some(0)`)
    /// must not leak that shell index onto a tall object's region
    /// (object B, region `top_shell_index = None`) on the same layer.
    #[test]
    #[cfg(feature = "host-algos")]
    fn shell_index_invariant_multi_object() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };

        // Shared square polygon, 10 mm × 10 mm, used for both objects.
        let square_10mm = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(10.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(10.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];

        // Object A: 10 mm cube. Its top layer is layer 9 (0-indexed), z ≈ 9.5 mm.
        // Object B: 50 mm cube. It extends far above object A; at layer 9 it is
        // deep interior, so its region must have `top_shell_index = None`.
        let region_a_top = SlicedRegion {
            object_id: "objA".to_string(),
            region_id: 0u64,
            polygons: square_10mm.clone(),
            top_solid_fill: square_10mm.clone(),
            top_shell_index: Some(0),
            ..Default::default()
        };
        let region_b_interior = SlicedRegion {
            object_id: "objB".to_string(),
            region_id: 0u64,
            polygons: square_10mm.clone(),
            // No top solid fill and no shell index: this is an interior layer of objB.
            ..Default::default()
        };

        // Build a 10-layer slice IR (layers 0..9). At layer 9 object A ends while
        // object B continues. Earlier layers carry a single combined region just to
        // keep the fixture minimal; only layer 9 needs the split state.
        let mut slices: Vec<SliceIR> = (0..9)
            .map(|i| SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: i as u32,
                z: i as f32 + 0.5,
                regions: vec![
                    SlicedRegion {
                        object_id: "objA".to_string(),
                        region_id: 0u64,
                        polygons: square_10mm.clone(),
                        ..Default::default()
                    },
                    SlicedRegion {
                        object_id: "objB".to_string(),
                        region_id: 0u64,
                        polygons: square_10mm.clone(),
                        ..Default::default()
                    },
                ],
            })
            .collect();
        slices.push(SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 9,
            z: 9.5,
            regions: vec![region_a_top.clone(), region_b_interior.clone()],
        });

        // Mesh: both objects have paint data so the driver does not short-circuit.
        // We paint one facet of object A with ToolIndex(1) so the kernel creates a
        // painted variant; the unpainted base falls back to ToolIndex(0) via the
        // base-extruder config. Object B is fully unpainted (ToolIndex(0) only).
        let mut config_a = std::collections::HashMap::new();
        config_a.insert("extruder".to_string(), ConfigValue::Int(0));
        let mut config_b = std::collections::HashMap::new();
        config_b.insert("extruder".to_string(), ConfigValue::Int(0));

        let vertices_10 = vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 10.0,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 10.0,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 10.0,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: 10.0,
            },
        ];
        let vertices_50 = vertices_10
            .iter()
            .map(|v| Point3 {
                x: v.x,
                y: v.y,
                z: v.z * 5.0,
            })
            .collect();
        let indices: Vec<u32> = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            2, 3, 7, 2, 7, 6, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];

        let mut facet_values_a: Vec<Option<PaintValue>> = (0..12).map(|_| None).collect();
        facet_values_a[2] = Some(PaintValue::ToolIndex(1)); // one top-face triangle

        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![
                ObjectMesh {
                    id: "objA".to_string(),
                    mesh: IndexedTriangleSet {
                        vertices: vertices_10,
                        indices: indices.clone(),
                    },
                    transform: identity_transform(),
                    config: ObjectConfig { data: config_a },
                    modifier_volumes: Vec::new(),
                    paint_data: Some(FacetPaintData {
                        layers: vec![PaintLayer {
                            semantic: PaintSemantic::Material,
                            facet_values: facet_values_a,
                            strokes: Vec::new(),
                        }],
                    }),
                    ..Default::default()
                },
                ObjectMesh {
                    id: "objB".to_string(),
                    mesh: IndexedTriangleSet {
                        vertices: vertices_50,
                        indices,
                    },
                    transform: identity_transform(),
                    config: ObjectConfig { data: config_b },
                    modifier_volumes: Vec::new(),
                    paint_data: Some(FacetPaintData {
                        layers: vec![PaintLayer {
                            semantic: PaintSemantic::Material,
                            facet_values: (0..12).map(|_| None).collect(),
                            strokes: Vec::new(),
                        }],
                    }),
                    ..Default::default()
                },
            ],
            build_volume: default_build_volume(),
        });

        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objA".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objA".to_string(),
                region_id: 0,
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(0))],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objA".to_string(),
                region_id: 1,
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objB".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        let rmap = Arc::new(RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![slicer_ir::ResolvedConfig::default()],
        });
        let result =
            execute_paint_segmentation(mesh, Arc::new(slices), rmap).expect("paint segmentation");

        // Locate layer 9 and the regions belonging to each object.
        let layer_9 = result
            .iter()
            .find(|s| s.global_layer_index == 9)
            .expect("layer 9 must exist in result");

        let region_a = layer_9
            .regions
            .iter()
            .find(|r| r.object_id == "objA")
            .expect("objA region must exist on layer 9");
        let region_b = layer_9
            .regions
            .iter()
            .find(|r| r.object_id == "objB")
            .expect("objB region must exist on layer 9");

        assert_eq!(
            region_a.top_shell_index,
            Some(0),
            "objA's top layer must retain top_shell_index = Some(0)"
        );
        assert_eq!(
            region_b.top_shell_index, None,
            "objB's region at the same layer must NOT inherit objA's top shell index; \
             expected None, got {:?}",
            region_b.top_shell_index
        );
    }

    // ---- AC-4 packet 128 Step 3: shell index invariant on a 3-colour slice ----

    /// Single-object, three-colour partial paint: every region on every layer must
    /// share the same `top_shell_index` and `bottom_shell_index`. This is the
    /// degenerate single-object case of the per-object invariant added in Step 1.
    #[test]
    #[cfg(feature = "host-algos")]
    fn shell_index_invariant_multi_color() {
        // Use the 2x2x2 cube from `phase6_7_none_arm_stamps_shell_index_on_new_region`
        // but paint both top-face triangles so the top surface is split between two
        // colours and the unpainted base facets resolve to ToolIndex(0). On the top
        // layer every colour region must inherit the BASE region's exposed top surface
        // and therefore the same top_shell_index.
        let vertices = vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            }, // 0
            Point3 {
                x: 2.0,
                y: 0.0,
                z: 0.0,
            }, // 1
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 0.0,
            }, // 2
            Point3 {
                x: 0.0,
                y: 2.0,
                z: 0.0,
            }, // 3
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 2.0,
            }, // 4
            Point3 {
                x: 2.0,
                y: 0.0,
                z: 2.0,
            }, // 5
            Point3 {
                x: 2.0,
                y: 2.0,
                z: 2.0,
            }, // 6
            Point3 {
                x: 0.0,
                y: 2.0,
                z: 2.0,
            }, // 7
        ];
        let indices: Vec<u32> = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            2, 3, 7, 2, 7, 6, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];
        let mut facet_values: Vec<Option<PaintValue>> = (0..12).map(|_| None).collect();
        // Paint both top-face triangles so all top-layer colour regions remain
        // exposed top surfaces and share the same top_shell_index.
        facet_values[2] = Some(PaintValue::ToolIndex(1)); // top first half
        facet_values[3] = Some(PaintValue::ToolIndex(2)); // top second half

        let mut config_data = std::collections::HashMap::new();
        config_data.insert("extruder".to_string(), ConfigValue::Int(0));

        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![ObjectMesh {
                id: "obj1".to_string(),
                mesh: IndexedTriangleSet { vertices, indices },
                transform: identity_transform(),
                config: ObjectConfig { data: config_data },
                modifier_volumes: Vec::new(),
                paint_data: Some(FacetPaintData {
                    layers: vec![PaintLayer {
                        semantic: PaintSemantic::Material,
                        facet_values,
                        strokes: Vec::new(),
                    }],
                }),
                ..Default::default()
            }],
            build_volume: default_build_volume(),
        });

        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };
        let base_polys = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(2.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(2.0),
                        y: u(2.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(2.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];

        let mid_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: base_polys.clone(),
            ..Default::default()
        };
        let top_region = SlicedRegion {
            object_id: "obj1".to_string(),
            region_id: 0u64,
            polygons: base_polys.clone(),
            top_solid_fill: base_polys.clone(),
            top_shell_index: Some(0),
            ..Default::default()
        };

        let slice = Arc::new(vec![
            SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: 0,
                z: 1.0,
                regions: vec![mid_region],
            },
            SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: 1,
                z: 1.5,
                regions: vec![top_region],
            },
        ]);

        // Region map must know all three painted variant chains plus the BASE chain.
        let mut entries = std::collections::HashMap::new();
        for layer_idx in [0u32, 1u32] {
            for chain in [
                vec![],
                vec![("material".to_string(), PaintValue::ToolIndex(0))],
                vec![("material".to_string(), PaintValue::ToolIndex(1))],
                vec![("material".to_string(), PaintValue::ToolIndex(2))],
            ] {
                entries.insert(
                    RegionKey {
                        global_layer_index: layer_idx,
                        object_id: "obj1".to_string(),
                        region_id: 0,
                        variant_chain: chain,
                    },
                    RegionPlan::default(),
                );
            }
        }
        let rmap = Arc::new(RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![slicer_ir::ResolvedConfig::default()],
        });

        let result = execute_paint_segmentation(mesh, slice, rmap).expect("paint segmentation");

        // The top layer must have been split into at least three colour regions.
        let top_layer = result
            .iter()
            .find(|s| s.global_layer_index == 1)
            .expect("top layer must exist");
        assert!(
            top_layer.regions.len() >= 3,
            "expected at least 3 colour regions on the top layer, found {}",
            top_layer.regions.len()
        );

        // Per-object invariant degenerates to: every region on a layer agrees.
        for layer in result.iter() {
            let top_values: std::collections::HashSet<Option<u8>> =
                layer.regions.iter().map(|r| r.top_shell_index).collect();
            let bottom_values: std::collections::HashSet<Option<u8>> =
                layer.regions.iter().map(|r| r.bottom_shell_index).collect();
            assert_eq!(
                top_values.len(),
                1,
                "layer {}: regions disagree on top_shell_index: {:?}",
                layer.global_layer_index,
                top_values
            );
            assert_eq!(
                bottom_values.len(),
                1,
                "layer {}: regions disagree on bottom_shell_index: {:?}",
                layer.global_layer_index,
                bottom_values
            );
        }
    }

    #[test]
    #[cfg(debug_assertions)]
    fn shell_index_invariant_assert_fires() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };
        let square = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(10.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(10.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];

        let slice = SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![
                SlicedRegion {
                    object_id: "obj1".to_string(),
                    region_id: 0,
                    polygons: square.clone(),
                    top_shell_index: Some(0),
                    ..Default::default()
                },
                SlicedRegion {
                    object_id: "obj1".to_string(),
                    region_id: 1,
                    polygons: square.clone(),
                    top_shell_index: Some(2),
                    ..Default::default()
                },
            ],
        };

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_per_object_shell_index_invariant(&slice);
        }));
        assert!(
            result.is_err(),
            "invariant helper must panic when same-object regions disagree on top_shell_index"
        );
    }

    #[test]
    #[cfg(debug_assertions)]
    fn shell_index_invariant_cross_object_legal() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };
        let square = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(10.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(10.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];

        let slice = SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 0,
            z: 0.5,
            regions: vec![
                SlicedRegion {
                    object_id: "objA".to_string(),
                    region_id: 0,
                    polygons: square.clone(),
                    top_shell_index: Some(0),
                    ..Default::default()
                },
                SlicedRegion {
                    object_id: "objB".to_string(),
                    region_id: 0,
                    polygons: square.clone(),
                    top_shell_index: None,
                    ..Default::default()
                },
            ],
        };

        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            assert_per_object_shell_index_invariant(&slice);
        }));
        assert!(
            result.is_ok(),
            "invariant helper must NOT panic when different objects have different top_shell_index"
        );
    }

    /// Regression test for the Phase 6/7 None arm: when a painted color has
    /// NO existing region on a layer, the new region's `object_id` must come
    /// from the painted color's source object, not from
    /// `working[l].regions.first()` (which is layer-global and can pick the
    /// wrong object on a multi-object layer).
    #[test]
    #[cfg(feature = "host-algos")]
    fn shell_index_invariant_none_arm_multi_object() {
        let u = |mm: f64| -> i64 { (mm * 10_000.0).round() as i64 };

        // Shared square polygon, 10 mm × 10 mm.
        let square_10mm = vec![ExPolygon {
            contour: Polygon {
                points: vec![
                    Point2 {
                        x: u(0.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(0.0),
                    },
                    Point2 {
                        x: u(10.0),
                        y: u(10.0),
                    },
                    Point2 {
                        x: u(0.0),
                        y: u(10.0),
                    },
                ],
            },
            holes: Vec::new(),
        }];

        // Object A: 10 mm cube. Object B: 50 mm cube.
        // Layer 9 is the top layer of objA. objA has a painted ToolIndex(1)
        // top-face triangle, but objA has ZERO existing regions on layer 9
        // (the fixture places objA's region only on layers 0..8). objB has
        // a region on layer 9. The None arm must create the ToolIndex(1)
        // region with `object_id = "objA"`, not "objB".
        let region_b = SlicedRegion {
            object_id: "objB".to_string(),
            region_id: 0u64,
            polygons: square_10mm.clone(),
            ..Default::default()
        };

        // Build a 10-layer slice IR (layers 0..9). Layers 0..8 carry both
        // objects. Layer 9 carries ONLY objB (objA has ended).
        let mut slices: Vec<SliceIR> = (0..9)
            .map(|i| SliceIR {
                schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
                global_layer_index: i as u32,
                z: i as f32 + 0.5,
                regions: vec![
                    SlicedRegion {
                        object_id: "objA".to_string(),
                        region_id: 0u64,
                        polygons: square_10mm.clone(),
                        ..Default::default()
                    },
                    SlicedRegion {
                        object_id: "objB".to_string(),
                        region_id: 0u64,
                        polygons: square_10mm.clone(),
                        ..Default::default()
                    },
                ],
            })
            .collect();
        slices.push(SliceIR {
            schema_version: slicer_ir::CURRENT_SLICE_IR_SCHEMA_VERSION,
            global_layer_index: 9,
            z: 9.5,
            // objA has NO region on this layer — the None arm must fire
            // for objA's painted color and must pick object_id = "objA".
            regions: vec![region_b.clone()],
        });

        let mut config_a = std::collections::HashMap::new();
        config_a.insert("extruder".to_string(), ConfigValue::Int(0));
        let mut config_b = std::collections::HashMap::new();
        config_b.insert("extruder".to_string(), ConfigValue::Int(0));

        let vertices_10 = vec![
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 0.0,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: 0.0,
            },
            Point3 {
                x: 0.0,
                y: 0.0,
                z: 10.0,
            },
            Point3 {
                x: 10.0,
                y: 0.0,
                z: 10.0,
            },
            Point3 {
                x: 10.0,
                y: 10.0,
                z: 10.0,
            },
            Point3 {
                x: 0.0,
                y: 10.0,
                z: 10.0,
            },
        ];
        let vertices_50 = vertices_10
            .iter()
            .map(|v| Point3 {
                x: v.x,
                y: v.y,
                z: v.z * 5.0,
            })
            .collect();
        let indices: Vec<u32> = vec![
            0, 2, 1, 0, 3, 2, // bottom
            4, 5, 6, 4, 6, 7, // top
            0, 1, 5, 0, 5, 4, // front
            2, 3, 7, 2, 7, 6, // back
            0, 4, 7, 0, 7, 3, // left
            1, 2, 6, 1, 6, 5, // right
        ];

        let mut facet_values_a: Vec<Option<PaintValue>> = (0..12).map(|_| None).collect();
        facet_values_a[2] = Some(PaintValue::ToolIndex(1)); // one top-face triangle

        let mesh = Arc::new(slicer_ir::MeshIR {
            schema_version: CURRENT_MESH_IR_SCHEMA_VERSION,
            objects: vec![
                ObjectMesh {
                    id: "objA".to_string(),
                    mesh: IndexedTriangleSet {
                        vertices: vertices_10,
                        indices: indices.clone(),
                    },
                    transform: identity_transform(),
                    config: ObjectConfig { data: config_a },
                    modifier_volumes: Vec::new(),
                    paint_data: Some(FacetPaintData {
                        layers: vec![PaintLayer {
                            semantic: PaintSemantic::Material,
                            facet_values: facet_values_a,
                            strokes: Vec::new(),
                        }],
                    }),
                    ..Default::default()
                },
                ObjectMesh {
                    id: "objB".to_string(),
                    mesh: IndexedTriangleSet {
                        vertices: vertices_50,
                        indices,
                    },
                    transform: identity_transform(),
                    config: ObjectConfig { data: config_b },
                    modifier_volumes: Vec::new(),
                    paint_data: Some(FacetPaintData {
                        layers: vec![PaintLayer {
                            semantic: PaintSemantic::Material,
                            facet_values: (0..12).map(|_| None).collect(),
                            strokes: Vec::new(),
                        }],
                    }),
                    ..Default::default()
                },
            ],
            build_volume: default_build_volume(),
        });

        let mut entries = std::collections::HashMap::new();
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objA".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objA".to_string(),
                region_id: 0,
                variant_chain: vec![("material".to_string(), PaintValue::ToolIndex(1))],
            },
            RegionPlan::default(),
        );
        entries.insert(
            RegionKey {
                global_layer_index: 9,
                object_id: "objB".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan::default(),
        );
        let rmap = Arc::new(RegionMapIR {
            schema_version: CURRENT_REGION_MAP_IR_SCHEMA_VERSION,
            entries,
            configs: vec![slicer_ir::ResolvedConfig::default()],
        });
        let result =
            execute_paint_segmentation(mesh, Arc::new(slices), rmap).expect("paint segmentation");

        // Locate layer 9.
        let layer_9 = result
            .iter()
            .find(|s| s.global_layer_index == 9)
            .expect("layer 9 must exist in result");

        // Find the ToolIndex(1) region — it was created by the None arm.
        let t1_region = layer_9
            .regions
            .iter()
            .find(|r| r.variant_chain == vec![("material".to_string(), PaintValue::ToolIndex(1))])
            .expect("ToolIndex(1) region must exist on layer 9 (created by None arm)");

        // The critical assertion: the new region must belong to objA, not objB.
        assert_eq!(
            t1_region.object_id, "objA",
            "None arm must stamp object_id from the painted color's source object, \
             not from working[l].regions.first() which is layer-global. \
             Pre-fix this would have been 'objB' (the only region on layer 9)."
        );
    }
}

// ---------------------------------------------------------------------------
// Arc-walk tiling tests (host-algos only)
// ---------------------------------------------------------------------------

#[cfg(all(test, feature = "host-algos"))]
mod arc_walk_tiling_tests {
    use super::*;
    use crate::algos::paint_segmentation::{
        colorize::ColoredLine, extract_segments, triangle_intersect::Line,
        voronoi_graph::MMU_Graph, voronoi_prune,
    };
    use slicer_ir::{PaintValue, Point2};

    /// AC-4: arc-walk decomposition of a fully-painted 4-colour face tiles without
    /// leaving a gap wider than one extrusion width (~0.5 mm; reject > 0.6 mm),
    /// AND produces true area-covering polygons (not degenerate boundary slivers).
    ///
    /// Geometry: a 250 000 × 250 000 unit square (~25 mm × 25 mm at 100 nm/unit)
    /// divided into 8 boundary segments (2 per side), mirroring the left-face
    /// geometry of cube_4color.3mf where 4 painted circles interrupt the red base.
    ///
    /// Colour assignment: [0,1,2,3,3,2,1,0] (symmetric). Each colour appears on at
    /// least one forward-traversed arc so the seed-colour test is reliable even though
    /// the arc-walk's backward-traversal of the closing arc N-1→0 produces a
    /// degenerate zero-length repair chord (a known property of the current graph's
    /// closed-ring topology; the REAL segment is still emitted and counted in coverage).
    ///
    /// Checks:
    ///   1. All 4 tool colours appear as walk seed colours.
    ///   2. No residual (`None`-keyed) polygon has bounding-box width > 0.6 mm (6 000 units).
    ///   3. The total arc-length covered by real (non-repair) segments equals the
    ///      full perimeter within the gap tolerance (6 000 units).
    ///   4. (Falsifiable area gate) The total area of all non-None colour polygons
    ///      is ≥ 90% of the input square area. Before the from_colored_lines fix the
    ///      arc-walk produced only boundary slivers (area ≈ 0) and would fail here.
    #[test]
    fn cube_4color_left_face_circles_tile_without_gap() {
        let x_min: i64 = 1_125_000;
        let y_min: i64 = 925_000;
        let x_max: i64 = 1_375_000;
        let y_max: i64 = 1_175_000;
        let x_mid: i64 = (x_min + x_max) / 2;
        let y_mid: i64 = (y_min + y_max) / 2;

        // 8 boundary segments, 2 per side.  Colours [0,1,2,3,3,2,1,0] ensure each
        // colour has at least one forward-traversed arc (avoiding the degenerate
        // closed-ring backward-traversal issue for arc 7→0).
        let colored_lines: Vec<ColoredLine> = vec![
            // Bottom-left half: ToolIndex(0)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_min, y: y_min },
                    end: Point2 { x: x_mid, y: y_min },
                },
                value: Some(PaintValue::ToolIndex(0)),
                poly_idx: 0,
                local_line_idx: 0,
            },
            // Bottom-right half: ToolIndex(1)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_mid, y: y_min },
                    end: Point2 { x: x_max, y: y_min },
                },
                value: Some(PaintValue::ToolIndex(1)),
                poly_idx: 0,
                local_line_idx: 1,
            },
            // Right-bottom half: ToolIndex(2)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_max, y: y_min },
                    end: Point2 { x: x_max, y: y_mid },
                },
                value: Some(PaintValue::ToolIndex(2)),
                poly_idx: 0,
                local_line_idx: 2,
            },
            // Right-top half: ToolIndex(3)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_max, y: y_mid },
                    end: Point2 { x: x_max, y: y_max },
                },
                value: Some(PaintValue::ToolIndex(3)),
                poly_idx: 0,
                local_line_idx: 3,
            },
            // Top-right half: ToolIndex(3)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_max, y: y_max },
                    end: Point2 { x: x_mid, y: y_max },
                },
                value: Some(PaintValue::ToolIndex(3)),
                poly_idx: 0,
                local_line_idx: 4,
            },
            // Top-left half: ToolIndex(2)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_mid, y: y_max },
                    end: Point2 { x: x_min, y: y_max },
                },
                value: Some(PaintValue::ToolIndex(2)),
                poly_idx: 0,
                local_line_idx: 5,
            },
            // Left-top half: ToolIndex(1)
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_min, y: y_max },
                    end: Point2 { x: x_min, y: y_mid },
                },
                value: Some(PaintValue::ToolIndex(1)),
                poly_idx: 0,
                local_line_idx: 6,
            },
            // Left-bottom half: ToolIndex(0)  [arc 7, seeded backward from node 0 — known degenerate walk;
            // ToolIndex(0) is still present via arc 0's forward walk]
            ColoredLine {
                line: Line {
                    start: Point2 { x: x_min, y: y_mid },
                    end: Point2 { x: x_min, y: y_min },
                },
                value: Some(PaintValue::ToolIndex(0)),
                poly_idx: 0,
                local_line_idx: 7,
            },
        ];

        let mut graph =
            MMU_Graph::from_colored_lines(&colored_lines).expect("graph construction must succeed");
        voronoi_prune::remove_multiple_edges_in_vertices(&mut graph, &[colored_lines.clone()]);
        voronoi_prune::remove_nodes_with_one_arc(&mut graph);

        let segments = extract_segments::extract_colored_segments(&graph, 4);
        assert!(
            !segments.is_empty(),
            "arc-walk must produce at least one segment for a fully-painted face"
        );

        let result = segments_to_expolygons_by_color(&segments);
        assert!(
            !result.is_empty(),
            "arc-walk decomposition must produce at least one coloured region"
        );

        // ---- Check 1: all 4 tool colours appear as walk seed colours ----
        for tool_idx in 0..4u32 {
            assert!(
                result.contains_key(&Some(PaintValue::ToolIndex(tool_idx))),
                "ToolIndex({tool_idx}) missing from arc-walk decomposition output"
            );
        }

        // ---- Check 2: no large residual (None-keyed) polygon ----
        // A residual polygon with bounding-box extent > 6 000 units (0.6 mm) represents
        // a gap too wide to ignore. With a fully-painted face (all 4 sides coloured), no
        // `None`-keyed polygon should appear at all.
        let gap_threshold_units: i64 = 6_000; // 0.6 mm
        if let Some(residual) = result.get(&None) {
            for exp in residual {
                let pts = &exp.contour.points;
                if pts.is_empty() {
                    continue;
                }
                let x_extent = pts.iter().map(|p| p.x).max().unwrap_or(0)
                    - pts.iter().map(|p| p.x).min().unwrap_or(0);
                let y_extent = pts.iter().map(|p| p.y).max().unwrap_or(0)
                    - pts.iter().map(|p| p.y).min().unwrap_or(0);
                assert!(
                    x_extent <= gap_threshold_units && y_extent <= gap_threshold_units,
                    "residual (unassigned) polygon bounding box {x_extent}×{y_extent} units \
                     exceeds the 0.6 mm gap threshold ({gap_threshold_units} units) — \
                     arc-walk left a gap"
                );
            }
        }

        // ---- Check 3: boundary-coverage (no arc left unrepresented) ----
        // Real segments (arc_idx.is_some()) must sum to ≥ (perimeter − 6 000 units).
        // For this 4-side square each side is 250 000 units; perimeter = 1 000 000 units.
        let total_perimeter: i64 = (x_max - x_min) * 2 + (y_max - y_min) * 2;
        let covered_length: i64 = segments
            .iter()
            .filter(|s| s.arc_idx.is_some())
            .map(|s| {
                let dx = (s.line.end.x - s.line.start.x) as f64;
                let dy = (s.line.end.y - s.line.start.y) as f64;
                (dx * dx + dy * dy).sqrt() as i64
            })
            .sum();
        assert!(
            covered_length >= total_perimeter - gap_threshold_units,
            "arc-walk boundary coverage {covered_length} units < perimeter {total_perimeter} units \
             − tolerance {gap_threshold_units} — a gap exists in the walk"
        );

        // ---- Check 4: area coverage (falsifiable sliver guard) ----
        // Before the from_colored_lines connectivity fix the walk produced boundary
        // slivers with area ≈ 0. After the fix, NonBorder bisector arcs connect border
        // nodes to interior Voronoi vertices, enabling closed loops that enclose real area.
        // Total area of all non-None colour polygons must be ≥ 90% of the input square.
        let total_sq_area = ((x_max - x_min) as f64) * ((y_max - y_min) as f64);
        fn polygon_area_abs(pts: &[Point2]) -> f64 {
            if pts.len() < 3 {
                return 0.0;
            }
            let mut acc: i128 = 0;
            for i in 0..pts.len() {
                let j = (i + 1) % pts.len();
                acc += (pts[i].x as i128) * (pts[j].y as i128)
                    - (pts[j].x as i128) * (pts[i].y as i128);
            }
            (acc as f64).abs() * 0.5
        }
        let covered_area: f64 = result
            .iter()
            .filter(|(k, _)| k.is_some())
            .flat_map(|(_, polys)| polys.iter())
            .map(|exp| polygon_area_abs(&exp.contour.points))
            .sum();
        assert!(
            covered_area >= 0.9 * total_sq_area,
            "arc-walk covered area {covered_area:.0} units² < 90% of square area \
             {total_sq_area:.0} units² — walk produced slivers instead of area polygons \
             (from_colored_lines connectivity fix missing or incomplete)"
        );
    }
}

// ---------------------------------------------------------------------------
// Per-variant-chain shell-config resolution tests (packet 207, Step 1)
// ---------------------------------------------------------------------------

#[cfg(test)]
mod shell_config_resolver_tests {
    use super::*;
    use slicer_ir::{ConfigValue, PaintValue, RegionKey, RegionMapIR, RegionPlan, ResolvedConfig};
    use std::collections::BTreeMap;

    fn material_chain(tool: u32) -> Vec<(String, PaintValue)> {
        vec![("material".to_string(), PaintValue::ToolIndex(tool))]
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!(
            (actual - expected).abs() < 1e-6,
            "expected {expected}, got {actual}"
        );
    }

    /// AC-1: the resolver must read the painted chain's interned config
    /// (top=7, bottom=5, line_width=0.6, layer_height=0.3), never the BASE
    /// chain's top=3 nor the placeholder's 3/3/0.2.
    #[test]
    fn resolver_reads_painted_chain_config_not_base_or_placeholder() {
        let mut region_map = RegionMapIR::default();
        let base_cfg_id = region_map.intern_config(ResolvedConfig {
            top_shell_layers: 3,
            ..ResolvedConfig::default()
        });
        let painted_cfg_id = region_map.intern_config(ResolvedConfig {
            top_shell_layers: 7,
            bottom_shell_layers: 5,
            line_width: 0.6,
            layer_height: 0.3,
            ..ResolvedConfig::default()
        });
        assert_ne!(
            base_cfg_id, painted_cfg_id,
            "fixture must intern two distinct configs"
        );

        region_map.entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj-a".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan {
                config: base_cfg_id,
                ..RegionPlan::default()
            },
        );
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj-a".to_string(),
                region_id: 0,
                variant_chain: material_chain(1),
            },
            RegionPlan {
                config: painted_cfg_id,
                ..RegionPlan::default()
            },
        );

        let chain = material_chain(1);
        let params = resolve_shell_params(&region_map, "obj-a", &chain);
        assert_eq!(params.top, 7);
        assert_eq!(params.bottom, 5);
        assert_close(params.width_mm, 0.6);
        assert_close(params.layer_height_mm, 0.3);
    }

    /// AC-4: `extensions["outer_wall_line_width"] = Float(0.62)` with
    /// `line_width = 0.45` must resolve the width to 0.62, not 0.45.
    #[test]
    fn outer_wall_line_width_is_honoured() {
        let mut extensions = BTreeMap::new();
        extensions.insert(
            "outer_wall_line_width".to_string(),
            ConfigValue::Float(0.62),
        );
        let cfg = ResolvedConfig {
            line_width: 0.45,
            extensions,
            ..ResolvedConfig::default()
        };
        let params = shell_params_from_config(&cfg);
        assert_close(params.width_mm, 0.62);
    }

    /// AC-5: `extensions["nozzle_diameter"] = Float(0.8)` with `line_width = 0.0`
    /// must resolve the width to 1.125 * 0.8 = 0.9.
    #[test]
    fn nozzle_diameter_comes_from_config() {
        let mut extensions = BTreeMap::new();
        extensions.insert("nozzle_diameter".to_string(), ConfigValue::Float(0.8));
        let cfg = ResolvedConfig {
            line_width: 0.0,
            extensions,
            ..ResolvedConfig::default()
        };
        let params = shell_params_from_config(&cfg);
        assert_close(params.width_mm, 0.9);
    }

    /// AC-N1: an object with no RegionKey at all falls back to the documented
    /// terminal defaults (top=3, bottom=3, width=1.125*0.4=0.45, layer=0.2).
    #[test]
    fn missing_region_key_uses_single_documented_fallback() {
        let region_map = RegionMapIR::default();
        let chain = material_chain(1);
        let params = resolve_shell_params(&region_map, "obj-a", &chain);
        assert_eq!(params.top, 3);
        assert_eq!(params.bottom, 3);
        assert_close(params.width_mm, 0.45);
        assert_close(params.layer_height_mm, 0.2);
    }

    /// AC-N3: `ext_abs_mm` resolves the four `outer_wall_line_width` forms.
    #[test]
    fn percent_widths_resolve_against_nozzle_base() {
        let mut cfg = ResolvedConfig::default();
        cfg.extensions.insert(
            "outer_wall_line_width".to_string(),
            ConfigValue::Percent(150.0),
        );
        assert_eq!(ext_abs_mm(&cfg, "outer_wall_line_width", 0.4), Some(0.6));

        let mut cfg2 = ResolvedConfig::default();
        cfg2.extensions.insert(
            "outer_wall_line_width".to_string(),
            ConfigValue::FloatOrPercent {
                value: 150.0,
                is_percent: true,
            },
        );
        assert_eq!(ext_abs_mm(&cfg2, "outer_wall_line_width", 0.4), Some(0.6));

        let mut cfg3 = ResolvedConfig::default();
        cfg3.extensions.insert(
            "outer_wall_line_width".to_string(),
            ConfigValue::FloatOrPercent {
                value: 0.62,
                is_percent: false,
            },
        );
        assert_eq!(ext_abs_mm(&cfg3, "outer_wall_line_width", 0.4), Some(0.62));

        let mut cfg4 = ResolvedConfig::default();
        cfg4.extensions.insert(
            "outer_wall_line_width".to_string(),
            ConfigValue::Percent(150.0),
        );
        assert_eq!(ext_abs_mm(&cfg4, "outer_wall_line_width", 0.0), None);
    }

    /// AC-N4: an object with a BASE RegionKey (top=6) but no painted-chain key
    /// must fall back to the BASE chain's top=6, not the terminal default 3.
    #[test]
    fn missing_chain_falls_back_to_base_chain_not_default() {
        let mut region_map = RegionMapIR::default();
        let base_cfg_id = region_map.intern_config(ResolvedConfig {
            top_shell_layers: 6,
            ..ResolvedConfig::default()
        });
        region_map.entries.insert(
            RegionKey {
                global_layer_index: 0,
                object_id: "obj-a".to_string(),
                region_id: 0,
                variant_chain: vec![],
            },
            RegionPlan {
                config: base_cfg_id,
                ..RegionPlan::default()
            },
        );
        let chain = material_chain(1);
        let params = resolve_shell_params(&region_map, "obj-a", &chain);
        assert_eq!(params.top, 6);
    }
}

#[cfg(test)]
mod canonical_trim_guard_tests {
    use super::{filter_unprintable_base_remainder, remove_top_bottom_merge_dimples};
    use crate::polygon_ops::union_ex;
    use slicer_ir::{ExPolygon, Point2, Polygon};

    fn ring(points: &[(i64, i64)]) -> Polygon {
        Polygon {
            points: points.iter().map(|&(x, y)| Point2 { x, y }).collect(),
        }
    }

    fn doubled_area(points: &[Point2]) -> i128 {
        let n = points.len();
        (0..n)
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % n]);
                i128::from(a.x) * i128::from(b.y) - i128::from(b.x) * i128::from(a.y)
            })
            .sum()
    }

    fn cross(a: Point2, b: Point2, c: Point2) -> i128 {
        i128::from(b.x - a.x) * i128::from(c.y - a.y)
            - i128::from(b.y - a.y) * i128::from(c.x - a.x)
    }

    fn within_box(a: Point2, b: Point2, p: Point2) -> bool {
        a.x.min(b.x) <= p.x && p.x <= a.x.max(b.x) && a.y.min(b.y) <= p.y && p.y <= a.y.max(b.y)
    }

    /// Independent strict-simplicity predicate (the typed-projection contract in
    /// `docs/03_wit_and_manifest.md`): no vertex lies on a non-adjacent edge and
    /// no two non-adjacent edges properly cross.
    fn strictly_simple(points: &[Point2]) -> bool {
        let n = points.len();
        if n < 3 {
            return false;
        }
        for i in 0..n {
            let (a, b) = (points[i], points[(i + 1) % n]);
            for (k, &p) in points.iter().enumerate() {
                if k == i || k == (i + 1) % n {
                    continue;
                }
                if cross(a, b, p) == 0 && within_box(a, b, p) {
                    return false;
                }
            }
            for j in (i + 2)..n {
                if i == 0 && j == n - 1 {
                    continue;
                }
                let (c, d) = (points[j], points[(j + 1) % n]);
                let (d1, d2) = (cross(a, b, c), cross(a, b, d));
                let (d3, d4) = (cross(c, d, a), cross(c, d, b));
                if d1.signum() * d2.signum() < 0 && d3.signum() * d4.signum() < 0 {
                    return false;
                }
            }
        }
        true
    }

    /// The `hole_void_classic` layer-5 BASE remainder the lightning typed
    /// projection rejected (`lightning_migration_tdd::typed_projection_is_atomic_and_neutral`):
    /// after the top/bottom patch was subtracted, a needle at most 2 units wide
    /// runs from `(2800000,-950731)` down `x≈2799998..2800000` and back up the
    /// right edge, so that vertex sits on the non-adjacent edge
    /// `(2800000,-2049991)->(2800000,2049984)`.
    fn hole_void_classic_layer5_remainder() -> ExPolygon {
        ExPolygon {
            contour: ring(&[
                (-2695202, -2050000),
                (-2695602, -2045942),
                (2800000, -950731),
                (2799998, -2049999),
                (2800000, -2049991),
                (2800000, 2049984),
                (2799999, 2049998),
                (2799987, 2050000),
                (-2799984, 2050000),
                (-2799998, 2049999),
                (-2799999, 2049998),
                (-2800000, 2049984),
                (-2800000, -2049984),
                (-2799999, -2049998),
                (-2799987, -2050000),
            ]),
            holes: Vec::new(),
        }
    }

    #[test]
    fn unprintable_remainder_filter_removes_the_subtraction_needle() {
        let input = hole_void_classic_layer5_remainder();
        assert!(
            !strictly_simple(&input.contour.points),
            "fixture must reproduce the rejected self-touching ring"
        );
        // Needle triangle (2800000,-950731)/(2799998,-2049999)/(2800000,-2049991).
        let needle_doubled = cross(
            input.contour.points[2],
            input.contour.points[3],
            input.contour.points[4],
        )
        .abs();
        let input_doubled = doubled_area(&input.contour.points);

        let output = filter_unprintable_base_remainder(std::slice::from_ref(&input));

        assert_eq!(output.len(), 1, "the printable body stays one polygon");
        let contour = &output[0].contour.points;
        assert!(output[0].holes.is_empty());
        assert!(
            strictly_simple(contour),
            "the opened remainder must be strictly simple: {contour:?}"
        );
        let output_doubled = doubled_area(contour);
        assert!(output_doubled > 0, "contour stays CCW");
        // Opening by 5 units with miter limit 3 restores every edge and convex
        // corner of the body, so beyond the needle it may only lose Clipper's
        // integer rounding: at most a 1-unit band along the perimeter (doubled
        // area 2 * perimeter * 1). Losing a real feature (a corner, the diagonal
        // cut) would exceed this; keeping the needle fails strictness above.
        let perimeter: f64 = {
            let p = &input.contour.points;
            (0..p.len())
                .map(|i| {
                    let (a, b) = (p[i], p[(i + 1) % p.len()]);
                    ((b.x - a.x) as f64).hypot((b.y - a.y) as f64)
                })
                .sum()
        };
        let rounding_band_doubled = (2.0 * perimeter).ceil() as i128;
        // An exact opening is a subset of its input; at integer resolution a
        // rounded corner vertex may still step out by one unit, so anything the
        // output gains must also fit in the rounding band.
        let gained_doubled: i128 =
            crate::polygon_ops::difference_ex(&output, std::slice::from_ref(&input))
                .iter()
                .map(|piece| {
                    doubled_area(&piece.contour.points)
                        - piece
                            .holes
                            .iter()
                            .map(|hole| doubled_area(&hole.points).abs())
                            .sum::<i128>()
                })
                .sum();
        assert!(
            gained_doubled <= rounding_band_doubled,
            "an opening only gains integer rounding (gained {gained_doubled}, band {rounding_band_doubled})"
        );
        let lost = input_doubled - output_doubled;
        assert!(
            lost >= needle_doubled && lost <= needle_doubled + rounding_band_doubled,
            "opening must drop the needle and otherwise only rounding \
             (lost {lost}, needle {needle_doubled}, rounding band {rounding_band_doubled}; doubled units²)"
        );
    }

    #[test]
    fn merge_dimple_removal_closes_a_one_unit_slit() {
        // Side-segmented colour and its top/bottom projection meet across a
        // 1-unit slit: a plain union keeps two pieces, canonical #7235 closing
        // by SCALED_EPSILON (1 unit) fuses them.
        let side = ExPolygon {
            contour: ring(&[(0, 0), (5000, 0), (5000, 10000), (0, 10000)]),
            holes: Vec::new(),
        };
        let top_bottom = ExPolygon {
            contour: ring(&[(5001, 0), (10000, 0), (10000, 10000), (5001, 10000)]),
            holes: Vec::new(),
        };
        let merged = vec![side, top_bottom];
        assert_eq!(union_ex(&merged).len(), 2, "plain union keeps the slit");

        let closed = remove_top_bottom_merge_dimples(&merged);

        assert_eq!(closed.len(), 1, "closing fuses the slit: {closed:?}");
        assert_eq!(doubled_area(&closed[0].contour.points), 2 * 10000 * 10000);
        assert!(closed[0].holes.is_empty());
    }
}
