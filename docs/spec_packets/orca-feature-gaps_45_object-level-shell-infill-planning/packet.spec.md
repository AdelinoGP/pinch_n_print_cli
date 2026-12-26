---
packet: orca-feature-gaps_45_object-level-shell-infill-planning
status: draft
legacy_id: 299-object-level-shell-infill-planning (P73)
backlog_source: docs/specs/orca-feature-gap/issues/80-author-packet-p73-strength-advanced-strength-object-level-planning.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
---

# Object-level shell and infill-combination planning (split: Half A prepass-only, Half B `SliceIR` + WIT + all sparse holders)

## Goal

Wire the four P73 keys at canonical OrcaSlicer semantics (`PrintObject.cpp` / `utils.cpp`), explicitly split into two independently shippable halves:

- **Half A (Prepass-only, zero IR/WIT bump):** `ensure_vertical_shell_thickness` (canonical default `"ensure_all"`) and `extra_solid_infills` (canonical default `""`), driving `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) after packet 60's relocated `classify_unsupported_bridges_in_slices`.
- **Half B (`SlicedRegion` additive fields + WIT + `SliceIR` minor bump + all sparse holders):** `infill_combination` (default `false`) and `infill_combination_max_layer_height` (float-or-percent, default `"100%"`), grouping contiguous sparse-infill layers in `commit_shell_classification_builtin` and propagating the combined height metadata and void mask to **every** sparse `Layer::Infill` holder (`rectilinear-infill`, `gyroid-infill`, `lightning-infill`, with explicit handling verified for `wave-overhangs`).

All four keys register in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) backed by `ResolvedConfig.extensions` — **not** as new typed `ResolvedConfig` fields — preserving the frozen postcard layout of `RegionMapIR` (drift triage S8).

## Why

1. **Two very different blast radii (split required by ticket 217).** Half A touches only `HOST_RUNTIME_KEYS` and `commit_shell_classification_builtin` with no IR schema bump and no WIT change. Half B adds additive `SlicedRegion` carrier fields, bumps `CURRENT_SLICE_IR_SCHEMA_VERSION` (`crates/slicer-ir/src/slice_ir.rs`, currently `4.11.0`), widens `slice-region-view` (`crates/slicer-schema/wit/deps/ir-types.wit`), rebuilds all guest WASMs, and updates every sparse `Layer::Infill` module — not just `rectilinear-infill`.
2. **Typed-field churn avoided (S8).** Legacy draft `299` proposed adding four `cli` fields to `declare_resolved_config!`. `HOST_RUNTIME_KEYS` + `extensions` (with `ConfigScope::Object` / `resolve_scope_stack` / `denied_scopes`) avoids altering `RegionMapIR`'s postcard layout.
3. **Post-packet-60 prepass seam.** `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) now opens with `classify_unsupported_bridges_in_slices` (packet 60, D3) before running Pass 1/2 shell classification, `convert_small_sparse_islands`, `update_external_bridge_orientation`, and `gate_internal_bridge_sites`. Half A and Half B integrate directly into that sequence without re-running bridge classification.
4. **Reserved ID hygiene (S5).** Legacy draft `299` reserved `DEV-190`, which is already taken in `docs/DEVIATION_LOG.md`. Any new deviation row minted at implementation must re-derive `max(DEV-*)`.

## Scope

- In — **Half A (Prepass-only):**
  - `ensure_vertical_shell_thickness` (`string`, canonical enum `"none"`, `"ensure_critical_only"`, `"ensure_moderate"`, `"ensure_all"`, default `"ensure_all"`) in `HOST_RUNTIME_KEYS`.
  - `extra_solid_infills` (`string`, default `""`) in `HOST_RUNTIME_KEYS`.
  - `check_layer_id_pattern` parser matching canonical `check_layer_id_pattern` (`utils.cpp`) in `crates/slicer-core/src/algos/` (ungated) or `crates/slicer-runtime/src/slice_postprocess_prepass.rs`.
  - `discover_vertical_shells` / `discover_horizontal_shells` mode gating inside `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`), resolving per-region settings via `RegionMapIR::config_for` (`ConfigScope::Object` / `resolve_scope_stack`).
