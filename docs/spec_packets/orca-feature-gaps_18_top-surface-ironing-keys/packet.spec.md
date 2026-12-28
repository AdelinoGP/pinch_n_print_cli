---
status: implemented
packet: orca-feature-gaps_18_top-surface-ironing-keys
legacy_id: 266-top-surface-ironing-keys (P14)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/21-author-packet-p14-quality-ironing-top-surface-ironing.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
---

# Packet Contract: orca-feature-gaps_18_top-surface-ironing-keys

## Goal

Replace top-surface-ironing's legacy `ironing_enabled` gate with the canonical `ironing_type` mode and wire the canonical `ironing_angle`, `ironing_angle_fixed`, and `ironing_inset` controls through the existing top-surface emission path, with invariant coverage for every mode and geometry control.

## Scope Boundaries

This packet changes the top-surface-ironing manifest and module, top-owned tests and configuration fixtures, scheduler bounds coverage, and the generated config reference. It does **not** touch `ORCA_CONFIG_PADDING` or any CONFIG_BLOCK twin: under the map's Authoring rule 2 the padding table is not evidence and is never a deliverable, so no AC, step, or file in this packet reads or edits it. It preserves the existing support-surface-ironing `ironing_enabled` gate because canonical support ironing consumes `support_ironing`; that independent support migration belongs to [22 - Author packet P15 - Support / Support ironing - support-surface-ironing](../specs/orca-feature-gap/issues/22-author-packet-p15-support-support-ironing-support-surface-ironing.md), not this packet. No IR, WIT, or host `ResolvedConfig` field is required.

## Prerequisites and Blockers

- Depends on [06 - Settle packet numbering and how this queue interleaves with live work](../specs/orca-feature-gap/issues/06-queue-numbering-and-sequencing.md), [05 - Decide packet granularity and grouping](../specs/orca-feature-gap/issues/05-packet-granularity.md), [07 - Document the Orca to Pinch alias map and retire the hand-maintained column](../specs/orca-feature-gap/issues/07-alias-map-and-column-retirement.md), and [106 - Rename ironing keys to Orca names](../specs/orca-feature-gap/issues/106-rename-ironing-keys.md); all are resolved map decisions.
- Unblocks [21 - Author packet P14 - Quality / Ironing - top-surface-ironing](../specs/orca-feature-gap/issues/21-author-packet-p14-quality-ironing-top-surface-ironing.md) for packet authoring completion and supplies the boundary P15 must preserve.
- Activation blockers: none for the draft packet; activation remains a separate explicit `/swarm` decision.

## Acceptance Criteria

