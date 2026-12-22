// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: src/libslic3r/Arachne/SkeletalTrapezoidation.cpp
// (`constructFromPolygons`, `transferEdge`, `discretize`),
// src/libslic3r/Arachne/utils/SkeletalTrapezoidationGraph.cpp (`makeRib`),
// src/libslic3r/Geometry/VoronoiUtils.cpp (`compute_segment_cell_range`,
// `compute_point_cell_range`, `get_source_point`, `get_source_segment`),
// src/libslic3r/Geometry.cpp (`is_point_inside_polygon_corner`).
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! `SkeletalTrapezoidationGraph`: the Orca-shaped half-edge graph, built by a
//! faithful per-cell port of Arachne's `constructFromPolygons` /
//! `transferEdge` / `makeRib` over [`crate::voronoi::voronoi_from_segments`]'s
//! boostvoronoi-shaped [`crate::voronoi::HalfEdgeGraph`].
//!
//! # Topology (packet 113c — faithful graph construction)
//!
//! Unlike the earlier port (packets 112 / 113b), `next`/`prev`/`twin` are **no
//! longer a 1:1 copy** of boostvoronoi's raw per-cell DCEL. That verbatim copy
//! encoded "walk around one Voronoi cell's own boundary," which is not the same
//! as "continue along the medial-axis spine," and broke `getNextUnconnected`-style
//! domain traversal at every junction. Instead, [`SkeletalTrapezoidationGraph::from_polygons`]
//! now:
//!
//! - iterates the raw Voronoi **cells** (both point-cells at polygon vertices
//!   and segment-cells at polygon edges), narrowing each to the medial-axis
//!   sub-arc via `compute_segment_cell_range` / `compute_point_cell_range`
//!   (vertex-coordinate boundary matching plus a point-cell polygon-corner
//!   membership gate);
//! - builds a **fresh** local half-edge chain per cell (`transferEdge`), one
//!   graph edge per (discretized) raw Voronoi sub-segment, chained via
//!   `prev`/`next`;
//! - inserts a rib pair (`EdgeType::EXTRA_VD`) **after every transferred edge
//!   except each cell's final closing edge** (`makeRib`), reassigning the
//!   caller's cursor to the rib's `back_edge` so the chain **interleaves**
//!   (`spine → forth_rib` dead-end; `back_rib → next spine → forth_rib` …);
//! - cross-links adjacent cells by mirror-constructing the matching chain when
//!   a raw Voronoi edge's twin was already transferred, stepping
//!   `twin.prev.twin.prev` and setting `.twin` bidirectionally on the shared
//!   spine edges.
//!
//! This interleaving is exactly what makes `getNextUnconnected`
//! (`walk .next until a dead end, then take that edge's .twin`) correctly walk
//! through junction/branch vertices of any degree.
//!
//! # Half-edge `to` vertex
//!
//! [`STHalfEdge`] stores only `start_vertex` (the "from" vertex); the "to"
//! vertex is recovered from the edge's twin's `start_vertex` (boostvoronoi's
//! `edge.vertex1() == edge.twin().vertex0()` convention). The construction sets
//! `.twin` bidirectionally on every spine and rib edge. The construction
//! finalizer removes collapsed tombstones and verifies twin involution, so this
//! holds for every edge returned by [`SkeletalTrapezoidationGraph::from_polygons`].
//!
//! # Sentinel / storage conventions
//!
//! Topology fields use [`crate::voronoi::NO_INDEX`] (`usize::MAX`) for "no
//! value", and vertices/edges live in `Vec`s indexed by `usize` — Vec+index is
//! actually safer than OrcaSlicer's raw-pointer/`std::list` scheme (index
//! stability across `push` is guaranteed). Iteration is over stable index
//! order with no `HashMap`, so construction is deterministic (AC-N3).
//!
//! - **`distance_to_boundary`** (per vertex): boundary (rib-foot) nodes are the
//!   sentinel `0.0`; spine nodes are the nearest point-to-segment clearance,
//!   which `makeRib` additionally (re)asserts via its perpendicular-foot
//!   projection onto the source segment's infinite line.
//! - **`r_min`/`r_max`** (per edge): `(min, max)` of the edge's two endpoints'
//!   `distance_to_boundary`, always finite and `r_min <= r_max`.
//! - **`central`** defaults `false` — the centrality pass fills it in.

use std::collections::HashSet;
use std::fmt;

use slicer_ir::{ExPolygon, Point2, Polygon, UNITS_PER_MM};

use super::discretize::discretize_parabolic_edge;
use super::rib::{EdgeType, RibData};
use crate::beading::Beading;
use crate::voronoi::{self, Segment, SourceCategory, Vertex, VoronoiError, NO_INDEX};

/// Numerical tolerance (in `f64` scaled-integer units) below which a length or
/// direction magnitude is treated as zero.
const EPS: f64 = 1e-6;

/// Spacing bound (in scaled-integer units) between consecutive sample points
/// when discretizing a curved (parabolic) Voronoi edge, mirroring OrcaSlicer's
/// `discretization_step_size`. 0.2 mm in this crate's unit space
/// (`1 unit = 100 nm`, so `0.2 mm = 2000 units`). Only affects the geometric
/// fidelity of curved edges (more sub-segments = closer chord fit); topology,
/// closure, and determinism are independent of its exact value.
pub const DISCRETIZATION_STEP_UNITS: f64 = 0.2 * UNITS_PER_MM;

/// A `SkeletalTrapezoidationGraph` vertex: a graph node annotated with its
/// distance to the nearest input polygon boundary edge.
///
/// Mirrors OrcaSlicer's `SkeletalTrapezoidationJoint`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct STVertex {
    /// This vertex's position, in the scaled-integer unit space of the input
    /// polygons (`f64` coordinates).
    pub position: Vertex,
    /// Nearest distance from `position` to any input polygon boundary edge.
    /// Rib-foot (boundary) nodes carry the sentinel `0.0`.
    pub distance_to_boundary: f64,
    /// The number of extrusion beads (walls) this vertex should carry, as
    /// decided by the `assign_bead_counts` pass. `None` until that pass runs.
    pub bead_count: Option<u32>,
    /// Fractional position within a bead-count transition region, in `[0, 1]`.
    /// Set by the `apply_transitions` pass.
    pub transition_ratio: f64,
}

/// A `SkeletalTrapezoidationGraph` half-edge.
///
/// Mirrors OrcaSlicer's `SkeletalTrapezoidationEdge`. Topology fields
/// (`start_vertex`/`twin`/`next`/`prev`) encode the freshly-constructed
/// per-cell-chain-with-interleaved-ribs topology (packet 113c), **not** a 1:1
/// copy of the raw boostvoronoi DCEL. Same sentinel convention
/// ([`crate::voronoi::NO_INDEX`] for "no value").
#[derive(Debug, Clone, PartialEq)]
pub struct STHalfEdge {
    /// Index into [`SkeletalTrapezoidationGraph::vertices`] for this
    /// half-edge's start ("from") point, or [`crate::voronoi::NO_INDEX`].
    pub start_vertex: usize,
    /// Index into [`SkeletalTrapezoidationGraph::edges`] for this half-edge's
    /// twin, or [`crate::voronoi::NO_INDEX`]. The half-edge's "to" vertex is
    /// `edges[twin].start_vertex`.
    pub twin: usize,
    /// Index into [`SkeletalTrapezoidationGraph::edges`] for the next
    /// half-edge along the spine/rib chain, or [`crate::voronoi::NO_INDEX`]
    /// (a dead end — e.g. every rib `forth_edge`).
    pub next: usize,
    /// Index into [`SkeletalTrapezoidationGraph::edges`] for the previous
    /// half-edge along the chain, or [`crate::voronoi::NO_INDEX`] (a
    /// domain/quad start — e.g. every rib `back_edge`).
    pub prev: usize,
    /// Minimum of this edge's two endpoints' `distance_to_boundary`.
    pub r_min: f64,
    /// Maximum of this edge's two endpoints' `distance_to_boundary`.
    pub r_max: f64,
    /// Whether this edge is on the "central" spine of the skeleton. Filled in
    /// by the centrality pass; `false` here.
    pub central: bool,
    /// `true` for a curved (parabolic point-to-segment bisector) spine edge;
    /// `false` for straight spine edges and all rib edges.
    pub is_curved: bool,
    /// Vestigial since packet 113c (ribs are now the ordinary `twin` pair, so
    /// this is never populated by construction). Retained as a field for
    /// source compatibility with hand-built test fixtures; always `None`.
    pub rib_twin: Option<usize>,
    /// Vestigial since packet 113c (the separate quad-cell side table was
    /// removed; ribs live directly in `edges`). Retained as a field for source
    /// compatibility; always `None`.
    pub quad_cell: Option<u32>,
    /// Classification of this edge: normal spine edge (`NORMAL`) or synthetic
    /// rib edge (`EXTRA_VD`). Set directly by construction.
    pub edge_type: EdgeType,
    /// Transition-mid annotations placed by
    /// [`super::propagation::generate_transition_mids`] before `apply_transitions`
    /// splits edges at these positions.
    pub transition_mids: Vec<TransitionMiddle>,
    /// Transition-end annotations placed by
    /// [`super::propagation::generate_all_transition_ends`], consumed by
    /// [`super::propagation::apply_transitions`].
    pub transition_ends: Vec<TransitionEnd>,
}

/// A single transition-middle annotation on a half-edge, placed by
/// [`super::propagation::generate_transition_mids`].
///
/// Mirrors OrcaSlicer's `TransitionMiddle` struct.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionMiddle {
    /// Position along the half-edge at which the transition from
    /// `lower_bead_count` to `lower_bead_count + 1` occurs, as a fraction of
    /// the edge length (`0.0..=1.0`).
    pub pos: f64,
    /// The bead count on the lower-R side of the transition.
    pub lower_bead_count: u32,
    /// Radius (`distance_to_boundary`) at which the transition occurs.
    pub mid_r: f64,
}

/// A transition end annotation placed by `generate_all_transition_ends`,
/// consumed by `apply_transitions` to split edges at the end positions.
///
/// Mirrors OrcaSlicer's `TransitionEnd` struct.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TransitionEnd {
    /// Position along the half-edge as a fraction of the edge length (`0.0..=1.0`).
    pub pos: f64,
    /// The bead count on the lower-R side of the transition.
    pub lower_bead_count: u32,
    /// Radius (`distance_to_boundary`) at which this end occurs.
    pub mid_r: f64,
    /// Whether this end is the lower end (`true`) or upper end (`false`).
    pub is_lower_end: bool,
}

