---
packet: orca-feature-gaps_25_spiral-vase-modes
status: implemented
legacy_id: 279-spiral-vase-modes (P44)
backlog_source: docs/specs/orca-feature-gap/issues/52-author-packet-p44-others-g-code-output-emitter.md
reauthored_by: docs/specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md
---

# Spiral vase mode (`spiral_mode`), legacy alias, SpiralVase post-stage, and time-lapse gate

## Goal

Adopt canonical `spiral_mode` as the sole spiral-vase setting (routing legacy `spiral_vase` through `CONFIG_KEY_ALIASES`), implement the `SpiralVase` continuous-Z / XY-smoothing / flow-ramp post-stage in `crates/slicer-gcode`, enforce canonical `Print::validate` preconditions and arc-fitting suppression, and close the missing `!spiral` clause in `machine-gcode-emit`'s time-lapse gate.

## Why

Re-authored from the legacy 5-file draft under [216](../../specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md) and [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) row 25, applying Authoring Rules 1–6, 8, and 9 plus systemic drift fixes:

- **Alias through `CONFIG_KEY_ALIASES` (not dual-read fallback).** `CONFIG_KEY_ALIASES` (`crates/slicer-ir/src/config_schema.rs`) is the repo's canonical alias table, paired with `reject_alias_conflicts` (`crates/slicer-scheduler/src/config_resolution.rs`), which rejects supplying both spellings in one source so resolution never depends on hash order. Adding `("spiral_vase", "spiral_mode")` unifies the spelling cleanly with zero duplicate-mechanism drift.
- **Claim forcing through selector values.** `crates/slicer-wasm-host/src/execution_plan_live.rs` already reads the spiral flag from `ingestion.scoped.global()` and passes it to `dedup_same_claim_modules_with_typed_wall_generator` (`crates/slicer-scheduler/src/execution_plan.rs`) to force `com.core.classic-perimeters` over `com.core.arachne-perimeters`. Marking `spiral_mode` as `selector: true` in `HOST_RUNTIME_KEYS` (`crates/slicer-ir/src/resolved_config.rs`) follows the `wall_generator` precedent with zero new typed `ResolvedConfig` fields (S8).
- **Padding/registry disjointness (S4).** `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) currently contains `("spiral_mode", "0")`, and `ORCA_CONFIG_ALIAS_KEYS` contains `("spiral_mode", "spiral_vase")`. Both must be updated/deleted in the same step that registers `spiral_mode` so the canary in `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` stays green.
- **Canonical slicing-side checks verified directly in `OrcaSlicerDocumented`.** The legacy draft left slicing-side changes as an unverified `[FWD]` question. Direct inspection of `OrcaSlicerDocumented` confirms five concrete slicing-side behaviours: (1) classic-forcing (`PerimeterGenerator.hpp`, already live), (2) `alternate_extra_wall` suppression (`classic-perimeters/src/lib.rs`, already live), (3) `G2`/`G3` arc-fitting suppression in `GCode::_extrude` (`GCode.cpp`) and `Layer::simplify_support_*` (`Layer.cpp`), (4) `Print::validate` (`Print.cpp`) copy-count, mixed-filament, and region-compatibility rejections, and (5) `PrintObject.cpp` (`interface_shells` suppression and `bottom_shell_layers` capping) plus `Fill/Fill.cpp` (`top_shell_layers` / ironing rules).

## Scope

- **In:**
  - `CONFIG_KEY_ALIASES` entry `("spiral_vase", "spiral_mode")` (`crates/slicer-ir/src/config_schema.rs`), updating `ORCA_CONFIG_ALIAS_KEYS` and **deleting** `("spiral_mode", "0")` from `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).
  - `HOST_RUNTIME_KEYS` entries (`crates/slicer-ir/src/resolved_config.rs`, no new typed fields):
    - `spiral_mode` (`bool`, default `false`, `selector: true`, `denied_scopes: WHOLE_PRINT_ONLY_SCOPES`)
    - `spiral_mode_smooth` (`bool`, default `false`)
    - `spiral_mode_max_xy_smoothing` (`float_or_percent`, default `200%`, `min = 0`, `max = 1000`, `max_literal = 10`, `ratio_over = "nozzle_diameter"`)
    - `spiral_starting_flow_ratio` (`float`, default `0.0`, `min = 0.0`, `max = 1.0`)
    - `spiral_finishing_flow_ratio` (`float`, default `0.0`, `min = 0.0`, `max = 1.0`)
  - Unified classic-perimeter forcing (`crates/slicer-wasm-host/src/execution_plan_live.rs`, `crates/slicer-scheduler/src/execution_plan.rs`) reading canonical `spiral_mode` (via `CONFIG_KEY_ALIASES` / `selector_values`).
  - Orchestration validation matching `Print::validate` (`Print.cpp`): reject `total_copies_count > 1 && print_sequence != ByObject`, reject incompatible multi-material regions when `spiral_mode = true`, and reject absolute extrusion (`use_relative_e_distances = false`) before SpiralVase transition ramps run.
  - Pure `SpiralVase` post-stage (`crates/slicer-gcode/src/spiral_vase.rs`, hooked into `DefaultGCodeEmitter::emit_gcode` in `crates/slicer-gcode/src/emit.rs` after layer lowering and before `PostPass::GCodePostProcess`, matching canonical `GCode::process_layers` order `generator & spiral_mode & pressure_equalizer & cooling & fan_mover & output`): continuous Z-ramp, XY smoothing under cap with E rescaling, first/last-layer flow ramps, tiny-move removal (`max(EPSILON, 2 * resolution)`).
  - Arc-fitting suppression when `spiral_mode = true` (coordinate with packet 30; canonical `GCode::_extrude` disables `G2`/`G3` in spiral mode).
  - Time-lapse gate in `modules/core-modules/machine-gcode-emit/src/lib.rs`: add the missing `!spiral_mode` clause matching canonical `need_insert_timelapse_gcode_for_traditional` (`(is_i3_printer && !m_spiral_vase) || is_multi_extruder`). Declare `spiral_mode` in `machine-gcode-emit.toml` with **no `default`** (S9).
  - Update perimeter manifests (`modules/core-modules/classic-perimeters/classic-perimeters.toml`, `modules/core-modules/arachne-perimeters/arachne-perimeters.toml`) and their `spiral_vase` reads to consume canonical `spiral_mode` (resolved through `CONFIG_KEY_ALIASES`).
