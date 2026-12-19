//! Validation helpers for IR schemas.

use crate::slice_ir::IndexedTriangleSet;
use crate::LayerCollectionIR;
use std::collections::HashSet;
use std::fmt;

/// Errors returned when validating an [`IndexedTriangleSet`] against its three
/// mesh invariants (see [`validate_mesh`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeshValidationError {
    /// The index table's length is not a multiple of three, so the trailing
    /// indices cannot form a complete triangle.
    IndexCountNotTriangleMultiple {
        /// The observed index count.
        len: usize,
    },
    /// An index references a vertex ordinal outside the vertex table.
    IndexOutOfRange {
        /// Ordinal of the triangle (index triple) holding the offending index.
        triangle: usize,
        /// The offending index value.
        index: u32,
        /// The number of vertices in the table.
        vertex_count: usize,
    },
    /// A vertex holds a non-finite coordinate (`NaN` or infinite) in `x`, `y`
    /// or `z`.
    NonFiniteVertex {
        /// Ordinal of the offending vertex in the vertex table.
        index: usize,
    },
}

impl fmt::Display for MeshValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::IndexCountNotTriangleMultiple { len } => write!(
                f,
                "index count {len} is not a multiple of 3; a triangle mesh needs exactly three indices per triangle"
            ),
            Self::IndexOutOfRange {
                triangle,
                index,
                vertex_count,
            } => write!(
                f,
                "triangle {triangle} references vertex index {index}, but the vertex table has only {vertex_count} entries"
            ),
            Self::NonFiniteVertex { index } => write!(
                f,
                "vertex {index} has a non-finite coordinate (NaN or infinite)"
            ),
        }
    }
}

impl std::error::Error for MeshValidationError {}

/// Validates the three mesh invariants of `set`, checked in this order:
///
/// 1. `indices.len()` is a multiple of three (no trailing partial triangle),
/// 2. every index is inside the vertex table,
/// 3. every vertex coordinate is finite.
///
/// An empty set (no vertices, no indices) is valid. The function borrows the
/// set so a loader can validate a large mesh in place instead of cloning it;
/// construct a checked set with [`IndexedTriangleSet::try_new`] or re-check an
/// existing one with [`IndexedTriangleSet::validate`].
pub fn validate_mesh(set: &IndexedTriangleSet) -> Result<(), MeshValidationError> {
    if !set.indices.len().is_multiple_of(3) {
        return Err(MeshValidationError::IndexCountNotTriangleMultiple {
            len: set.indices.len(),
        });
    }
    let vertex_count = set.vertices.len();
    for (position, &index) in set.indices.iter().enumerate() {
        if index as usize >= vertex_count {
            return Err(MeshValidationError::IndexOutOfRange {
                triangle: position / 3,
                index,
                vertex_count,
            });
        }
    }
    for (ordinal, vertex) in set.vertices.iter().enumerate() {
        if !vertex.x.is_finite() || !vertex.y.is_finite() || !vertex.z.is_finite() {
            return Err(MeshValidationError::NonFiniteVertex { index: ordinal });
        }
    }
    Ok(())
}

/// Validates that all `TravelMove` entries in a layer reference entity IDs that exist
/// in `layer.ordered_entities`.
///
/// Returns `Err(String)` if a dangling travel anchor is found (travel's entity_id not in layer).
/// The error message includes the offending entity_id.
pub fn validate_travel_anchors(layer: &LayerCollectionIR) -> Result<(), String> {
    // Build a set of valid entity IDs from ordered_entities
    let valid_ids: HashSet<u64> = layer
        .ordered_entities
        .iter()
        .map(|entity| entity.entity_id)
        .collect();

    // Check each travel move
    for travel in &layer.travel_moves {
        if !valid_ids.contains(&travel.entity_id) {
            return Err(format!(
                "dangling travel anchor: TravelMove.entity_id = {} not present in layer.ordered_entities",
                travel.entity_id
            ));
        }
    }

    Ok(())
}
