---
packet: orca-feature-gaps_43_conical-overhang-slice-prepass
status: implemented
legacy_id: 297-conical-overhang-slice-prepass (P71)
backlog_source: docs/specs/orca-feature-gap/issues/78-author-packet-p71-quality-overhangs-slice-prepass.md
reauthored_by: docs/specs/orca-feature-gap/issues/217-reauthor-shell-prepass-and-slice-compensation.md
---

# Conical overhang slice-transform module (`com.core.conical-overhang`)

## Goal

Ship the three P71 overhang keys as a core WASM module `modules/core-modules/conical-overhang/` (`com.core.conical-overhang`) targeting the shipped ADR-0077 `PrePass::SliceTransform` seam (`slicer:prepass-slice-postprocess@1.0.0`), matching canonical `PrintObject::apply_conical_overhang` (`PrintObjectSlice.cpp`): disabled by default, top-down slope propagation by negative offset `-tan(angle) * layer_height` with `== 90.0` early-return, and covered-hole preservation up to `make_overhang_printable_hole_size` mm².

Also land the shared additive per-region config accessor on `slicer:prepass-slice-postprocess@1.0.0`'s `slice-postprocess-view` (consumed by this module, `_49` `com.core.slice-compensation`, and `_50` `com.core.polyhole`) so whole-print slice mutators observe `ConfigScope::Object` / `resolve_scope_stack` overrides via `RegionMapIR::config_for` rather than a single global config.

## Why

1. **ADR-0077 placement (supersedes legacy host built-in design).** Legacy draft `297` proposed a host built-in prepass between `PrePass::Slice` and `PrePass::OverhangAnnotation`. [ADR-0077](../../adr/0077-prepass-slice-postprocess-seams-and-multi-mutator-ordering.md) and [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) replaced that path with `PrePass::SliceTransform`, running immediately after `PrePass::Slice` and before `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` (which now hosts `classify_unsupported_bridges_in_slices`), `PrePass::PaintSegmentation`, and `PrePass::SupportAnalysis`.
2. **Stale raw-config premise & missing per-region WIT view.** Legacy draft `297` read global `raw_config_source` and referenced the retired overlay terminology. Under `config-scope-resolution` (ADR-0067–0070), per-object settings resolve via `ConfigScope::Object` / `resolve_scope_stack` / `denied_scopes` and are stored per `RegionKey` in `RegionMapIR::config_for`. However, `crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`'s `slice-postprocess-view` currently exposes only `regions: func() -> list<slice-region>;` with a single module-level `config: config-view` argument in `slice-postprocess.run`. Adding an additive `region-config` accessor on `slice-postprocess-view` closes that gap once for all three `PrePass::SliceTransform` core modules.
3. **Canonical direction correction.** Legacy draft `297` described layer growth loosely as "contains the `tan(45°) * layer_h` offset". Reading canonical `PrintObject::apply_conical_overhang` (`PrintObjectSlice.cpp`) shows it **insets** `upper_poly` by `-scale_(tan(angle) * layer_thickness)` before unioning uncovered parts into the lower layer and subtracting them from other regions. Writing the arithmetic explicitly prevents inverting the slope.

## Scope

- In:
  - Pure ungated kernel `crates/slicer-core/src/algos/conical_overhang.rs` (exported from `crates/slicer-core/src/algos/mod.rs` with no feature gate so it compiles for `wasm32-unknown-unknown`), carrying the AGPLv3 OrcaSlicer porting header (`docs/ORCASLICER_ATTRIBUTION.md`).
  - Shared additive per-region config extension on `slicer:prepass-slice-postprocess@1.0.0` (`crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`), `SlicePostProcessView` (`crates/slicer-sdk/src/prepass_types.rs`), `dispatch.rs` (`crates/slicer-wasm-host/src/dispatch.rs`), `marshal/in_.rs` (`crates/slicer-wasm-host/src/marshal/in_.rs`), and native parity (`crates/slicer-sdk/src/native.rs`), projecting `RegionMapIR::config_for` filtered to the module's declared config keys.
  - New core WASM module `modules/core-modules/conical-overhang/` (`com.core.conical-overhang`, `stage = "PrePass::SliceTransform"`, `priority = 100` [< `COMMUNITY_PRIORITY_FLOOR = 1000` in `crates/slicer-schema/src/lib.rs`], empty `compatibility.after`/`before` — runs first in the core chain ahead of `com.core.slice-compensation` and `com.core.polyhole`).
  - Three module-manifest-declared keys in `modules/core-modules/conical-overhang/conical-overhang.toml`: `make_overhang_printable`, `make_overhang_printable_angle`, `make_overhang_printable_hole_size`.
  - Registration in workspace/guest discovery (`xtask` + `crates/slicer-runtime`) matching sibling core modules.