- **Out (with Rule 9 carriers):**
  - `filament_is_mixed` rejection in `Print::validate` (`Print.cpp`): PnP has no `filament_is_mixed` virtual-filament model; follow-up ticket drafted in ticket 216.
  - `PrintObject.cpp` `interface_shells` suppression, `bottom_shell_layers` capping (`std::min(bottom_shell_layers, m_layers.size())`), and `Fill/Fill.cpp` `spiral_mode` top-ironing/surface-type rules: `interface_shells` itself is still an unlanded draft (packet 47 / [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md)), and `PrintObject` solid-shell capping belongs with the shell-classification prepass (ticket 217) / follow-up drafted in ticket 216.

## Depends on

None blocking. Coordinates with packet `orca-feature-gaps_30_quality-precision-emitter` (both honor `spiral_mode` suppressing `G2`/`G3`) and `orca-feature-gaps_58_by-object-emission` (`print_sequence == ByObject` exemption for multiple copies).

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM (`machine-gcode-emit`, `classic-perimeters`, `arachne-perimeters`): run `cargo xtask build-guests --check` after manifest/guest edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

### Key disposition table (Authoring Rules 1–6)

Zero declaration-only keys. Every key drives a behaviour-changing decision point at a non-default value.

| Key | Owner / carrier | Canonical type / default / bounds | Canonical consumer (`OrcaSlicerDocumented`) | Padding twin to delete |
| --- | --- | --- | --- | --- |
| `spiral_mode` | `HOST_RUNTIME_KEYS` (`selector: true`); alias `spiral_vase` in `CONFIG_KEY_ALIASES` | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `Print::validate` (`Print.cpp`); `GCode::process_layers` / `GCode::_extrude` (`GCode.cpp`) | **delete** `("spiral_mode", "0")` in `crates/slicer-gcode/src/serialize.rs`; remove `("spiral_mode", "spiral_vase")` from `ORCA_CONFIG_ALIAS_KEYS` |
| `spiral_mode_smooth` | `HOST_RUNTIME_KEYS` → `crates/slicer-gcode/src/spiral_vase.rs` | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `SpiralVase::SpiralVase` (`SpiralVase.hpp`); `SpiralVase::process_layer` (`SpiralVase.cpp`) | none |
| `spiral_mode_max_xy_smoothing` | `HOST_RUNTIME_KEYS` → `crates/slicer-gcode/src/spiral_vase.rs` | `coFloatOrPercent`, `200%`, `min = 0`, `max = 1000`, `max_literal = 10`, `ratio_over = "nozzle_diameter"` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::process_layers` (`GCode.cpp`); `SpiralVase::process_layer` (`SpiralVase.cpp`) | none |
| `spiral_starting_flow_ratio` | `HOST_RUNTIME_KEYS` → `crates/slicer-gcode/src/spiral_vase.rs` | `coFloat`, `0.0`, `min = 0.0`, `max = 1.0` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `SpiralVase::process_layer` (`SpiralVase.cpp`) | none |
| `spiral_finishing_flow_ratio` | `HOST_RUNTIME_KEYS` → `crates/slicer-gcode/src/spiral_vase.rs` | `coFloat`, `0.0`, `min = 0.0`, `max = 1.0` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `SpiralVase::process_layer` (`SpiralVase.cpp`) | none |

### Canonical `SpiralVase::process_layer` math (`SpiralVase.cpp`)

Verify arithmetic directly against `SpiralVase::process_layer` (`SpiralVase.cpp`), carrying the OrcaSlicer attribution header (`docs/ORCASLICER_ATTRIBUTION.md`) on the new `crates/slicer-gcode/src/spiral_vase.rs`:

1. **Disabled pass-through:** when `!enabled`, update previous-layer position tracking only and return the layer unchanged (byte-identical default output).
2. **Layer metrics:** sum `total_layer_length` over XY extruding moves; accumulate `layer_height` from Z-only moves; record initial `z`, then subtract `layer_height` (`z -= layer_height`) so the layer starts at the previous layer's Z.
3. **Tiny-move filter:** `min_segment_length = max(EPSILON, 2.0 * resolution)`. Drop retractions at layer change and extruding moves shorter than `min_segment_length`.
4. **Cumulative progress factor:** for each extruding XY move with `dist_XY > 0`, `len += dist_XY` and `factor = len / total_layer_length`.
5. **Flow ramps (relative E only):**
   - Transition-in (first enabled spiral layer): `starting_e_factor = starting_flowrate + factor * (1.0 - starting_flowrate)`; scale move E by `starting_e_factor`.
   - Transition-out (last spiral layer): clone the pre-Z-ramp move into an appended flat-Z transition layer with `finishing_e_factor = finishing_flowrate + (1.0 - factor) * (1.0 - finishing_flowrate)`; scale cloned move E by `finishing_e_factor`.
   - Note canonical edge semantics: at default `0.0`, `starting_e_factor` ramps from `0% → 100%` and `finishing_e_factor` ramps from `100% → 0%` (do **not** invent "`0` disables the ramp" — match canonical `SpiralVase.cpp` directly!). Verify against installed `orca-slicer.exe` in the Rule 8 differential.
6. **Z-ramp:** set `move.z = z + factor * layer_height`.
7. **XY smoothing (`spiral_mode_smooth == true`):** find `nearestp` and `dist` to the previous layer's polyline via `nearest_point_on_lines`. If `found && dist < max_xy_dist_for_smoothing`:
   - `target = nearestp * (1.0 - factor) + p * factor`
   - `modified_dist_XY = distance(last_point, target)`
   - Drop if `modified_dist_XY < min_segment_length`; otherwise replace `(x, y)` with `target` and rescale `E = e * modified_dist_XY / dist_XY`.
   - Otherwise keep `p` and update `last_point = p`.

### Validation and dispatch order

- **`CONFIG_KEY_ALIASES`:** `("spiral_vase", "spiral_mode")`. Supplying **both** in one config source is rejected deterministically by `reject_alias_conflicts` (`crates/slicer-scheduler/src/config_resolution.rs`).
- **Perimeter forcing:** `execution_plan_live.rs` reads resolved `spiral_mode` (via `selector_values` / `ingestion.scoped.global()`) and calls `dedup_same_claim_modules_with_typed_wall_generator` (`crates/slicer-scheduler/src/execution_plan.rs`).
- **`Print::validate` checks:**
  - `total_copies_count > 1 && print_sequence != ByObject` → fatal error naming `spiral_mode`.
  - Incompatible multi-material regions → fatal error naming `spiral_mode`.
  - `use_relative_e_distances == false` → fatal error before SpiralVase transition ramps run (note: canonical `SpiralVase::process_layer` disables tapering on absolute E; rejecting upfront is a deliberate recorded divergence — verify UX preference vs canonical silent disable during implementation).
- **Pipeline position:** `DefaultGCodeEmitter::emit_gcode` (`crates/slicer-gcode/src/emit.rs`) runs `spiral_vase` right after layer lowering, **before** `PostPass::GCodePostProcess` (so `pressure-equalizer` and `machine-gcode-emit` see the spiraled stream — matching canonical `generator & spiral_mode & pressure_equalizer & cooling & fan_mover & output`).

### Recorded divergences

- **Absolute E rejected upfront** rather than silently disabling flow tapering (recorded for safety; canonical `SpiralVase.cpp` checks `use_relative_e_distances`).
- **No `filament_is_mixed` check** and **deferred `PrintObject` shell-layer capping / `Fill.cpp` top-ironing rule** (follow-up ticket drafts in ticket 216).

## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite by file + function only):

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declarations, defaults, and bounds for `spiral_mode`, `spiral_mode_smooth`, `spiral_mode_max_xy_smoothing`, `spiral_starting_flow_ratio`, `spiral_finishing_flow_ratio`.
- `src/libslic3r/GCode/SpiralVase.cpp` `SpiralVase::process_layer`, `SpiralVaseHelpers::nearest_point_on_line`, `SpiralVaseHelpers::nearest_point_on_lines`: exact Z-ramp, tiny-move filter, flow-ramp, and XY-smoothing formulas.
- `src/libslic3r/GCode/SpiralVase.hpp` `SpiralVase::SpiralVase`: constructor initialization of `m_smooth_spiral`.
- `src/libslic3r/GCode.cpp` `GCode::process_layers` (pipeline filter order and `get_abs_value("spiral_mode_max_xy_smoothing", nozzle_diameter)`), `GCode::_extrude` (`m_config.spiral_mode` disables `G2`/`G3` arc fitting).
- `src/libslic3r/Print.cpp` `Print::validate`: copy-count, `filament_is_mixed`, and `Layer::is_perimeter_compatible` checks.
- `src/libslic3r/PrintObject.cpp` / `src/libslic3r/Fill/Fill.cpp` / `src/libslic3r/Layer.cpp`: slicing-side `spiral_mode` consumers (`interface_shells` suppression, `bottom_shell_layers` cap, support arc suppression).

## Acceptance criteria

Every test follows `docs/22_test_quality.md`: hand-derived expected values from `SpiralVase.cpp` (oracle function cited in test comments), nonempty populations, negative controls, no silent skips.

- **AC-1** Alias and selector dispatch: `spiral_mode = true` forces `com.core.classic-perimeters` regardless of `wall_generator = "arachne"`. Legacy `spiral_vase = true` alone resolves through `CONFIG_KEY_ALIASES` to the same result. Default (both absent) preserves `wall_generator`. Supplying **both** `spiral_mode` and `spiral_vase` in one source is rejected by `reject_alias_conflicts`. `cargo test -p slicer-scheduler --test scheduler_contract -- spiral_vase_arachne_dispatch` and `cargo test -p slicer-config --test resolved_config_view_tdd -- spiral_mode_alias`
- **AC-2** Orchestration validation: with `spiral_mode = true`, (a) >1 object copy with `print_sequence = "by layer"` fails with a fatal error naming `spiral_mode` (while `print_sequence = "by object"` passes); (b) incompatible multi-material regions fail with a fatal error naming `spiral_mode`. `cargo test -p slicer-scheduler --test scheduler_integration -- spiral_vase_modes`
- **AC-3** Continuous Z-ramp: on a 3-layer loop fixture with `spiral_mode = true` and `layer_height = 0.2`, layer 1's initial Z equals layer 0's end Z, and each segment's Z equals `z_prev + (cumulative_len / total_layer_length) * 0.2` within `1e-4` mm (hand-derived from `SpiralVase::process_layer`). `cargo test -p slicer-gcode --test spiral_vase_modes_tdd -- z_ramp_continuous`
- **AC-4** XY smoothing flag and cap: with `spiral_mode_smooth = true` and `spiral_mode_max_xy_smoothing = "200%"` (0.8 mm at 0.4 mm nozzle), shifted upper-layer vertices within 0.8 mm interpolate to `nearestp * (1 - factor) + p * factor` with `E` rescaled by `modified_dist_XY / dist_XY`; vertices farther than the cap remain unshifted. With `spiral_mode_smooth = false`, XY is byte-identical to unsmoothed output. `cargo test -p slicer-gcode --test spiral_vase_modes_tdd -- xy_smoothing_gated_by_flag_and_cap`
- **AC-5** First/last-layer flow ramps: with `use_relative_e_distances = true`, `spiral_starting_flow_ratio = 0.5`, and `spiral_finishing_flow_ratio = 0.25`, the first spiral layer scales E monotonically from `0.5` to `1.0`, and the appended flat-Z transition layer scales E from `1.0` to `0.25`. At default `0.0`, canonical ramps `0.0 → 1.0` and `1.0 → 0.0` (matching `SpiralVase::process_layer`, verified in Rule 8 differential). `cargo test -p slicer-gcode --test spiral_vase_modes_tdd -- flow_ramps_first_last_layers`
- **AC-6** Tiny-move filter: segments shorter than `max(EPSILON, 2.0 * resolution)` are removed in spiral mode while longer segments survive. `cargo test -p slicer-gcode --test spiral_vase_modes_tdd -- tiny_move_filter`
- **AC-7** Time-lapse gate: with `printer_structure = "i3"`, `time_lapse_gcode = "M240"`, and single extruder, `spiral_mode = true` suppresses `M240` injection; `spiral_mode = false` emits `M240`. Multi-extruder still emits `M240` even when `spiral_mode = true` (matching `(is_i3_printer && !m_spiral_vase) || is_multi_extruder`). `cargo test -p machine-gcode-emit --test spiral_timelapse_gate_tdd`
- **AC-8** Padding/registry disjointness: `("spiral_mode", "0")` is deleted from `ORCA_CONFIG_PADDING` and `("spiral_mode", "spiral_vase")` is removed from `ORCA_CONFIG_ALIAS_KEYS`; the e2e canary passes. `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`
- **AC-N1** Strict type and range validation: `spiral_mode = "yes"`, `spiral_starting_flow_ratio = 1.5`, `spiral_finishing_flow_ratio = -0.1`, and `spiral_mode_max_xy_smoothing = "abc"` are each rejected via `assemble_registry` → `resolve_scope_stack` → `validate_extension`. `cargo test -p slicer-config --test resolved_config_view_tdd -- spiral_mode_rejects_invalid_values`
- **AC-N2** Absolute extrusion guard: `spiral_mode = true` with `use_relative_e_distances = false` fails validation before SpiralVase transition ramps execute. `cargo test -p slicer-runtime --test integration -- spiral_vase_modes`

## Verification

Run each `cargo test` with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero pass count via `rg 'test result: ok\. [1-9]' target/test-output.log` (never `| grep -E '^test result'` or `| tail -5`).

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0`; rebuild with `cargo xtask build-guests` after manifest/guest edits)
- `cargo test -p slicer-gcode --test spiral_vase_modes_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_contract -- spiral_vase_arachne_dispatch 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-config --test resolved_config_view_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p machine-gcode-emit --test spiral_timelapse_gate_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test integration -- spiral_vase_modes 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd 2>&1 | tee target/test-output.log`

