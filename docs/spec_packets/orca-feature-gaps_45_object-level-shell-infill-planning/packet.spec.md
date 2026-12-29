---
packet: orca-feature-gaps_45_object-level-shell-infill-planning
status: implemented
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

## Closure record

Branch: `pkt/45-object-level-shell-infill-planning` (workspace
`D:\slicerProject\pinch_n_print_cli_6`). Both halves landed together because
Half B's `SlicedRegion`/WIT/schema bump and guest rebuild share the same
prepass seam.

### What changed

- **Config and IR metadata.** The four keys are `HOST_RUNTIME_KEYS` rows backed
  by `ResolvedConfig.extensions` (`denied_scopes: &[]`, object/region capable)
  with no `ResolvedConfig` struct fields, so the frozen `RegionMapIR` postcard
  layout is unchanged. `ensure_vertical_shell_thickness` is a strict enum
  (`none` / `ensure_critical_only` / `ensure_moderate` / `ensure_all`, default
  `ensure_all`, wire type `enum`); unknown values fail config validation with
  `ResolutionError::InvalidEnumValue` naming the key. The
  `WHOLE_PRINT_ONLY_HOST_KEYS` test roster in
  `crates/slicer-ir/src/resolved_config.rs` was reconciled for the pre-existing
  packet-24/37 whole-print-only rows (`exclude_object`, `gcode_label_objects`,
  `gcode_comments`, `gcode_skip_config_block`, `slow_down_layers`) that were
  missing from the test pin.
- **Half A prepass.** `commit_shell_classification_builtin`
  (`crates/slicer-runtime/src/slice_postprocess_prepass.rs`) applies
  `extra_solid_infills` through canonical `check_layer_id_pattern` (1-based
  `N`, `N#K`, comma-separated list; ASCII whitespace and surrounding quotes
  stripped; malformed tokens ignored) before the `ensure_all` skip. Unset /
  missing `ensure_vertical_shell_thickness` resolves to `ensure_all`; that mode
  runs the ported vertical-shell projection (with the resolved wall-band inset
  clipping the fill domain) and bypasses horizontal-shell scattering, while the
  other three modes run the existing horizontal Pass 2 shell scatter.
- **Half B carrier and grouping.** `SlicedRegion` gains three additive
  `#[serde(default)]` fields
  (`sparse_infill_height_mm: Option<f32>`,
  `combined_sparse_infill_areas: Vec<ExPolygon>`,
  `sparse_infill_void_areas: Vec<ExPolygon>`) and
  `CURRENT_SLICE_IR_SCHEMA_VERSION` moves `4.11.0` -> `4.12.0`. `slice-region-view`
  and `preparation-region` expose matching read-only accessors/fields with SDK,
  macro and wasm-host marshalling updated. `apply_infill_combination` implements
  canonical `PrintObject::combine_infill`: first-layer skip,
  `min(infill_combination_max_layer_height resolved against nozzle_diameter,
  nozzle_diameter)` cap (`"100%"` -> 0.4 mm), contiguous grouping, intersection
  with `area > spacing²` filter, clearance expansion (conservative `1.5 ×`
  solid-infill factor, `DEV-247`), thick intersection on the uppermost layer at
  summed height, and void masks on lower/remainder regions.
  `sync_perimeter_infill_areas_into_slice` clips both polygon carriers to the
  sparse bucket preserving five-way disjointness.
- **Sparse holders.** `rectilinear-infill`, `gyroid-infill` and
  `lightning-infill` emit combined sparse areas at `sparse_infill_height_mm`
  (flow scaled by `height / effective_layer_height`), skip void-masked areas,
  and keep uncombined remainders and wall roles at `effective_layer_height`.
  `wave-overhangs` was audited and pinned as unaffected by the combination
  metadata.

### Rule 8 live differential

- **Oracle binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, header
  `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; port `pnp_cli 0.1.0`.
- **Presets:** `target/orca-vendor` BBL X1 Carbon 0.4 nozzle + `0.20mm Standard
  @BBL X1C` + Bambu PLA Basic (`--arrange 0`).
- **Models:** generated by `target/rule8/pkt45/generate_models.py` into
  `target/rule8/pkt45/models/`: `wedge_slope45.3mf` (20 x 20 mm base, 45-degree
  top slope z 4 -> 8 mm), `box_5layers.3mf` (20 x 20 x 1.0 mm),
  `box_8layers.3mf` (20 x 20 x 1.6 mm).
- **Commands:** `python target/rule8/pkt45/run_rule8.py` (driver and parser) and
  `python target/rule8/pkt45/report_rule8.py` under `target/rule8/pkt45/`.
  Orca per case: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>"
  --load-filaments "<filament>" --arrange 0 --outputdir <case dir> <common>
  <case flags> <model>`. Port per case: `target/debug/pnp_cli.exe slice --model
  <model> --config <case config.json> --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events --output <case>/plate_1.gcode`.
  Common geometry: 0.2 mm layer height and initial layer, 0.42 mm line width
  for walls/sparse/top/internal-solid/bridge (Orca also got
  `--sparse-infill-line-width 0.42` because its process preset defaults to
  0.45), 2 wall loops, 1 top / 1 bottom shell layer (2 / 2 on the wedge), 15%
  rectilinear sparse infill, 0 skirt/brim/support/prime-tower/elefant-foot, no
  arc fitting.
