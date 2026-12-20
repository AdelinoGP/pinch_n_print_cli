//! Incremental drain of legacy `insert_synthetic_layer(z, paths)` builder entries.
//!
//! The legacy WIT method `insert_synthetic_layer` stores `(z, paths)` pairs on
//! `FinalizationOutputBuilder.synthetic_layers`, which `apply_to` does not
//! consume. This module appends those entries after `apply_to` returns, at
//! `insert_pos == layers.len()` (so no existing row shifts), with entity IDs
//! allocated above the caller-supplied collection-wide max. Host-only: no WIT
//! or schema change.

use slicer_ir::{ExtrusionPath3D, LayerCollectionIR, PrintEntity, RegionKey};

/// A failure of [`append_legacy_synthetic_layers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FinalizationDrainError {
    /// Shifting the last row's `global_layer_index` by one would overflow `u32`.
    Overflow {
        /// The index that cannot be incremented.
        global_layer_index: u32,
    },
    /// The entity-ID space is exhausted; no row was appended.
    IdExhausted,
    /// An appended path carries an `order_lock`, which post-`apply_to` appends
    /// cannot globalize.
    OrderLockPresent,
}

impl std::fmt::Display for FinalizationDrainError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Overflow {
                global_layer_index,
            } => write!(
                f,
                "layer row global_layer_index {global_layer_index} would overflow u32 when shifted for a legacy append"
            ),
            Self::IdExhausted => {
                write!(f, "entity id space exhausted during legacy synthetic-layer append")
            }
            Self::OrderLockPresent => write!(
                f,
                "legacy synthetic-layer append carries an order_lock path; post-apply_to appends bypass order-lock globalization"
            ),
        }
    }
}

impl std::error::Error for FinalizationDrainError {}