- **AC-1. Given** `modules/core-modules/top-surface-ironing/top-surface-ironing.toml`, **when** its `[config.schema]` is parsed, **then** it contains `ironing_type` as an enum with values `['no ironing', 'top', 'topmost', 'solid']` and default `'no ironing'`, `ironing_angle` as a float with default `0.0`, min `0.0`, max `359.0`, `ironing_angle_fixed` as a bool with default `false`, and `ironing_inset` as a float with default `0.0`, min `0.0`, max `100.0`; each has a `display` and `group = 'TopSurface'`; the manifest additionally declares `infill_direction` (float, default `45.0`, min `0.0`, max `360.0`, `group = 'Infill'`) byte-identical to the table `modules/core-modules/rectilinear-infill/rectilinear-infill.toml` already carries, because AC-3's base angle reads it and `ConfigView::from_declared` hides undeclared keys — it is a supporting input, not a fifth P14 key; and the top manifest no longer declares `ironing_enabled`. | `cargo test -p top-surface-ironing --test top_surface_ironing_config_schema_tdd 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-2. Given** `SliceRegionView` fixtures with top, bottom, and internal solid fills, **when** `TopSurfaceIroning::run_infill` receives each `ironing_type`, **then** `no ironing` emits no paths, `topmost` emits only a region with `top_shell_index() == Some(0)`, `top` also emits deeper top-shell regions, and `solid` emits the available top/bottom/internal solid fills while excluding bridge-only regions; every emitted path has `ExtrusionRole::Ironing`. | `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd ironing_type 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-3. Given** a square top fill and `infill_direction = 30.0`, **when** `ironing_angle_fixed = false` and `ironing_angle = 15.0`, **then** the emitted scan segments run at 45 degrees — the canonical base-plus-offset rule, with the base read from the same `infill_direction` key `rectilinear-infill` and `gyroid-infill` already read as their fill base angle; **when** `ironing_angle_fixed = true` and `ironing_angle = 90.0`, the segments run vertically regardless of `infill_direction`, and changing `infill_direction` to 30.0 or 0.0 does not move them. The two configurations produce different segment directions for the same polygon. | `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd ironing_angle 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-3b. Given** a square top fill, **when** `ironing_inset = 1.0`, **then** every emitted point lies inside the one-millimetre inward offset of the source polygon and at least one point of the un-inset run lies outside it (so the assertion cannot pass on an unchanged geometry); **when** `ironing_inset = 0.0`, the module uses its half-`IRONING_LINE_WIDTH` effective inset, matching canonical `Layer::make_ironing`'s zero-maps-to-half-nozzle rule. | `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd ironing_inset 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-4. Given** the real top-surface-ironing manifest is loaded into `ConfigBoundsIndex`, **when** global configuration resolves, **then** `ironing_type = 'sideways'`, `ironing_angle = -1.0`, and `ironing_inset = -1.0` are rejected with the existing `slicer_ir::resolved_config::ConfigResolutionError` variants `TypeMismatch` (enum) and `OutOfRange` (numeric) — the enum is defined in `crates/slicer-ir/src/resolved_config.rs`, not in the scheduler crate that raises it, while `ironing_type = 'topmost'`, `ironing_angle = 359.0`, and `ironing_inset = 100.0` resolve successfully. | `cargo test -p slicer-scheduler --test scheduler_integration config_bounds_enforcement_tdd 2>&1 | tee target/test-output.log | grep -E '^test result'`
- **AC-5. Given** the manifests are final, **when** `cargo xtask gen-config-docs` regenerates `docs/15_config_keys_reference.md`, **then** the generated module table contains the four top-surface-ironing keys under the top owner, omits the removed top-owner `ironing_enabled` row, and the existing support-surface-ironing `ironing_enabled` row remains present; the generated deviation section gains no P14 row. | `cargo xtask gen-config-docs --check && rg -q 'ironing_type' docs/15_config_keys_reference.md && rg -q 'ironing_angle_fixed' docs/15_config_keys_reference.md && rg -q 'support-surface-ironing.*ironing_enabled|ironing_enabled.*support-surface-ironing' docs/15_config_keys_reference.md`

## Negative Test Cases

- **AC-N1. Given** a direct top-surface module config containing legacy `ironing_enabled = true` but no `ironing_type`, **when** `TopSurfaceIroning::from_config` and `run_infill` are invoked, **then** the top module defaults to canonical `no ironing` and emits no ironing path; the support module's separate legacy gate is not changed by this packet. | `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd legacy_ironing_enabled_is_not_a_top_mode 2>&1 | tee target/test-output.log | grep -E '^test result'`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd 2>&1 | tee target/test-output.log | grep -E '^test result'` and `cargo xtask build-guests --check; echo "exit=$?"`

## Authoritative Docs

- `docs/03_wit_and_manifest.md` - delegated summary of `[config.schema]` enum, float, and bool forms and host-enforced bounds.
- `docs/08_coordinate_system.md` - direct geometry-unit contract; mm configuration values must cross into scaled polygon operations through the existing helpers.
- `docs/15_config_keys_reference.md` - generated output; regenerated and checked, never hand-edited.
- `docs/ORCASLICER_ATTRIBUTION.md` - standard header required if the implementation adds a new Rust file containing translated canonical logic.

## Doc Impact Statement (Required)