impl Default for STHalfEdge {
    fn default() -> Self {
        Self {
            start_vertex: NO_INDEX,
            twin: NO_INDEX,
            next: NO_INDEX,
            prev: NO_INDEX,
            r_min: 0.0,
            r_max: 0.0,
            central: false,
            is_curved: false,
            rib_twin: None,
            quad_cell: None,
            edge_type: EdgeType::NORMAL,
            transition_mids: Vec::new(),
            transition_ends: Vec::new(),
        }
    }
}

/// The Orca-shaped skeletal trapezoidation half-edge graph.
///
/// Built via [`SkeletalTrapezoidationGraph::from_polygons`]. See the module
/// docs for the per-cell chain + interleaved-rib topology.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SkeletalTrapezoidationGraph {
    /// All graph vertices, indexed by [`STHalfEdge::start_vertex`].
    pub vertices: Vec<STVertex>,
    /// All half-edges, indexed by [`STHalfEdge::twin`]/`next`/`prev`.
    pub edges: Vec<STHalfEdge>,
    /// Whether [`super::centrality::filter_central`] has been run yet.
    pub centrality_filtered: bool,
    /// Rib-topology payload. Empty since packet 113c (ribs live in `edges`).
    pub rib: RibData,
    /// Per-vertex `Beading` side table, parallel to `vertices` (packet 141
    /// Step 1, N7). Mirrors OrcaSlicer's `std::vector<BeadingPropagation>
    /// beading_propagation` (`SkeletalTrapezoidation.hpp`,
    /// `SkeletalTrapezoidation.cpp:2091-2127` for the `getBeading` /
    /// `getNearestBeading` accessors). Initialised to `vec![None;
    /// vertices.len()]` in [`SkeletalTrapezoidationGraph::from_polygons`]
    /// and populated vertex-by-vertex by
    /// [`super::propagation::populate_beading_propagation`] (one entry per
    /// vertex whose `bead_count` is `Some(_)`); the merge branch of
    /// [`super::propagation::propagate_beadings_downward_with_transition_dist`]
    /// overwrites merged vertices' entries with a width/location-blended
    /// beading when both endpoints already carry one. Step 2 (N1) reads
    /// this via [`SkeletalTrapezoidationGraph::get_beding`] /
    /// [`SkeletalTrapezoidationGraph::get_nearest_beding`].
    pub beading_propagation: Vec<Option<Beading>>,
    /// Per-vertex `dist_to_bottom_source` (slicer units), parallel to
    /// `beading_propagation`. Mirrors the field of the same name on
    /// OrcaSlicer's `BeadingPropagation` (`SkeletalTrapezoidationJoint.hpp`),
    /// which canonical stores *with* each node's beading: `0` for a beading
    /// computed from the node's own bead count
    /// ([`super::propagation::populate_beading_propagation`]), and the
    /// lower node's value plus the edge length for a beading copied upward
    /// ([`super::propagation::propagate_beadings_upward`]).
    /// [`super::propagation::propagate_beadings_downward_with_transition_dist`]
    /// reads it as the numerator of canonical `propagateBeadingsDownward`'s
    /// `ratio_of_top`, so a thin beading copied far up a spine is overwritten
    /// by the wider beading coming down from the top.
    ///
    /// An empty or short vector reads as `0.0` for the missing vertices (the
    /// value of a freshly constructed `BeadingPropagation`).
    pub beading_dist_to_bottom_source: Vec<f64>,
}

/// Errors from [`SkeletalTrapezoidationGraph::from_polygons`].
#[derive(Debug, Clone, PartialEq)]
pub enum SktError {
    /// `from_polygons` was called with an empty polygon slice, or every
    /// supplied polygon contributed zero boundary segments.
    EmptyInput,
    /// An input polygon ring (contour or hole) has fewer than 3 points.
    DegeneratePolygon(String),
    /// The underlying segment Voronoi diagram construction failed.
    Voronoi(VoronoiError),
    /// Graph construction produced a surviving edge with malformed topology.
    MalformedTopology(String),
}

impl fmt::Display for SktError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SktError::EmptyInput => write!(
                f,
                "SkeletalTrapezoidationGraph::from_polygons: empty polygon input"
            ),
            SktError::DegeneratePolygon(msg) => write!(
                f,
                "SkeletalTrapezoidationGraph::from_polygons: degenerate polygon: {msg}"
            ),
            SktError::Voronoi(err) => write!(
                f,
                "SkeletalTrapezoidationGraph::from_polygons: voronoi construction failed: {err}"
            ),
            SktError::MalformedTopology(msg) => write!(
                f,
                "SkeletalTrapezoidationGraph::from_polygons: malformed topology: {msg}"
            ),
        }
    }
}

impl std::error::Error for SktError {}

impl From<VoronoiError> for SktError {
    fn from(err: VoronoiError) -> Self {
        SktError::Voronoi(err)
    }
}

/// Duplicates shared boundary start-nodes so each quad traversal has a
/// unique start, mirroring OrcaSlicer's `separatePointyQuadEndNodes`
/// (`SkeletalTrapezoidation.cpp` / `SkeletalTrapezoidationGraph.cpp`).
///
/// Iterates all half-edges; for each chain head (`prev == NO_INDEX`), if
/// its `start_vertex` was already seen, duplicates the vertex and repoints
/// the chain head. This ensures each quad owns a private start node,
/// preventing cross-quad contamination during junction generation.
///
/// NOTE: incident-edge normalization (canonical's `edge.from->incident_edge
/// = &edge`) is a documented no-op in PNP — `STVertex` has no
/// `incident_edge` field (confirmed as a fan-walk optimization, not
/// correctness; PNP's all-edges scans produce the same results).
fn separate_pointy_quad_end_nodes(vertices: &mut Vec<STVertex>, edges: &mut Vec<STHalfEdge>) {
    let mut seen: HashSet<usize> = HashSet::new();
    for i in 0..edges.len() {
        if edges[i].prev != NO_INDEX {
            continue; // Not a chain head.
        }
        let from_v = edges[i].start_vertex;
        if from_v == NO_INDEX {
            continue;
        }
        if seen.contains(&from_v) {
            // Duplicate the vertex and repoint the chain head.
            let new_v = vertices.len();
            vertices.push(vertices[from_v]);
            edges[i].start_vertex = new_v;
            // The twin's "to" vertex is derived from edges[i].start_vertex,
            // so no explicit twin update is needed — changing start_vertex
            // implicitly changes the twin's "to" vertex.
        } else {
            seen.insert(from_v);
        }
    }
}

/// Removes degenerate zero-length edges produced by integer rounding,
/// mirroring OrcaSlicer's `collapseSmallEdges`
/// (`SkeletalTrapezoidationGraph.cpp:310-431`).
///
/// The snap distance is 5 nm (0.05 PNP units at `UNITS_PER_MM = 10_000`,
/// matching OrcaSlicer's default `snap_dist = 5` in its 1-nm-unit system).
///
/// Two collapse patterns are applied per quad (chain of edges starting from
/// an edge with `prev == NO_INDEX`):
///
/// **Pattern A**: If the quad has a middle edge (3-edge quad) and its
/// endpoints are within snap distance, collapse the middle edge — merge its
/// "to" vertex into its "from" vertex and splice it out.
///
/// **Pattern B** (finding #7): If both side edges of the quad have
/// collapsable length, bypass the quad entirely — reconnect the twin of
/// the start edge to the twin of the end edge, merging the two side nodes.
///
/// Collapsed edges are temporarily marked with `start_vertex == NO_INDEX` and
/// merged-away vertices remain in storage while this routine rewires by stable
/// index. [`compact_graph_after_collapse`] removes both kinds of tombstone
/// before the graph is exposed publicly, matching canonical
/// `collapseSmallEdges`'s physical erasure from its edge and node lists.
///
/// NOTE: incident-edge SET/READ lines are skipped (PNP's `STVertex` has no
/// `incident_edge` field — documented no-op).
fn collapse_small_edges(vertices: &mut Vec<STVertex>, edges: &mut Vec<STHalfEdge>) {
    // 5 nm snap distance in PNP units (1 unit = 100 nm).
    const SNAP_DIST_SQ: f64 = 0.05 * 0.05;

    let should_collapse = |vertices: &[STVertex], a: usize, b: usize| -> bool {
        if a == NO_INDEX || b == NO_INDEX {
            return false;
        }
        let dx = vertices[a].position.x - vertices[b].position.x;
        let dy = vertices[a].position.y - vertices[b].position.y;
        (dx * dx + dy * dy) < SNAP_DIST_SQ
    };

    // Iterate chain heads (prev == NO_INDEX) and process each quad.
    // Matches canonical `collapseSmallEdges` which only processes chain heads.
    let chain_heads: Vec<usize> = (0..edges.len())
        .filter(|&i| edges[i].prev == NO_INDEX && edges[i].start_vertex != NO_INDEX)
        .collect();

    for head in chain_heads {
        if head >= edges.len() || edges[head].start_vertex == NO_INDEX {
            continue;
        }

        // Find the quad: walk next pointers to find the end.
        let quad_start = head;
        let mut quad_end = quad_start;
        let mut count = 0;
        while edges[quad_end].next != NO_INDEX && count < 1000 {
            quad_end = edges[quad_end].next;
            count += 1;
        }
        if quad_end == quad_start {
            continue; // Single-edge chain, nothing to collapse
        }

        let quad_mid = if edges[quad_start].next == quad_end {
            None // 2-edge quad, no middle edge
        } else {
            Some(edges[quad_start].next)
        };

        // Pattern A: collapse the middle edge of a 3-edge quad.
        if let Some(mid) = quad_mid {
            if mid < edges.len() {
                let mid_twin = edges[mid].twin;
                let mid_from = edges[mid].start_vertex;
                let mid_to = if mid_twin != NO_INDEX {
                    edges[mid_twin].start_vertex
                } else {
                    NO_INDEX
                };
                if mid_from != NO_INDEX
                    && mid_to != NO_INDEX
                    && should_collapse(vertices, mid_from, mid_to)
                {
                    // Merge mid_to into mid_from: repoint all edges starting from mid_to.
                    for e in edges.iter_mut() {
                        if e.start_vertex == mid_to {
                            e.start_vertex = mid_from;
                        }
                    }
                    // Splice the middle edge out of its chain.
                    let prev = edges[mid].prev;
                    let next = edges[mid].next;
                    if prev != NO_INDEX {
                        edges[prev].next = next;
                    }
                    if next != NO_INDEX {
                        edges[next].prev = prev;
                    }
                    // Splice the twin out of its chain.
                    if mid_twin != NO_INDEX {
                        let twin_prev = edges[mid_twin].prev;
                        let twin_next = edges[mid_twin].next;
                        if twin_prev != NO_INDEX {
                            edges[twin_prev].next = twin_next;
                        }
                        if twin_next != NO_INDEX {
                            edges[twin_next].prev = twin_prev;
                        }
                    }
                    // Mark both as removed.
                    edges[mid].start_vertex = NO_INDEX;
                    edges[mid].prev = NO_INDEX;
                    edges[mid].next = NO_INDEX;
                    if mid_twin != NO_INDEX {
                        edges[mid_twin].start_vertex = NO_INDEX;
                        edges[mid_twin].prev = NO_INDEX;
                        edges[mid_twin].next = NO_INDEX;
                    }
                }
            }
        }

        // Finding #7 — Pattern B: bypass the quad entirely when both side
        // edges are collapsable. Matching canonical
        // `SkeletalTrapezoidationGraph.cpp:395-420`.
        if quad_start >= edges.len() || quad_end >= edges.len() {
            continue;
        }
        let start_twin = edges[quad_start].twin;
        let end_twin = edges[quad_end].twin;
        if start_twin == NO_INDEX || end_twin == NO_INDEX {
            continue;
        }
        let start_from = edges[quad_start].start_vertex;
        let start_to = edges[start_twin].start_vertex;
        let end_from = edges[quad_end].start_vertex;
        let end_to = edges[end_twin].start_vertex;

        if should_collapse(vertices, start_from, end_to)
            && should_collapse(vertices, start_to, end_from)
        {
            // Pattern B: bypass the quad — reconnect twins.
            // Merge start_from into end_to (keep end_to).
            for e in edges.iter_mut() {
                if e.start_vertex == start_from {
                    e.start_vertex = end_to;
                }
            }
            // Reconnect: start_twin's twin becomes end_twin and vice versa.
            edges[start_twin].twin = end_twin;
            edges[end_twin].twin = start_twin;
            // Splice start and end edges out of their chains.
            // (start has no prev, end has no next — they're chain boundaries)
            // Remove start edge.
            edges[quad_start].start_vertex = NO_INDEX;
            edges[quad_start].prev = NO_INDEX;
            edges[quad_start].next = NO_INDEX;
            // Remove end edge.
            edges[quad_end].start_vertex = NO_INDEX;
            edges[quad_end].prev = NO_INDEX;
            edges[quad_end].next = NO_INDEX;
            // Remove middle edges if any.
            if let Some(mid) = quad_mid {
                if mid < edges.len() && edges[mid].start_vertex != NO_INDEX {
                    let mid_twin = edges[mid].twin;
                    edges[mid].start_vertex = NO_INDEX;
                    edges[mid].prev = NO_INDEX;
                    edges[mid].next = NO_INDEX;
                    if mid_twin != NO_INDEX {
                        edges[mid_twin].start_vertex = NO_INDEX;
                        edges[mid_twin].prev = NO_INDEX;
                        edges[mid_twin].next = NO_INDEX;
                    }
                }
            }
        }
    }
}