- In — **Half B (IR + WIT + all sparse holders):**
  - `infill_combination` (`bool`, default `false`) and `infill_combination_max_layer_height` (`float_or_percent`, default `"100%"`, `min = 0.0`) in `HOST_RUNTIME_KEYS`.
  - Additive `#[serde(default)]` fields on `SlicedRegion` (`crates/slicer-ir/src/slice_ir.rs`): combined sparse height (`Option<f32>`, `None` when uncombined; `0.0` or void mask marks suppressed lower layers) and void-area exclusion (`Vec<ExPolygon>`), plus a minor bump to `CURRENT_SLICE_IR_SCHEMA_VERSION` (re-derive current value at implementation).
  - Additive accessors on `slice-region-view` (`crates/slicer-schema/wit/deps/ir-types.wit`), SDK view bindings (`crates/slicer-sdk/src/views.rs`), and WASM/native marshalling (`crates/slicer-wasm-host`).
  - Grouping pass in `commit_shell_classification_builtin` (canonical `PrintObject::combine_infill`), running after `convert_small_sparse_islands` so solid vs sparse classification is final.
  - Sparse-holder consumption across **every** sparse `Layer::Infill` core module:
    - `modules/core-modules/rectilinear-infill/src/lib.rs` (reads `effective_layer_height`)
    - `modules/core-modules/gyroid-infill/src/lib.rs` (reads `effective_layer_height`)
    - `modules/core-modules/lightning-infill/src/` (`planning_input.rs`, `preparation.rs`)
    - `modules/core-modules/wave-overhangs/src/lib.rs` (verify exclusion / compatibility — wave overhangs operate on overhang bridges, not sparse volume infill)
    - Non-sparse `Layer::Infill` modules verified unaffected: `top-surface-ironing`, `raft-default`.
- Out:
  - `top_shell_thickness` / `bottom_shell_thickness` (legacy `_46`) and `interface_shells` (legacy `_47`) — owned by direct ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md).
  - `counterbore_hole_bridging` (`_48`) and `bridge_angle` (ticket 221).
  - `ORCA_CONFIG_PADDING` edits: verified none of the four P73 keys has a padding twin in `crates/slicer-gcode/src/serialize.rs`.
  - Per-tool axis (ADR-0075 / packet 54): all four keys are canonical `PrintRegionConfig` / `PrintObjectConfig` scalars carried via `ConfigScope::Object` / `resolve_scope_stack`, though Half B's nozzle-diameter lookup uses the single-nozzle default today until packet 54 exposes per-tool `nozzle_diameter` (record as Rule 9 note).

## Key Disposition Table