### Rule 8 live differential closure plan (at `/swarm` closure)

Compare `pnp_cli slice` against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Synthetic model: 20 mm tapered cylinder (to trigger XY smoothing across layers) + two-object plate for validation rejection.

| Case | CLI overrides | Expected comparison |
| --- | --- | --- |
| Default Z-ramp | `--spiral_mode=1` | Continuous Z ramp across loop; no layer-change Z jump; zero `G2`/`G3` |
| Starting/finishing flow ramps | `--spiral_mode=1 --spiral_starting_flow_ratio=0.5 --spiral_finishing_flow_ratio=0.25` | First loop E ramps `0.5→1.0`; appended flat-Z loop E ramps `1.0→0.25` |
| Default `0` flow ratio semantics | `--spiral_mode=1 --spiral_starting_flow_ratio=0 --spiral_finishing_flow_ratio=0` | Confirm `0→1` and `1→0` vs disabled end in installed binary |
| XY smoothing on/off & cap | `--spiral_mode=1 --spiral_mode_smooth=1 --spiral_mode_max_xy_smoothing=200%` vs `=50%` vs `smooth=0` | Interpolated XY shifts bounded by cap; E rescaled for segment length |
| Multi-object by-layer vs by-object | Two cylinders, `--spiral_mode=1 --print_sequence="by layer"` vs `"by object"` | By-layer rejected; by-object succeeds |
| Time-lapse suppression | `--spiral_mode=1 --printer_structure=i3 --time_lapse_gcode=M240` | `M240` suppressed under spiral, emitted when spiral off |