- `docs/15_config_keys_reference.md` generated module-key table - regenerated by `cargo xtask gen-config-docs`; verify with `rg -q 'ironing_type' docs/15_config_keys_reference.md`, `rg -q 'ironing_angle_fixed' docs/15_config_keys_reference.md`, and the AC-5 support-owner preservation grep. No hand edit is allowed.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` and `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp` - canonical P14 declarations, enum values, defaults, bounds, and the per-region ownership of the four keys.
- `OrcaSlicerDocumented/src/libslic3r/Fill/Fill.cpp` - `Layer::make_ironing` mode selection, effective inset, angle offset, fixed-angle flag, and the `Fill::fill_surface` call.
- `OrcaSlicerDocumented/tests/fff_print/test_fill.cpp` - invariant coverage for ironing angle selection and the solid-infill rotation-template case.

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Implementation closure record (2026-12-28)

Implemented on branch `pkt/18-top-surface-ironing-keys`.

### Files changed

- `modules/core-modules/top-surface-ironing/top-surface-ironing.toml`: replaced `[config.schema.ironing_enabled]` with canonical `ironing_type` (enum `no ironing`/`top`/`topmost`/`solid`, default `no ironing`), `ironing_angle` (float 0.0, min 0.0, max 359.0), `ironing_angle_fixed` (bool false), and `ironing_inset` (float 0.0, min 0.0, max 100.0), each with display and `group = "TopSurface"`; co-declared `[config.schema.infill_direction]` byte-identically to `rectilinear-infill.toml` (`group = "Infill"`).
- `modules/core-modules/top-surface-ironing/Cargo.toml` and `Cargo.lock`: added `toml = "0.8"` dev-dependency for the manifest schema guard.
- `modules/core-modules/top-surface-ironing/src/lib.rs`: replaced the legacy bool with a private `IroningMode` parsed from `ironing_type` (absent key defaults to `no ironing`); added `ironing_angle`, `ironing_angle_fixed`, `ironing_inset`, and `infill_direction` reads; selects top/bottom/internal solid fills per mode (never bridge areas); offsets each selected polygon inward via `slicer_sdk::host::offset_polygons` with `OffsetJoinType::Miter` (zero inset → `IRONING_LINE_WIDTH / 2.0` = 0.2 mm); rotates the scan frame by the effective angle (`ironing_angle` when fixed, `infill_direction + ironing_angle` otherwise) around the polygon bbox centre and rotates emitted points back; no `layer_index` use in angle computation.
- `modules/core-modules/top-surface-ironing/tests/top_surface_ironing_config_schema_tdd.rs`: new AC-1 direct TOML guard (types/defaults/bounds/values/display/group, byte-identical `infill_direction` block, no `ironing_enabled`).
- `modules/core-modules/top-surface-ironing/tests/top_surface_ironing_emission_tdd.rs`: migrated fixtures to canonical config keys; added AC-2 mode matrix (`ironing_type`), AC-3 angle tests (`ironing_angle` non-fixed base+offset and fixed absolute/base-independent plus difference), AC-3b inset tests (`ironing_inset` 1.0 mm containment vs zero half-line-width 0.2 mm equivalence and boundary extent), unknown-mode rejection, fail-closed missing-key coverage, and AC-N1 `legacy_ironing_enabled_is_not_a_top_mode`.
- `crates/slicer-runtime/tests/contract/integrated_parity_top_surface_ironing_tdd.rs`, `crates/slicer-runtime/tests/executor/cube_4color_ironing_per_painted_top_color_tdd.rs`, `crates/slicer-runtime/tests/e2e/slicing_promotion_e2e_dispatch_regression_tdd.rs`, `resources/test_config/benchy_combined_feature_evidence.json`: migrated top-owned fixtures from `ironing_enabled = true` to `ironing_type = "topmost"` (plus P14 defaults in the raw ConfigView parity fixture); support fixtures untouched.
- `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`: added real-manifest coverage loading `top-surface-ironing` together with `rectilinear-infill` (proving the co-declared `infill_direction` table reconciles), asserting `ironing_type = "sideways"` → `TypeMismatch`, `ironing_angle = -1.0` / `ironing_inset = -1.0` → `OutOfRange`, boundary values (`topmost`, `359.0`, `100.0`) resolving, and merged `infill_direction` max bound 360 rejecting 361.
- `docs/15_config_keys_reference.md`: regenerated only via `cargo xtask gen-config-docs` (563 module keys, 125 host keys, 32 Orca deviations; no P14 deviation row).
- Guest WASM: `top-surface-ironing-guest` rebuilt by `cargo xtask build-guests`; `cargo xtask build-guests --check` exits 0.

### Acceptance reconciliation

- AC-1, AC-2, AC-3, AC-3b, AC-4, AC-N1: pass via the named tests (counts below).
- AC-5: `gen-config-docs --check` exits 0; the generated module table now contains `ironing_type` (values `no ironing|top|topmost|solid`) and `ironing_angle_fixed` under `top-surface-ironing`, omits the former top-owner `ironing_enabled` row, and adds no P14 deviation row (32 before and after). **Boundary note:** the packet's AC-5 support-preservation grep expects a `support-surface-ironing` `ironing_enabled` row, but the current `master` support manifest no longer declares `ironing_enabled` — its live canonical gate is `support_ironing` (verified by `support-surface-ironing/support-surface-ironing.toml` and its `support_ironing_config_schema_tdd`). That `support_ironing` row remains present in the generated reference, the support module and its tests were not modified, and P15 owns its further migration. The literal support-`ironing_enabled` grep is therefore stale against the baseline and was not satisfied by fabricating a support declaration.

### Implementation notes

- Missing `ironing_type` in a direct `ConfigView` resolves to canonical `no ironing` (AC-N1); the other declared P14 keys remain fail-closed `require_*` reads (a missing required key names the key).
- Default manifest config now yields a 45° non-fixed angle (`infill_direction = 45.0`), canonical base-plus-zero; existing emission fixtures set the canonical active mode `topmost` and retain their geometric invariants under the effective 0.2 mm default inset.
- Rotation is round-tripped through the canonical 100 nm polygon units (`Point2::from_mm`) for the scan frame and back in f64 millimetres for emitted points; angle multiples of 360° skip rotation so unrotated output stays bit-exact.

### Verification results (closing tree)

- `cargo xtask gen-config-docs` and `cargo xtask gen-config-docs --check` — exit 0 (`563 module keys, 125 host keys, 32 Orca deviation(s)`).
- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — exit 0 (`51 lockfile(s)` synced, 27 root-workspace members skipped; `top-surface-ironing-guest` rebuilt; final `--check` exit 0).
- `cargo build --workspace` — exit 0.
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s)`).
- `cargo xtask check-fmt` — exit 0 (`84 package(s) clean`).
- `cargo test -p top-surface-ironing --test top_surface_ironing_config_schema_tdd` — 2 passed, 0 failed.
- `cargo test -p top-surface-ironing --test top_surface_ironing_emission_tdd` — 25 passed, 0 failed (AC filters: `ironing_type` 5 passed; `ironing_angle` 2 passed; `ironing_inset` 2 passed; `legacy_ironing_enabled_is_not_a_top_mode` 1 passed).
- `cargo test -p slicer-scheduler --test scheduler_integration config_bounds_enforcement_tdd` — 43 passed, 0 failed (71 filtered).
- `cargo test -p slicer-runtime --test contract integrated_parity_top_surface_ironing` — 1 passed, 0 failed (328 filtered).
- `cargo test -p slicer-runtime --test executor cube_4color_ironing_per_painted_top_color` — 1 passed, 0 failed (265 filtered).
- `cargo test -p slicer-runtime --test e2e slicing_promotion_e2e_dispatch_regression` — 3 passed, 0 failed (201 filtered).

