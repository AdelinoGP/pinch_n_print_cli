#![allow(missing_docs)]
// -----------------------------------------------------------------------------
// Portions of this file are derived from OrcaSlicer, Bambu Studio, PrusaSlicer,
// and Slic3r, which are licensed under the GNU Affero General Public License,
// version 3 (AGPLv3).
//
// Original C++ source path: FillBase.cpp (BoundaryInfillGraph, connect_infill,
// chain_or_connect_infill)
//
// This file is an LLM-generated Rust port of the original C++ implementation,
// adapted for the Pinch 'n Print architecture.
// -----------------------------------------------------------------------------

//! Pure boundary-connect engine shared by `infill-linker` and `support-linker`.
//!
//! Relocated from `infill-linker` (packet orca-feature-gaps_61) so that both
//! linker modules depend on a narrow crate that depends only on `slicer-ir`.
//! `slicer-core` and every non-linker guest keep zero coupling to linking code
//! (ADR-0025).

pub mod connect;
pub mod graph;

pub use connect::*;
pub use graph::*;