/// Removes collapse tombstones, remaps stable indices, and verifies the public
/// graph topology produced by [`collapse_small_edges`].
fn compact_graph_after_collapse(
    vertices: &mut Vec<STVertex>,
    edges: &mut Vec<STHalfEdge>,
) -> Result<(), SktError> {
    let mut edge_remap = vec![NO_INDEX; edges.len()];
    let mut next_edge_idx = 0usize;
    for (old_idx, edge) in edges.iter().enumerate() {
        if edge.start_vertex != NO_INDEX {
            edge_remap[old_idx] = next_edge_idx;
            next_edge_idx += 1;
        }
    }

    // Validate every surviving reference before mutating either vector. A live
    // edge pointing into a collapse tombstone cannot be repaired by remapping.
    for (edge_idx, edge) in edges.iter().enumerate() {
        if edge.start_vertex == NO_INDEX {
            continue;
        }
        for (field, target) in [
            ("twin", edge.twin),
            ("next", edge.next),
            ("prev", edge.prev),
        ] {
            if target != NO_INDEX && (target >= edges.len() || edge_remap[target] == NO_INDEX) {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has {field} reference {target} to a removed or missing edge"
                )));
            }
        }
        if edge.start_vertex >= vertices.len() {
            return Err(SktError::MalformedTopology(format!(
                "edge {edge_idx} has out-of-range start_vertex {}",
                edge.start_vertex
            )));
        }
    }

    edges.retain(|edge| edge.start_vertex != NO_INDEX);
    for edge in edges.iter_mut() {
        if edge.twin != NO_INDEX {
            edge.twin = edge_remap[edge.twin];
        }
        if edge.next != NO_INDEX {
            edge.next = edge_remap[edge.next];
        }
        if edge.prev != NO_INDEX {
            edge.prev = edge_remap[edge.prev];
        }
    }

    let mut referenced_vertices = vec![false; vertices.len()];
    for edge in edges.iter() {
        referenced_vertices[edge.start_vertex] = true;
    }
    let mut vertex_remap = vec![NO_INDEX; vertices.len()];
    let mut next_vertex_idx = 0usize;
    for (old_idx, is_referenced) in referenced_vertices.iter().copied().enumerate() {
        if is_referenced {
            vertex_remap[old_idx] = next_vertex_idx;
            next_vertex_idx += 1;
        }
    }
    let mut old_vertex_idx = 0usize;
    vertices.retain(|_| {
        let retain = referenced_vertices[old_vertex_idx];
        old_vertex_idx += 1;
        retain
    });
    for edge in edges.iter_mut() {
        edge.start_vertex = vertex_remap[edge.start_vertex];
    }

    let mut post_referenced_vertices = vec![false; vertices.len()];
    for (edge_idx, edge) in edges.iter().enumerate() {
        if edge.start_vertex >= vertices.len() {
            return Err(SktError::MalformedTopology(format!(
                "edge {edge_idx} has out-of-range compacted start_vertex {}",
                edge.start_vertex
            )));
        }
        post_referenced_vertices[edge.start_vertex] = true;

        // `twin == NO_INDEX` is a pre-existing construction artifact: cells
        // whose point-cell range is rejected (outside the polygon) or that are
        // degenerate are never transferred, so the opposite half-edge of that
        // raw Voronoi edge is never mirrored and stays twin-less. Compaction
        // neither creates nor removes that condition; it only validates the
        // twins that exist.
        if edge.twin != NO_INDEX {
            if edge.twin >= edges.len() {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has out-of-range twin {} after compaction",
                    edge.twin
                )));
            }
            if edges[edge.twin].twin != edge_idx {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has non-reciprocal twin {} after compaction",
                    edge.twin
                )));
            }
        }
        if edge.next != NO_INDEX {
            if edge.next >= edges.len() {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has out-of-range next {} after compaction",
                    edge.next
                )));
            }
            if edges[edge.next].prev != edge_idx {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has inverse-inconsistent next {} after compaction",
                    edge.next
                )));
            }
        }
        if edge.prev != NO_INDEX {
            if edge.prev >= edges.len() {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has out-of-range prev {} after compaction",
                    edge.prev
                )));
            }
            if edges[edge.prev].next != edge_idx {
                return Err(SktError::MalformedTopology(format!(
                    "edge {edge_idx} has inverse-inconsistent prev {} after compaction",
                    edge.prev
                )));
            }
        }
    }
    if let Some(vertex_idx) = post_referenced_vertices
        .iter()
        .position(|is_referenced| !is_referenced)
    {
        return Err(SktError::MalformedTopology(format!(
            "vertex {vertex_idx} is unreferenced after compaction"
        )));
    }

    Ok(())
}

impl SkeletalTrapezoidationGraph {
    /// Builds a `SkeletalTrapezoidationGraph` from closed input polygons.
    ///
    /// Each polygon's contour and holes are turned into closed loops of
    /// boundary [`Segment`]s, fed to [`crate::voronoi::voronoi_from_segments`],
    /// and the resulting diagram is converted into the per-cell chain +
    /// interleaved-rib topology described in the module docs.
    ///
    /// Returns [`SktError::EmptyInput`] for an empty `polys` slice or when
    /// every polygon contributes zero segments, and
    /// [`SktError::DegeneratePolygon`] for any ring with fewer than 3 points.
    /// Never panics.
    pub fn from_polygons(polys: &[ExPolygon]) -> Result<Self, SktError> {
        if polys.is_empty() {
            return Err(SktError::EmptyInput);
        }

        let (segments, rings, seg_prov) = flatten_polys(polys)?;
        if segments.is_empty() {
            return Err(SktError::EmptyInput);
        }

        let he = voronoi::voronoi_from_segments(&segments)?;

        // Defensive bounds-clamp on raw boostvoronoi vertex positions
        // See `clamp_implausible_vertex`'s doc comment for the full rationale.
        let input_bbox = segments_bbox(&segments);
        let clamped: Vec<Vertex> = he
            .vertices
            .iter()
            .map(|v| clamp_implausible_vertex(*v, input_bbox))
            .collect();

        let inp = Inputs {
            he: &he,
            segments: &segments,
            rings: &rings,
            seg_prov: &seg_prov,
            clamped: &clamped,
            step: DISCRETIZATION_STEP_UNITS,
        };

        let mut builder = Builder {
            vertices: Vec::new(),
            edges: Vec::new(),
            edge_to: Vec::new(),
            vd_node_to_he_node: vec![NO_INDEX; he.vertices.len()],
            vd_edge_to_he_edge: vec![NO_INDEX; he.edges.len()],
        };
        builder.build(&inp);

        // N10 construction epilogue (OrcaSlicer
        // `constructFromPolygons` in `SkeletalTrapezoidation.cpp`):
        // 1. Separate pointy quad end nodes — duplicate shared boundary
        //    start-nodes so each quad traversal has a unique start.
        // 2. Collapse small edges — remove degenerate zero-length edges
        //    produced by integer rounding.
        // NOTE: incident-edge normalization is a documented no-op in PNP
        // (STVertex has no `incident_edge` field — confirmed as fan-walk
        // optimization, not correctness; PNP's all-edges scans produce the
        // same results for all 6 canonical read sites).
        separate_pointy_quad_end_nodes(&mut builder.vertices, &mut builder.edges);
        collapse_small_edges(&mut builder.vertices, &mut builder.edges);
        compact_graph_after_collapse(&mut builder.vertices, &mut builder.edges)?;

        // Finalize radius bounds from the compacted endpoints. Collapse can
        // merge an endpoint, so Builder's pre-collapse `edge_to` side table is
        // deliberately not used here.
        for i in 0..builder.edges.len() {
            let twin = builder.edges[i].twin;
            let to_vertex = if twin == NO_INDEX {
                NO_INDEX
            } else {
                builder
                    .edges
                    .get(twin)
                    .map(|edge| edge.start_vertex)
                    .unwrap_or(NO_INDEX)
            };
            let (r_min, r_max) =
                edge_radius_bounds(&builder.vertices, builder.edges[i].start_vertex, to_vertex);
            builder.edges[i].r_min = r_min;
            builder.edges[i].r_max = r_max;
        }

        let n = builder.vertices.len();
        Ok(Self {
            vertices: builder.vertices,
            edges: builder.edges,
            centrality_filtered: false,
            rib: RibData::default(),
            beading_propagation: {
                let mut side = Vec::with_capacity(n);
                for _ in 0..n {
                    side.push(None);
                }
                side
            },
            beading_dist_to_bottom_source: vec![0.0; n],
        })
    }