All four keys are registered in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`), seeded into `ResolvedConfig.extensions` by `seed_registry_defaults` (`crates/slicer-config/src/resolution.rs`), and read per region via `RegionMapIR::config_for` (`crates/slicer-ir/src/slice_ir.rs`). None has an `ORCA_CONFIG_PADDING` twin.

| Key | Half | Type | Canonical default | Scope | Decision point | Padding twin | Disposition |
|---|---|---|---|---|---|---|---|
| `ensure_vertical_shell_thickness` | A | `string` (enum) | `"ensure_all"` | `ConfigScope::Object` / region | Vertical-shell projection & `evstAll` horizontal-shell bypass in `commit_shell_classification_builtin` | none | wired |
| `extra_solid_infills` | A | `string` | `""` | `ConfigScope::Object` / region | `check_layer_id_pattern` solid-layer insertion in `commit_shell_classification_builtin` | none | wired |
| `infill_combination` | B | `bool` | `false` | `ConfigScope::Object` / region | `combine_infill` grouping pass in `commit_shell_classification_builtin` | none | wired |
| `infill_combination_max_layer_height` | B | `float_or_percent` | `"100%"` | `ConfigScope::Object` / region | Max combined height cap (`min(max_lh, nozzle_diameter)`) in `combine_infill` | none | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: these keys branch internally inside one prepass seam and pass numeric height metadata to existing `Layer::Infill` holders; no new claim or holder is introduced.

## Depends on

- None strictly blocking Half A or Half B.
- Post-packet-60 baseline: `commit_shell_classification_builtin` (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) already invokes `classify_unsupported_bridges_in_slices` first and reads `SliceIR::object_reference_footprint`.
- Soft coordination: ticket [221](../../specs/orca-feature-gap/issues/221-direct-config-and-surface-keys.md) (owns `top_shell_thickness`/`bottom_shell_thickness` and `interface_shells` in the same file) and packet `orca-feature-gaps_54` (ADR-0075 per-tool `nozzle_diameter` for multi-extruder combination caps).

## Design notes

### D1. Half A — `ensure_vertical_shell_thickness` and `extra_solid_infills`

Oracle: `PrintObject::discover_vertical_shells`, `PrintObject::discover_horizontal_shells` (`PrintObject.cpp`), `check_layer_id_pattern` (`utils.cpp`).

- **`extra_solid_infills` runs before the `evstAll` continue** (matching canonical `discover_horizontal_shells`):
  - `check_layer_id_pattern(pattern, layer_id_0based)`: increments `layer_id` to 1-based, strips ASCII whitespace and surrounding single/double quotes.
  - If `,` is present: split by `,`; each token is `N` (matches `layer_id == N`) or `N#K` (matches `layer_id >= N && layer_id < N + K`; empty `K` defaults to `1`). Ignore malformed tokens (canonical `catch (...)`).
  - Otherwise (interval form): `N` (`K = 1`) or `N#K` (empty `K` defaults to `1`); invalid if `N <= 0 || K <= 0` or `layer_id < N`; matches `(layer_id % N) < K`.
  - Matching layers convert their sparse infill area to `internal_solid_fill` (canonical marks `stInternal` → `stInternalSolid`).
- **`ensure_vertical_shell_thickness` modes** (`none`, `ensure_critical_only`, `ensure_moderate`, `ensure_all`, default `ensure_all`):
  - Unknown string fails strict config validation (type/enum error naming the key — never silently decays).
  - `"ensure_all"` activates vertical-shell solid-fill projection near sloping surfaces (`top_bottom_expansion_coeff = 0.05` in canonical `discover_vertical_shells`) and bypasses horizontal-shell scattering inside `discover_horizontal_shells`.
  - **Intended default-output change:** canonical default is `"ensure_all"`. Re-baseline any self-captured sloping-wall fixtures to canonical-correct output (AGENTS.md §Test Discipline); `"none"` matches the pre-packet baseline.

### D2. Half B — `combine_infill` carrier and sparse-holder propagation

Oracle: `PrintObject::combine_infill` (`PrintObject.cpp`).

- **Grouping rule (verbatim canonical arithmetic):**
  - Skip region if `!infill_combination || sparse_infill_density == 0.0`.
  - `max_lh = infill_combination_max_layer_height.get_abs_value(nozzle_diameter)`; `cap = max_lh > 0.0 ? min(max_lh, nozzle_diameter) : nozzle_diameter`.
  - Skip `global_layer_index == 0` (canonical skips `layer->id() == 0`, the first print layer, not raft layers).
  - Walk layers upward maintaining `current_height` and `num_layers`: if `current_height + layer.height >= cap + EPSILON`, assign `combine[layer_idx - 1] = num_layers` and reset before adding current layer; flush final `combine[last] = num_layers`.
  - For each group with `num_layers > 1`, intersect the sparse fill areas across all grouped layers, drop islands with `area <= infill_area_threshold`, expand the intersection by the canonical pattern-dependent clearance offset (`0.5 * perimeter_width + (1.5 or 0.5) * solid_infill_width`), subtract the cleared zone from all grouped layers' sparse areas, add the intersection back to the **uppermost** layer with summed `thickness` (`sum(layer.height)`), and mark the lower layers' cleared zone as void (excluded from sparse emission).
  - **Walls are never combined** — wall roles continue to emit at original `effective_layer_height`.