- Out:
  - Coupled XY + elephant-foot compensation (`_49`, `com.core.slice-compensation`) and polyhole conversion (`_50`, `com.core.polyhole`).
  - `ORCA_CONFIG_PADDING` edits (`crates/slicer-gcode/src/serialize.rs`): verified none of the three P71 keys has a padding twin.
  - `PrintObject::invalidate_state` and `Preset.cpp` blacklist entries (canonical GUI/cache plumbing, no port counterpart).
  - Range rejection on `make_overhang_printable_angle`: canonical `min = 0` / `max = 90` in `PrintConfigDef::init_fff_params` are GUI hints under ticket 113's rule, while `== 90.0` is live kernel behaviour. (File a follow-up ticket only if a downstream audit requires enforcing `min`/`max`.)

## Key Disposition Table

All three keys live in `modules/core-modules/conical-overhang/conical-overhang.toml` (`[config.schema]`), with no `default` conflict against host-declared keys (`HOST_RUNTIME_KEYS` / `ResolvedConfig::typed_field_keys()`). None has an `ORCA_CONFIG_PADDING` twin in `crates/slicer-gcode/src/serialize.rs`.

| Key | Type | Canonical default | Scope | Decision point | Padding twin | Disposition |
|---|---|---|---|---|---|---|
| `make_overhang_printable` | `bool` | `false` | `ConfigScope::Object` (`PrintObjectConfig`, per-region read via `region-config`) | Layer & per-region enable gate in `apply_conical_overhang` | none | wired |
| `make_overhang_printable_angle` | `float` | `55.0` | `ConfigScope::Object` (`PrintObjectConfig`, per-region read via `region-config`) | `== 90.0` early-return & `tan(angle * π / 180) * layer_height` inset | none | wired |
| `make_overhang_printable_hole_size` | `float` | `0.0` | `ConfigScope::Object` (`PrintObjectConfig`, per-region read via `region-config`) | Covered-hole area guard (`abs(hole.area()) < max_hole_area`) before upper-layer inset | none | wired |

**Declaration-only keys: 0.** Rule 4 does not fire: these three scalar parameters configure one geometric algorithm, not cross-module algorithm selection (`docs/specs/orca-feature-gap/map.md` Authoring Rule 4 Q8 trigger test).

## Depends on

- [`orca-feature-gaps_60_prepass-slice-postprocess-seams`](../orca-feature-gaps_60_prepass-slice-postprocess-seams/packet.spec.md) (`status: implemented`): provides `PrePass::SliceTransform`, `slicer:prepass-slice-postprocess@1.0.0`, `apply_slice_mutator_output` (`crates/slicer-runtime/src/slice_postprocess_commit.rs`), soft ordering (`compatibility.after`/`before`, `module.priority`), and relocated `classify_unsupported_bridges_in_slices` (`crates/slicer-core/src/algos/prepass_slice.rs`).

## Design notes

### D1. Per-region config view on `slicer:prepass-slice-postprocess@1.0.0`

`PrepassStageInput` (`crates/slicer-runtime/src/prepass.rs`) already carries `region_map: Option<Arc<RegionMapIR>>`, and `RegionMapIR::config_for(&RegionKey)` (`crates/slicer-ir/src/slice_ir.rs`) resolves `ConfigScope::Object` / `resolve_scope_stack` overrides (respecting `denied_scopes`) per region. Add one additive method to `slice-postprocess-view` in `crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit`:

```wit
resource slice-postprocess-view {
    regions: func() -> list<slice-region>;
    region-config: func(key: region-key) -> option<config-view>;
}
```