    /// Returns the per-vertex `Beading` for `node_id`, or `None` if no
    /// beading has been stored for that vertex (either the side table has
    /// not been populated by
    /// [`super::propagation::populate_beading_propagation`] yet, or the
    /// vertex is a rib-foot node with `bead_count = None`).
    ///
    /// Mirrors OrcaSlicer's `SkeletalTrapezoidation::getBeading`
    /// (`SkeletalTrapezoidation.cpp:2091`). Out-of-range lookups return
    /// `None` rather than panicking; the side table is index-parallel to
    /// [`SkeletalTrapezoidationGraph::vertices`], so an in-range index is
    /// always the right one to use.
    ///
    /// The hot path carries a `debug_assert!` of the documented
    /// `Beading` invariant
    /// (`bead_widths.len() == toolpath_locations.len()`) so a regression
    /// in the population step surfaces at the first call site rather than
    /// deep in a downstream consumer.
    pub fn get_beding(&self, node_id: usize) -> Option<&Beading> {
        let entry = self.beading_propagation.get(node_id)?.as_ref();
        if let Some(beading) = entry {
            debug_assert_eq!(
                beading.bead_widths.len(),
                beading.toolpath_locations.len(),
                "beading_propagation[{node_id}] violates the bead_widths.len() == toolpath_locations.len() invariant"
            );
        }
        entry
    }

    /// Returns the nearest populated `Beading` to `node_id` within
    /// `radius_units` (in slicer units, where 1 unit = 100 nm), or `None`
    /// if no populated entry lies within the radius.
    ///
    /// Mirrors OrcaSlicer's `SkeletalTrapezoidation::getNearestBeading`
    /// (`SkeletalTrapezoidation.cpp:2098-2127`). The canonical call site
    /// uses a 0.1 mm radius (`1000` slicer units at
    /// `UNITS_PER_MM = 10_000`); the radius is a parameter here so
    /// callers can override for non-default lookups.
    ///
    /// "Nearest" is defined as Euclidean vertex-to-vertex distance in the
    /// scaled-integer unit space, matching the rest of this module's
    /// distance conventions. Self-lookups (`node_id` itself, distance 0)
    /// are returned when `node_id` is populated; for an unpopulated
    /// `node_id` with `radius_units > 0`, the function performs a
    /// breadth-first walk through the half-edge adjacency until the
    /// cumulative edge length exceeds `radius_units` or the frontier is
    /// exhausted. For `radius_units <= 0.0`, only `node_id` itself is
    /// considered (degenerate nearest-neighbour).
    pub fn get_nearest_beding(&self, node_id: usize, radius_units: f64) -> Option<&Beading> {
        if self.beading_propagation.get(node_id)?.is_some() {
            return self.get_beding(node_id);
        }
        if !radius_units.is_finite() || radius_units <= 0.0 {
            return None;
        }
        // BFS over half-edge adjacency; cumulative Euclidean edge length
        // is the distance metric. `visited` guards against the cycle a
        // graph topology can introduce (twin pair, prev/next loops).
        let mut visited: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        visited.insert(node_id);
        let mut frontier: std::collections::VecDeque<(usize, f64)> =
            std::collections::VecDeque::new();
        // Seed the frontier with the immediate neighbours via twin
        // (predecessor via twin's start_vertex) and via next/prev on the
        // edges that start at `node_id`.
        for (edge_idx, edge) in self.edges.iter().enumerate() {
            if edge.start_vertex == node_id {
                if let Some(twin_idx) = (edge.twin != NO_INDEX).then_some(edge.twin) {
                    if let Some(twin) = self.edges.get(twin_idx) {
                        let to_v = twin.start_vertex;
                        if visited.insert(to_v) {
                            let edge_len = edge_length(self, edge_idx).unwrap_or(0.0);
                            if edge_len <= radius_units {
                                frontier.push_back((to_v, edge_len));
                            }
                        }
                    }
                }
                let mut cursor = edge.next;
                let mut guard = 0usize;
                while cursor != NO_INDEX && guard <= self.edges.len() {
                    if let Some(next_edge) = self.edges.get(cursor) {
                        let to_v = next_edge.start_vertex;
                        if visited.insert(to_v) {
                            let edge_len = edge_length(self, cursor).unwrap_or(0.0);
                            if edge_len <= radius_units {
                                frontier.push_back((to_v, edge_len));
                            }
                        }
                        cursor = next_edge.next;
                    } else {
                        break;
                    }
                    guard += 1;
                }
            }
        }
        while let Some((v, dist)) = frontier.pop_front() {
            if self
                .beading_propagation
                .get(v)
                .and_then(|e| e.as_ref())
                .is_some()
            {
                // The first populated vertex popped is the nearest
                // (BFS by cumulative distance). `get_beding` re-validates
                // the structural invariant as a `debug_assert!` hot-path
                // check, so a regression in the population step surfaces
                // here.
                return self.get_beding(v);
            }
            if dist >= radius_units {
                continue;
            }
            // Expand `v`'s neighbours.
            for (edge_idx, edge) in self.edges.iter().enumerate() {
                if edge.start_vertex != v {
                    continue;
                }
                // Form 2: this walk accumulates a *travelled distance* spent
                // against the `radius_units` budget, so an unresolvable edge
                // contributes `0.0` rather than pruning the neighbour a
                // `continue` would skip.
                let edge_len = edge_length(self, edge_idx).unwrap_or(0.0);
                let new_dist = dist + edge_len;
                if new_dist > radius_units {
                    continue;
                }
                if let Some(twin_idx) = (edge.twin != NO_INDEX).then_some(edge.twin) {
                    if let Some(twin) = self.edges.get(twin_idx) {
                        let to_v = twin.start_vertex;
                        if visited.insert(to_v) {
                            frontier.push_back((to_v, new_dist));
                        }
                    }
                }
                let mut cursor = edge.next;
                let mut guard = 0usize;
                while cursor != NO_INDEX && guard <= self.edges.len() {
                    if let Some(next_edge) = self.edges.get(cursor) {
                        let to_v = next_edge.start_vertex;
                        if visited.insert(to_v) {
                            frontier.push_back((to_v, new_dist));
                        }
                        cursor = next_edge.next;
                    } else {
                        break;
                    }
                    guard += 1;
                }
            }
        }
        None
    }
}

/// Resolve a half-edge's `to` vertex through its twin's `start_vertex`.
/// Returns [`NO_INDEX`] for a missing edge, missing/out-of-range twin, or
/// unresolved twin `start_vertex`.
pub(crate) fn resolve_to_vertex(graph: &SkeletalTrapezoidationGraph, edge_idx: usize) -> usize {
    let Some(edge) = graph.edges.get(edge_idx) else {
        return NO_INDEX;
    };
    if edge.twin == NO_INDEX {
        return NO_INDEX;
    }
    graph
        .edges
        .get(edge.twin)
        .map(|twin| twin.start_vertex)
        .unwrap_or(NO_INDEX)
}

/// Euclidean length of a half-edge, or `None` when the half-edge has no
/// resolvable `to` endpoint.
///
/// Packet 06 (INC-05) makes this the single owner of half-edge length for
/// `skeletal_trapezoidation`: the module-scoped copies in `centrality.rs` and
/// `propagation.rs` are deleted in favour of this helper. Geometry mirrors
/// OrcaSlicer's `(from->p - to->p).cast<int64_t>().norm()`
/// (`SkeletalTrapezoidation.cpp` `updateIsCentral` et al.), computed directly
/// on the `f64` Voronoi vertex positions this graph stores (see
/// [`crate::voronoi::Vertex`]) rather than rounding through integer
/// coordinates.
///
/// `None` states "this half-edge has no resolvable `to` endpoint": the edge
/// index is out of range, `start_vertex == NO_INDEX`, `twin == NO_INDEX`, the
/// twin's `start_vertex` is `NO_INDEX`, or either vertex record is missing.
/// That condition is PnP-only — a [`compact_graph_after_collapse`] artifact
/// (cells whose point-cell range is rejected or that are degenerate are never
/// transferred, so the opposite half-edge of that raw Voronoi edge is never
/// mirrored and stays twin-less); canonical OrcaSlicer's
/// `constructFromPolygons` always produces both endpoints of every half-edge,
/// so canonical has no such half-edge and no sentinel to inherit. Each call
/// site states its own response to `None` (skip, contribute `0.0` travelled
/// distance, or a negative verdict).
pub(super) fn edge_length(graph: &SkeletalTrapezoidationGraph, edge_idx: usize) -> Option<f64> {
    let edge = graph.edges.get(edge_idx)?;
    if edge.start_vertex == NO_INDEX {
        return None;
    }
    let to_idx = resolve_to_vertex(graph, edge_idx);
    if to_idx == NO_INDEX {
        return None;
    }
    let from = graph.vertices.get(edge.start_vertex)?;
    let to = graph.vertices.get(to_idx)?;
    let dx = to.position.x - from.position.x;
    let dy = to.position.y - from.position.y;
    Some((dx * dx + dy * dy).sqrt())
}

/// Read-only inputs to the graph construction: the raw Voronoi diagram plus
/// the flatten-time provenance side tables. Kept separate from [`Builder`]'s
/// mutable output so reads and writes never borrow-conflict.
struct Inputs<'a> {
    he: &'a voronoi::HalfEdgeGraph,
    segments: &'a [Segment],
    /// Ring point lists, one per contour/hole, in flatten order.
    rings: &'a [Vec<Point2>],
    /// Per flattened segment: `(ring_id, position_of_point_a_in_ring)`. Used to
    /// recover a point-cell's polygon-adjacent (prev/next) corner vertices for
    /// the membership gate, resolved from `source_index` + `source_category`
    /// directly (no fragile "previous-segment-wins" assumption; see packet
    /// 113c design §Step 2 Spike Findings).
    seg_prov: &'a [(usize, usize)],
    /// boostvoronoi vertex positions, bounds-clamped, indexed like `he.vertices`.
    clamped: &'a [Vertex],
    /// Curved-edge discretization spacing bound (units).
    step: f64,
}

