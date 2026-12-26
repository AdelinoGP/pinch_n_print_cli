---
packet: orca-feature-gaps_65_tree-support-brim
status: implemented
---

# Tree-support first-layer bed brim

## Goal

Declare `tree_support_auto_brim` (bool, default `true`) and `tree_support_brim_width` (float, default `3.0`, min `0.0`) on `tree-support-planner` and apply canonical's first-layer brim to every classic tree node's cross-section at object layer 0, so a classic tree support that lands on the build plate widens into the bed-contact brim OrcaSlicer draws instead of printing a bare trunk disc.

## Why

Both keys exist in canonical and neither exists in this tree: `rg 'tree_support_auto_brim|tree_support_brim_width' modules/` returns nothing, so a sliced tree support has no bed-contact brim at all and the two keys are unread (`docs/config/host-keys.toml` does not carry them either — they are module keys). Their single logic read site in canonical is `TreeSupport::draw_circles` (`Support/TreeSupport.cpp`), which this planner already ports: `SupportPlanner::plan_for_object` (`modules/core-modules/tree-support-planner/src/lib.rs`) builds the per-node cross-section through `node_ellipse`, and the `PlannedSupportNode` fields the brim needs are already carried with comments naming this exact gap — `dist_mm_to_top` is documented as "Consumed by the step 7 `draw_circles` rewrite (the ellipse/first-layer-brim radius terms)" and `radius` is "Canonical `radius`, in mm". The rewrite landed the ellipse and left the brim, so the keys were never declared.

The 2026-11-30 draft `orca-feature-gaps_44_organic-tree-support-keys` carried these two keys bundled with six organic-engine parameters; it was deleted on 2026-12-02 under ticket 160's ruling. The six organic parameters belong to `support-generation-remediation_07_organic-tree-engine` and are not re-opened here: canonical's organic engine (`TreeSupport3D.cpp`) has zero occurrences of either brim key, so the brim is classic-engine geometry and this packet keeps it there.

## Scope