### Rule 8 live differential

- OrcaSlicer: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; gcode header `; generated by OrcaSlicer 2.5.1 on 2026-12-28 ...`.
- Presets: `target/orca-vendor` — `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`, `BBL/filament/Bambu PLA Basic @BBL X1C.json`.
- Model: synthetic `20 × 20 × 10 mm` box centered at `(128, 128)` (`target/scratch/orca-diff-18/box20x20x10.stl`; plus a `20 × 20 × 10.2 mm` variant for the layer-parity probe). Common overrides: line width `0.42`, top/bottom shell layers `3`, wall loops `2`, sparse infill `20%`, `top_surface_pattern = monotonicline`, `bottom_surface_pattern = monotonic`, `ironing_spacing = 0.2`, `ironing_speed = 20`, `ironing_flow = 10%`, `ironing_pattern = rectilinear`.
- Driver/evidence: `target/scratch/orca-diff-18/run_diff18.py`, `results.json`, `run.log`, and per-case `out/orca_<case>/plate_1.gcode` + `out/port_<case>.gcode` (ignored under `target/`). Metrics: ironing moves/layers/angle/extent parsed from `;TYPE:Ironing` blocks (port) and `; FEATURE: Ironing` blocks (Orca 2.5.1).
- Orca command shape: `orca-slicer.exe --slice 0 --load-settings <machine>;<process> --load-filaments <filament> --arrange=0 [--key=value ...] --outputdir <dir> <model>`.
- Port command shape: `target/debug/pnp_cli.exe slice --model <model> --module-dir modules/core-modules --no-default-module-paths --config <json> --output <gcode> --no-progress-events`.