/// Append legacy `insert_synthetic_layer(z, paths)` entries after `apply_to`.
///
/// Each entry is appended at `insert_pos == layers.len()`, so
/// `slicer_ir::layer_index::renumber_rows_for_insert` shifts no existing row
/// and returns `last.global_layer_index + 1` (checked overflow). Entity IDs
/// allocate above `max_entity_id`, sequential in `topo_order` within each
/// appended row, with checked `u64` addition. Returns the number of appended
/// rows. On any error, `layers` is left unchanged.
///
/// AC-18 guard: if any appended path has `order_lock.is_some()`, returns
/// `Err(OrderLockPresent)` before any mutation, because post-`apply_to`
/// appends bypass the order-lock globalization that `apply_to` performs.
pub(crate) fn append_legacy_synthetic_layers(
    layers: &mut Vec<LayerCollectionIR>,
    synthetic: &[(f32, Vec<ExtrusionPath3D>)],
    max_entity_id: u64,
) -> Result<u32, FinalizationDrainError> {
    if synthetic.is_empty() {
        return Ok(0);
    }

    // AC-18: reject order_lock-bearing paths before any mutation.
    for (_, paths) in synthetic {
        for path in paths {
            if path.order_lock.is_some() {
                return Err(FinalizationDrainError::OrderLockPresent);
            }
        }
    }

    let mut next_id = max_entity_id;
    let mut appended: u32 = 0;

    for (z, paths) in synthetic {
        let insert_pos = layers.len();
        // At insert_pos == len, renumber_rows_for_insert shifts no existing
        // row and returns last.global_layer_index + 1 (checked overflow).
        let global_layer_index =
            slicer_ir::layer_index::renumber_rows_for_insert(layers.as_mut_slice(), insert_pos)
                .map_err(|e| match e {
                    slicer_ir::layer_index::LayerRowIndexError::Overflow { global_layer_index } => {
                        FinalizationDrainError::Overflow { global_layer_index }
                    }
                })?;

        // Pre-validate the ID range before building any entity.
        let path_count = paths.len() as u64;
        let Some(_) = next_id.checked_add(path_count) else {
            return Err(FinalizationDrainError::IdExhausted);
        };

        let mut entities: Vec<PrintEntity> = Vec::with_capacity(paths.len());
        for (topo_order, path) in paths.iter().enumerate() {
            next_id = next_id
                .checked_add(1)
                .ok_or(FinalizationDrainError::IdExhausted)?;
            let role = path.role.clone();
            entities.push(PrintEntity {
                entity_id: next_id,
                path: path.clone(),
                role,
                region_key: RegionKey {
                    global_layer_index,
                    object_id: String::new(),
                    region_id: 0,
                    variant_chain: Vec::new(),
                },
                topo_order: topo_order as u32,
                tool_index: 0,
            });
        }

        let new_layer = LayerCollectionIR {
            global_layer_index,
            z: *z,
            ordered_entities: entities,
            ..Default::default()
        };
        layers.push(new_layer);
        appended += 1;
    }

    Ok(appended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use slicer_ir::{ExtrusionRole, Point3WithWidth};

    fn make_path(role: ExtrusionRole) -> ExtrusionPath3D {
        // exhaustive: test fixture sets every field explicitly
        ExtrusionPath3D {
            points: vec![Point3WithWidth {
                x: 0.0,
                y: 0.0,
                z: 0.0,
                width: 0.4,
                ..Default::default()
            }],
            role,
            speed_factor: 1.0,
            tool_index: None,
            order_lock: None,
        }
    }

    fn make_layer(global_layer_index: u32, z: f32) -> LayerCollectionIR {
        LayerCollectionIR {
            global_layer_index,
            z,
            ..Default::default()
        }
    }

    #[test]
    fn empty_synthetic_returns_zero_and_leaves_layers_untouched() {
        let mut layers = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
        let result = append_legacy_synthetic_layers(&mut layers, &[], 0);
        assert_eq!(result, Ok(0));
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].global_layer_index, 0);
        assert_eq!(layers[1].global_layer_index, 1);
    }

    #[test]
    fn single_append_at_end_shifts_no_existing_row() {
        let mut layers = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
        let synthetic = vec![(0.25, vec![make_path(ExtrusionRole::Ironing)])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);
        assert_eq!(result, Ok(1));
        assert_eq!(layers.len(), 3);
        // Existing rows unchanged.
        assert_eq!(layers[0].global_layer_index, 0);
        assert_eq!(layers[1].global_layer_index, 1);
        // Appended row takes last + 1.
        assert_eq!(layers[2].global_layer_index, 2);
        assert!((layers[2].z - 0.25).abs() < 1e-6);
    }

    #[test]
    fn entity_ids_allocate_above_max_sequential_in_topo_order() {
        let mut layers = vec![make_layer(0, 0.1)];
        let synthetic = vec![(
            0.15,
            vec![
                make_path(ExtrusionRole::Ironing),
                make_path(ExtrusionRole::OuterWall),
            ],
        )];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 100);
        assert_eq!(result, Ok(1));
        let entities = &layers[1].ordered_entities;
        assert_eq!(entities.len(), 2);
        assert_eq!(entities[0].entity_id, 101);
        assert_eq!(entities[0].topo_order, 0);
        assert_eq!(entities[1].entity_id, 102);
        assert_eq!(entities[1].topo_order, 1);
    }

    #[test]
    fn multiple_appends_have_disjoint_id_ranges() {
        let mut layers = vec![make_layer(0, 0.1)];
        let synthetic = vec![
            (0.15, vec![make_path(ExtrusionRole::Ironing)]),
            (0.20, vec![make_path(ExtrusionRole::OuterWall)]),
        ];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 50);
        assert_eq!(result, Ok(2));
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[1].ordered_entities[0].entity_id, 51);
        assert_eq!(layers[2].ordered_entities[0].entity_id, 52);
        assert_eq!(layers[1].global_layer_index, 1);
        assert_eq!(layers[2].global_layer_index, 2);
    }

    #[test]
    fn gapped_rows_append_at_last_plus_one() {
        let mut layers = vec![make_layer(0, 0.1), make_layer(5, 0.2)];
        let synthetic = vec![(0.25, vec![make_path(ExtrusionRole::Ironing)])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);
        assert_eq!(result, Ok(1));
        assert_eq!(layers.len(), 3);
        assert_eq!(layers[0].global_layer_index, 0);
        assert_eq!(layers[1].global_layer_index, 5);
        assert_eq!(layers[2].global_layer_index, 6);
    }

    #[test]
    fn shared_index_rows_append_at_last_plus_one() {
        // ADR-0059 shape: two rows intentionally share index 2.
        let mut layers = vec![
            make_layer(0, 0.1),
            make_layer(1, 0.2),
            make_layer(2, 0.3),
            make_layer(2, 0.35),
        ];
        let synthetic = vec![(0.40, vec![make_path(ExtrusionRole::Ironing)])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);
        assert_eq!(result, Ok(1));
        assert_eq!(layers.len(), 5);
        // Existing rows unchanged (no shift at insert_pos == len).
        assert_eq!(layers[2].global_layer_index, 2);
        assert_eq!(layers[3].global_layer_index, 2);
        // Appended row takes last + 1 = 3.
        assert_eq!(layers[4].global_layer_index, 3);
    }

    #[test]
    fn overflow_on_last_index_returns_err_and_leaves_layers_unchanged() {
        let mut layers = vec![make_layer(0, 0.1), make_layer(u32::MAX, 0.2)];
        let synthetic = vec![(0.25, vec![make_path(ExtrusionRole::Ironing)])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);
        assert_eq!(
            result,
            Err(FinalizationDrainError::Overflow {
                global_layer_index: u32::MAX
            })
        );
        assert_eq!(layers.len(), 2);
        assert_eq!(layers[0].global_layer_index, 0);
        assert_eq!(layers[1].global_layer_index, u32::MAX);
    }

    #[test]
    fn order_lock_path_is_rejected_before_any_mutation() {
        let mut layers = vec![make_layer(0, 0.1)];
        let mut locked_path = make_path(ExtrusionRole::Ironing);
        locked_path.order_lock = Some(42);
        let synthetic = vec![(0.15, vec![locked_path])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);
        assert_eq!(result, Err(FinalizationDrainError::OrderLockPresent));
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].global_layer_index, 0);
    }

    #[test]
    fn id_exhaustion_returns_err_before_any_append() {
        let mut layers = vec![make_layer(0, 0.1)];
        let synthetic = vec![(0.15, vec![make_path(ExtrusionRole::Ironing)])];
        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, u64::MAX);
        assert_eq!(result, Err(FinalizationDrainError::IdExhausted));
        assert_eq!(layers.len(), 1);
    }
}