- **IR & WIT carrier:**
  - Add additive `#[serde(default)]` fields on `SlicedRegion` (`crates/slicer-ir/src/slice_ir.rs`), e.g.:
    - `sparse_infill_height_mm: Option<f32>` (`None` = use `effective_layer_height`)
    - `combined_sparse_infill_areas: Vec<ExPolygon>` (empty when uncombined)
    (Exact field split finalized in Step 4 so a layer carrying both uncombined remainder and combined thick infill emits each at its own height, matching canonical `Surface::thickness`!)
  - Bump `CURRENT_SLICE_IR_SCHEMA_VERSION` minor version (re-derive current value; update `bridge_detector_schema_versions_are_constant_sourced` in `crates/slicer-ir/tests/ir_tests.rs`, README gotcha 6).
  - Add matching read-only accessors on `slice-region-view` (`crates/slicer-schema/wit/deps/ir-types.wit`), leaving existing methods unchanged.
  - Because `Layer::Infill` runs after `region_partition` (`crates/slicer-runtime/src/region_partition.rs`), ensure `sync_perimeter_infill_areas_into_slice` clips combined areas cleanly to the effective wall inset `W` without breaking the five-way disjointness invariant.
- **Locked infill paths:** preserve ADR-0062/0063 order-locked paths untouched during vertical-shell growth and combination.
- **Every sparse holder updated:** `rectilinear-infill`, `gyroid-infill`, and `lightning-infill` emit combined sparse areas at `sparse_infill_height_mm` (extrusion volume scales with the combined height) and uncombined remainders at `effective_layer_height`; `wave-overhangs` is explicitly audited and tested to confirm it does not mis-scale overhang waves.

### D3. Canonical divergences / deferrals (Rule 9)

- Multi-extruder `min(nozzle_diameter[sparse], nozzle_diameter[internal_solid])` uses single-nozzle `nozzle_diameter` until packet 54 (ADR-0075) lands per-tool `nozzle_diameter` lookup. File a cross-ref / follow-up ticket before closing Half B if multi-tool prints differ.
- `infill_pattern`-dependent `1.5×` vs `0.5×` clearance factor in `combine_infill`: because pattern selection is holder-only (ADR-0076), either expose a holder-declared clearance multiplier or conservatively use `1.5×` for rectilinear/grid/line/monotonic/honeycomb-class holders and record any deviation row (re-deriving `max(DEV-*)`).

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (file + function only, never line numbers).

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: defaults/types for all four keys (`ensure_vertical_shell_thickness` `"ensure_all"`, `extra_solid_infills` `""`, `infill_combination` `false`, `infill_combination_max_layer_height` `"100%"` `min = 0`).
- `src/libslic3r/PrintObject.cpp` `PrintObject::discover_vertical_shells`: vertical shell projection, `top_bottom_expansion_coeff = 0.05`, `evstAll` gate.
- `src/libslic3r/PrintObject.cpp` `PrintObject::discover_horizontal_shells`: `extra_solid_infills` call site before `evstAll` skip.
- `src/libslic3r/utils.cpp` `check_layer_id_pattern`: 1-based layer parsing for `N`, `N#K`, and comma-separated forms.
- `src/libslic3r/PrintObject.cpp` `PrintObject::combine_infill`: first-layer skip, `min(max_lh, nozzle_diameter)` cap, layer-group intersection, pattern-dependent clearance offset, `stInternalVoid`, summed `thickness`, wall exclusion.

## Acceptance criteria

All tests follow `docs/22_test_quality.md`: independent oracles, non-empty population checks before loops, negative controls, and non-zero pass-count guards.