- In:
  - `modules/core-modules/tree-support-planner/tree-support-planner.toml`: `[config.schema.tree_support_auto_brim]` (`type = "bool"`, `default = true`, `display = "Auto Brim Width"`, `group = "Support"`) and `[config.schema.tree_support_brim_width]` (`type = "float"`, `default = 3.0`, `min = 0.0`, `display = "Tree Support Brim Width"`, `group = "Support"`; no `max`, canonical declares none). Labels carry canonical's wording (`PrintConfig.cpp`: "Auto brim width", "Tree support brim width") in this manifest's Title Case; `group` stays `"Support"` like every other row in this manifest, because canonical's `category = L("Quality")` is a GUI tab with no module-manifest counterpart.
  - `SupportPlanner::from_config` reads both (`require_bool` / `require_float`) into new fields.
  - `SupportPlanner::plan_for_object`'s `draw_circles` emit pass: after `node_ellipse` returns, when `node.obj_layer_nr == 0` and `self.support_raft_layers == 0`, replace the cross-section with `slicer_sdk::host::offset_polygons(&[cross_section], brim_width_mm, OffsetJoinType::Miter, 0.0)[0]`, keeping the un-offset polygon when the offset comes back empty. This applies to **every** cross-section `node_ellipse` produces — the movement-elongated ellipse *and* the coarse `CIRCLE_RESOLUTION_COARSE` quad — because canonical's brim block sits outside the ellipse/quad shape test (Design notes).
  - Private constants `MIN_BRANCH_RADIUS_FIRST_LAYER_MM: f32 = 2.0` and `MAX_BRANCH_RADIUS_FIRST_LAYER_MM: f32 = 12.0` (canonical `TreeSupport.hpp`'s `MIN_BRANCH_RADIUS_FIRST_LAYER` / `MAX_BRANCH_RADIUS_FIRST_LAYER`), and a `fn first_layer_brim_mm(&self, radius_mm: f32, dist_mm_to_top_mm: f32) -> f32` holding the formula so it is unit-testable without a plan.
  - New test binary `modules/core-modules/tree-support-planner/tests/tree_brim_tdd.rs`.
  - `docs/15_config_keys_reference.md` regeneration and a `docs/03_wit_and_manifest.md` § Support-family claims sentence naming the keys as classic-engine first-layer geometry.
- Out:
  - The organic engine. Canonical's `TreeSupport3D.cpp` never reads either key; `organic::settings::OrganicConfig` gains no field (a declared-but-unread organic key would be a Rule 1 violation, not parity).
  - The six organic keys (`tree_support_branch_diameter_organic`, `tree_support_branch_distance_organic`, `tree_support_branch_angle_organic`, `tree_support_tip_diameter`, `tree_support_top_rate`, `tree_support_branch_diameter_double_wall` or whichever set `support-generation-remediation_07` fixes) — that packet's scope.
  - `has_brim` / `brim_skirt_layers` from the object's own skirt-brim (`skirt_brim` finalization) and the object brim itself.
  - Nodes whose area comes from the overhang rather than from a generated cross-section: canonical's `node.type == ePolygon` (and virtual `distance_to_top < 0` non-sharp-tail) branch returns before the circle is built, so no brim exists to apply there. That is the real gate; `SQUARE_SUPPORT` is **not** one.
  - Canonical's `avoid_object_remove_extra_small_parts` / `get_collision` re-clip of the brimmed circle (see Design notes — recorded divergence).
  - The sheath (`with_sheath = tree_support_wall_count > 0`) and the bed-flange work that ticket [242](../../specs/orca-feature-gap/issues/242-port-traditional-support-base-flange-first-layer.md) owns for the traditional family.

## Depends on

None. The planner, the per-node fields and the offset helper all exist; the packet adds two keys and one branch.

## Design notes

### Canonical algorithm (oracle `OrcaSlicerDocumented`, `Support/TreeSupport.cpp`, `TreeSupport::draw_circles`)

Per node, inside the branch that builds a generated cross-section — the `else` of `if (node.type == ePolygon || (node.distance_to_top < 0 && !node.is_sharp_tail))` — the shape test picks the ellipse or the quad:

```
if (!SQUARE_SUPPORT && std::abs(moveX) > 0.001 && std::abs(moveY) > 0.001) {
    ... ellipse matrix, circle.points[i] = node.position + vertex ...
} else {
    for (i in circle.points) circle.points[i] = circle.points[i] * scale + node.position;
}
```

and the brim block follows **outside** that test, so it widens whichever shape was just produced:

```
if (obj_layer_nr == 0 && m_raft_layers == 0) {
    double brim_width = !config.tree_support_auto_brim
        ? tree_brim_width
        : std::max(MIN_BRANCH_RADIUS_FIRST_LAYER,
                   std::min(node.radius + node.dist_mm_to_top / (scale * branch_radius) * 0.5,
                            MAX_BRANCH_RADIUS_FIRST_LAYER) - node.radius);
    auto tmp = offset(circle, scale_(brim_width));
    if (!tmp.empty()) circle = tmp[0];
}
```

- `node.radius` is **mm** (`TreeSupport.hpp`), `node.dist_mm_to_top` is **mm**, `scale = node.radius / branch_radius` is dimensionless, so `scale * branch_radius == node.radius`. The expression therefore reduces to
  `brim = max(2.0, min(radius + 0.5 * dist_mm_to_top / radius, 12.0) - radius)`
  and the `0.5 * dist / radius` term is dimensionless but added to a millimetre radius — canonical relies on that (the ratio dominates and saturates the 12 mm clamp for any branch taller than a couple of millimetres). Write it out exactly like this in `first_layer_brim_mm`; do not "fix" the units.
- `tree_support_auto_brim` default is `1` (`ConfigOptionBool(1)`); `tree_support_brim_width` default is `3`, `min = 0`, no `max`.
- With `auto_brim = false` and `brim_width = 0`, `offset(circle, 0)` returns the circle unchanged, so the layer is byte-identical to no brim.
- The offset uses canonical's default `offset()` join, which the planner already models as `OffsetJoinType::Miter` with `arc_tolerance_mm = 0.0` (`inflate_model_occupancy` uses the same pair).
- `obj_layer_nr` is the **object** layer index, not the global support layer index; it is already a field on `PlannedSupportNode` and is `0` exactly on the nodes that touch the plate. `m_raft_layers` is `self.support_raft_layers`.
- **The gate is the cross-section, not its shape.** Because the brim block sits *after* the ellipse/quad `if`, a node drawn as the coarse quad (`SQUARE_SUPPORT`, i.e. `avg_node_per_layer > 200` → `CIRCLE_RESOLUTION = 4`, rotated by `M_PI_4 + nodes_angle`) is brimmed exactly like a fine 100-gon. Port the branch with no shape test: the only conditions are `obj_layer_nr == 0` and `m_raft_layers == 0`, plus the structural fact that an area-from-overhang node never reaches the circle branch. Do not add a `circle_resolution != CIRCLE_RESOLUTION_COARSE` guard — canonical has none, and the coarse path is the default on dense models (`avg_node_per_layer > 200`), so the guard would silently suppress the brim exactly where the tree engine is most used.
- **Width tolerance.** A miter offset of a convex `n`-gon moves each extreme vertex by `w / cos(π/n)`, so the axis increase is `2 * w / cos(π/n)` rather than exactly `2 * w`: for the fine 100-gon that is `+0.05 %` of `w` (10.005 mm against 10.0 at `w = 5`), and for the coarse quad, whose vertices sit at `45° + i·90° + nodes_angle`, the increase is `2 * w * sqrt(2)` on the diagonal axes and depends on `nodes_angle`. Assert the fine cases with a `±0.02 mm` tolerance (miter excess plus integer-unit rounding), and for the coarse quad assert only that the brimmed extent is strictly larger and bounded by `2 * w * sqrt(2) + tolerance`.
- Canonical then clips the brimmed circle with `avoid_object_remove_extra_small_parts(ExPolygon(circle), get_collision(...))`. The port's equivalent gate (`is_node_swallowed`) runs on the node's own radius before the ellipse is built, and the emit pass has no per-polygon occupancy clip. Recorded divergence: the first-layer brim is not re-clipped against model occupancy, so it can overlap the object footprint by up to `brim_width` where canonical would trim it. Rationale: the brim is the one place canonical deliberately widens a bed-contact trunk, the node centre already keeps `support_object_xy_distance` from the object, and re-deriving `get_collision` for the brim radius would add a fifth collision-cache key for a first-layer-only case. Bound it with a test asserting the brim's extra area lies outside the node's un-brimmed extent only.
- Both keys are module keys (declared in this planner's manifest, `default` included), not `HOST_RUNTIME_KEYS` rows: they are read only by the planner that owns the geometry.

## Acceptance criteria

- **AC-1** — `tree-support-planner.toml` declares `tree_support_auto_brim` (`bool`, `default = true`) and `tree_support_brim_width` (`float`, `default = 3.0`, `min = 0.0`, no `max`), and `SupportPlanner::from_config` fails when either key is absent from the bound `ConfigView` (a contract violation, not a silent default). `mkdir -p target && cargo test -p tree-support-planner --test tree_brim_tdd -- brim_keys_are_declared_and_required 2>&1 | tee target/test-output.log` and `grep -q 'test result: ok' target/test-output.log`
- **AC-2** — `first_layer_brim_mm(0.4, 4.0)` returns `5.0` mm (`0.4 + 0.5 * 4.0 / 0.4 = 5.4`, inside the 12 mm clamp, minus `0.4`), `first_layer_brim_mm(0.4, 40.0)` returns `11.6` mm (clamped at 12), and `first_layer_brim_mm(2.0, 0.0)` returns `2.0` mm (the `MIN_BRANCH_RADIUS_FIRST_LAYER` floor). `cargo test -p tree-support-planner --test tree_brim_tdd -- first_layer_brim_formula 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-3** — with `support_style = "tree_strong"`, `support_raft_layers = 0` and a single bed-contact branch whose layer-0 node has `radius = 0.4` mm and `dist_mm_to_top = 4.0` mm, the emitted `SupportPlanRole::SupportBody` polygon at object layer 0 has a bounding box `10.0 ± 0.02` mm wider and taller than the same run with `tree_support_auto_brim = false, tree_support_brim_width = 0.0` (the `0.02` covers the miter excess `w / cos(π/n)` of the 100-gon and integer-unit rounding), and every object layer above 0 is byte-identical between the two runs. `cargo test -p tree-support-planner --test tree_brim_tdd -- auto_brim_widens_layer_zero_only 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-4** — with `tree_support_auto_brim = false`, `tree_support_brim_width = 1.0`, the same fixture's layer-0 bounding box is `2.0 ± 0.02` mm wider and taller than the un-brimmed run — the literal width is used instead of the formula. `cargo test -p tree-support-planner --test tree_brim_tdd -- literal_brim_width 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-5** — shape independence: with the fixture's `avg_node_per_layer` forced to `COARSE_CIRCLE_NODE_THRESHOLD + 1` (the `circle_resolution_switches_at_two_hundred_nodes_per_layer` pattern in `src/lib.rs`'s test module, so `circle_resolution == CIRCLE_RESOLUTION_COARSE` and the node is the rotated quad), the layer-0 `SupportPlanRole::SupportBody` polygon is still strictly larger than the un-brimmed run, and its bounding-box increase per axis is at most `2 * brim * sqrt(2) + 0.02` mm — the quad's rotated bbox scales by `|cos θ| + |sin θ| ≤ sqrt(2)`. A brim suppressed on the coarse cross-section fails this criterion, which is why the branch must not test `circle_resolution`. `cargo test -p tree-support-planner --test tree_brim_tdd -- coarse_quad_cross_section_is_brimmed 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N1** — no brim when `support_raft_layers > 0` (canonical's `m_raft_layers == 0` gate), no brim on a node whose area comes from the overhang set rather than a generated cross-section (canonical's `node.type == ePolygon` branch, where no circle exists to offset), and no brim under `support_style = "organic"`; in all three cases the plan is byte-identical to the pre-packet baseline at the same config. `cargo test -p tree-support-planner --test tree_brim_tdd -- brim_is_gated 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N2** — with `tree_support_auto_brim = false, tree_support_brim_width = 0.0` the offset is a no-op: no empty polygon, no zero-length contour, and the emitted polygons equal the un-brimmed run exactly. `cargo test -p tree-support-planner --test tree_brim_tdd -- zero_brim_is_a_noop 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`
- **AC-N3** — the organic engine is untouched: `organic_tree_engine_tdd` stays green, and the identical-plan-at-both-values case under `support_style = "organic"` (in AC-N1) is the criterion that proves the key reaches no organic decision point. A static `rg 'tree_support_auto_brim|tree_support_brim_width' modules/core-modules/tree-support-planner/src/organic/` finding nothing is a supporting check, not the criterion — it cannot see an indirect read. `cargo test -p tree-support-planner --test organic_tree_engine_tdd 2>&1 | tee target/test-output.log` then `grep -q 'test result: ok' target/test-output.log`

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality --report`
- `cargo test -p tree-support-planner --test tree_brim_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p tree-support-planner --test tree_family_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p tree-support-planner --test tree_style_styles_tdd 2>&1 | tee target/test-output.log`
- `cargo xtask build-guests --check` (the planner manifest is a guest-fingerprint input; rebuild with `cargo xtask build-guests` if stale)
- Closure evidence under Authoring Rule 8: a live differential against the installed `orca-slicer.exe` on a synthetic 8 × 8 mm plate floating 12 mm over the bed with `support_type = tree(auto)`, `support_style = tree(strong)`, comparing the first-layer support footprint width at `tree_support_auto_brim = 1` and `= 0` with `tree_support_brim_width = 1.0` and `= 3.0`; command, version, model and per-case table go into the ticket's Answer.

## Docs impact

- `docs/15_config_keys_reference.md` — regenerate: two new tree-planner rows. Check: `cargo xtask gen-config-docs --check && rg -q 'tree_support_auto_brim' docs/15_config_keys_reference.md`
- `docs/03_wit_and_manifest.md` § Support-family claims: one sentence recording that the tree brim keys are classic-`TreeSupport::draw_circles` first-layer geometry and are deliberately not read by the organic engine. Check: `rg -q 'tree_support_auto_brim' docs/03_wit_and_manifest.md`
- `docs/DEVIATION_LOG.md`: one row for the un-re-clipped first-layer brim, naming the `brim_width` overlap bound from Design notes.
- No ADR: no new claim, stage, seam, schema, WIT surface or shared crate.

## Open questions

None.

## Deviations

1. **ePolygon gate made explicit (packet claim corrected).** The Scope and
   Design notes asserted that area-from-overhang (`node.type == ePolygon`)
   nodes structurally never reach the circle branch ("no circle exists to
   offset"), so no explicit gate was planned beyond `obj_layer_nr == 0 &&
   support_raft_layers == 0`. In this port canonical's ePolygon draw branch was
   never ported: `PlannedSupportNode::overhang` is write-only and the
   `draw_circles` emit pass draws `TreeNodeType::Polygon` nodes through the
   same `node_ellipse` circle path as circle nodes. Without an explicit
   `node.type_ != TreeNodeType::Polygon` condition, a Hybrid polygon contact on
   object layer 0 would be brimmed where canonical draws no circle at all.
   Implemented canonical parity with the explicit type gate (the brim block
   lives in the `else` of canonical's `if (node.type == ePolygon || ...)`);
   AC-N1's ePolygon case pins it with a circle-typed positive control.
2. **Un-re-clipped first-layer brim (recorded in Design notes; now filed).**
   The brimmed cross-section is not re-clipped against model occupancy, so it
   can overlap the object footprint by up to `brim_width` where canonical's
   `avoid_object_remove_extra_small_parts(..., get_collision(...))` would trim
   it. Filed as DEV-213 in `docs/DEVIATION_LOG.md` per Docs impact.
3. **AC-3 fixture realization (no assertion changed).** The AC-3 fixture
   (layer-0 node with `radius = 0.4` mm, `dist_mm_to_top = 4.0` mm) is realized
   exactly by pinning `tree_support_branch_diameter_angle = 0` (stored-radius
   inheritance adds `height * tan(0) = 0` per layer), a 0.5 mm overhang square
   (bbox half-diagonal clamps up to `MIN_BRANCH_RADIUS = 0.4`; area below
   `minimum_roof_area()` so every node is `InterfaceRole::Body`), a candidate
   at layer 21 of a 22-layer 0.2 mm plan, and the default
   `support_top_z_distance = 0.2` (contact `height` 0.2 mm, so `dist_mm_to_top`
   accumulates to `0.2 + 19 * 0.2 = 4.0` mm at layer 0). The measured layer-0
   bbox delta is 10.0 mm per axis within the AC's ±0.02 mm tolerance.

## Closure evidence (2026-12-26, branch `pkt/65-tree-support-brim`)

- `cargo test -p tree-support-planner --test tree_brim_tdd`: 7/7 pass
  (`brim_keys_are_declared_and_required`, `first_layer_brim_formula`,
  `auto_brim_widens_layer_zero_only`, `literal_brim_width`,
  `coarse_quad_cross_section_is_brimmed`, `brim_is_gated`,
  `zero_brim_is_a_noop`).
- Full module suite `cargo test -p tree-support-planner`: all binaries green
  (lib 91 passed; `tree_family_tdd`, `tree_style_styles_tdd`,
  `organic_tree_engine_tdd` for AC-N3, `orca_parity_tdd`, `to_buildplate_tdd`,
  `wall_clearance_tdd`, `diagnostics_tdd`, `paint_semantic_key_tdd`,
  `tree_brim_tdd` 7/7, and the rest).
- Gates (all exit 0 on the final tree): `cargo build --workspace`,
  `cargo check --workspace --all-targets`,
  `cargo clippy --workspace --all-targets -- -D warnings`,
  `cargo xtask check-literals`, `cargo xtask check-test-quality`,
  `cargo xtask check-fmt`, `cargo xtask gen-config-docs --check`,
  `cargo xtask build-guests --check` (guests rebuilt after the manifest and
  lib.rs changes; the fingerprint covers module `src/` bytes, so the
  post-fmt reformat triggered one rebuild).
- Contract-required-read fallout: every seeded `ConfigView` feeding
  `SupportPlanner::from_config` now seeds `tree_support_auto_brim = true` /
  `tree_support_brim_width = 3.0` at manifest defaults — the module's test
  helpers, the lib test module's `default_planner` / fail-closed seed
  closures, `crates/slicer-runtime/tests/contract/integrated_parity_support_planner_tdd.rs`,
  and five runtime test files that dispatch the planner with hand-built maps
  (`executor/prepass_support_geometry_tdd.rs`,
  `executor/prepass_support_geometry_layer_plan_tdd.rs`,
  `executor/support_config_surface_tdd.rs` — which also hardcodes a
  `config_schema` key list that pre-filters the view and needed the two keys
  added, `executor/tree_support_top_gap_variable_height_tdd.rs`,
  `integration/support_geometry_config_normalization_tdd.rs`).
  Verified green: executor `support` filter 48/48, integration
  `support_geometry_config_normalization` 3/3, integration `support_family`
  12/12, contract `integrated_parity_support_planner` 1/1 (native vs WASM
  parity with the rebuilt guest), contract `resolved_config_view` 8/8,
  executor `source_identity_repair` 4/4, wasm-host contract
  `support_decline` 2/2, scheduler integration `support_family_selection` 3/3.
- Rule 8 live differential against the installed OrcaSlicer 2.5.1
  (`C:\Program Files\OrcaSlicer\orca-slicer.exe`, version per G-code header
  `; generated by OrcaSlicer 2.5.1`). Model: 8×8×0.4 mm plate floating 12 mm
  over the bed (3MF build-item transform `z+12`, `auto_drop="0"` so the CLI
  preserves the height; centered at (106, 96) on the 220×200 bed of the
  inherited "Anet AM8 0.5 nozzle" machine preset). Command per case:
  `orca-slicer.exe --datadir <data> --arrange 0 --load-settings "machine_flat.json;case_<tag>.json" --load-filaments filament_flat.json --outputdir out_<tag> --slice 0 plate_8x8_z12.3mf`
  with `support_type = tree(auto)`, `support_style = tree_strong`,
  `enable_support = 1`. Measured metric: centerline bbox of `;TYPE:Support`
  extrusion moves at the lowest support layer (z = 0.25):

  | `tree_support_auto_brim` | `tree_support_brim_width` | footprint W × H (mm) |
  |---|---|---|
  | 0 | 1.0 | 6.376 × 6.376 |
  | 0 | 3.0 | 10.378 × 10.378 |
  | 1 | 1.0 | 9.085 × 9.085 |
  | 1 | 3.0 | 9.085 × 9.085 |

  Findings: (a) auto = 1 ignores the literal width entirely (identical
  footprints at 1.0 and 3.0); (b) auto = 0 scales linearly — Δw = 2.0 mm
  gives Δfootprint = 4.002 mm ≈ 2×Δw; (c) the auto-formula footprint sits
  between the two literal cases (formula-driven, clamp-bounded width);
  (d) only the bottom support layer differs across the four cases — every
  higher support layer is byte-identical, confirming the
  `obj_layer_nr == 0` gate semantics. Artifacts (model, configs, G-code,
  analyzer) kept at `D:\slicerProject\rule8\` (outside all repos).
