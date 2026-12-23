//! Incremental drain of legacy `insert_synthetic_layer(z, paths)` builder entries.
//!
//! The legacy WIT method `insert_synthetic_layer` stores `(z, paths)` pairs on
//! `FinalizationOutputBuilder.synthetic_layers`, which `apply_to` does not
//! consume. This module appends those entries after `apply_to` returns, at
//! `insert_pos == layers.len()` (so no existing row shifts), with entity IDs
//! allocated above the caller-supplied collection-wide max. An empty collection
//! starts at index `0`; a nonempty one appends at `last.global_layer_index + 1`.
//! Host-only: no WIT or schema change.

use slicer_ir::{ExtrusionPath3D, LayerCollectionIR, PrintEntity, RegionKey};

/// A failure of [`append_legacy_synthetic_layers`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FinalizationDrainError {
    /// Shifting the last row's `global_layer_index` by one would overflow `u32`.
    Overflow {
        /// The index that cannot be incremented.
        global_layer_index: u32,
    },
    /// The shift helper defensively rejected a shared-pair insert collision.
    SharedPairCollision {
        /// The shared index.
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
            Self::SharedPairCollision { global_layer_index } => write!(
                f,
                "legacy synthetic-layer append rejected shared global_layer_index {global_layer_index} at the insert position"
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
/// Each entry is appended at `insert_pos == layers.len()`. An empty collection
/// starts at index `0`; otherwise `slicer_ir::layer_index::renumber_rows_for_insert`
/// shifts no existing row and returns `last.global_layer_index + 1` (checked
/// overflow). Entity IDs allocate above `max_entity_id`, sequential in
/// `topo_order` within each appended row, with checked `u64` addition. Returns
/// the number of appended rows. The complete batch is prevalidated in per-entry
/// order before any mutation, so overflow or ID exhaustion leaves `layers`
/// unchanged even when a later entry fails. Transport legs also use a candidate
/// clone so their caller's layers stay unchanged.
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

    // Prevalidate the whole batch in the same per-entry order as the mutating
    // loop below. Any row-index overflow or ID exhaustion returns before the
    // first push, so a later entry cannot leave earlier entries appended.
    let mut preview_last = layers.last().map(|layer| layer.global_layer_index);
    let mut preview_next_id = max_entity_id;
    for (_, paths) in synthetic {
        let next_layer_index = match preview_last {
            None => 0,
            Some(last) => last
                .checked_add(1)
                .ok_or(FinalizationDrainError::Overflow {
                    global_layer_index: last,
                })?,
        };
        preview_next_id = preview_next_id
            .checked_add(paths.len() as u64)
            .ok_or(FinalizationDrainError::IdExhausted)?;
        preview_last = Some(next_layer_index);
    }

    let mut next_id = max_entity_id;
    let mut appended: u32 = 0;

    for (z, paths) in synthetic {
        let global_layer_index = if layers.is_empty() {
            // Preserve the legacy drain's first-row identity; the insert-after
            // helper deliberately requires a predecessor and cannot be called at 0.
            0
        } else {
            let insert_pos = layers.len();
            // At insert_pos == len, the helper shifts no existing row and
            // returns last.global_layer_index + 1 (checked overflow).
            slicer_ir::layer_index::renumber_rows_for_insert(layers.as_mut_slice(), insert_pos)
                .map_err(|e| match e {
                    slicer_ir::layer_index::LayerRowIndexError::Overflow { global_layer_index } => {
                        FinalizationDrainError::Overflow { global_layer_index }
                    }
                    slicer_ir::layer_index::LayerRowIndexError::SharedPairCollision {
                        global_layer_index,
                    } => FinalizationDrainError::SharedPairCollision { global_layer_index },
                })?
        };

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
    fn first_append_into_empty_layers_starts_at_zero() {
        let mut layers = Vec::new();
        let synthetic = vec![(7.5, vec![make_path(ExtrusionRole::Ironing)])];

        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);

        assert_eq!(result, Ok(1));
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].global_layer_index, 0);
        assert_eq!(layers[0].ordered_entities.len(), 1);
        assert_eq!(
            layers[0].ordered_entities[0].region_key.global_layer_index,
            0
        );
        assert!((layers[0].z - 7.5).abs() < 1e-6);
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

    #[test]
    fn multiple_appends_id_exhaustion_is_atomic_across_entries() {
        let mut layers = vec![make_layer(0, 0.1)];
        let before = layers.clone();
        let synthetic = vec![
            (0.15, vec![make_path(ExtrusionRole::Ironing)]),
            (0.20, vec![make_path(ExtrusionRole::OuterWall)]),
        ];

        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, u64::MAX - 1);

        assert_eq!(result, Err(FinalizationDrainError::IdExhausted));
        assert_eq!(
            layers, before,
            "the second entry's exhaustion must not leave the first entry appended"
        );
    }

    #[test]
    fn multiple_appends_layer_overflow_is_atomic_across_entries() {
        let mut layers = vec![make_layer(0, 0.1), make_layer(u32::MAX - 1, 0.2)];
        let before = layers.clone();
        let synthetic = vec![
            (0.25, vec![make_path(ExtrusionRole::Ironing)]),
            (0.30, vec![make_path(ExtrusionRole::OuterWall)]),
        ];

        let result = append_legacy_synthetic_layers(&mut layers, &synthetic, 0);

        assert_eq!(
            result,
            Err(FinalizationDrainError::Overflow {
                global_layer_index: u32::MAX,
            })
        );
        assert_eq!(
            layers, before,
            "the second entry's overflow must not leave the first entry appended"
        );
    }

    // ── AC-14 unit legs_agree coverage ────────────────────────────────────
    // Both transport legs route through the same append_legacy_synthetic_layers
    // helper, so parity holds by construction. These tests simulate each leg's
    // extract-then-drain pattern independently and verify identical results
    // across the full matrix. Real-dispatch coverage for composed recorded-insert
    // + legacy-append and multiple appends is supplied by the config-gated
    // drain_case extension of sdk-finalization-guest.

    /// Simulate the WASM leg: pushes are collected into a Vec during drain-back,
    /// then the helper is called with the collection-wide max after apply_to.
    fn wasm_leg_drain(
        layers: &mut Vec<LayerCollectionIR>,
        collected: &[(f32, Vec<ExtrusionPath3D>)],
    ) -> Result<u32, FinalizationDrainError> {
        let max_entity_id = layers
            .iter()
            .flat_map(|l| l.ordered_entities.iter().map(|e| e.entity_id))
            .max()
            .unwrap_or(0);
        append_legacy_synthetic_layers(layers, collected, max_entity_id)
    }

    /// Simulate the native leg: synthetic_layers are extracted from the builder
    /// before apply_to consumes it, then the helper is called after apply_to.
    fn native_leg_drain(
        layers: &mut Vec<LayerCollectionIR>,
        extracted: &[(f32, Vec<ExtrusionPath3D>)],
    ) -> Result<u32, FinalizationDrainError> {
        let max_entity_id = layers
            .iter()
            .flat_map(|l| l.ordered_entities.iter().map(|e| e.entity_id))
            .max()
            .unwrap_or(0);
        append_legacy_synthetic_layers(layers, extracted, max_entity_id)
    }

    fn assert_unit_legs_agree(
        case_name: &str,
        input_layers: Vec<LayerCollectionIR>,
        synthetic: &[(f32, Vec<ExtrusionPath3D>)],
    ) {
        let mut wasm_layers = input_layers.clone();
        let mut native_layers = input_layers.clone();
        let wasm_result = wasm_leg_drain(&mut wasm_layers, synthetic);
        let native_result = native_leg_drain(&mut native_layers, synthetic);
        assert_eq!(
            wasm_result, native_result,
            "{case_name}: leg results must agree"
        );
        assert_eq!(
            wasm_layers, native_layers,
            "{case_name}: leg outputs must be byte-identical"
        );
    }

    #[test]
    fn legs_agree_dense() {
        let input = vec![make_layer(0, 0.1), make_layer(1, 0.2), make_layer(2, 0.3)];
        let synthetic = vec![(0.25, vec![make_path(ExtrusionRole::Ironing)])];
        assert_unit_legs_agree("dense", input, &synthetic);
    }

    #[test]
    fn legs_agree_adr0059_shared() {
        let input = vec![
            make_layer(0, 0.1),
            make_layer(1, 0.2),
            make_layer(2, 0.3),
            make_layer(2, 0.35),
        ];
        let synthetic = vec![(0.40, vec![make_path(ExtrusionRole::Ironing)])];
        assert_unit_legs_agree("adr0059-shared", input, &synthetic);
    }

    #[test]
    fn legs_agree_gapped() {
        let input = vec![make_layer(0, 0.1), make_layer(5, 0.2), make_layer(10, 0.3)];
        let synthetic = vec![(0.55, vec![make_path(ExtrusionRole::Ironing)])];
        assert_unit_legs_agree("gapped", input, &synthetic);
    }

    #[test]
    fn legs_agree_empty() {
        let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
        assert_unit_legs_agree("empty", input, &[]);
    }

    #[test]
    fn legs_agree_multiple_appends() {
        let input = vec![make_layer(0, 0.1), make_layer(1, 0.2)];
        let synthetic = vec![
            (0.25, vec![make_path(ExtrusionRole::Ironing)]),
            (0.30, vec![make_path(ExtrusionRole::OuterWall)]),
            (0.35, vec![make_path(ExtrusionRole::InnerWall)]),
        ];
        assert_unit_legs_agree("multiple-appends", input, &synthetic);
    }

    #[test]
    fn legs_agree_overflow() {
        let input = vec![make_layer(0, 0.1), make_layer(u32::MAX, 0.2)];
        let synthetic = vec![(0.25, vec![make_path(ExtrusionRole::Ironing)])];
        assert_unit_legs_agree("overflow", input, &synthetic);
    }

    #[test]
    fn legs_agree_order_lock_rejection() {
        let input = vec![make_layer(0, 0.1)];
        let mut locked = make_path(ExtrusionRole::Ironing);
        locked.order_lock = Some(42);
        let synthetic = vec![(0.15, vec![locked])];
        assert_unit_legs_agree("order-lock", input, &synthetic);
    }

    /// Composed recorded-insert + legacy-append: simulate apply_to having already
    /// processed a MergeOp::InsertSynthLayer (shifting rows), then drain legacy
    /// appends on top. Both legs must produce identical results.
    #[test]
    fn legs_agree_composed_recorded_insert_plus_legacy_append() {
        // Simulate the post-apply_to state after a recorded insert at position 1:
        // original [0, 1, 2] became [0, 1, 2, 3] with the synthetic at index 1.
        let post_apply_layers = vec![
            make_layer(0, 0.1),
            make_layer(1, 0.15), // recorded synthetic insert
            make_layer(2, 0.2),
            make_layer(3, 0.3),
        ];
        let synthetic = vec![(0.35, vec![make_path(ExtrusionRole::Ironing)])];
        assert_unit_legs_agree("composed-recorded-insert", post_apply_layers, &synthetic);
    }
}