Paste command, binary version, and per-case table into the closure record. If installed binary and `OrcaSlicerDocumented` disagree, record both and file a ticket (Rule 8).

## Docs impact

- `docs/config/host-keys.toml` `[host_runtime]`: add the five `spiral_*` keys pointing to `HOST_RUNTIME_KEYS`.
- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs`.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`: annotate `spiral_mode` adopting canonical spelling with `spiral_vase` routed through `CONFIG_KEY_ALIASES`.

## Open questions

None blocking. Follow-up ticket drafts (`filament_is_mixed` validation, `PrintObject` `bottom_shell_layers` cap / `Fill.cpp` top-ironing spiral rules, retiring legacy `spiral_vase` alias after transition) are carried in the ticket 216 Answer.

## Closure record — Rule 8 live differential

- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from
  `modules/core-modules`, `--no-default-module-paths --no-progress-events`,
  snake_case config JSON. Port and Orca used matching base settings
  (`layer_height = 0.2`, `initial_layer_print_height = 0.2`, `line_width = 0.4`,
  `wall_loops = 2`, `top_shell_layers = 3`, `bottom_shell_layers = 3`,
  `sparse_infill_density = 20%`, `enable_arc_fitting = 0`, `nozzle_diameter = 0.4`,
  `filament_diameter = 1.75`, relative E).
- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, installed version
  header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`; presets from
  `target/orca-vendor/BBL` / `target/orca-vendor-src/resources/profiles/BBL`
  (`machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `process/0.20mm Standard @BBL X1C.json`,
  `filament/Bambu PLA Basic @BBL X1C.json`; scratch custom non-BBL `PNP I3`
  machine in `target/rule8/pkt25/vendor` for the time-lapse probe). Documented
  reference tree commit `3e1daccd7c567a0a3d2b5721841d30845f21307e`.
- **Models (scratch, uncommitted):** `target/rule8/pkt25/frustum_20mm_taper.stl`
  (20 mm tall, r 10→8 mm, 96 segments), `frustum_steep_4mm.stl` (4 mm tall,
  r 10→2 mm, 48 segments, 0.4 mm/layer XY shift for cap sensitivity), and
  `two_cubes.3mf` (two 10 mm cubes at x=0 / x=60, clearance-safe).
- **Scripts/artifacts (scratch, uncommitted):** `target/rule8/pkt25/run_pkt25.py`,
  `analyze_pkt25.py`, `results.json`, per-case `{orca,pnp}_*.gcode`, plus the
  steep-cap probe outputs.
- **Orca command shape:** `orca-slicer.exe --slice 0 --load-settings
  "<machine>;<process>" --load-filaments "<filament>" --outputdir <dir>
  --logfile <log> <model>` with per-case process JSON deltas (machine-only
  `printer_structure` / `time_lapse_gcode` passed as CLI overrides).
