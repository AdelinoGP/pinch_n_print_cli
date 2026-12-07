# 242 — Port the traditional-support base flange on the first support layer

Type: task
Status: open
Assignee: —
Blocked by: — (gated by implementation of packet `orca-feature-gaps_61_honeycomb-support-body-holder`, which establishes the ADR-0076 `claim:support-base-fill` body holders; coordinate with ticket [213](./213-reauthor-support-and-tree-brim.md))
Map: ../map.md

## Question

Filed by [170](./170-author-packet-honeycomb-support-body-holder.md) under Authoring Rule 9. The facts below were re-derived 2026-12-06 against oracle `OrcaSlicerDocumented` HEAD `3e1daccd` and the tree.

Canonical `generate_support_toolpaths` (`Support/SupportCommon.cpp`) handles the body of the support layer resting on the bed (`base_layer.layer->bottom_z < EPSILON`) differently from every other layer, **for every `support_base_pattern`**:
- **Filler.** It uses `filler_first_layer`, which is `ipRectilinear` (or the interface filler when that is already rectilinear), not the base filler.
- **Angle.** `support_angle + 90°`.
- **Density.** `raft_first_layer_density · 0.01`, with `first_layer_flow`.
- **Sheath.** `sheath = true` and `no_sort = true`, so `fill_expolygons_with_sheath_generate_paths` draws a perimeter at `0.15·spacing` and fills `offset_ex(−0.4·spacing)`.

The port has no such branch. `TraditionalSupport::run_support` (`modules/core-modules/traditional-support/src/lib.rs`) has no first-layer case; `rg raft_first_layer_density` matches only the raft plan plumbing (`crates/slicer-macros/src/lib.rs`, `crates/slicer-wasm-host/tests/raft_plan_read_accessor_tdd.rs`). Packet 61 keeps `traditional-support-body-honeycomb` pure honeycomb (no inline `fill_rectilinear` fallback and no raft-unsafe `layer_index == 0` check), so all traditional body holders share this single gap cleanly until this ticket lands.

Decide the owner and implement. One option is a shared `slicer_core::support_fill` first-layer helper called by every traditional body holder. The other is a dedicated pattern-independent flange writer. Rule 4 applies: this is not a pattern alternative. Also decide whether the sheath path (`with_sheath = tree_support_wall_count > 0`, also absent) folds in here. Rule 8 differential: layer-0 support lines' angle, pitch, and perimeter presence vs installed `orca-slicer.exe`, at non-default `raft_first_layer_density` and `support_angle`.

## Answer