- Host dispatch (`crates/slicer-wasm-host/src/dispatch.rs`, arm `"PrePass::SliceTransform" | "PrePass::SlicePostProcess"`) builds a per-`RegionKey` `config_view` map from `region_map.config_for(&key)`, filtered to the invoking module's declared config keys (reusing the same projection filter as Tier-2 `slice-region-view.config`), and pushes handles on demand.
- Native parity: `SlicePostProcessView` (`crates/slicer-sdk/src/prepass_types.rs`) gains `region_config(&self, key: &RegionKey) -> Option<&ConfigView>` backed by a `BTreeMap<RegionKey, ConfigView>` (default empty so existing unit tests stay source-compatible via `..`).
- `crates/slicer-runtime/tests/contract/wit_drift_detection_tdd.rs` is inspected and updated if it pins methods of `slice-postprocess-view`.
- Note for `_49` (`com.core.slice-compensation`) and `_50` (`com.core.polyhole`): both reuse this exact accessor without another WIT change.

### D2. Canonical algorithm and coordinate arithmetic

Oracle: `PrintObject::apply_conical_overhang` (`OrcaSlicerDocumented/src/libslic3r/PrintObjectSlice.cpp`).

- **Coordinate system (`docs/08_coordinate_system.md`).** `1 unit = 100 nm` (`slicer_ir::UNITS_PER_MM = 10_000.0`), not OrcaSlicer's `1 nm`. Use `mm_to_units()` / `UNITS_PER_MM` for all linear thresholds and `UNITS_PER_MM * UNITS_PER_MM` for `hole.area()` vs `make_overhang_printable_hole_size` mm². Never use bare `10_000.0`.
- **Early returns.**
  - Empty layer stack → emit zero `set_polygons` updates.
  - `make_overhang_printable_angle == 90.0` → emit zero updates (canonical checks exact `== 90.0`).
  - On each layer `i` iterating top-down (`num_layers - 2` down to `0`): skip if upper layer `i + 1` is empty, or if every region on layer `i` is empty or has `make_overhang_printable == false`.
- **Upper-layer inset.**
  - `angle_radians = conical_overhang_angle * PI / 180.0`
  - `max_dist_mm = tan(angle_radians) * layer_height_mm`
  - `scaled_max_dist = -max_dist_mm` (passed to `slicer_core::polygon_ops::offset` — **negative** inset on the merged upper layer!).
  - Note: canonical reads `m_config.layer_height.value` (object layer height); when adaptive/variable heights differ, record whether `layer_height` comes from the object's config key or the slice's `effective_layer_height` in Step 0 and verify against the Rule 8 differential.
- **Covered-hole preservation.**
  - When `max_hole_area_mm2 > 0.0`, merge current layer (`current_poly = union_ex(...)`) and upper layer (`upper_poly = union_ex(...)`).
  - For each hole in `current_poly` whose `abs(area_mm2) < max_hole_area_mm2`: intersect with `upper_poly`; if non-empty and `xor(intersection, hole_poly)` is empty (hole fully covered by the upper layer), subtract `hole_poly` from `upper_poly` before insetting.
- **Per-region attribution & non-overlap.**
  - Offset `upper_poly` by `-max_dist_mm`.
  - For each region `r` where the matching upper region has `make_overhang_printable == true`:
    - `p = union_ex(intersection_ex(upper_region, upper_poly))`
    - Drop any island in `p` already fully covered by `current_poly` (`difference_ex(ex, current_poly)` empty).
    - Union `p` into current region `r` (`union_ex`), and subtract `p` from every other region on layer `i` (`difference_ex`), emitting `set_polygons` only for regions whose polygons actually changed.
- **Commit side effects (inherited from packet 60).** `apply_slice_mutator_output` (`crates/slicer-runtime/src/slice_postprocess_commit.rs`) sets `region.infill_areas = region.polygons` for every updated region. `PrePass::OverhangAnnotation`, `PrePass::ShellClassification` (including relocated `classify_unsupported_bridges_in_slices`), and `PrePass::SupportAnalysis` run afterwards and see the conical geometry automatically.

### D3. Ordering and defaults

- Manifest: `modules/core-modules/conical-overhang/conical-overhang.toml` with `[stage] id = "PrePass::SliceTransform"`, `[module] priority = 100` (core `< COMMUNITY_PRIORITY_FLOOR`), `[claims] holds = []`, `requires = []`, `[ir-access] reads = ["SliceIR"]`, `writes = ["SliceIR"]`, `[compatibility] after = []`, `before = []`.
- `com.core.slice-compensation` (`_49`) declares `after = ["com.core.conical-overhang"]`, and `com.core.polyhole` (`_50`) declares `after = ["com.core.slice-compensation"]`. Neither is hard-required (`compatibility.requires` stays empty), so unloading any sibling never fails scheduling.
- Default config (`make_overhang_printable = false`) emits zero `set_polygons` updates, so default slices stay byte-identical.