- **Port command shape:** `pnp_cli.exe slice --model <model> --config
  <case.json> --output <out.gcode> --module-dir modules/core-modules
  --no-default-module-paths --no-progress-events`.

### Per-case table

| Case | OrcaSlicer 2.5.1 | Port `pnp_cli` | Verdict |
|---|---|---|---|
| Default Z-ramp (`spiral_mode=1`) | 101 layer blocks (100 print + appended flat transition); 0 `G2`/`G3` in layer stream; spiral layers 3..99 ramp Z continuously, e.g. layer z=0.8 moves 0.602→0.800; adjacent-layer Z seam delta ≤0.002 mm (3-decimal output) | 101 layer blocks (100 + transition); 0 `G2`/`G3`; same continuous ramp (z=0.8 layer 0.602→0.800; max seam delta 0.002 mm); bottom 3 layers flat | Match |
| Starting/finishing flow ramps (`starting=0.5`, `finishing=0.25`) | First spiral layer E sum 1.4118 vs 0.9477 baseline (+49.0%); appended transition E sum 0.9350 vs 0.7448 (+25.5%); E monotonically ramps up then down | First spiral layer E sum 1.5300 vs 1.0270 (+49.0%); transition E sum 1.0136 vs 0.8074 (+25.5%); same monotonic ramps | Match (hand-derived linear averages 0.75× and 0.625× of unramped E) |
| Default `0` flow ratio (`starting=0`, `finishing=0`) | Byte-identical to default Z-ramp case: first-layer E sum 0.9477, transition 0.7448; ramps `0→100%` and `100→0%` (not disabled) | Byte-identical to default Z-ramp case: first-layer E sum 1.0270, transition 0.8074; same `0→100%` / `100→0%` semantics | Match |
| XY smoothing 200% vs 50% vs off (20 mm taper, 200%=0.8 mm cap) | Off unscaled; 200% max XY shift 0.0211 mm, mean 0.0092 mm; 50% (0.2 mm cap) identical because 20 mm taper shifts only 0.02 mm/layer | Off unscaled; 200% max XY shift 0.0204 mm, mean 0.0068 mm; 50% identical for same reason | Match (shifts bounded by cap) |
| XY smoothing cap probe (4 mm steep taper, 0.4 mm/layer shift) | 200% max shift 0.3949 mm, mean 0.1118 mm; 50% max shift 0.0000 mm (all vertices exceed 0.2 mm cap, unshifted); off unscaled | 200% max shift 0.4118 mm, mean 0.0433 mm; 50% max shift 0.0000 mm; off unscaled | Match on cap gating/bound (means differ with path sampling) |
| Multi-object by layer (`two_cubes.3mf`, `spiral_mode=1`, `print_sequence="by layer"`) | Exit non-zero (`stderr`: `Please select "By object" print sequence to print multiple objects in spiral vase mode.`) | Exit 1 (`spiral_mode: please select "By object" print sequence to print multiple objects in spiral vase mode (found 2 copies)`) | Match (both fatal naming spiral/by-object) |
| Multi-object by object (`print_sequence="by object"`) | Exit 0; 102 layer blocks (51 per cube incl. final flat transition); spiral ramps on layers 3..50 of each cube | Exit 0; 102 layer blocks (51 per cube incl. final transition); spiral ramps on each cube; per-instance spiral state/E reset | Match |
| Time-lapse suppression (`printer_structure=i3`, `time_lapse_gcode=M240`, non-BBL `PNP I3` scratch machine, `layer_change_gcode=G92 E0`) | Emits `M240` on every layer both `spiral_mode=1` (101 × `M240`) and `spiral_mode=0` (100 × `M240`) | `spiral_mode=1`: 0 × `M240`; `spiral_mode=0`: 100 × `M240` | **Divergence recorded below** (port follows AC-7 formula) |

