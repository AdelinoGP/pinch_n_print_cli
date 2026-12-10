# Implementation Plan: orca-feature-gaps_65_tree-support-brim

One key pair, one formula, one branch. Step 1 introduces the formula as a pure method so it can be pinned before any plan runs; Step 2 wires it into the `draw_circles` emit pass; Step 3 documents it. The default behaviour changes — `tree_support_auto_brim` defaults to `true` in canonical — so AC-3/AC-4 compare against an explicit `auto_brim = false, brim_width = 0` run rather than against a pre-packet golden.

## Step 1: Declare the keys and the brim formula

- Objective: the two keys load with canonical defaults and `first_layer_brim_mm` is pinned against hand-derived values.
- Surface:
  - `modules/core-modules/tree-support-planner/tree-support-planner.toml`: `[config.schema.tree_support_auto_brim]` (`type = "bool"`, `default = true`, `display = "Auto Brim Width"`, `group = "Support"`) and `[config.schema.tree_support_brim_width]` (`type = "float"`, `default = 3.0`, `min = 0.0`, `display = "Tree Support Brim Width"`, `group = "Support"`). Place them beside `support_bottom_z_distance`. The labels are canonical's (`PrintConfig.cpp`: "Auto brim width" / "Tree support brim width") in this manifest's Title Case, and `group = "Support"` matches every sibling row — canonical's `category = L("Quality")` is a GUI tab with no module-manifest counterpart.
  - `modules/core-modules/tree-support-planner/src/lib.rs`: `SupportPlanner` gains `tree_support_auto_brim: bool` and `tree_support_brim_width_mm: f32`, read in `from_config` with `require_bool` / `require_float`; add `const MIN_BRANCH_RADIUS_FIRST_LAYER_MM: f32 = 2.0;` and `const MAX_BRANCH_RADIUS_FIRST_LAYER_MM: f32 = 12.0;` (doc comments citing `TreeSupport.hpp`), and
    `fn first_layer_brim_mm(&self, radius_mm: f32, dist_mm_to_top_mm: f32) -> f32` implementing
    `if !self.tree_support_auto_brim { self.tree_support_brim_width_mm } else { (radius_mm + 0.5 * dist_mm_to_top_mm / radius_mm).min(MAX).max(MIN) - radius_mm }.max(MIN)`.
    Guard `radius_mm <= 0.0` by returning the literal width (canonical divides by `scale * branch_radius` and would divide by zero on a zero-radius node).
  - `modules/core-modules/tree-support-planner/tests/tree_brim_tdd.rs` (new): AC-1's declared-and-required pair, AC-2's three formula cases, AC-N2's zero-width no-op (pure formula level). The crate sets no `autotests = false`, so the file is auto-discovered and needs no `[[test]]` row.
- Fallout: every struct literal of `SupportPlanner` in `src/lib.rs`'s test module, `src/property_tests.rs`, and the planner's seeded `ConfigView` fixtures gains the two keys; `seeded_config()`-style helpers must seed `tree_support_auto_brim = true` and `tree_support_brim_width = 3.0` or `require_*` aborts.
- Verify: `cargo test -p tree-support-planner --test tree_brim_tdd -- first_layer_brim_formula 2>&1 | tee target/test-output.log`
- Done when: AC-1 and AC-2 pass.

## Step 2: Apply the brim in the `draw_circles` emit pass

- Objective: the first-layer bed-contact cross-section widens by exactly the canonical brim on the classic engine only.
- Surface:
  - `modules/core-modules/tree-support-planner/src/lib.rs`, `SupportPlanner::plan_for_object`'s emit loop (the `for (i, id) in active_nodes.iter().enumerate()` block that builds `branch_areas`/`interface_areas`/`base_areas`/`floor_areas`): immediately after `let Some(ellipse) = node_ellipse(...)`, add
    `let ellipse = if node.obj_layer_nr == 0 && self.support_raft_layers == 0 { apply_brim(ellipse, self.first_layer_brim_mm(node.radius, node.dist_mm_to_top)) } else { ellipse };`
    where a small private `fn apply_brim(ellipse: ExPolygon, brim_mm: f32) -> ExPolygon` returns the input unchanged when `brim_mm <= 0.0`, otherwise `slicer_sdk::host::offset_polygons(&[ellipse], brim_mm, OffsetJoinType::Miter, 0.0)`'s first element, falling back to the input when the offset is empty (canonical's `if (!tmp.empty()) circle = tmp[0];`). **There is no `circle_resolution` condition**: canonical's brim block sits outside the ellipse/quad shape test, so the coarse `CIRCLE_RESOLUTION_COARSE` cross-section is brimmed too — the coarse path is the default above `COARSE_CIRCLE_NODE_THRESHOLD`, so a shape guard would suppress the brim where the tree engine is most used. Take the width from the node **before** the ellipse is built: `node.radius` and `node.dist_mm_to_top` are both millimetres, so no unit conversion is needed (`mm_to_units` is not involved).
  - `modules/core-modules/tree-support-planner/tests/tree_brim_tdd.rs`: AC-3, AC-4, AC-5 (the coarse-quad case, which must widen rather than pass through) and AC-N1's three gating cases, built on the smallest fixture that produces a single bed-contact branch at object layer 0 under `support_style = "tree_strong"` (`tree_style_styles_tdd.rs` already builds such fixtures for the classic styles — reuse its model).
- Fallout: none beyond Step 1's fixtures; `COARSE_CIRCLE_NODE_THRESHOLD` and `circle_resolution` already exist at the top of the emit pass, and the brim branch must **not** read them.
- Verify: `cargo test -p tree-support-planner --test tree_brim_tdd 2>&1 | tee target/test-output.log`; `cargo test -p tree-support-planner --test tree_style_styles_tdd 2>&1 | tee target/test-output.log`; `cargo test -p tree-support-planner --test tree_family_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-3, AC-4, AC-5 and AC-N1 pass and the family/style suites are green — including the organic identity guard (AC-N3), which must hold because no code under `src/organic/` changed.

## Step 3: Documentation, generated tables and closure evidence

- Objective: the keys appear in the generated reference, the classic-only rule is recorded, and the Rule 8 differential is in the ticket.
- Surface: `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`; the `docs/03_wit_and_manifest.md` § Support-family claims sentence; one `docs/DEVIATION_LOG.md` row for the un-re-clipped first-layer brim, naming the `brim_width` bound from the packet's Design notes; the differential table in the ticket Answer.
- Verify: `cargo xtask gen-config-docs --check`; `rg -q 'tree_support_auto_brim' docs/03_wit_and_manifest.md`; `cargo xtask build-guests --check` exits 0 after `cargo xtask build-guests`.
- Done when: all three checks pass and the differential table is pasted into the ticket.