- **Review artifacts:** the seven port G-code outputs are copied to
  `D:\slicerProject\review_artifacts\gcode\pkt45-*.gcode`
  (`pkt45-wedge-ensure-all.gcode`, `pkt45-wedge-ensure-none.gcode`,
  `pkt45-extra-solid-3.gcode`, `pkt45-extra-solid-2-2.gcode`,
  `pkt45-infill-combination-100.gcode`, `pkt45-infill-combination-0.2.gcode`,
  `pkt45-infill-combination-off.gcode`).

| Case | OrcaSlicer 2.5.1 measured | PnP port measured | Verdict |
|---|---|---|---|
| A1 wedge `ensure_vertical_shell_thickness=ensure_all` (`top/bottom=2`) | Internal solid z 0.4 = 904.33 mm; slope band z 4.2-7.4 = 17.9 mm/layer; z 7.6 = 57.81 mm (total 1266.44 mm). Sparse z 0.6-7.6 = 166.74 -> 93.0 mm. Internal bridge z 7.8 = 454.21 mm. 40 wall layers. | Internal solid z 0.4 = 808.16 mm; slope band z 4.2-7.6 = 25.26 mm/layer (total 1262.84 mm). Sparse z 0.6-7.6 = 132.92 -> 81.95 mm. Internal bridge z 7.8 = 427.98 mm. 40 wall layers. | Same slope-adjacent solid band z 4.2-7.6 and internal bridge layer z 7.8; total solid within 0.3% (per-layer split differs from pre-existing shell geometry) |
| A1 wedge `ensure_vertical_shell_thickness=none` | Internal solid z 0.4 = 904.33 mm, z 7.6 = 39.3 mm (total 943.63 mm); no z 4.2-7.4 slope band. Sparse and bridge same Z sets as `ensure_all`. | Internal solid z 0.4 = 808.16 mm only; no z 4.2-7.6 slope band. Sparse and bridge same Z sets as `ensure_all`. | `none` removes the `ensure_all` slope band in both; port matches its pre-packet baseline (no z 7.6 scatter; pre-existing horizontal-shell geometry) |
| A2 5-layer box `extra_solid_infills=3` | Layer z 0.6 full solid (labeled Internal Bridge) = 757.57 mm; z 0.4 sparse 149.12 + additional ensuring solid ring 71.93 mm; z 0.8 sparse 166.74 mm. | Layer z 0.6 full solid (labeled Internal Bridge) = 704.03 mm; z 0.4 sparse 132.92 mm; z 0.8 sparse 132.92 mm. | Same target layer z 0.6 converted 1-based layer 3; Orca's 71.93 mm z 0.4 `bridge_over_infill` additional-ensuring ring and sparse trim are absent in the port (pre-existing internal-bridge gap, outside packet) |
| A2 5-layer box `extra_solid_infills=2#2` | Internal solid z 0.4 / 0.6 / 0.8 = 904.33 mm each (total 2712.99 mm); no sparse infill. | Internal solid z 0.4 / 0.6 / 0.8 = 808.16 mm each (total 2424.48 mm); no sparse infill. | Identical 3 solid layer Z set; absolute length delta from pre-existing flow width geometry |
| B1 8-layer box `infill_combination=true`, `max_layer_height=100%` | Sparse only z 0.6 / 1.0 / 1.4 = 166.74 mm each, E 9.081 (E/len 0.05446 = 1.772 x normal 0.03073); walls all 8 layers; no internal solid / bridge. | Sparse only z 0.6 / 1.0 / 1.4 = 132.92 mm each, E 9.284 (E/len 0.06985 = 2.000 x normal 0.03492); walls all 8 layers; no internal solid / bridge. | Same grouped sparse Z layers (groups z 0.4+0.6, 0.8+1.0, 1.2+1.4; z 1.6 top uncombined) and unchanged wall layer heights; E ratio differs only by Orca's rounded-rectangle `Flow::mm3_per_mm` vs port rectangular flow model |
| B1 `infill_combination=true`, `max_layer_height=0.2` | Sparse z 0.4-1.4 = 166.74 mm each, E 5.124 (E/len 0.03073); walls all 8 layers. | Sparse z 0.4-1.4 = 132.92 mm each, E 4.642 (E/len 0.03492); walls all 8 layers. | Cap 0.2 suppresses grouping in both (same Z set as off) |
| B1 `infill_combination=false` | Sparse z 0.4-1.4 = 166.74 mm each, E 5.124; walls all 8 layers. | Sparse z 0.4-1.4 = 132.92 mm each, E 4.642; walls all 8 layers. | Matches off baseline in both |