### Rule 8 findings and divergences

- **Flow-ramp default `0` semantics confirmed live:** both OrcaSlicer 2.5.1 and
  `SpiralVase.cpp` ramp `spiral_starting_flow_ratio = 0` from `0→100%` and
  `spiral_finishing_flow_ratio = 0` from `100→0%`; `0` does **not** disable
  tapering.
- **Time-lapse literal-template observation (recorded, not hidden):** for a
  non-empty `time_lapse_gcode = M240` the installed 2.5.1 binary (and the
  documented `GCode.cpp` `process_layer` unconditional non-BBL emission plus
  the BBL fallback arm) emits `M240` every layer regardless of `spiral_mode`;
  the `need_insert_timelapse_gcode_for_traditional` formula
  `(is_i3_printer && !m_spiral_vase) || is_multi_extruder` only gates the
  traditional insertion arm, not the literal layer-start template emission.
  The port applies the packet's AC-7 gate to its single time-lapse injection
  site (`machine-gcode-emit`), so it suppresses `M240` under spiral on i3
  single-extruder and still injects on multi-extruder. Recorded as a Rule 9
  follow-up candidate for coordinator triage (multi-site canonical template
  emission vs AC-7 expectation).
- **Implemented normalization needed for parity:** canonical
  `DynamicPrintConfig::normalize_fdm` forces `wall_loops=1`,
  `alternate_extra_wall=false`, `top_shell_layers=0`, `sparse_infill_density=0`
  when `spiral_mode` is enabled. The port applies the same overrides in
  `normalize_spiral_mode_configs` (`crates/slicer-runtime/src/run.rs`) so live
  slices produce a single-wall vase like OrcaSlicer; without it the default
  wall/infill stack would disable every spiral layer.
- **Selector default materialization:** `spiral_mode` is `selector: true` and
  `resolve_scope_stack` deliberately does not seed selector defaults into
  extensions; the runtime materializes canonical `spiral_mode = false` on every
  resolved config so the CONFIG_BLOCK and module views expose the live setting.