### D4. Canonical divergences / deferrals (Rule 9)

- Canonical `PrintObject::invalidate_state` and `Preset.cpp` blacklist entries are GUI/cache plumbing with no port equivalent (out of scope, no key dropped).
- `make_overhang_printable_angle` range `[0, 90]` in `PrintConfigDef::init_fff_params` is documented as a GUI hint (ticket 113 precedent); no manifest `min`/`max` rejection is added unless a separate validation ticket supersedes it.
- Canonical's per-layer loop reads `m_config.layer_height.value` while multi-layer-height prints carry per-layer `effective_layer_height`; Step 0 checks the Rule 8 differential against `orca-slicer.exe` and files a ticket if a discrepancy arises.

## OrcaSlicer references

Oracle: `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite by file + function, never line numbers).

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: defaults and types (`make_overhang_printable` `coBool` `false`; `make_overhang_printable_angle` `coFloat` `55.`; `make_overhang_printable_hole_size` `coFloat` `0.`).
- `src/libslic3r/PrintConfig.hpp` `PrintObjectConfig`: confirms all three keys are per-object (`ConfigScope::Object`).
- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::apply_conical_overhang`: full algorithm (top-down loop, `== 90.0` early-return, `-tan(angle) * layer_height` inset, covered-hole `xor_ex` check, region attribution and non-overlap difference).
- `src/libslic3r/PrintObjectSlice.cpp` `PrintObject::slice_volumes`: confirms `apply_conical_overhang` runs before coupled XY + EFC compensation.

## Acceptance criteria

Every test complies with `docs/22_test_quality.md`: independent hand-derived oracles, non-empty population assertions before loops, negative controls, zero source-grep-only ACs, and non-zero pass-count verification guards.

- **AC-1** `conical-overhang.toml` declares `PrePass::SliceTransform`, `priority = 100`, empty `holds`/`requires`, `reads`/`writes = ["SliceIR"]`, and all three keys with canonical defaults (`false`, `55.0`, `0.0`) validated through `assemble_registry` → `resolve_scope_stack` (`crates/slicer-config`), emitting no `ModuleDefaultForHostKey` warning. | `cargo test -p conical-overhang --test slicer_module_binding_tdd 2>&1 | tee target/test-output.log`
- **AC-2** Disabled default (`make_overhang_printable = false`) emits zero `set_polygons` calls across cube, 45° overhang step, and holed-plate fixtures, leaving committed `SliceIR` equal to the pre-module baseline. | `cargo test -p slicer-core --test algo_conical_overhang_tdd disabled_is_identity 2>&1 | tee target/test-output.log`
- **AC-3** Non-default angle `45.0` with `layer_height = 0.2` mm on a two-layer overhang step (layer 0: `[0, 10] × [0, 10]` mm, layer 1: `[0, 14] × [0, 10]` mm) insets layer 1 by `tan(45°) * 0.2 = 0.2` mm to `[0.2, 13.8] × [0.2, 9.8]` mm and unions the uncovered strip into layer 0, yielding layer 0 X-max `= 13.8` mm (within 1 internal unit, hand-derived). | `cargo test -p slicer-core --test algo_conical_overhang_tdd angle_45_insets_upper_and_grows_lower 2>&1 | tee target/test-output.log`
- **AC-4** `make_overhang_printable = true` with `make_overhang_printable_angle = 90.0` produces zero updates (canonical exact `== 90.0` early-return). | `cargo test -p slicer-core --test algo_conical_overhang_tdd angle_90_is_noop 2>&1 | tee target/test-output.log`
- **AC-5** Covered-hole preservation: on a two-layer plate where layer 0 has a circular/square hole of area `A` fully covered by layer 1, `make_overhang_printable_hole_size = 0.0` closes the hole while `make_overhang_printable_hole_size > A` cuts the hole out of `upper_poly` before insetting so layer 0 retains the hole (area preserved within tolerance). | `cargo test -p slicer-core --test algo_conical_overhang_tdd hole_size_preserves_covered_hole 2>&1 | tee target/test-output.log`
- **AC-6** Multi-region non-overlap: two regions on layer 0 receive attributed growth from their corresponding enabled upper regions, and the grown strip is subtracted from the sibling region so sibling regions remain disjoint (zero intersection area). | `cargo test -p slicer-core --test algo_conical_overhang_tdd multi_region_growth_stays_disjoint 2>&1 | tee target/test-output.log`
- **AC-7** Per-object isolation through `slice-postprocess-view.region-config` (`ConfigScope::Object` via `resolve_scope_stack`): a two-object print where object A has `make_overhang_printable = true` and object B has `false` mutates only object A's lower layers and leaves object B byte-identical; both WASM and native dispatch match. | `cargo test -p slicer-runtime --test executor -- conical_overhang_per_object_isolation 2>&1 | tee target/test-output.log`
- **AC-8** Downstream visibility (ADR-0077 / S13): with `com.core.conical-overhang` loaded and `make_overhang_printable = true`, `PrePass::ShellClassification`'s relocated `classify_unsupported_bridges_in_slices` and `PrePass::OverhangAnnotation` observe the mutated layer-0 geometry and report strictly smaller unsupported area than with `make_overhang_printable = false`. | `cargo test -p slicer-runtime --test executor -- conical_overhang_feeds_downstream_prepasses 2>&1 | tee target/test-output.log`
- **AC-9** Guest build and WIT freshness: `cargo xtask build-guests --check` exits `0` and `modules/core-modules/conical-overhang/conical-overhang.wasm` is discovered and fresh.
- **AC-N1** Negative control — upper-layer overhang already fully covered by layer 0 produces zero updates and zero unnecessary `set_polygons` calls. | `cargo test -p slicer-core --test algo_conical_overhang_tdd covered_upper_layer_emits_no_update 2>&1 | tee target/test-output.log`
- **AC-N2** Negative control — wrong key type (`make_overhang_printable = "yes"` or `make_overhang_printable_angle = "steep"`) is rejected by `resolve_scope_stack` / `validate_extension` (`crates/slicer-config`). | `cargo test -p conical-overhang --test slicer_module_binding_tdd invalid_key_types_rejected 2>&1 | tee target/test-output.log`
- **AC-N3** Negative control — `region-config` queried with an unknown `RegionKey` returns `None` rather than falling back to another object's config. | `cargo test -p slicer-wasm-host --test contract -- slice_postprocess_region_config_unknown_key 2>&1 | tee target/test-output.log`

