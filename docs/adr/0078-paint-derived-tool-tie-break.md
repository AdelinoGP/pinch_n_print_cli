# ADR-0078 — Paint-derived dominant tool resolves ties to the lowest tool index

## Status

Accepted (2026-12-17). Implemented by [`rust-audit-remediation_02_live-bugs-and-soundness`](../spec_packets/rust-audit-remediation_02_live-bugs-and-soundness/packet.spec.md) (steps 2–3), which fixed audit finding `BUG-09`.

## Context

`dominant_tool_index` (`crates/slicer-runtime/src/layer_executor.rs`) reduces one wall loop's painted `WallFeatureFlags::tool_index` values to a single `PrintEntity.tool_index`: the tool with the most occurrences across the loop's flags wins, and `None` when no flag carries a tool. The reduction previously counted into a `std::collections::HashMap` and selected the maximum by iteration order, so an equal-count tie resolved by hash-table accident — the winner could differ between runs of the same slice, between processes, and between insertion orders of the same multiset. Nondeterministic tool assignment breaks reproducible output, which this repository's structural invariants require (the same requirement that produced ADR-0061's deterministic bridge-orientation tie-break).

Dominance voting itself has no canonical OrcaSlicer counterpart: canonical `LayerTools::extruder` (`GCode/ToolOrdering.cpp`, cited in `feature_tool_for_role`'s doc comment in `crates/slicer-runtime/src/layer_executor.rs`) selects a per-feature filament, not a majority over conflicting painted tools. The dominance reduction is PnP's own bridge between per-wall paint flags and one `PrintEntity.tool_index`, so there is no canonical behaviour to match and no canonical behaviour to deviate from.

## Decision

1. **The rule is a function of the input multiset alone.** `dominant_tool_index` counts occurrences into a `std::collections::BTreeMap<u64, usize>` and selects with `max_by_key(|&(tool, count)| (count, std::cmp::Reverse(tool)))`: most occurrences wins, **equal counts resolve to the lowest tool index**, and `None` when no flag carries a tool. Insertion order, hash seeding, and thread count cannot influence the answer.
2. **Lowest-index is the tie-break direction** because it is the direction the tree already uses twice: `dominant_paint_state` (`crates/slicer-model-io/src/loader.rs`) resolves equally common paint states to the lowest, and ADR-0061 chooses the smallest quantized angle on equal cost. Lowest-index also matches the `DEFAULT_TOOL = 0` base extrusion the value sits beside.
3. **The rule is pinned by a registered property, not only by unit tests.** `H-RUNTIME-TOOL-DOMINANCE` (`test-properties.toml`; charter `docs/testing/properties.md#h-runtime-tool-dominance`) generatively checks oracle equality, membership of the returned tool in the input, permutation invariance across a drawn shuffle sequence, the tie control (a drawn multiset whose maximum count is shared by two tools returns the lower index and never the higher), and the mutation control (changing one flag's tool so a different tool strictly wins moves the answer to the new maximum). The inline `#[cfg(test)] mod dominant_tool_index_tests` in `crates/slicer-runtime/src/layer_executor.rs` pins the four concrete multisets.

## Consequences

- Slice output is reproducible across runs, processes, and platforms for painted multi-tool walls; a tie always elects the lowest tool index.
- Because dominance voting has no canonical counterpart, this ADR records an intentional PnP-owned rule and **no `DEVIATION_LOG` entry is filed** — the same disposition shape ADR-0061 records for its own smallest-key rule ("intentional, documented divergence … not a `DEVIATION_LOG` entry").
- A future refactor that reintroduces order-dependent selection fails the `H-RUNTIME-TOOL-DOMINANCE` registry lane (routine and extended tiers) and the inline control tests, so the rule cannot silently regress.