### Gate evidence (final run on 2026-12-28, all commands exit 0 unless noted)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`: exit `0` (51 lockfiles synced; built 68 guests; fresh).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit `0` (`592 module keys, 168 host keys, 33 Orca deviation(s)`).
- `cargo build --workspace`: exit `0`.
- `cargo check --workspace --all-targets`: exit `0`.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit `0` (pre-existing `slicer-wasm-host` dead-code warnings only).
- `cargo clippy --workspace --all-targets -- -D warnings`: exit `0`.
- `cargo xtask check-literals`: exit `0` (`0 violation(s) in 0 file(s) (watchlist: 247 types)`).
- `cargo xtask check-test-quality`: exit `0` (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit `0` (`84 package(s) clean`).
- `cargo test -p slicer-gcode --test spiral_vase_modes_tdd`: `5 passed; 0 failed`.
- `cargo test -p slicer-scheduler --test scheduler_contract -- spiral_vase_arachne_dispatch`: `4 passed; 0 failed`.
- `cargo test -p slicer-config --test resolved_config_view_tdd`: `11 passed; 0 failed` (includes `spiral_mode_alias` and `spiral_mode_rejects_invalid_values`).
- `cargo test -p machine-gcode-emit --test spiral_timelapse_gate_tdd`: `3 passed; 0 failed`.
- `cargo test -p slicer-scheduler --test scheduler_integration -- spiral_vase_modes`: `3 passed; 0 failed`.
- `cargo test -p slicer-runtime --test integration -- spiral_vase_modes`: `1 passed; 0 failed`.
- `cargo test -p slicer-runtime --test e2e -- slice_end_to_end_tdd`: `34 passed; 0 failed` (structured canary green).
- `cargo test -p pnp-cli --test frontend_slice_preview_contract`: `1 passed; 0 failed`.
- `cargo test -p classic-perimeters -p arachne-perimeters`: all green.
- `cargo test -p slicer-runtime --test unit -- host_keys_doc_lock`: `10 passed; 0 failed`.
- `cargo test -p slicer-runtime --test integration -- manifest_default_reconcile`: `4 passed; 0 failed`.
- **Pre-existing unrelated red observed while auditing fixture fallout:** `cargo test -p slicer-runtime --test executor -- ingestion_fidelity_oracle` has 2 failures in `oracle_selector_matrix_exposes_each_perimeter_owner` / `oracle_authored_values_reach_owning_module_config_views` from `initial_layer_travel_acceleration` expanding against fixture `travel_acceleration = "0"` (`base key ... must be positive and finite, got 0`), unrelated to spiral mode (caused by packet 35/38 fixture interaction); `oracle_population_derivation_controls` was updated for the now-declared `spiral_mode` key and passes.

### Test/doc fallout needed for this packet

- `padding_break_counts_accepted_pairs_not_emitted_lines` fixture count `.take(47)` to `.take(48)` because deleting the `spiral_mode` padding row shrinks the padding table (check preserved: pre-padding accepted still < 96 and padding loop must reach 96).
- `frontend_slice_preview_contract` neutral-slice assertion updated: `spiral_mode` is now a live PnP registry key emitted from the resolved config (`; spiral_mode = 0`) rather than Orca-only padding; `raft_layers` remains absent.
- `manifest_default_reconcile_tdd` gained a `HostOwned` classification for defaultless host keys and classified pre-existing unclassified packet 33/73 keys (`enable_overhang_bridge_fan`, `overhang_fan_threshold`, `overhang_flow_ratio`, `set_other_flow_ratios`, `top_shell_layers`, `top_surface_expansion`) plus `spiral_mode`; `ingestion_fidelity_oracle_tdd`'s undeclared control replaced `spiral_mode` (now declared) with a synthetic undeclared probe.
- Test fixtures across perimeter modules / runtime / wasm-host switched from `spiral_vase` to canonical `spiral_mode`; `ORCA_CONFIG_REJECTED_KEYS` dropped `spiral_vase` so the e2e exact-rejected-set canary stays green.

### Visual-debug artifacts (generated, uncommitted outside repo)

Rendered through `pnp_cli visual-debug` schema `1.2.0` from standalone G-code
sources (`source.kind = "gcode"`, `visualizations = [{type: silhouette,
options: {view: front}}]`, all layers, `resolution_scale = 1`), outputs under
`D:\slicerProject\review_artifacts\packets\pkt25-spiral-vase\`:

- `standard\images\gcode_silhouette_front.png` (1024×1024) — `spiral_mode=0`
  baseline (`pnp_c6_timelapse_off.gcode`).
- `spiral_vase\images\gcode_silhouette_front.png` (1024×1024) — default
  `spiral_mode=1` Z-ramp (`pnp_c1_default_zramp.gcode`); differs from standard
  in 132,657 pixels.
- `spiral_vase_smooth\images\gcode_silhouette_front.png` (1024×1024) —
  `spiral_mode_smooth=1`, `spiral_mode_max_xy_smoothing=200%`
  (`pnp_c4_smooth200.gcode`); differs from standard in 132,821 pixels and from
  default spiral in 164 pixels.
- Each directory also contains the `manifest.json` produced by the renderer.

### Rule 9 deferral candidates (unnumbered — coordinator assigns IDs)

1. `filament_is_mixed` rejection in `Print::validate` (`Print.cpp`): PnP has no virtual-filament model (already authored out-of-scope carrier in ticket 216).
2. `PrintObject.cpp` `interface_shells` suppression, `bottom_shell_layers` capping (`std::min(bottom_shell_layers, layers.size())`), and `Fill/Fill.cpp` spiral top-ironing/surface-type rules (already authored out-of-scope carriers; `interface_shells` still unlanded packet 47, shell capping belongs with ticket 217).
3. Time-lapse literal template emission nuance: canonical `GCode.cpp::process_layer` emits non-empty `time_lapse_gcode` unconditionally at layer start for non-BBL printers (and via the BBL fallback at `!need_insert_timelapse_gcode_for_traditional`), in addition to the `(is_i3 && !m_spiral_vase) || is_multi_extruder` traditional arm; reconcile the port's single-site AC-7 gate against installed 2.5.1 behavior if literal-template spiral suppression is required.
4. Retire the legacy `spiral_vase` alias after transition (already noted in Open questions/ticket 216), and migrate the remaining test fixtures/fixture `spiral_vase_cone/config.json` name if desired.
5. Retiring the import-normalization mapping in `compat/orca.rs::normalize_import_key` (`spiral_mode` to internal legacy `spiral_vase`, later canonicalized by the alias table); left in place to avoid churning the existing Orca-3MF import contract while the alias exists.