Rule 8 observations (all outside this packet's key semantics):

1. **Absolute geometry lengths** differ on both sides of every case (port walls
   ~78.32 / 75.3 mm vs Orca ~78.28 / 74.92 mm; port sparse 132.92 mm vs Orca
   166.74 mm) from pre-existing perimeter/inset and sparse-line geometry
   differences; the feature role/layer/Z-set transitions match.
2. **Flow cross-section model:** port E scales sparse flow by the height ratio
   over a rectangular width x height area (2.000x for 0.2 -> 0.4 mm); Orca uses
   `Flow::mm3_per_mm`'s rounded-rectangle area `h (w - (1 - pi/4) h)`, giving
   1.772x at 0.42 mm width. The port consumes `sparse_infill_height_mm` as
   required; the cross-section formula is pre-existing.
3. **A2 `extra_solid_infills=3` additional-ensuring ring:** when layer 3 becomes
   solid over sparse layer 2, canonical `PrintObject::bridge_over_infill` adds a
   `stInternalSolid` ensuring ring on layer 2 (71.93 mm) and trims its sparse
   infill by the ring; the port prepass does not emit that ring (pre-existing
   internal-bridge classification gap, tracked in the DEV-153 bridge-parity
   area, not introduced here). No new issue file was allocated per packet
   constraints; record as a Rule 9 follow-up.
4. **Deviations recorded:** `DEV-247` covers the conservative `1.5x` clearance
   factor for all holders (pattern selection is holder-only per ADR-0076) and
   the single-nozzle cap until per-tool `nozzle_diameter` lands in packet 54.

### Verification gates

All commands below ran to exit 0 on the final tree (rebuilt from a clean
`target/` after a disk-guard reclaim; the guest build produced 91 guests). The
one source edit after the first clippy pass was a test-only `.into()` removal
in `modules/core-modules/lightning-infill/src/lib.rs`; affected tests, xtask
checks, clippy, guest rebuild and guest `--check` were re-run afterwards.

- `cargo xtask build-guests` — `built 91 guest(s)`; `cargo xtask build-guests --check` — exit 0 (fresh after final edit).
- `cargo xtask gen-config-docs --check` — exit 0 (`714 module keys, 202 host keys, 36 Orca deviation(s)`).
- `cargo xtask check-literals` — exit 0 (0 violations, watchlist 252 types).
- `cargo xtask check-test-quality` — exit 0 (0 findings, enforce mode).
- `cargo xtask check-fmt` — exit 0 (`97 package(s) clean`).
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0 (pre-existing wasm-target warnings in `slicer-wasm-host` only).
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo test -p slicer-config --lib host_runtime_keys` — 2 passed, 0 failed.
- `cargo test -p slicer-runtime --lib vertical_shell_mode_drives_solid_fill` — 1 passed.
- `cargo test -p slicer-runtime --lib extra_solid_pattern_inserts_solid_layers` — 1 passed.
- `cargo test -p slicer-ir` — 241 passed, 0 failed (28 test-result lines all ok).
- `cargo test -p slicer-runtime --lib infill_combination_groups_sparse_layers` — 1 passed.
- `cargo test -p rectilinear-infill --lib combined_height` — 1 passed.
- `cargo test -p gyroid-infill --lib combined_height` — 1 passed.
- `cargo test -p lightning-infill --lib combined_height` — 1 passed (re-run after lint fix).
- `cargo test -p slicer-runtime --test executor -- infill_combination_partition_invariant` — 1 passed.
- `cargo test -p slicer-runtime --lib unknown_shell_mode_rejects` — 1 passed.
- `cargo test -p slicer-runtime --lib combination_zero_density_is_noop` — 1 passed.
- `cargo test -p slicer-runtime --lib combination_and_shell_bypass_locked_paths` — 1 passed.
- `cargo test -p slicer-runtime --lib shell_classification` — 1 passed (non-zero via `shell_classification_extra_solid_runs_before_evst_all_skip`).
- `cargo test -p slicer-runtime --lib infill_combination` — 1 passed.
- `cargo test -p slicer-runtime --test executor -- infill_combination` — 1 passed (2 test-result lines, both ok).
- `cargo test -p rectilinear-infill -p gyroid-infill -p lightning-infill` — all targets passed, 0 failed.
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd` — 34 + 15 + 10 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit packet45` — 1 passed (host-keys doc lock).
- `cargo test -p wave-overhangs --test wave_overhangs_tdd combined_height_metadata` — 1 passed.
- `cargo test -p slicer-runtime --lib slice_postprocess_prepass` — 26 passed, 0 failed.
- `cargo test -p slicer-runtime --lib` — 178 passed, 0 failed.
- `cargo build --bin pnp_cli` — exit 0 (used for the Rule 8 rerun on the final rebuilt tree).
- `git diff --check` — clean.