| Case | CLI overrides | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1a `no ironing` | `ironing_type = no ironing` | 0 moves, 0 layers | 0 moves, 0 layers | Match: default-off gate |
| D1b `topmost` | `ironing_type = topmost`, base 30° | 264 moves, layer `[10.0]`, angle 120° (odd-layer +90°), span 19.47 | 244 moves, layer `[10.0]`, angle 30°, span 17.88 | Same mode gate (topmost = exposed top only); angle differs by Orca odd-layer alternation (D7) |
| D1c `top` | `ironing_type = top`, base 30° | 264 moves, layer `[10.0]` only | 485 moves, layers `[9.8, 10.0]` | Both iron exposed top; port also selects deeper top-shell region per AC-2 (R9-2) |
| D1d `solid` | `ironing_type = solid`, base 30° | 2342 moves, layers `[0.2,0.4,0.6,0.8, 9.0..10.0]`, angle 30.01° | 1210 moves, layers `[0.2,0.4,0.6, 9.8,10.0]`, angle 30° | Both include top + bottom solid surfaces; surface-set extent differs (R9-3) |
| D2 relative angle | `topmost`, base 30°, `ironing_angle = 15`, fixed 0 | 276 moves, layer `[10.0]`, angle 135° | 252 moves, layer `[10.0]`, angle 45° | Port matches AC-3 base+offset (45°); Orca odd layer adds 90° (R9-1) |
| D3 fixed 90, base 30 | `topmost`, base 30°, `ironing_angle = 90`, `ironing_angle_fixed = 1` | 191 moves, layer `[10.0]`, angle 90°, span `(19.0, 19.47)` | 178 moves, layer `[10.0]`, angle 90°, span `(17.6, 17.88)` | Match: fixed angle is absolute |
| D4 fixed 90, base 0 | same with base 0° | 191 moves, angle 90°, identical to D3 | 178 moves, angle 90°, identical to D3 | Match: fixed angle ignores base |
| D5 inset 0 | `topmost`, fixed 0°, `ironing_inset = 0` | 193 moves, angle 180° (0°), span `(19.58, 19.2)` | 178 moves, angle 180° (0°), span `(17.88, 17.6)` | Both apply zero→half-width inset (port proxy 0.2 mm; Orca output 0.21 mm) |
| D6 inset 1.0 | same, `ironing_inset = 1.0` | 177 moves, span `(17.98, 17.6)` (Δ `(-1.6, -1.6)`) | 162 moves, span `(16.28, 16.0)` (Δ `(-1.6, -1.6)`) | Match: identical 1.6 mm span reduction |
| D7 inset 2.0 | same, `ironing_inset = 2.0` | 157 moves, span `(15.98, 15.6)` (Δ `(-2.0, -2.0)`) | 142 moves, span `(14.28, 14.0)` (Δ `(-2.0, -2.0)`) | Match: identical 2.0 mm span reduction |
| D8 even-layer probe | `20×20×10.2` box, `topmost`, base 30°, `ironing_angle = 0`, fixed 0 | 264 moves, layer `[10.2]`, angle 30° | 244 moves, layer `[10.2]`, angle 30° | Match on even top layer; confirms D1b/D2 +90° is Orca odd-layer parity |

Live observations beyond the recorded rows:

- Orca 2.5.1's non-fixed ironing angle alternates 90° on odd layer indices through `Fill::_infill_direction` (`fixed_angle` disables it); the 10.2 mm probe's even top layer matches the port exactly at 30°. The packet's AC-3 and `DIV-266-A` deliberately pin base + offset with no `layer_index` turn, so this is recorded rather than silently adopted (R9-1).
- Orca's zero inset printed an effective `ironing_inset = 0.21` in the generated config block (half of the 0.42 line width) whereas the packet pins the in-tree proxy `IRONING_LINE_WIDTH / 2 = 0.2`; absolute footprint also differs because Orca clips/offsets the full layer slice while the port offsets the already-wall-inset `top_solid_fill` polygon. Relative inset responses match exactly (D5–D7).

### Rule 9 deferral drafts (unnumbered — orchestrator assigns IDs)

1. **Non-fixed ironing angle layer parity.** Align `ironing_angle_fixed = false` with Orca 2.5.1's odd-layer 90° alternation (`Fill::_infill_direction`) or record an explicit divergence with rationale; currently AC-3 pins base + offset with no layer-index turn (D1b/D2/D8).
2. **`ironing_type = top` surface selection.** Reconcile port selection of every `top_shell_index().is_some()` region with Orca's exposed-`stTop` surface selection (on a simple box Orca's `top` irons only the topmost layer, D1c); needs exposed-surface classification available to `SliceRegionView`.
3. **`ironing_type = solid` solid-surface availability.** Reconcile the port's 5 ironed layers against Orca's 10 on the 3/3-shell box (D1d) by aligning shell classification / internal-solid surface population with canonical.
4. **Ironing footprint extent and zero-inset width basis.** Orca offsets the full layer slice and resolves zero inset to half the 0.42 line width (0.21), while the port offsets the wall-inset `top_solid_fill` polygon with `IRONING_LINE_WIDTH / 2 = 0.2` (D5–D7 absolute spans; existing `DIV-266-B` remains the gyroid base-angle gap).
