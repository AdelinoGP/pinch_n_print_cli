# Implementation Plan: orca-feature-gaps_17_support-support-keys

Order: the filters land in the pure kernel first (Step 1), then the gating that canonical attaches to them (Step 2), then the two planners (Steps 3–4). Every step leaves the tree compiling, and each step's Verify proves its own behaviour at a non-default value.

## Step 1: Add the two contact filters to `detect_support_contacts`

- Objective: `critical_regions_only` and `remove_small_overhang` become pure filter stages over the detected contact set, with canonical's arithmetic written out in the test.
- Surface:
  - `crates/slicer-core/src/algos/overhang_annotation.rs`: `SupportContactParams` gains `pub critical_regions_only: bool` (default `false`), `pub remove_small_overhang: bool` (default `true`) and `pub line_width_mm: f32` (canonical `line_width`, no sensible non-zero default — set it from the caller; if the struct's `Default` is load-bearing, default it to `0.4` and say so in the field doc); `Default for SupportContactParams` fills the booleans with canonical's `PrintConfig.cpp` defaults, so every existing struct literal keeps compiling (README gotcha 6 — list the literal sites: `crates/slicer-core/tests/` fixtures, `crates/slicer-core/tests/property_prepass_common/contact.rs`, `crates/slicer-runtime/src/builtins/support_analysis_producer.rs`, `crates/slicer-runtime/src/builtins/*_producer.rs` siblings that build contacts).
  - Filter stages in `detect_support_contacts`, after the existing union and cantilever annotation and before the sharp-tail pass:
    - `critical_regions_only`: return `cantilever_surfaces ∪ sharp_tail_surfaces` instead of the angle-detected contact set (canonical `TreeSupport::detect_overhangs`).
    - `remove_small_overhang`: dilate the contact set by `line_width_mm` (canonical's `offset_ex(*overhang_new, offset_scaled)` with `offset_scaled = fw_scaled` — this dilation is what canonical's cluster merge is built on, so omitting it removes strictly more), take connected components of the dilated set, skip components that intersect a cantilever or sharp-tail surface, and otherwise drop the component when `offset(component, -line_width_mm)`'s bounding box is narrower than `2 * line_width_mm` on either axis (`get_extents(erode1)` test in `PrintObjectSupportMaterial::top_contact_layers`). An empty erosion also drops the component. The clearance width is `line_width_mm`; do not reach for `external_perimeter_width_mm`.
  - `crates/slicer-core/Cargo.toml`: `[[test]] name = "support_contact_filters_tdd"` with `required-features = ["host-algos"]`.
  - `modules/core-modules/traditional-support-planner/tests/support_gap_keys_tdd.rs` and `modules/core-modules/tree-support-planner/tests/support_first_layer_gap_tdd.rs`: neither planner sets `autotests = false`, so a new file under `tests/` is auto-discovered and needs **no** `[[test]]` row — only the `slicer-core` target above does, because it carries `required-features`.
  - `crates/slicer-core/tests/support_contact_filters_tdd.rs` (new): cite `Support/TreeSupport.cpp` and `Support/SupportMaterial.cpp` per test comment; AC-1 and AC-2 plus the cantilever exemption and the empty-erosion case.
- Fallout: new fields on a public struct — every `SupportContactParams { .. }` literal site listed above, and any test asserting `PartialEq` on the struct.
- Verify: `cargo test -p slicer-core --features host-algos --test support_contact_filters_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-1 and AC-2 pass, including the two exemption cases.

## Step 2: Resolve canonical's gating in `resolve_contact_params`

- Objective: the flags reach the kernel only for the family/mode canonical applies them to.
- Surface: `crates/slicer-runtime/src/builtins/support_analysis_producer.rs` — `resolve_contact_params` sets `critical_regions_only: config.support_critical_regions_only && family_is_tree(config) && is_auto(config)` and `remove_small_overhang: config.support_remove_small_overhang && (family_is_traditional(config) || is_auto(config))`, using the module's private `support_family`, `slicer_ir::canonical_support_family` and `slicer_ir::SupportType::is_auto`; it also fills `line_width_mm` from the typed `config.line_width` (the same `typed_line_width` local the function already computes for `external_perimeter_width_mm`, which keeps that field's outer-wall meaning). Add the unit test asserting AC-3's four combinations and AC-N1's severed `enforce_support_layers: 0` in the same module.
- Fallout: `resolve_contact_params` callers keep their signature; no manifest change (both keys are typed `ResolvedConfig` fields).
- Verify: `cargo test -p slicer-runtime --lib resolve_contact_params 2>&1 | tee target/test-output.log`
- Done when: AC-3 and AC-N1 pass.

## Step 3: Traditional planner — first-layer clearance and the bottom Z gap

- Objective: both keys change the traditional plan at non-default values, and the plate case is untouched.
- Surface:
  - `modules/core-modules/traditional-support-planner/traditional-support-planner.toml`: two host-key reader tables, `[config.schema.support_object_first_layer_gap]` and `[config.schema.support_bottom_z_distance]` — `type = "float"`, `min = 0.0`, `display`/`group = "Support"`, and **no `default`**.
  - `modules/core-modules/traditional-support-planner/src/lib.rs`: `TraditionalSupportPlanner::from_config` reads both with `require_float`; the propagation carry substitutes the first-layer gap when `layer == raft_layers`; `plan_for_object`'s termination handling advances the lowest emitted layer past `surface_z + snapped_gap` with `snapped_gap = independent_support_layer_height ? gap : (gap / layer_height).round() * layer_height`, keeping `bottom_contact_area` derived from the termination surfaces.
  - `modules/core-modules/traditional-support-planner/tests/support_gap_keys_tdd.rs` (new): AC-4, AC-6 and their plate/byte-identical guards.
- Fallout: the planner's `seeded_config` fixtures and `property_tests.rs`' `SeededFields` gain the two keys; `traditional_family_tdd` assertions that pin the first-layer area at the old clearance need re-deriving.
- Verify: `cargo test -p traditional-support-planner --test support_gap_keys_tdd 2>&1 | tee target/test-output.log`; `cargo test -p traditional-support-planner --test traditional_family_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-4 and AC-6 pass and the family test is green.

## Step 4: Tree planner — classic layer-0 collision inflation

- Objective: the key changes the classic tree plan at object layer 0 only, and the organic engine is untouched.
- Surface:
  - `modules/core-modules/tree-support-planner/tree-support-planner.toml`: add `[config.schema.support_object_first_layer_gap]` (no `default`) and drop the `default = 0.2` from the existing `[config.schema.support_bottom_z_distance]` table.
  - `modules/core-modules/tree-support-planner/src/lib.rs`: read the key in `from_config`; at the classic `draw_circles` collision inflation (`inflate_model_occupancy`, called with `support_object_xy_distance`), substitute the first-layer gap when the node's `obj_layer_nr == 0`. Leave `organic::settings::OrganicConfig` unchanged — canonical never reads the key there.
  - `modules/core-modules/tree-support-planner/tests/support_first_layer_gap_tdd.rs` (new): AC-5 plus the organic-identity guard.
- Fallout: `tree-support-planner`'s seeded fixtures gain the key; `modules/core-modules/tree-support-planner/src/property_tests.rs` may pin the inflation distance.
- Verify: `cargo test -p tree-support-planner --test support_first_layer_gap_tdd 2>&1 | tee target/test-output.log`; `cargo test -p tree-support-planner --test tree_family_tdd 2>&1 | tee target/test-output.log`
- Done when: AC-5 passes and the organic plan is provably identical at both values.

## Step 5: Docs, generated tables and closure evidence

- Objective: the keys are documented as live, the generated reference matches, and the four Rule 8 differentials are recorded.
- Surface: `docs/03_wit_and_manifest.md` § Support-family claims sentence; `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`; one `docs/DEVIATION_LOG.md` row for the per-layer-component divergence (Design notes: per-layer components instead of canonical's 3-D `OverhangCluster`, with the removed-stack bound); the four differential tables in the ticket Answer. Do **not** touch `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`): it carries no `support_remove_small_overhang` row — the only occurrences are inside `config_block_renders_booleans_as_orca_wire_literals`, which keeps passing — and once the key is live the registry declares it and the real value is emitted.
- Verify: `cargo xtask gen-config-docs --check`; `rg -q 'support_critical_regions_only' docs/03_wit_and_manifest.md`; `cargo xtask check-literals`; `cargo xtask build-guests --check` exits 0 after a rebuild.
- Done when: all checks pass and the four differential tables are pasted into the ticket.