- **AC-1 (Half A)** `HOST_RUNTIME_KEYS` declares `ensure_vertical_shell_thickness` (`"ensure_all"`) and `extra_solid_infills` (`""`), registered through `assemble_registry` → `resolve_scope_stack` with no `ResolvedConfig` struct-field change (`RegionMapIR` postcard layout unchanged). | `cargo test -p slicer-config --lib host_runtime_keys 2>&1 | tee target/test-output.log`
- **AC-2 (Half A)** Vertical-shell default active: on a sloping-wall fixture, unset default matches `"ensure_all"` and carries strictly more `internal_solid_fill` area on slope-adjacent layers than `"none"` (which matches the pre-packet baseline). | `cargo test -p slicer-runtime --lib vertical_shell_mode_drives_solid_fill 2>&1 | tee target/test-output.log`
- **AC-3 (Half A)** `check_layer_id_pattern` matches canonical 1-based semantics: `"3"` converts layer index 2 (1-based layer 3) only; `"2#2"` converts 1-based layers 2–3, 4–5, ...; `"1,4#2"` converts 1-based layers 1, 4, 5; `" 2 "` and `"\"3\""` trim whitespace/quotes; malformed tokens are ignored without panic. | `cargo test -p slicer-runtime --lib extra_solid_pattern_inserts_solid_layers 2>&1 | tee target/test-output.log`
- **AC-4 (Half B)** `HOST_RUNTIME_KEYS` declares `infill_combination` (`false`) and `infill_combination_max_layer_height` (`"100%"`, `min = 0.0`). `CURRENT_SLICE_IR_SCHEMA_VERSION` is bumped one minor above its pre-change value and old JSON `SlicedRegion` fixtures decode with default empty/none fields (`#[serde(default)]`). | `cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- **AC-5 (Half B)** `infill_combination = true` on a 4-layer 0.2 mm uniform box with `max_layer_height = "100%"` (0.4 mm nozzle) combines layers 1+2 and leaves layer 0 uncombined; capping at `"0.2"` yields strictly fewer combined layers than `"100%"`; `infill_combination = false` matches pre-packet baseline. | `cargo test -p slicer-runtime --lib infill_combination_groups_sparse_layers 2>&1 | tee target/test-output.log`
- **AC-6 (Half B)** **Every** sparse `Layer::Infill` holder consumes combined height metadata: `rectilinear-infill`, `gyroid-infill`, and `lightning-infill` each emit combined sparse paths at the summed height while uncombined remainders and wall roles keep original per-layer height; `wave-overhangs` is unaffected. | `cargo test -p rectilinear-infill --lib combined_height && cargo test -p gyroid-infill --lib combined_height && cargo test -p lightning-infill --lib combined_height 2>&1 | tee target/test-output.log`
- **AC-7 (Half B)** Five-way fill partition invariant preserved after `sync_perimeter_infill_areas_into_slice`: combined sparse area stays inside wall inset `W` and disjoint from bridge/bottom/top/internal-solid buckets. | `cargo test -p slicer-runtime --test executor -- infill_combination_partition_invariant 2>&1 | tee target/test-output.log`
- **AC-N1 (Half A)** Unknown `ensure_vertical_shell_thickness = "bogus_mode"` is rejected at config validation with a typed error naming the key. | `cargo test -p slicer-runtime --lib unknown_shell_mode_rejects 2>&1 | tee target/test-output.log`
- **AC-N2 (Half A/B)** Negative control — `infill_combination = true` with `sparse_infill_density = 0.0` performs no grouping and leaves all regions identical to `false`. | `cargo test -p slicer-runtime --lib combination_zero_density_is_noop 2>&1 | tee target/test-output.log`
- **AC-N3 (Half A/B)** Order-locked infill paths are neither clipped nor merged when `ensure_vertical_shell_thickness = "ensure_all"` and `infill_combination = true` both engage. | `cargo test -p slicer-runtime --lib combination_and_shell_bypass_locked_paths 2>&1 | tee target/test-output.log`

## Verification

Run every `cargo test` with `mkdir -p target && <cmd>` and assert non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (required for Half B; exit code `0`)
- `cargo test -p slicer-ir 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --lib shell_classification 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --lib infill_combination 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- infill_combination 2>&1 | tee target/test-output.log`
- `cargo test -p rectilinear-infill -p gyroid-infill -p lightning-infill 2>&1 | tee target/test-output.log`
- Closure gate (after narrow runs pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/02_ir_schemas.md`: document Half B's additive `SlicedRegion` fields and `SliceIR` schema minor bump.
- `docs/03_wit_and_manifest.md`: document Half B's additive `slice-region-view` accessors.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs`.
- `docs/DEVIATION_LOG.md`: add row only if clearance-factor or multi-extruder nozzle deferral requires one (re-derive `max(DEV-*)`, do not reuse `DEV-190`).

## Open questions

None blocking authoring. Confirm at `/swarm` kickoff whether to land Half A and Half B as two sequential PRs or one packet run (Half A has zero WIT/IR churn and can close independently first).
