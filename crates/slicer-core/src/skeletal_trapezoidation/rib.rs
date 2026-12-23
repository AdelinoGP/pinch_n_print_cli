// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: OrcaSlicerDocumented/src/libslic3r/Arachne/
// SkeletalTrapezoidationGraph.cpp:452 (`makeRib`).
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------
//! Rib edge classification types for the skeletal trapezoidation graph.
//!
//! # Packet 113c supersession
//!
//! Earlier (packet 113b) this module owned `build_quad_rib_topology`, a
//! *separate* pass that inserted rib (`EXTRA_VD`) edges **only at reflex/sharp
//! polygon corners** where a Voronoi vertex sat exactly on the boundary. That
//! assumption was wrong: OrcaSlicer's real `makeRib` runs **unconditionally
//! after every transferred edge** during graph construction, interleaving a
//! rib pair between every spine sub-segment. A square (no sharp corners)
//! therefore has *many* ribs, not zero — the previous corner-only pass left
//! almost every spine edge un-ribbed, breaking `getNextUnconnected`-style
//! domain traversal at every junction.
//!
//! Packet 113c moves faithful rib insertion **into**
//! [`super::graph::SkeletalTrapezoidationGraph::from_polygons`] (the per-cell
//! `transferEdge`/`makeRib` port), so this module no longer performs a separate
//! rib pass. What remains here is [`EdgeType`], the edge classification
//! (`NORMAL` / `EXTRA_VD`) set directly by `from_polygons` and read by
//! centrality / bead-count / toolpath passes.

/// Edge classification used by Arachne's later passes.
///
/// Mirrors OrcaSlicer's `SkeletalTrapezoidationEdge::type` enum. Variant
/// names intentionally preserve upstream spelling (`EXTRA_VD`) for
/// cross-reference clarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[allow(non_camel_case_types)]
pub enum EdgeType {
    /// A normal skeleton edge (Voronoi bisector).
    #[default]
    NORMAL,
    /// A synthetic rib edge inserted by `makeRib` (`EXTRA_VD` upstream).
    EXTRA_VD,
}