/// Mutable output of the graph construction.
struct Builder {
    vertices: Vec<STVertex>,
    edges: Vec<STHalfEdge>,
    /// Parallel to `edges`: each edge's "to" vertex index. `STHalfEdge` has no
    /// `to` field (it is derived from the twin downstream), but construction
    /// needs it explicitly before every edge's twin is wired.
    edge_to: Vec<usize>,
    /// boostvoronoi vertex index -> graph node index (`NO_INDEX` = not created).
    vd_node_to_he_node: Vec<usize>,
    /// boostvoronoi edge index -> last graph edge of that edge's chain
    /// (`NO_INDEX` = not yet transferred). Mirrors `vd_edge_to_he_edge`.
    vd_edge_to_he_edge: Vec<usize>,
}

impl Builder {
    /// Runs the per-cell `constructFromPolygons` loop.
    fn build(&mut self, inp: &Inputs) {
        for cell_idx in 0..inp.he.cells.len() {
            let cell = &inp.he.cells[cell_idx];
            if cell.is_degenerate || cell.incident_edge == NO_INDEX {
                continue; // "There is no spoon"
            }

            let (start_src, end_src, begin, end) = if cell.contains_point {
                match inp.point_cell_range(cell_idx) {
                    Some((src, b, e)) => (src, src, b, e),
                    None => continue,
                }
            } else if cell.contains_segment {
                match inp.segment_cell_range(cell_idx) {
                    Some((s, e_pt, b, e)) => (s, e_pt, b, e),
                    None => continue,
                }
            } else {
                continue;
            };

            if begin == NO_INDEX || end == NO_INDEX {
                continue;
            }

            let mut prev_edge = NO_INDEX;

            // Starting edge.
            self.transfer_edge(inp, begin, &mut prev_edge, start_src, end_src);
            let v0_begin = inp.vertex0_idx(begin);
            if v0_begin != NO_INDEX {
                let node = self.vd_node_to_he_node[v0_begin];
                if node != NO_INDEX {
                    self.vertices[node].distance_to_boundary = 0.0;
                }
            }
            self.make_rib(&mut prev_edge, start_src, end_src);

            // Middle edges (starting.next() .. ending, exclusive), each ribbed.
            let mut vd_edge = inp.he.edges[begin].next;
            let mut guard = 0usize;
            while vd_edge != NO_INDEX && vd_edge != end && guard <= inp.he.edges.len() {
                self.transfer_edge(inp, vd_edge, &mut prev_edge, start_src, end_src);
                self.make_rib(&mut prev_edge, start_src, end_src);
                vd_edge = inp.he.edges[vd_edge].next;
                guard += 1;
            }

            // Ending (closing) edge — NO rib after it; just mark its end node.
            self.transfer_edge(inp, end, &mut prev_edge, start_src, end_src);
            if prev_edge != NO_INDEX {
                let to = self.edge_to[prev_edge];
                if to != NO_INDEX {
                    self.vertices[to].distance_to_boundary = 0.0;
                }
            }
        }
    }

    /// Ports `transferEdge`: converts one raw Voronoi edge into one or more
    /// graph half-edges, chaining them onto `prev_edge`.
    fn transfer_edge(
        &mut self,
        inp: &Inputs,
        vd_edge: usize,
        prev_edge: &mut usize,
        start_src: Point2,
        end_src: Point2,
    ) {
        let vd_twin = inp.he.edges[vd_edge].twin;
        let source_twin = if vd_twin != NO_INDEX {
            self.vd_edge_to_he_edge[vd_twin]
        } else {
            NO_INDEX
        };

        if source_twin != NO_INDEX {
            // Branch A — the twin raw edge was already transferred; mirror it.
            let v1_idx = inp.vertex1_idx(vd_edge);
            let end_node = if v1_idx != NO_INDEX {
                self.vd_node_to_he_node[v1_idx]
            } else {
                NO_INDEX
            };
            let is_curved = inp.he.edges[vd_edge].is_curved;

            let mut twin = source_twin;
            let mut guard = 0usize;
            loop {
                if twin == NO_INDEX || guard > self.edges.len() {
                    return;
                }
                let new_from = self.edge_to[twin]; // twin.to
                let new_to = self.edges[twin].start_vertex; // twin.from
                let new_edge = self.push_edge(new_from, new_to, is_curved, EdgeType::NORMAL);
                self.edges[new_edge].twin = twin;
                self.edges[twin].twin = new_edge;
                if *prev_edge != NO_INDEX {
                    self.edges[new_edge].prev = *prev_edge;
                    self.edges[*prev_edge].next = new_edge;
                }
                *prev_edge = new_edge;

                if end_node != NO_INDEX && self.edge_to[new_edge] == end_node {
                    return;
                }

                // Step twin = twin.prev.twin.prev, guarding each hop.
                let tp = self.edges[twin].prev;
                if tp == NO_INDEX {
                    return;
                }
                let tpt = self.edges[tp].twin;
                if tpt == NO_INDEX {
                    return;
                }
                let tptp = self.edges[tpt].prev;
                if tptp == NO_INDEX {
                    return;
                }

                self.make_rib(prev_edge, start_src, end_src);
                twin = tptp;
                guard += 1;
            }
        } else {
            // Branch B — fresh transfer; discretize and build the chain.
            let disc = inp.discretize_edge(vd_edge);
            let n = disc.len();
            if n < 2 {
                return;
            }

            let mut v0 = if *prev_edge != NO_INDEX {
                self.edge_to[*prev_edge]
            } else {
                self.make_node_vd(inp, inp.vertex0_idx(vd_edge), disc[0])
            };

            let is_curved = inp.he.edges[vd_edge].is_curved;
            for p1_idx in 1..n {
                let p1 = disc[p1_idx];
                let v1 = if p1_idx < n - 1 {
                    // Interior discretization node — never registered, and
                    // (F5 fix) created with the `NAN` "uncomputed" sentinel
                    // matching `make_node_vd`, since these nodes are never
                    // ribbed so no `make_rib` overwrite will set a real
                    // perpendicular-foot distance. The previous
                    // `nearest_boundary_distance` (global min) was
                    // semantically wrong for these nodes.
                    self.push_node(p1.0, p1.1, f64::NAN)
                } else {
                    self.make_node_vd(inp, inp.vertex1_idx(vd_edge), p1)
                };

                let new_edge = self.push_edge(v0, v1, is_curved, EdgeType::NORMAL);
                if *prev_edge != NO_INDEX {
                    self.edges[new_edge].prev = *prev_edge;
                    self.edges[*prev_edge].next = new_edge;
                }
                *prev_edge = new_edge;
                v0 = v1;

                if p1_idx < n - 1 {
                    // Rib for the last sub-segment is inserted by the caller.
                    self.make_rib(prev_edge, start_src, end_src);
                }
            }

            if *prev_edge != NO_INDEX {
                self.vd_edge_to_he_edge[vd_edge] = *prev_edge;
            }
        }
    }

    /// Ports `makeRib`: inserts a rib pair from `prev_edge`'s "to" node out to
    /// its perpendicular foot on the source segment's infinite line, and
    /// reassigns the caller's cursor to the rib's `back_edge`.
    fn make_rib(&mut self, prev_edge: &mut usize, start_src: Point2, end_src: Point2) {
        let pe = *prev_edge;
        if pe == NO_INDEX {
            return;
        }
        let spine_node = self.edge_to[pe];
        if spine_node == NO_INDEX {
            return;
        }

        let sp = self.vertices[spine_node].position;
        let (px, py) = project_onto_infinite_line((sp.x, sp.y), start_src, end_src);
        let dist = ((sp.x - px).powi(2) + (sp.y - py).powi(2)).sqrt();
        self.vertices[spine_node].distance_to_boundary = dist;

        // Boundary (rib-foot) node — sentinel distance 0.
        let node = self.push_node(px, py, 0.0);

        let forth = self.push_edge(spine_node, node, false, EdgeType::EXTRA_VD);
        let back = self.push_edge(node, spine_node, false, EdgeType::EXTRA_VD);

        self.edges[pe].next = forth;
        self.edges[forth].prev = pe;
        self.edges[forth].twin = back;
        self.edges[back].twin = forth;
        // back_edge.prev / back_edge.next / forth_edge.next intentionally unset:
        // back_edge having no prev is what seeds it as an unprocessed quad start.

        *prev_edge = back;
    }

    /// Looks up or creates the graph node for a boostvoronoi vertex, mirroring
    /// `makeNode` (endpoints are shared across cells via `vd_node_to_he_node`).
    ///
    /// # F5 fix (Arachne parity audit)
    ///
    /// The node is created with `distance_to_boundary = f64::NAN` — an
    /// explicit "uncomputed" sentinel — rather than the previous
    /// `nearest_boundary_distance` (global min over all segments).
    /// OrcaSlicer's `makeNode` (`SkeletalTrapezoidation.cpp:132-143`)
    /// leaves the node at the sentinel `-1` until `makeRib` sets the
    /// perpendicular-foot value (line 459) or
    /// `constructFromPolygons` sets `0.0` on boundary start/end nodes.
    /// The previous eager global-min was semantically wrong for un-ribbed
    /// interior discretization nodes (Branch B of `transfer_edge`), which
    /// retained a plausible-looking but incorrect distance. The two
    /// consumers that actually use the value are unaffected:
    ///
    /// - `make_rib` overwrites the spine node with the perpendicular-foot
    ///   distance (line 552 in this file).
    /// - `build` sets `0.0` on boundary start/end nodes (lines 399, 419).
    ///
    /// `f64::NAN` is used instead of OrcaSlicer's `-1.0` because downstream
    /// `distance_to_boundary` math assumes non-negative values (radii), and
    /// `NAN` propagates visibly if a code path mistakenly reads an un-ribbed
    /// node's distance — surfacing the bug rather than hiding it behind a
    /// plausible-looking wrong number.
    fn make_node_vd(&mut self, inp: &Inputs, vd_idx: usize, fallback: (f64, f64)) -> usize {
        if vd_idx != NO_INDEX {
            let existing = self.vd_node_to_he_node[vd_idx];
            if existing != NO_INDEX {
                return existing;
            }
            let pos = inp.clamped[vd_idx];
            let node = self.push_node(pos.x, pos.y, f64::NAN);
            self.vd_node_to_he_node[vd_idx] = node;
            node
        } else {
            self.push_node(fallback.0, fallback.1, f64::NAN)
        }
    }

    /// Appends a vertex and returns its index.
    fn push_node(&mut self, x: f64, y: f64, distance_to_boundary: f64) -> usize {
        let idx = self.vertices.len();
        self.vertices.push(STVertex {
            position: Vertex { x, y },
            distance_to_boundary,
            bead_count: None,
            transition_ratio: 0.0,
        });
        idx
    }