## Verification

Run every `cargo test` with `mkdir -p target && <cmd>` and verify non-zero passes (`rg 'test result: ok\. [1-9]' target/test-output.log`).

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-fmt`
- `cargo xtask check-literals`
- `cargo xtask check-test-quality`
- `cargo xtask build-guests --check` (exit code `0`)
- `cargo test -p slicer-core --test algo_conical_overhang_tdd 2>&1 | tee target/test-output.log` (bare `-p slicer-core`, proving the kernel is ungated)
- `cargo test -p conical-overhang 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-wasm-host --test contract -- slice_postprocess 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test executor -- conical_overhang 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd 2>&1 | tee target/test-output.log`
- Closure gate (only after narrow commands pass): `cargo xtask test --summary --workspace`

## Docs impact

- `docs/03_wit_and_manifest.md`: document `slice-postprocess-view.region-config` on `slicer:prepass-slice-postprocess@1.0.0`.
- `docs/15_config_keys_reference.md`: regenerate via `cargo xtask gen-config-docs` (and verify `cargo xtask gen-config-docs --check`).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` & `05-asset-packet-list.md`: update P71 owner to `com.core.conical-overhang` (`PrePass::SliceTransform`).

## Open questions

None blocking authoring. At `/swarm` closure, run the Rule 8 live differential against `orca-slicer.exe` (see `implementation-plan.md`).

## Implementation closure record (2026-12-28)

### Files changed

