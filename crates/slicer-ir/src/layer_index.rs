//! Layer-row index ownership (packet 11, step 3).
//!
//! A layer row's `global_layer_index` is its identity, never its position in a
//! `Vec`: lookups resolve by index ([`find_slice`], [`find_slice_mut`]), and
//! the synthetic-insert shift ([`renumber_rows_for_insert`]) renumbers every
//! subsequent row — and every entity `region_key` on it — exactly once while
//! refusing to wrap `u32`.

use crate::slice_ir::{LayerCollectionIR, SliceIR};

/// A layer-row index operation cannot complete safely.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LayerRowIndexError {
    /// Shifting `global_layer_index` by one would overflow `u32`.
    #[error("layer row global_layer_index {global_layer_index} would overflow u32 when shifted for an insert")]
    Overflow {
        /// The index that cannot be incremented.
        global_layer_index: u32,
    },
    /// The row at the insert position already shares its predecessor's index.
    #[error("layer row global_layer_index {global_layer_index} at the insert position already shares its predecessor's index")]
    SharedPairCollision {
        /// The shared index.
        global_layer_index: u32,
    },
}

/// Resolve a slice by its `global_layer_index` identity, never by `Vec` position.
pub fn find_slice(slices: &[SliceIR], global_layer_index: u32) -> Option<&SliceIR> {
    slices
        .iter()
        .find(|slice| slice.global_layer_index == global_layer_index)
}

/// Resolve a slice mutably by its `global_layer_index` identity, never by `Vec` position.
pub fn find_slice_mut(slices: &mut [SliceIR], global_layer_index: u32) -> Option<&mut SliceIR> {
    slices
        .iter_mut()
        .find(|slice| slice.global_layer_index == global_layer_index)
}

/// Shift every row at or after `insert_pos` up by one — the row's
/// `global_layer_index` and each `ordered_entities` `region_key.global_layer_index` —
/// and return the index the caller stamps on the row it then inserts at
/// `insert_pos` (the unshifted predecessor's index + 1).
///
/// Every index the shift touches is pre-validated with `checked_add(1)` before
/// anything is written, so an overflow returns [`LayerRowIndexError::Overflow`]
/// with every row untouched — no saturating increment, no partial shift, no
/// duplicate. The returned index is validated the same way, because the caller
/// stamps it on the inserted row.
///
/// `insert_pos == 0` and `insert_pos > rows.len()` are the caller's error to
/// prevent: an insert-after-index position is always in `1..=rows.len()`.
/// A violated caller contract panics in every build profile (not only under
/// `debug_assertions`), before anything is written.
/// A row at `insert_pos` that already shares its predecessor's index returns
/// [`LayerRowIndexError::SharedPairCollision`] before anything is written;
/// shifting that pair would collide with the inserted row.
pub fn renumber_rows_for_insert(
    rows: &mut [LayerCollectionIR],
    insert_pos: usize,
) -> Result<u32, LayerRowIndexError> {
    assert!(
        insert_pos >= 1 && insert_pos <= rows.len(),
        "insert_pos {insert_pos} must be within 1..=rows.len() (got len {})",
        rows.len()
    );

    if insert_pos > 0
        && insert_pos < rows.len()
        && rows[insert_pos].global_layer_index == rows[insert_pos - 1].global_layer_index
    {
        return Err(LayerRowIndexError::SharedPairCollision {
            global_layer_index: rows[insert_pos].global_layer_index,
        });
    }

    // Pre-validate every index the shift will touch before writing anything.
    for row in &rows[insert_pos..] {
        row.global_layer_index
            .checked_add(1)
            .ok_or(LayerRowIndexError::Overflow {
                global_layer_index: row.global_layer_index,
            })?;
        for entity in &row.ordered_entities {
            entity.region_key.global_layer_index.checked_add(1).ok_or(
                LayerRowIndexError::Overflow {
                    global_layer_index: entity.region_key.global_layer_index,
                },
            )?;
        }
    }
    // The returned index is stamped on the inserted row, so it is validated too.
    let inserted_index = rows[insert_pos - 1]
        .global_layer_index
        .checked_add(1)
        .ok_or(LayerRowIndexError::Overflow {
            global_layer_index: rows[insert_pos - 1].global_layer_index,
        })?;

    // Walk downward so each row keeps its own value while being read.
    for pos in (insert_pos..rows.len()).rev() {
        rows[pos].global_layer_index += 1;
        for entity in &mut rows[pos].ordered_entities {
            entity.region_key.global_layer_index += 1;
        }
    }

    Ok(inserted_index)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "insert_pos 0 must be within 1..=rows.len()")]
    fn renumber_rows_for_insert_rejects_zero_insert_pos() {
        let mut rows = vec![LayerCollectionIR::default()];
        assert!(
            renumber_rows_for_insert(&mut rows, 0).is_err(),
            "insert_pos 0 must panic before returning a value"
        );
    }

    #[test]
    #[should_panic(expected = "insert_pos 2 must be within 1..=rows.len()")]
    fn renumber_rows_for_insert_rejects_insert_pos_past_end() {
        let mut rows = vec![LayerCollectionIR::default()];
        assert!(
            renumber_rows_for_insert(&mut rows, 2).is_err(),
            "an insert_pos past rows.len() must panic before returning a value"
        );
    }
}