    /// Appends a half-edge (with its "to" vertex recorded in `edge_to`) and
    /// returns its index.
    fn push_edge(&mut self, from: usize, to: usize, is_curved: bool, edge_type: EdgeType) -> usize {
        let idx = self.edges.len();
        self.edges.push(STHalfEdge {
            start_vertex: from,
            is_curved,
            edge_type,
            ..STHalfEdge::default()
        });
        self.edge_to.push(to);
        idx
    }
}

impl Inputs<'_> {
    /// boostvoronoi `vertex0()` index of a raw edge (its `start_vertex`).
    fn vertex0_idx(&self, e: usize) -> usize {
        self.he.edges[e].start_vertex
    }

    /// boostvoronoi `vertex1()` index of a raw edge (its twin's `start_vertex`).
    fn vertex1_idx(&self, e: usize) -> usize {
        let twin = self.he.edges[e].twin;
        if twin == NO_INDEX {
            NO_INDEX
        } else {
            self.he.edges[twin].start_vertex
        }
    }

    /// Clamped position of a boostvoronoi vertex, as an `(x, y)` `f64` pair.
    fn vertex_pos(&self, idx: usize) -> (f64, f64) {
        let v = self.clamped[idx];
        (v.x, v.y)
    }

    /// `true` if the raw edge has no finite start or end vertex.
    fn is_infinite(&self, e: usize) -> bool {
        self.vertex0_idx(e) == NO_INDEX || self.vertex1_idx(e) == NO_INDEX
    }

    /// Rounded `(i64, i64)` position of a raw edge's `vertex0`.
    fn round_v0(&self, e: usize) -> (i64, i64) {
        round_pt(self.vertex_pos(self.vertex0_idx(e)))
    }

    /// Rounded `(i64, i64)` position of a raw edge's `vertex1`.
    fn round_v1(&self, e: usize) -> (i64, i64) {
        round_pt(self.vertex_pos(self.vertex1_idx(e)))
    }

    /// Resolves a point-cell's generating polygon vertex (the "source point")
    /// from `source_index` + `source_category`.
    fn source_point_of(&self, cell_idx: usize) -> Option<Point2> {
        let cell = &self.he.cells[cell_idx];
        let seg = self.segments.get(cell.source_index)?;
        match cell.source_category {
            SourceCategory::SegmentStart => Some(seg.a),
            SourceCategory::SegmentEnd => Some(seg.b),
            _ => None,
        }
    }

    /// Resolves a segment-cell's generating source segment.
    fn source_segment_of(&self, cell_idx: usize) -> Option<Segment> {
        let cell = &self.he.cells[cell_idx];
        self.segments.get(cell.source_index).copied()
    }

    /// The three polygon corner vertices `(prev, source, next)` around a
    /// point-cell's source vertex, for the membership gate.
    fn source_corner(&self, cell_idx: usize) -> Option<(Point2, Point2, Point2)> {
        let cell = &self.he.cells[cell_idx];
        let (ring_id, pos) = *self.seg_prov.get(cell.source_index)?;
        let ring = self.rings.get(ring_id)?;
        let n = ring.len();
        if n < 3 {
            return None;
        }
        let b_pos = match cell.source_category {
            SourceCategory::SegmentStart => pos,
            SourceCategory::SegmentEnd => (pos + 1) % n,
            _ => return None,
        };
        let a = ring[(b_pos + n - 1) % n];
        let b = ring[b_pos];
        let c = ring[(b_pos + 1) % n];
        Some((a, b, c))
    }

    /// Ports `compute_segment_cell_range`. Returns
    /// `(start_source_point, end_source_point, edge_begin, edge_end)` where
    /// `start = segment.to (HIGH)` and `end = segment.from (LOW)`.
    fn segment_cell_range(&self, cell_idx: usize) -> Option<(Point2, Point2, usize, usize)> {
        let cell = &self.he.cells[cell_idx];
        let seg = self.segments.get(cell.source_index)?;
        let from = seg.a; // LOW
        let to = seg.b; // HIGH
        let from_i = (from.x, from.y);
        let to_i = (to.x, to.y);

        let incident = cell.incident_edge;
        if incident == NO_INDEX {
            return None;
        }

        let mut seen_possible_start = false;
        let mut after_start = false;
        let mut ending_before_start = false;
        let mut edge_begin = NO_INDEX;
        let mut edge_end = NO_INDEX;

        let mut edge = incident;
        let mut guard = 0usize;
        loop {
            if !self.is_infinite(edge) {
                let v0 = self.round_v0(edge);
                let v1 = self.round_v1(edge);
                if v0 == to_i && !after_start {
                    edge_begin = edge;
                    seen_possible_start = true;
                } else if seen_possible_start {
                    after_start = true;
                }
                if v1 == from_i && (edge_end == NO_INDEX || ending_before_start) {
                    ending_before_start = !after_start;
                    edge_end = edge;
                }
            }
            edge = self.he.edges[edge].next;
            guard += 1;
            if edge == NO_INDEX || edge == incident || guard > self.he.edges.len() {
                break;
            }
        }

        if edge_begin == NO_INDEX || edge_end == NO_INDEX || edge_begin == edge_end {
            return None;
        }
        Some((to, from, edge_begin, edge_end))
    }

    /// Ports `compute_point_cell_range`. Returns `(source_point, edge_begin,
    /// edge_end)`, or `None` when the cell is outside the polygon (corner
    /// membership gate) or otherwise degenerate.
    fn point_cell_range(&self, cell_idx: usize) -> Option<(Point2, usize, usize)> {
        let cell = &self.he.cells[cell_idx];
        let src = self.source_point_of(cell_idx)?;
        let src_i = (src.x, src.y);

        let incident = cell.incident_edge;
        if incident == NO_INDEX || self.is_infinite(incident) {
            return None;
        }

        // Corner-membership gate: is the incident edge's far endpoint inside the
        // (prev, source, next) polygon corner?
        let (a, b, c) = self.source_corner(cell_idx)?;
        let v0 = self.round_v0(incident);
        let query = if v0 == src_i {
            let p = self.vertex_pos(self.vertex1_idx(incident));
            Point2 {
                x: p.0.round() as i64,
                y: p.1.round() as i64,
            }
        } else {
            let p = self.vertex_pos(self.vertex0_idx(incident));
            Point2 {
                x: p.0.round() as i64,
                y: p.1.round() as i64,
            }
        };
        if !is_point_inside_polygon_corner(a, b, c, query) {
            return None;
        }

        // Find the edge whose vertex1 == source point; begin = its successor.
        let mut edge_begin = NO_INDEX;
        let mut edge_end = NO_INDEX;
        let mut edge = incident;
        let mut guard = 0usize;
        loop {
            if !self.is_infinite(edge) && self.round_v1(edge) == src_i {
                edge_end = edge;
                edge_begin = self.he.edges[edge].next;
            }
            edge = self.he.edges[edge].next;
            guard += 1;
            if edge == NO_INDEX || edge == incident || guard > self.he.edges.len() {
                break;
            }
        }

        if edge_begin == NO_INDEX || edge_end == NO_INDEX || edge_begin == edge_end {
            return None;
        }
        Some((src, edge_begin, edge_end))
    }

    /// Ports `discretize`: returns the polyline of `(x, y)` points for a raw
    /// Voronoi edge. Straight edges become the chord `[start, end]`; curved
    /// (parabolic) edges are sampled via [`discretize_parabolic_edge`], bounded
    /// by the two Voronoi vertices projected onto the directrix line.
    fn discretize_edge(&self, e: usize) -> Vec<(f64, f64)> {
        let start = self.vertex_pos(self.vertex0_idx(e));
        let end = self.vertex_pos(self.vertex1_idx(e));

        if !self.he.edges[e].is_curved {
            return vec![start, end];
        }

        let twin = self.he.edges[e].twin;
        let left = self.he.edges[e].cell;
        let right = if twin != NO_INDEX {
            self.he.edges[twin].cell
        } else {
            NO_INDEX
        };
        if left == NO_INDEX || right == NO_INDEX {
            return vec![start, end];
        }

        let (focus_cell, seg_cell) = if self.he.cells[left].contains_point {
            (left, right)
        } else if self.he.cells[right].contains_point {
            (right, left)
        } else {
            return vec![start, end];
        };

        let focus = match self.source_point_of(focus_cell) {
            Some(p) => p,
            None => return vec![start, end],
        };
        let seg = match self.source_segment_of(seg_cell) {
            Some(s) => s,
            None => return vec![start, end],
        };

        // Project the two Voronoi vertices onto the directrix (source segment)
        // line, so `discretize_parabolic_edge`'s local-x bounds match the arc
        // between the vertices rather than the directrix's own endpoints.
        let pa = project_onto_infinite_line(start, seg.a, seg.b);
        let pb = project_onto_infinite_line(end, seg.a, seg.b);
        let line_a = Point2 {
            x: pa.0.round() as i64,
            y: pa.1.round() as i64,
        };
        let line_b = Point2 {
            x: pb.0.round() as i64,
            y: pb.1.round() as i64,
        };

        let pts = discretize_parabolic_edge(focus, line_a, line_b, self.step);
        if pts.len() < 2 {
            return vec![start, end];
        }
        pts.iter().map(|p| (p.x as f64, p.y as f64)).collect()
    }
}

/// Rounds an `(x, y)` `f64` pair to the nearest `(i64, i64)`.
fn round_pt(p: (f64, f64)) -> (i64, i64) {
    (p.0.round() as i64, p.1.round() as i64)
}

/// Projects point `p` (f64) onto the **infinite** line through integer points
/// `a`/`b`, returning the foot of the perpendicular. Falls back to `a` when
/// `a == b` (degenerate line — e.g. a point-cell whose source start == end).
fn project_onto_infinite_line(p: (f64, f64), a: Point2, b: Point2) -> (f64, f64) {
    let ax = a.x as f64;
    let ay = a.y as f64;
    let bx = b.x as f64;
    let by = b.y as f64;
    let dx = bx - ax;
    let dy = by - ay;
    let len2 = dx * dx + dy * dy;
    if len2 < EPS {
        return (ax, ay);
    }
    let t = ((p.0 - ax) * dx + (p.1 - ay) * dy) / len2;
    (ax + t * dx, ay + t * dy)
}