- Shared per-region config accessor (D1):
  - `crates/slicer-schema/wit/deps/prepass-slice-postprocess/prepass-slice-postprocess.wit` — added `use slicer:config/config-types.{config-view};` and `region-config: func(key: region-key) -> option<config-view>;` on `slice-postprocess-view`.
  - `crates/slicer-ir/src/slice_ir.rs` — derived `PartialOrd, Ord` on `RegionKey` (BTreeMap key for the native/SDK map).
  - `crates/slicer-sdk/src/prepass_types.rs` — `SlicePostProcessView::region_configs: BTreeMap<RegionKey, ConfigView>` (serde-default empty) and `region_config(&RegionKey) -> Option<&ConfigView>`.
  - `crates/slicer-macros/src/lib.rs` — slice-postprocess guest glue populates `sdk_regions.region_configs` by calling `regions.region_config(&wit_key)` for every projected region.
  - `crates/slicer-wasm-host/src/marshal/in_.rs` — `project_slice_postprocess_region_configs` resolves `RegionMapIR::config_for` at each source region's map-space address via `project_declared_config_view(declared_keys)`; `project_slice_postprocess_view` takes the region map + declared keys.
  - `crates/slicer-wasm-host/src/dispatch.rs` — `PrePass::SliceTransform` / `PrePass::SlicePostProcess` arm passes `region_map` and `config_view.declared_keys()` to the projection.
  - `crates/slicer-wasm-host/src/marshal/native.rs` — native prepass request builds the identical per-region config map.
  - `crates/slicer-wasm-host/src/host.rs` — `SlicePostprocessViewData.region_configs`; `HostSlicePostprocessView::region_config` returns `Some(config-view)` for a known key and `None` for unknown/malformed keys (never another region's config).
- Ungated kernel (D2): `crates/slicer-core/src/algos/conical_overhang.rs` (AGPLv3 porting header; `apply_conical_overhang`, `ConicalOverhangLayer/Region/Params/Update`), exported ungated from `crates/slicer-core/src/algos/mod.rs`; `crates/slicer-core/tests/algo_conical_overhang_tdd.rs`.
- Core WASM module (D3): `modules/core-modules/conical-overhang/{Cargo.toml,conical-overhang.toml,src/lib.rs,wit-guest/Cargo.toml,wit-guest/src/lib.rs,wit-guest/Cargo.lock,tests/slicer_module_binding_tdd.rs}` — `com.core.conical-overhang`, stage `PrePass::SliceTransform`, `priority = 100`, empty `holds`/`requires`/`after`/`before`, `reads`/`writes = ["SliceIR"]`, three canonical keys (`false`, `55.0`, `0.0`, object scope with narrower scopes denied).
- Registration: workspace `Cargo.toml`; `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}` (35th integrated module; `integrated-all` and roster-count test updated); `crates/slicer-runtime/Cargo.toml` (feature + dev-dependency); `crates/pnp-cli/Cargo.toml` (`integrated-conical-overhang`).
- Tests (Step 4): `crates/slicer-runtime/tests/executor/conical_overhang_tdd.rs` (+ `mod` in `executor/main.rs`), `crates/slicer-wasm-host/tests/contract/slice_postprocess_region_config_tdd.rs` (+ `mod` in `contract/main.rs`); `crates/pnp-cli/tests/frontend_contract_tdd.rs` catalog count updated 34 → 35 for the new integrated module.
- Docs: `docs/03_wit_and_manifest.md` (region-config contract), `docs/15_config_keys_reference.md` (regenerated by `cargo xtask gen-config-docs`), `docs/specs/orca-feature-gap/issues/{04-asset-tier-assignment,05-asset-packet-list}.md` (P71 owner updated to `com.core.conical-overhang` / `PrePass::SliceTransform`).

### Verification gates

| Gate | Result |
|---|---|
| `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` | pass (exit 0; `modules/core-modules/conical-overhang/conical-overhang.wasm` discovered and fresh) |
| `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` | pass (exit 0; 594 module keys, 154 host keys, 33 deviations) |
| `cargo build --workspace` | pass (exit 0) |
| `cargo check --workspace --all-targets` | pass (exit 0) |
| `cargo check --target wasm32-unknown-unknown -p pnp-wasm` | pass (exit 0) |
| `cargo clippy --workspace --all-targets -- -D warnings` | pass (exit 0) |
| `cargo xtask check-literals` | pass (0 violations) |
| `cargo xtask check-test-quality` | pass (0 findings) |
| `cargo xtask check-fmt` | pass (85 packages clean) |
| `cargo test -p slicer-core --test algo_conical_overhang_tdd` | pass (6 passed) |
| `cargo test -p conical-overhang` | pass (4 passed; 0-test binaries also ok) |
| `cargo test -p slicer-wasm-host --test contract -- slice_postprocess` | pass (1 passed) |
| `cargo test -p slicer-runtime --test executor -- conical_overhang` | pass (2 passed) |
| `cargo test -p slicer-runtime --test contract -- native_dispatch_parity_seam_tdd` | pass (14 passed) |
| `cargo xtask test --summary --workspace` | **FAIL (exit 1)** on pre-existing baseline failure — see note below; 109 test binaries green, 1 failing binary (`pnp-cli --test config_scope_ingestion_visual_debug_tdd`: `cube_4color_typed_ingestion_renders_manifest`, `config resolution failed: base key travel_acceleration required by initial_layer_travel_acceleration must be positive and finite, got 0`). Follow-up `cargo test -p pnp-cli --no-fail-fast` shows no packet-43 test failures; besides that same failure, 8 further pre-existing tests across `m73_progress_tdd` (2) and `support_preview_tdd` (5) fail with the identical `travel_acceleration = 0` base-key error (plus `frontend_contract_tdd`'s module-catalog count, fixed 34 → 35 and re-run green). Root cause: packet 35 (merged at base `9d88029c5`) forwards `HostKeyMeta::base_key` into the registry (`crates/slicer-config/src/lib.rs::declaration_from_host_parts`) and `resources/cube_4color.3mf` / `resources/bridge_support_enforcers.3mf` carry `travel_acceleration = 0`, so the registry default `initial_layer_travel_acceleration = 100%` fails `expand_automatic_values`; packet 43 does not touch config resolution, `resolved_config.rs`, or those fixtures. |

### Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`, built from this branch), modules loaded from `modules/core-modules` with the in-tree rebuilt `conical-overhang.wasm`; `--no-default-module-paths --no-progress-events`.
- **Oracle:** installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, artifact header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; `OrcaSlicerDocumented` HEAD `3e1daccd7c567a0a3d2b5721841d30845f21307e`; presets from `target/orca-vendor` (`BBL` machine `Bambu Lab X1 Carbon 0.4 nozzle.json`, process `0.20mm Standard @BBL X1C.json`, filament `Bambu PLA Basic @BBL X1C.json`).
- **Models (transient synthetic STLs/3MF under `target/scratch/orca-diff-43/`, not committed):**
  - `overhang_step.stl`: lower box x∈[100,110], y∈[100,110], z∈[0,0.2]; upper box x∈[100,114], y∈[100,110], z∈[0.2,0.4] (4 mm step on +X).
  - `covered_hole.stl`: 20×20 mm plate z∈[0,0.2] with a covered 2×2 mm central hole ([109,111]²) under a solid cap z∈[0.2,0.4].
  - `two_object.3mf`: two overhang-step objects (A at x∈[40,54], B at x∈[100,114]); `Metadata/model_settings.config` enables `make_overhang_printable=1`, angle 45, hole size 0 on object A only and `0` on object B.
- **Exact CLI shapes:**
  - Orca: `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 --outputdir <dir> --layer-height 0.2 --initial-layer-print-height 0.2 --line-width 0.42 --initial-layer-line-width 0.42 --outer-wall-line-width 0.42 --inner-wall-line-width 0.42 --wall-loops 2 --top-shell-layers 2 --bottom-shell-layers 2 --skirt-loops 0 --brim-width 0 --enable-support=0 --enable-prime-tower=0 [case overrides: --make-overhang-printable=1 --make-overhang-printable-angle=45 --make-overhang-printable-hole-size=0|10] <model>`
  - Port: `pnp_cli.exe slice --model <model> --config <per-case cfg.json> --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <out.gcode>`; base config mirrors the Orca overrides (`layer_height=0.2`, `initial_layer_print_height=0.2`, line widths 0.42, `wall_loops=2`, top/bottom shells 2, `skirt_loops=0`, `brim_width=0`, support/prime tower off) plus the case's snake_case keys (`make_overhang_printable`, `make_overhang_printable_angle`, `make_overhang_printable_hole_size`; two-object case uses `object_config:<uuid>:<key>` for object A only).
- **Metric extraction:** stateful G1/G0 positive-E extrusion parsing per layer: Orca layers split on `; layer num/total_layer_count: N/M`; port on `;LAYER_CHANGE`. Metrics are layer-0/layer-1 X-span of extrusion moves, the layer-0 extrusion segment length crossing the central 0.8 mm-half-width box (covered-hole centre), and two-cluster X-spans for the two-object model. Raw matrix: `target/scratch/orca-diff-43/results.json`; runner `target/scratch/orca-diff-43/run_diff43.py`.

| Case | Override / model | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| C1 default | overhang step, `make_overhang_printable=0` (default) | L0 X-span 9.28 mm, L1 13.58 mm | L0 X-span 9.58 mm, L1 13.58 mm | Match on unchanged footprint/feature delta 0; port default G-code is byte-identical (21,772 bytes) to a run with `com.core.conical-overhang` removed from the module directory; the constant 0.30 mm L0 span offset is a pre-existing first-layer wall-offset difference (L1 spans match exactly) |
| C2 angle 45, hole 0 | overhang step, enabled, angle 45°, layer_height 0.2 | L0 X-span 13.08 mm (+3.80), L1 13.58 mm | L0 X-span 13.38 mm (+3.80), L1 13.58 mm | Match: growth = 4.00 − tan(45°)×0.20 = 3.80 mm on both engines (within 1 internal unit on the hand-derived kernel oracle 13.8 mm boundary → 13.38 mm toolpath centre span) |
| C3 angle 90 | overhang step, enabled, angle 90° | L0 9.28 mm, L1 13.58 mm (identical to C1) | L0 9.58 mm, L1 13.58 mm (identical to C1) | Match: exact `== 90.0` no-op on both engines |
| C4 hole size 0 | covered 2×2 mm hole, enabled, angle 45°, hole_size 0 | L0 centre-crossing extrusion length 6.746 mm (hole closed) | L0 centre-crossing extrusion length 5.947 mm (hole closed) | Match on state: hole fills on both; absolute infill crossing length differs from pre-existing sparse-infill pattern differences, not the transform |
| C5 hole size 10 | covered 2×2 mm hole, enabled, angle 45°, hole_size 10 (> 4 mm²) | L0 centre-crossing extrusion length 0.000 mm (hole preserved) | L0 centre-crossing extrusion length 0.000 mm (hole preserved) | Match: covered hole cut out of upper layer before inset and preserved on both engines |
| C6 two-object | object A enabled (angle 45, hole 0), object B disabled | L0 cluster A span 13.08 mm (+3.80 vs C1), cluster B span 9.28 mm (unchanged) | L0 cluster A span 13.38 mm (+3.80 vs C1), cluster B span 9.58 mm (unchanged) | Match: per-object override mutates only object A on both engines; object B footprint unchanged |

- **Layer-height source (D2/D4 check):** the module reads the slice's `LayerPlanView.effective_layer_height` (top-most layer of the object's stack) because `layer_height` is not among the three manifest-declared keys; on the uniform 0.2 mm Rule 8 presets this equals canonical `m_config.layer_height.value` and the 3.80 mm growth matches exactly. Variable-layer-height behaviour remains a Rule 9 candidate (recorded below, no ticket filed by this sub-agent).

### Visual verification artifacts

Rendered via `pnp_cli visual-debug` (tap `PrePass::SliceTransform`, schema 1.1.0 `filled_areas` and schema 1.2.0 `silhouette` front view, layers 0–1, resolution_scale 1) into `D:\slicerProject\review_artifacts\packets\pkt43-conical-overhang\`:

- `step-baseline-areas/images/PrePass__SliceTransform_filled_areas_l0.png` / `step-enabled-areas/images/PrePass__SliceTransform_filled_areas_l0.png` (L0 grows on +X; L1 PNGs identical)
- `step-baseline-silhouette/images/PrePass__SliceTransform_silhouette_front.png` / `step-enabled-silhouette/images/PrePass__SliceTransform_silhouette_front.png`
- `hole-baseline-areas/images/PrePass__SliceTransform_filled_areas_l0.png` / `hole-enabled-areas/images/PrePass__SliceTransform_filled_areas_l0.png` (enabled closes the central hole)
- `hole-baseline-silhouette/images/PrePass__SliceTransform_silhouette_front.png` / `hole-enabled-silhouette/images/PrePass__SliceTransform_silhouette_front.png`

### Rule 9 deferral candidates (returned to coordinator; no new ticket files allocated)

1. Variable-layer-height / adaptive-height `layer_height`: port reads `LayerPlanView.effective_layer_height` (top-most layer) while canonical `PrintObject::apply_conical_overhang` reads the object config `layer_height`; uniform presets match in Rule 8 C2/C6.
2. Canonical `diff_ex(..., ApplySafetyOffset::Yes)` when subtracting the grown strip from sibling regions is ported as plain `difference_ex` (no safety offset); no Rule 8 divergence observed (safety offset is 10 canonical nm = 0.1 workspace unit).
3. Canonical `PrintObject::invalidate_state` and `Preset.cpp` blacklist entries remain GUI/cache plumbing with no port counterpart (already out of scope in the packet).