/// Ports `LinearAlg2D::isInsideCorner` / `is_point_inside_polygon_corner`:
/// is `query_point` inside the material-side corner `A-B-C` (`B` the shared
/// vertex)? Rings are oriented so the material lies to the left of each edge;
/// this means CCW for outer contours and CW for holes. Used to reject
/// point-cells lying outside the input polygon.
///
/// Retained deliberately: this material-side corner-triangle test is not an
/// even-odd ring containment predicate.
fn is_point_inside_polygon_corner(a: Point2, b: Point2, c: Point2, query_point: Point2) -> bool {
    let mut bax = (a.x - b.x) as f64;
    let mut bay = (a.y - b.y) as f64;
    let mut bcx = (c.x - b.x) as f64;
    let mut bcy = (c.y - b.y) as f64;
    let mut bqx = (query_point.x - b.x) as f64;
    let mut bqy = (query_point.y - b.y) as f64;

    let na = (bax * bax + bay * bay).sqrt();
    let nc = (bcx * bcx + bcy * bcy).sqrt();
    let nq = (bqx * bqx + bqy * bqy).sqrt();
    if na < EPS || nc < EPS || nq < EPS {
        return false;
    }
    bax /= na;
    bay /= na;
    bcx /= nc;
    bcy /= nc;
    bqx /= nq;
    bqy /= nq;

    // Left normal of BQ.
    let lnx = -bqy;
    let lny = bqx;
    let proj_a_on_bq_normal = bax * lnx + bay * lny;
    let proj_c_on_bq_normal = bcx * lnx + bcy * lny;

    if (proj_a_on_bq_normal > 0.0 && proj_c_on_bq_normal <= 0.0)
        || (proj_a_on_bq_normal <= 0.0 && proj_c_on_bq_normal > 0.0)
    {
        // Q lies angularly between BA and BC: inside iff A is on BQ's left side.
        proj_a_on_bq_normal > 0.0
    } else {
        let proj_a_on_bq = bax * bqx + bay * bqy;
        let proj_c_on_bq = bcx * bqx + bcy * bqy;
        (proj_a_on_bq_normal > 0.0 && proj_c_on_bq < proj_a_on_bq)
            || (proj_a_on_bq_normal <= 0.0 && proj_c_on_bq >= proj_a_on_bq)
    }
}

/// Flattens polygons into boundary segments plus the ring/provenance side
/// tables graph construction needs. Errors on any ring with fewer than 3
/// points. Rings are normalized to the material-left convention expected by
/// the point-cell corner gate: outer contours are CCW and holes are CW.
#[allow(clippy::type_complexity)]
fn flatten_polys(
    polys: &[ExPolygon],
) -> Result<(Vec<Segment>, Vec<Vec<Point2>>, Vec<(usize, usize)>), SktError> {
    let mut segments = Vec::new();
    let mut rings: Vec<Vec<Point2>> = Vec::new();
    let mut seg_prov: Vec<(usize, usize)> = Vec::new();
    for poly in polys {
        push_ring(
            &poly.contour,
            true,
            &mut segments,
            &mut rings,
            &mut seg_prov,
        )?;
        for hole in &poly.holes {
            push_ring(hole, false, &mut segments, &mut rings, &mut seg_prov)?;
        }
    }
    Ok((segments, rings, seg_prov))
}

/// Pushes one closed ring's segments (and its provenance) into the flattened
/// tables. `want_ccw` selects the orientation that leaves the material on the
/// ring's left side: CCW for an outer contour and CW for a hole. Errors if
/// `ring` has fewer than 3 points.
fn push_ring(
    ring: &Polygon,
    want_ccw: bool,
    segments: &mut Vec<Segment>,
    rings: &mut Vec<Vec<Point2>>,
    seg_prov: &mut Vec<(usize, usize)>,
) -> Result<(), SktError> {
    let mut pts = ring.points.clone();
    if pts.len() < 3 {
        return Err(SktError::DegeneratePolygon(format!(
            "polygon ring has {} point(s); at least 3 required",
            pts.len()
        )));
    }
    let twice_area = signed_twice_area(&pts);
    if twice_area != 0 && (twice_area > 0) != want_ccw {
        pts.reverse();
    }
    let ring_id = rings.len();
    for i in 0..pts.len() {
        let a = pts[i];
        let b = pts[(i + 1) % pts.len()];
        seg_prov.push((ring_id, i));
        segments.push(Segment { a, b });
    }
    rings.push(pts.clone());
    Ok(())
}

/// Returns twice the signed area of a closed ring. Positive values denote
/// counter-clockwise winding in the graph's XY coordinate system.
fn signed_twice_area(points: &[Point2]) -> i128 {
    points
        .iter()
        .enumerate()
        .map(|(i, point)| {
            let next = points[(i + 1) % points.len()];
            (point.x as i128) * (next.y as i128) - (next.x as i128) * (point.y as i128)
        })
        .sum()
}

/// Minimum clamp margin around an input polygon's bounding box, as a fraction
/// of the bbox diagonal. See [`clamp_implausible_vertex`].
const IMPLAUSIBLE_VERTEX_MARGIN_RATIO: f64 = 0.05;

/// Absolute floor (mm) for [`clamp_implausible_vertex`]'s margin.
const IMPLAUSIBLE_VERTEX_MARGIN_FLOOR_MM: f64 = 1.0;

/// Bounding box (`min_x, min_y, max_x, max_y`) of a segment set. `segments` is
/// assumed non-empty by all call sites.
fn segments_bbox(segments: &[Segment]) -> (f64, f64, f64, f64) {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for s in segments {
        for p in [s.a, s.b] {
            min_x = min_x.min(p.x as f64);
            min_y = min_y.min(p.y as f64);
            max_x = max_x.max(p.x as f64);
            max_y = max_y.max(p.y as f64);
        }
    }
    (min_x, min_y, max_x, max_y)
}

/// Clamps a raw boostvoronoi vertex position back into a bounded margin around
/// the input polygon's own bounding box (`bbox`).
///
/// # Why this exists (captured multi-segment Voronoi corruption)
///
/// Direct instrumentation of the
/// `cube_4color_arachne_per_color_footprint_within_bbox` regression (see
/// `docs/DEVIATION_LOG.md`) proved that boostvoronoi occasionally reports a
/// vertex tens to hundreds of thousands of mm away from a small (~10-40mm bbox
/// diagonal), sharp-cornered input polygon. Per `docs/adr/0023`'s degeneracy
/// table, resolving the specific near-collinear/near-duplicate configurations
/// that trigger this instability is `preprocess.rs`'s pre-snap responsibility —
/// but a captured reproduction showed the corruption is a multi-segment
/// interaction across sites from two fragments, not a single ring's own local
/// near-collinearity, so it does not reduce to one provably-complete pre-snap
/// rule. This defensive check is the narrowly-scoped downstream safety net: it
/// clamps the implausible position back to a bounded region, preventing the
/// corrupted vertex from propagating into emitted wall geometry.
///
/// # Threshold derivation (not an arbitrary number)
///
/// An empirical sweep over the regression measured, per produced vertex, how
/// far it fell outside its input polygon's raw bbox as a fraction of the bbox
/// diagonal. The result was a clean bimodal split: legitimate floating-point
/// noise never exceeded ~0.47% of the diagonal (worst: 0.1167mm on a 25.0mm
/// diagonal), while every genuine corruption escaped by ≥~18.5% (smallest:
/// 6.27mm on a 33.9mm diagonal) — a ~40x gap with no borderline cases.
/// [`IMPLAUSIBLE_VERTEX_MARGIN_RATIO`] (5% of the diagonal) sits centrally in
/// that gap: ~10x above the largest noise, ~3.7x below the smallest real
/// corruption. [`IMPLAUSIBLE_VERTEX_MARGIN_FLOOR_MM`] (1mm) only guards a very
/// small input polygon from an under-sized margin.
///
/// # Behavior
///
/// Clamps `v`'s `x`/`y` independently to `[bbox.min - margin, bbox.max +
/// margin]`. Lossy, best-effort recovery — a no-op for every in-bounds vertex.
fn clamp_implausible_vertex(v: Vertex, bbox: (f64, f64, f64, f64)) -> Vertex {
    let (min_x, min_y, max_x, max_y) = bbox;
    let diag = ((max_x - min_x).powi(2) + (max_y - min_y).powi(2)).sqrt();
    let margin = (IMPLAUSIBLE_VERTEX_MARGIN_RATIO * diag)
        .max(IMPLAUSIBLE_VERTEX_MARGIN_FLOOR_MM * UNITS_PER_MM);
    Vertex {
        x: v.x.clamp(min_x - margin, max_x + margin),
        y: v.y.clamp(min_y - margin, max_y + margin),
    }
}

/// Nearest distance from floating-point point `(x, y)` to any segment in
/// `segments`, via point-to-segment distance. `segments` is assumed non-empty.
///
/// Unused since the F5 fix replaced `make_node_vd`'s eager call with the
/// `NAN` sentinel; retained for the future F5-strengthening test that
/// asserts an un-ribbed node's distance equals the perpendicular-foot to
/// its own source segment (which would re-derive this via the cell's
/// source-segment provenance — see the F5 section of
/// `target/arachne_parity_audit_*.md`).
#[allow(dead_code)]
fn nearest_boundary_distance(x: f64, y: f64, segments: &[Segment]) -> f64 {
    segments
        .iter()
        .map(|s| point_to_segment_distance_f64(x, y, s.a, s.b))
        .fold(f64::INFINITY, f64::min)
}

/// Distance from floating-point point `(px, py)` to the closest point on
/// integer-coordinate segment `[a, b]`.
#[allow(dead_code)]
fn point_to_segment_distance_f64(px: f64, py: f64, a: Point2, b: Point2) -> f64 {
    let ax = a.x as f64;
    let ay = a.y as f64;
    let bx = b.x as f64;
    let by = b.y as f64;
    let dx = bx - ax;
    let dy = by - ay;
    let len_sq = dx * dx + dy * dy;

    let t = if len_sq == 0.0 {
        0.0
    } else {
        (((px - ax) * dx + (py - ay) * dy) / len_sq).clamp(0.0, 1.0)
    };
    let cx = ax + t * dx;
    let cy = ay + t * dy;
    let ddx = px - cx;
    let ddy = py - cy;
    (ddx * ddx + ddy * ddy).sqrt()
}

/// Derives `(r_min, r_max)` for an edge from its two endpoint vertex indices,
/// each either a valid index into `vertices` or [`crate::voronoi::NO_INDEX`].
///
/// - Both resolvable: `(min, max)` of the two `distance_to_boundary`s.
/// - One resolvable: that side's value for both.
/// - Neither resolvable: `(0.0, 0.0)`.
///
/// **NAN handling (F5 fix):** A `distance_to_boundary` of `f64::NAN` (the
/// "uncomputed" sentinel set by `make_node_vd` for un-ribbed interior
/// nodes) is treated as if the endpoint were unresolved — i.e. the other
/// endpoint's real value is used for both `r_min` and `r_max`. This keeps
/// downstream centrality/bead-count math finite and non-negative
/// (matching OrcaSlicer's treatment of its `-1` sentinel) while still
/// surfacing a `NAN` in any direct read of the node's own
/// `distance_to_boundary` field (the F5 diagnostic invariant).
///
/// Always returns finite, non-negative values with `r_min <= r_max`.
pub fn edge_radius_bounds(vertices: &[STVertex], from_idx: usize, to_idx: usize) -> (f64, f64) {
    let from_d = (from_idx != NO_INDEX)
        .then(|| vertices.get(from_idx).map(|v| v.distance_to_boundary))
        .flatten()
        .filter(|d| d.is_finite());
    let to_d = (to_idx != NO_INDEX)
        .then(|| vertices.get(to_idx).map(|v| v.distance_to_boundary))
        .flatten()
        .filter(|d| d.is_finite());

    match (from_d, to_d) {
        (Some(a), Some(b)) => (a.min(b), a.max(b)),
        (Some(a), None) | (None, Some(a)) => (a, a),
        (None, None) => (0.0, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A vertex already within the input bbox is untouched.
    #[test]
    fn clamp_implausible_vertex_is_noop_inside_bbox() {
        let bbox = (0.0, 0.0, 1_000_000.0, 1_000_000.0);
        let v = Vertex {
            x: 500_000.0,
            y: 500_000.0,
        };
        let clamped = clamp_implausible_vertex(v, bbox);
        assert_eq!(clamped, v, "an in-bounds vertex must be returned unchanged");
    }

    /// A vertex within the allowed margin (5% of the bbox diagonal, floored at
    /// 1mm) just outside the raw bbox is also left untouched.
    #[test]
    fn clamp_implausible_vertex_preserves_small_legitimate_overshoot() {
        let bbox = (0.0, 0.0, 1.0 * UNITS_PER_MM, 1.0 * UNITS_PER_MM);
        let v = Vertex {
            x: -0.5 * UNITS_PER_MM,
            y: 0.5 * UNITS_PER_MM,
        };
        let clamped = clamp_implausible_vertex(v, bbox);
        assert_eq!(
            clamped, v,
            "a small overshoot within the margin must not be clamped"
        );
    }

    /// A boostvoronoi-style runaway vertex is pulled back to within the margin.
    #[test]
    fn clamp_implausible_vertex_clamps_wild_escape() {
        let side = 25.0 * UNITS_PER_MM;
        let bbox = (0.0, 0.0, side, side);
        let diag = (side * side + side * side).sqrt();
        let margin = (0.05 * diag).max(1.0 * UNITS_PER_MM);

        let v = Vertex {
            x: side + 65.0 * UNITS_PER_MM,
            y: -20.0 * UNITS_PER_MM,
        };
        let clamped = clamp_implausible_vertex(v, bbox);

        assert!(
            clamped.x <= side + margin + 1e-6,
            "x must be clamped to within the allowed margin: got {}, bound {}",
            clamped.x,
            side + margin
        );
        assert!(
            clamped.y >= 0.0 - margin - 1e-6,
            "y must be clamped to within the allowed margin: got {}, bound {}",
            clamped.y,
            -margin
        );
    }

    /// Builds a minimal two-vertex graph whose vertices sit at `from` and
    /// `to`, joined by a resolvable twin pair (edge 0 runs `from -> to`,
    /// edge 1 runs `to -> from`).
    fn twin_pair_graph(from: Vertex, to: Vertex) -> SkeletalTrapezoidationGraph {
        SkeletalTrapezoidationGraph {
            vertices: vec![
                STVertex {
                    position: from,
                    distance_to_boundary: 0.0,
                    bead_count: None,
                    transition_ratio: 0.0,
                },
                STVertex {
                    position: to,
                    distance_to_boundary: 0.0,
                    bead_count: None,
                    transition_ratio: 0.0,
                },
            ],
            edges: vec![
                STHalfEdge {
                    start_vertex: 0,
                    twin: 1,
                    ..STHalfEdge::default()
                },
                STHalfEdge {
                    start_vertex: 1,
                    twin: 0,
                    ..STHalfEdge::default()
                },
            ],
            ..Default::default()
        }
    }

    #[test]
    fn twin_lookup_out_of_range_edge_resolve_to_vertex() {
        let graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        assert_eq!(resolve_to_vertex(&graph, graph.edges.len()), NO_INDEX);
    }

    #[test]
    fn twin_lookup_missing_twin_resolve_to_vertex() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[0].twin = NO_INDEX;
        assert_eq!(resolve_to_vertex(&graph, 0), NO_INDEX);
    }

    #[test]
    fn twin_lookup_out_of_range_twin_resolve_to_vertex() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[0].twin = 7;
        assert_eq!(resolve_to_vertex(&graph, 0), NO_INDEX);
    }

    #[test]
    fn twin_lookup_unresolved_start_resolve_to_vertex() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[1].start_vertex = NO_INDEX;
        assert_eq!(resolve_to_vertex(&graph, 0), NO_INDEX);
    }

    #[test]
    fn twin_lookup_resolvable_edges_resolve_to_vertex() {
        let graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        assert_eq!(resolve_to_vertex(&graph, 0), 1);
        assert_eq!(resolve_to_vertex(&graph, 1), 0);
    }

    /// AC-2: an `edge_idx` outside `graph.edges` has no resolvable endpoint.
    #[test]
    fn edge_length_returns_none_for_out_of_range_edge_idx() {
        let graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        assert_eq!(
            edge_length(&graph, graph.edges.len()),
            None,
            "an edge_idx past the end of `edges` must be unresolvable"
        );
        assert_eq!(
            edge_length(&graph, NO_INDEX),
            None,
            "NO_INDEX used as an edge_idx must be unresolvable"
        );
    }

    /// AC-2: an edge whose own `start_vertex` is `NO_INDEX` has no resolvable
    /// `from` endpoint.
    #[test]
    fn edge_length_returns_none_for_no_index_start_vertex() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[0].start_vertex = NO_INDEX;
        assert_eq!(
            edge_length(&graph, 0),
            None,
            "start_vertex == NO_INDEX must be unresolvable"
        );
    }

    /// AC-2: a twin-less edge (`twin == NO_INDEX`, a `compact_graph_after_collapse`
    /// artifact) has no resolvable `to` endpoint even when its `start_vertex`
    /// is valid; an out-of-range twin index is equally unresolvable.
    #[test]
    fn edge_length_returns_none_for_twin_less_edge() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[0].twin = NO_INDEX;
        assert_eq!(
            edge_length(&graph, 0),
            None,
            "twin == NO_INDEX must be unresolvable"
        );

        let mut out_of_range =
            twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        out_of_range.edges[0].twin = 7;
        assert_eq!(
            edge_length(&out_of_range, 0),
            None,
            "a twin index past the end of `edges` must be unresolvable"
        );
    }

    /// AC-2: an edge whose twin exists but whose twin's `start_vertex` is
    /// `NO_INDEX` has no resolvable `to` endpoint.
    #[test]
    fn edge_length_returns_none_for_twin_with_no_index_start_vertex() {
        let mut graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        graph.edges[1].start_vertex = NO_INDEX;
        assert_eq!(
            edge_length(&graph, 0),
            None,
            "a twin whose start_vertex == NO_INDEX must be unresolvable"
        );
    }

    /// AC-2: an endpoint index that is in range as a `usize` but has no
    /// vertex record is unresolvable on either side of the edge.
    #[test]
    fn edge_length_returns_none_for_missing_vertex_record() {
        let mut from_missing =
            twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        from_missing.edges[0].start_vertex = 7;
        assert_eq!(
            edge_length(&from_missing, 0),
            None,
            "a start_vertex with no vertex record must be unresolvable"
        );

        let mut to_missing = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        to_missing.edges[1].start_vertex = 7;
        assert_eq!(
            edge_length(&to_missing, 0),
            None,
            "a twin start_vertex with no vertex record must be unresolvable"
        );
    }

    /// AC-2: a fully resolvable half-edge returns the Euclidean length of its
    /// endpoints — the 3-4-5 triangle gives exactly `Some(5.0)` in 100 nm
    /// units, in both directions of the twin pair.
    #[test]
    fn edge_length_returns_hypot_for_resolvable_endpoints() {
        let graph = twin_pair_graph(Vertex { x: 0.0, y: 0.0 }, Vertex { x: 3.0, y: 4.0 });
        assert_eq!(
            edge_length(&graph, 0),
            Some(5.0),
            "hypot(3, 4) over (0,0)->(3,4) must be exactly 5.0"
        );
        assert_eq!(
            edge_length(&graph, 1),
            Some(5.0),
            "the twin direction (3,4)->(0,0) must give the same length"
        );
    }

    /// Regression test for the captured runaway-vertex reproduction: two
    /// disjoint quads that, pre-fix, made boostvoronoi report
    /// a vertex ~64.4mm away. After the fix every vertex stays within a
    /// generous bounded margin of the input polygons' own bbox.
    #[test]
    fn from_polygons_clamps_captured_runaway_reproduction() {
        let ring1 = expoly_from_units(vec![
            (1_374_998, 925_217),
            (1_374_998, 1_174_758),
            (1_249_998, 1_049_998),
            (1_374_843, 925_152),
        ]);
        let ring2 = expoly_from_units(vec![
            (1_246_202, 1_046_200),
            (1_125_000, 1_046_355),
            (1_125_000, 952_117),
            (1_152_119, 952_117),
        ]);

        let graph = SkeletalTrapezoidationGraph::from_polygons(&[ring1, ring2])
            .expect("captured reproduction cells should build a skeletal graph");

        let (min_x, min_y, max_x, max_y): (f64, f64, f64, f64) =
            (1_125_000.0, 925_152.0, 1_374_998.0, 1_174_758.0);
        let diag = ((max_x - min_x).powi(2) + (max_y - min_y).powi(2)).sqrt();
        let bound_units = (0.10 * diag).max(3.0 * UNITS_PER_MM);

        for (i, v) in graph.vertices.iter().enumerate() {
            let dx = if v.position.x < min_x - bound_units {
                min_x - bound_units - v.position.x
            } else if v.position.x > max_x + bound_units {
                v.position.x - (max_x + bound_units)
            } else {
                0.0
            };
            let dy = if v.position.y < min_y - bound_units {
                min_y - bound_units - v.position.y
            } else if v.position.y > max_y + bound_units {
                v.position.y - (max_y + bound_units)
            } else {
                0.0
            };
            let escape = (dx * dx + dy * dy).sqrt();
            assert!(
                escape <= 1e-6,
                "vertex {i} at {:?} escapes the bounded margin by {escape} units",
                v.position
            );
        }
    }

    fn expoly_from_units(points: Vec<(i64, i64)>) -> ExPolygon {
        ExPolygon {
            contour: Polygon {
                points: points.into_iter().map(|(x, y)| Point2 { x, y }).collect(),
            },
            holes: Vec::new(),
        }
    }
}
