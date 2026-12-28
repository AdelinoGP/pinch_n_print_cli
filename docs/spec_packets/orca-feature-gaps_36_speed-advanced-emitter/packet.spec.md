---
packet: orca-feature-gaps_36_speed-advanced-emitter
status: implemented
legacy_id: 290-speed-advanced-emitter (P57)
backlog_source: docs/specs/orca-feature-gap/issues/64-author-packet-p57-speed-advanced-speed-emitter.md
reauthored_by: docs/specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md
---

# PressureEqualizer (`com.core.pressure-equalizer`) as a `gcode-postprocess-plugin` module

## Goal

Port canonical `PressureEqualizer` (`max_volumetric_extrusion_rate_slope`, `max_volumetric_extrusion_rate_slope_segment_length`, `extrusion_rate_smoothing_external_perimeter_only`) as a standalone `PostPass::GCodePostProcess` WASM core module (`modules/core-modules/pressure-equalizer`, id `com.core.pressure-equalizer`) targeting the `slicer:root/gcode-postprocess-plugin` world (`crates/slicer-schema/wit/root.wit`), so it exposes both `PostPass::GCodePostProcess` and `slicer:plugin-pages/pages@1.0.0` (Rule 4 + ticket 159 late-merge delta).

## Why

Re-authored from the legacy 5-file draft under [216](../../specs/orca-feature-gap/issues/216-reauthor-gcode-output-and-postprocessing.md) and [158](../../specs/orca-feature-gap/issues/158-asset-packet-drift-triage.md) row 36, applying Authoring Rules 1–6, 8, and 9 plus the late-merge delta from [159](../../specs/orca-feature-gap/issues/159-gate-merge-closed-perf-and-proptest-into-branch.md):

- **Rule 4 + `gcode-postprocess-plugin` world.** The legacy draft placed `PressureEqualizer` as a host special case inside `DefaultGCodeEmitter::emit_gcode` with three new typed `ResolvedConfig` fields (S8). That bypassed the modular post-processing pipeline. Ticket 159 merged `world gcode-postprocess-plugin` (`crates/slicer-schema/wit/root.wit`, including `slicer:postpass-gcode-postprocess/gcode-postprocess-module@1.0.0` and exporting `slicer:plugin-pages/pages@1.0.0`, `crates/slicer-schema/wit/deps/plugin-pages/plugin-pages.wit`, proven by `crates/slicer-runtime/tests/fixtures/plugin/gcode_stamp/src/lib.rs`). Seating `com.core.pressure-equalizer` here keeps all three keys **module-owned** (`pressure-equalizer.toml`, zero new `ResolvedConfig` or `HOST_RUNTIME_KEYS` entries), makes the smoother swappable/extensible by community plugins, and ships a `"status"` page through `slicer:plugin-pages/pages.page-data`.
- **Automatic estimator invalidation already exists.** `postpass_preserves_kinematics` (`crates/slicer-runtime/src/postpass.rs`) fingerprints `Move { x, y, z, e, f, role }` (including `f` and move count). When `pressure-equalizer` retimes `F` or splits a `Move`, the cached `GCodeEmit` estimate is invalidated automatically and `run.rs` re-runs `estimate_print` on the smoothed stream. When disabled (`slope == 0`), it returns input commands unchanged and `postpass_preserves_kinematics` stays `true`. Zero edits to `postpass.rs` or `estimator.rs` are needed.
- **WIT reality check on `overhang_quartile` / `erOverhangPerimeter`.** `gcode-move-cmd` (`crates/slicer-schema/wit/deps/postpass-gcode-postprocess/postpass-gcode-postprocess.wit`) carries `{ x, y, z, e, f, role }` — **not** `overhang_quartile`. Canonical `PressureEqualizer::adjust_volumetric_rate` (`PressureEqualizer.cpp`) checks `line.extrusion_role != ExtrusionRole::erOverhangPerimeter && line.extrusion_role != ExtrusionRole::erExternalPerimeter` (and skips `erBridgeInfill` and `erIroning`). Today `ExtrusionRole` (`crates/slicer-ir/src/slice_ir.rs`) has `OuterWall`, `BridgeInfill`, `InternalBridgeInfill`, `Ironing`, and does **not** have `OverhangPerimeter` (that is ticket [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md)). Rather than widening `gcode-move-cmd` for a non-canonical quartile field, this packet gates `extrusion_rate_smoothing_external_perimeter_only` on `ExtrusionRole::OuterWall` now and records ticket 189 as the carrier for `OverhangPerimeter` (Rule 9).
- **Zero padding twins.** None of the three keys appear in `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`).
- **No reserved DEV ID (S5).** The legacy draft's hardcoded `DEV-182` collides in `docs/DEVIATION_LOG.md`; re-derive the next free ID at implementation time only if a deviation row is actually filed.

## Scope

- **In:**
  - New core module crate `modules/core-modules/pressure-equalizer/` (id `com.core.pressure-equalizer`, stage `PostPass::GCodePostProcess`, `reads = ["GCodeIR"]`, `writes = ["GCodeIR"]`, `compatibility.before = ["com.core.machine-gcode-emit"]`).
  - Guest component targeting `slicer:root/gcode-postprocess-plugin` (`crates/slicer-schema/wit/root.wit`), implementing:
    - `slicer:postpass-gcode-postprocess/gcode-postprocess.run` (the `PressureEqualizer` algorithm), and
    - `slicer:plugin-pages/pages.page-data` (page `"status"` returning JSON with effective config, enabled state, and last-run smoothed/split move counts — exercisable via `pnp_cli` / `crates/slicer-wasm-host/src/plugin_pages.rs`).
  - Three module-declared config keys in `pressure-equalizer.toml` (`[config.schema]`, zero `ResolvedConfig` / `HOST_RUNTIME_KEYS` entries):
    - `max_volumetric_extrusion_rate_slope` (`float`, default `0.0`, `min = 0.0`)
    - `max_volumetric_extrusion_rate_slope_segment_length` (`float`, default `3.0`, `min = 0.5`, `max = 5.0`)
    - `extrusion_rate_smoothing_external_perimeter_only` (`bool`, default `false`)
  - Workspace registration (`Cargo.toml`, `crates/slicer-integrated-modules/{Cargo.toml,src/lib.rs}`, `crates/pnp-cli/Cargo.toml`) plus core-module census updates (matching the `fan-mover` registration pattern in `orca-feature-gaps_62_part-cooling-fan-family-and-fan-mover`).
- **Out (with Rule 9 carriers):**
  - `ExtrusionRole::OverhangPerimeter` arm of `extrusion_rate_smoothing_external_perimeter_only`: carried by ticket [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md). Once ticket 189 adds `OverhangPerimeter`, `pressure-equalizer` admits it through the existing `role` field with zero WIT bump.
  - Text-parsing (`GCodeReader` over strings) and one-layer lookbehind delay: intentionally not borrowed — the typed `GcodeCommand` stream removes lossy text re-parsing and sees the full stream.
  - `;_EXTRUDE_SET_SPEED` / `;_EXTRUDE_END` `adjustable_flow` marker dimmer: PnP has no sequential-object travel dimmer blocks; every non-skipped print move is adjustable.
  - Separate positive/negative slopes: canonical constructor sets both from the one `max_volumetric_extrusion_rate_slope` config key today.

## Depends on

None blocking. Coordinates with `orca-feature-gaps_25_spiral-vase-modes` (runs before `PostPass::GCodePostProcess`, matching canonical `generator & spiral_mode & pressure_equalizer & cooling & fan_mover & output`) and `modules/core-modules/machine-gcode-emit` (`compatibility.before = ["com.core.machine-gcode-emit"]`).

## Design notes

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM (new `pressure-equalizer` module): run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

### Key disposition table (Authoring Rules 1–6)

Zero declaration-only keys.

| Key | Owner / carrier | Canonical type / default / bounds | Canonical consumer (`OrcaSlicerDocumented`) | Padding twin |
| --- | --- | --- | --- | --- |
| `max_volumetric_extrusion_rate_slope` | `pressure-equalizer.toml` | `coFloat`, `0.0`, `min = 0` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `GCode::_do_export` (`GCode.cpp`); `PressureEqualizer::PressureEqualizer` (`PressureEqualizer.cpp`) | none |
| `max_volumetric_extrusion_rate_slope_segment_length` | `pressure-equalizer.toml` | `coFloat`, `3.0`, `min = 0.5`, `max = 5.0` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `PressureEqualizer::PressureEqualizer` / `output_gcode_line` (`PressureEqualizer.cpp`) | none |
| `extrusion_rate_smoothing_external_perimeter_only` | `pressure-equalizer.toml` | `coBool`, `false` | `PrintConfigDef::init_fff_params` (`PrintConfig.cpp`); `PressureEqualizer::adjust_volumetric_rate` (`PressureEqualizer.cpp`) | none |

### Canonical `PressureEqualizer` math (`PressureEqualizer.cpp`)

Carry the OrcaSlicer attribution header (`docs/ORCASLICER_ATTRIBUTION.md`) in `modules/core-modules/pressure-equalizer/src/lib.rs`:

1. **Master gate (`slope <= 0.0`):** return every input command verbatim without mutating `F` or splitting moves (`postpass_preserves_kinematics` stays `true`).
2. **Unit conversion:** `slope_mm3_per_min2 = slope * 60.0 * 60.0` (canonical `PressureEqualizer::PressureEqualizer`).
3. **Extrusion-mode tracking:** `crates/slicer-wasm-host/src/dispatch.rs` bridges `GCodeCommand::ExtrusionMode` to `GcodeCommand::Raw("M82")` / `Raw("M83")`. Track `absolute_e` from those lines (defaulting to relative if unseen) so `dE` per move is exact in both modes.
4. **Skip list (`PressureEqualizer::adjust_volumetric_rate`):**
   - Skip travels (`ExtrusionRole::Custom("Travel")`), retracts, unretracts, fan/temp/toolchange/comment/raw commands.
   - Skip `BridgeInfill` and `Ironing` (canonical `erBridgeInfill`, `erIroning`; note `m_max_volumetric_extrusion_rate_slopes[erIroning]` is also zeroed in ctor).
   - When `extrusion_rate_smoothing_external_perimeter_only == true`, skip every role except `OuterWall` (and `OverhangPerimeter` once ticket 189 adds it).
   - Break look-back window across non-extruding travel gaps `> max_ignored_gap_between_extruding_segments` (`3.0` mm); cap look-back at `max_look_back_limit = 128` moves.
5. **Forward/backward limiter:** compute each move's volumetric rate `r = (dE_mm * filament_area) / dt_min` (or proportional directly via `dE / dt_min` when filament diameter is uniform — read `filament_diameter` or emit `f_new = f_orig * (r_limited / r_orig)` which cancels constant cross-section, wait: verify multi-diameter or cross-section-weighted `r` against `PressureEqualizer.cpp` during implementation). Limit `|r_end - r_start| / dt` to `slope_mm3_per_min2`.
6. **Splitting and trivial floor (`PressureEqualizer::output_gcode_line`):**
   - `NON_TRIVIAL_RATE_DELTA = 10` (mm³/min).
   - If `n_segments == 1` or `delta_volumetric_rate < NON_TRIVIAL_RATE_DELTA`, emit a single `Move` with adjusted `F` (no split).
   - Otherwise test accel-then-decel peak feasibility (`sloped_extrusion` vs `max_sloped_extrusion` with minimum steady segment `m_max_segment_length`); fall back to single-slope splitting when peak is infeasible or trivial.
   - Every split interpolates `(x, y, z, e)` monotonically in stream order and **conserves total `E` exactly**.
7. **F-only invariant:** never alter total `E` of any move or split group; never alter travel, retract, unretract, fan, temperature, or comment commands.
8. **Ordering relative to `machine-gcode-emit`:** declare `compatibility.before = ["com.core.machine-gcode-emit"]` in `pressure-equalizer.toml`. Confirm in Step 1 that `build_intra_stage_dag` (`crates/slicer-scheduler/src/dag.rs`) honors `compatibility.before` on `PostPass::GCodePostProcess` cleanly alongside the existing `is_postpass_filter_stage` chain!

### `slicer:plugin-pages@1.0.0` status page

- Export `slicer:plugin-pages/pages.page-data(page_id, request) -> result<string, string>` (world `slicer:root/gcode-postprocess-plugin` in `crates/slicer-schema/wit/root.wit`).
- Support `page_id == "status"`: return compact JSON `{ "module": "com.core.pressure-equalizer", "enabled": <bool>, "slope": <f32>, "segment_length": <f32>, "external_only": <bool> }`. Unknown `page_id` returns `Err("unknown page ...")`.
- Verify via `crates/slicer-wasm-host/src/plugin_pages.rs` (`invoke_plugin_page` / real `.wasm` instantiation matching `crates/slicer-runtime/tests/fixtures/plugin/gcode_stamp`).

### Recorded divergences

- **Full typed stream instead of text re-parsing + 1-layer delay.**
- **Always-on `adjustable_flow`** (no `;_EXTRUDE_SET_SPEED` sequential-object dimmer).
- **`OverhangPerimeter` awaits ticket 189** (`OuterWall` gated today; zero WIT change needed when 189 lands).
- **Enforced canonical bounds (`min 0`, `0.5..=5.0`)** via manifest schema validation (canonical mins/maxes are GUI hints), and `extrusion_rate_smoothing_external_perimeter_only` is read as a strict `ConfigValue::Bool` variant rather than through `ConfigView::require_bool`, so a CLI bool spelling (`"yes"`) is a config defect instead of a silent truthy.
- **No `;_EXTRUDE_END` / `;_EXTRUDE_SET_SPEED` / `;_EXTERNAL_PERIMETER` marker lines** are emitted: the typed `GcodeCommand` stream carries no in-band markers, and nothing downstream reads them.
- **Volumetric rate without the filament cross-section**: every consumer divides by the same per-line rate, so a constant `A_filament` cancels exactly; per-tool `filament_diameter` vectors are not modeled.


## OrcaSlicer references

Read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (cite by file + function only):

- `src/libslic3r/PrintConfig.cpp` `PrintConfigDef::init_fff_params`: declarations, defaults, and bounds for all three keys.
- `src/libslic3r/GCode.cpp` `GCode::_do_export`: equalizer construction gate (`max_volumetric_extrusion_rate_slope.value > 0`).
- `src/libslic3r/GCode.cpp` `GCode::process_layers`: pipeline order (`generator & spiral_mode & pressure_equalizer & cooling & fan_mover & output`).
- `src/libslic3r/GCode/PressureEqualizer.cpp`:
  - `PressureEqualizer::PressureEqualizer`: `slope * 60.0 * 60.0`, `m_max_segment_length`, `m_extrusion_rate_smoothing_external_perimeter_only`, ironing zeroing, `m_filament_crossections`.
  - `PressureEqualizer::adjust_volumetric_rate`: skip list (`erBridgeInfill`, `erIroning`, external-only gate on `erOverhangPerimeter` / `erExternalPerimeter`), `max_look_back_limit = 128`, `max_ignored_gap_between_extruding_segments = 3`.
  - `PressureEqualizer::output_gcode_line`: `NON_TRIVIAL_RATE_DELTA = 10`, segment splitting, accel-then-decel peak test, single-slope fallback.

## Acceptance criteria

Every test follows `docs/22_test_quality.md`: independent hand-derived oracle citing `PressureEqualizer.cpp`, nonempty populations, negative controls, no silent skips.

- **AC-1** Manifest schema: `pressure-equalizer.toml` declares `PostPass::GCodePostProcess`, `reads = ["GCodeIR"]`, `writes = ["GCodeIR"]`, `compatibility.before = ["com.core.machine-gcode-emit"]`, and all three keys with exact canonical types/defaults/bounds. `cargo test -p pressure-equalizer --test pressure_equalizer_config_schema_tdd`
- **AC-2** Disabled identity (`slope = 0`): with default config (and also with explicit `slope = 0.0`, `segment_length = 1.0`, `external_only = true`), `run_gcode_postprocess` returns the mixed-role stream verbatim — identical command count, `F`, and `E`. `postpass_preserves_kinematics` returns `true`. `cargo test -p pressure-equalizer --test pressure_equalizer_tdd -- default_and_zero_slope_are_identity`
- **AC-3** Transition retiming (`slope = 5.0`): on a high-flow → low-flow transition fixture (fast wide `OuterWall` into slow narrow `SparseInfill`), at least one move's `F` is rewritten downward, total `E` is conserved within `1e-5` mm, and travels/retracts/comments are untouched. Both `M83` (relative) and `M82` (absolute) `Raw` mode headers work identically. `cargo test -p pressure-equalizer --test pressure_equalizer_tdd -- slope_limit_retimes_transition`
- **AC-4** Skip list & `external_only` gate: `BridgeInfill` and `Ironing` are never retimed even when `external_only = false`. When `external_only = true`, `InnerWall` and `SparseInfill` are untouched while `OuterWall` transitions are retimed. `cargo test -p pressure-equalizer --test pressure_equalizer_tdd -- skip_list_and_external_only_gate`
- **AC-5** Segment splitting & trivial floor: on a long straight move transitioning across a steep volumetric step, `segment_length = 1.0` emits strictly more `Move` commands than `segment_length = 5.0`, both conserve total `E`, and a delta below `NON_TRIVIAL_RATE_DELTA` (`10` mm³/min) emits one unmodified-count move. `cargo test -p pressure-equalizer --test pressure_equalizer_tdd -- segment_length_and_trivial_floor`
- **AC-6** Guest WASM + `gcode-postprocess-plugin` + `slicer:plugin-pages@1.0.0`: the compiled `pressure-equalizer.wasm` component (a) passes native/WASM parity through `PostPass::GCodePostProcess` and invalidates the cached `GCodeEmit` estimate when `slope > 0`, and (b) answers `slicer:plugin-pages/pages.page-data("status", "{}")` with valid JSON and rejects unknown page IDs with `Err`. `cargo test -p slicer-runtime --test contract -- integrated_parity_pressure_equalizer` and `cargo test -p slicer-runtime --test contract -- plugin_pages_pressure_equalizer`
- **AC-N1** Bounds and type rejection: `max_volumetric_extrusion_rate_slope = -1.0`, `max_volumetric_extrusion_rate_slope_segment_length = 0.4` or `5.1`, and `extrusion_rate_smoothing_external_perimeter_only = "yes"` each fail validation. `cargo test -p pressure-equalizer --test pressure_equalizer_tdd -- rejects_out_of_range_and_bad_types`
- **AC-N2** Scheduler ordering & core-module contract: `com.core.pressure-equalizer` runs before `com.core.machine-gcode-emit` on `PostPass::GCodePostProcess` without `CyclicDependency`, and passes `core_module_ir_access_contract_tdd`. `cargo test -p slicer-scheduler --test scheduler_contract -- core_module_ir_access_contract_tdd`

## Verification

Run each `cargo test` with `mkdir -p target && <cmd> 2>&1 | tee target/test-output.log` and confirm non-zero pass count via `rg 'test result: ok\. [1-9]' target/test-output.log` (never `| grep -E '^test result'` or `| tail -5`).

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask check-literals`
- `cargo xtask check-fmt`
- `cargo xtask check-test-quality`
- `cargo xtask gen-config-docs --check`
- `cargo xtask build-guests --check` (exit `0`; rebuild with `cargo xtask build-guests` after creating/editing the guest)
- `cargo test -p pressure-equalizer 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-runtime --test contract -- integrated_parity_pressure_equalizer plugin_pages_pressure_equalizer 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-scheduler --test scheduler_contract -- core_module_ir_access_contract_tdd 2>&1 | tee target/test-output.log`
- `cargo test -p slicer-integrated-modules 2>&1 | tee target/test-output.log`
- `cargo xtask dist --edition integrated --debug`

### Rule 8 live differential closure plan (at `/swarm` closure)

Compare `pnp_cli slice --module-dir modules/core-modules` against installed `C:\Program Files\OrcaSlicer\orca-slicer.exe` using `target/orca-vendor` presets (`prepare_orca_vendor.ps1 -RepoRoot <abs path>`). Synthetic model: stepped speed/width test block transitioning between fast wide outer wall and slow narrow infill (plus bridge/ironing layer).

| Case | CLI overrides | Expected comparison |
| --- | --- | --- |
| Disabled default | `--max_volumetric_extrusion_rate_slope=0` | Byte-identical to baseline without smoother |
| Active smoothing | `--max_volumetric_extrusion_rate_slope=5 --max_volumetric_extrusion_rate_slope_segment_length=3` | Transition `F` ramps smoothly downward/upward; total `E` matches unsmoothed within `1e-2` mm |
| Segment length | `--max_volumetric_extrusion_rate_slope=5 --max_volumetric_extrusion_rate_slope_segment_length=1` vs `=5` | Strictly more `G1` lines over transition at `1` than `5` |
| External-only gate | `--max_volumetric_extrusion_rate_slope=5 --extrusion_rate_smoothing_external_perimeter_only=1` | Inner-wall and sparse-infill `F` unchanged; outer-wall `F` retimed |
| Bridge & ironing skip | `--max_volumetric_extrusion_rate_slope=5 --extrusion_rate_smoothing_external_perimeter_only=0` | `;TYPE:Bridge` and `;TYPE:Ironing` moves keep unsmoothed `F` |

Paste command, binary version, and per-case table into the closure record. If installed binary and `OrcaSlicerDocumented` disagree, record both and file a ticket (Rule 8).

## Docs impact

- `docs/15_config_keys_reference.md`: regenerate with `cargo xtask gen-config-docs` (picks up all three keys from `pressure-equalizer.toml`).
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and `05-asset-packet-list.md`: update owner from `crates/slicer-gcode` to `com.core.pressure-equalizer` (`PostPass::GCodePostProcess` / `gcode-postprocess-plugin`).

## Open questions

None blocking. Follow-up carrier for `ExtrusionRole::OverhangPerimeter` is ticket [189](../../specs/orca-feature-gap/issues/189-implement-canonical-overhang-wall-geometric-split.md).

## Closure record (Rule 8 live differential + gates)

Run on 2026-12-28 in worktree `pinch_n_print_cli_3`, branch `pkt/36-next`.

### Binaries

| Tool | Version | Invocation form |
| --- | --- | --- |
| `pnp_cli` (debug) | `pnp_cli 0.1.0` | `pnp_cli slice --model <stl> --config <json> --module-dir modules/core-modules --output <gcode> --no-progress-events` |
| OrcaSlicer | `2.5.1` (from the generated G-code header) | `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --logfile <log> --outputdir <dir> <stl>` |

OrcaSlicer vendor tree: `target/orca-vendor` (`prepare_orca_vendor.ps1` output already present; the rig's pinned presets are `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`, `BBL/filament/Generic PLA.json`). The three keys were injected by patching the process preset in place (`"max_volumetric_extrusion_rate_slope": "5"`, `..._segment_length: "3"`, `extrusion_rate_smoothing_external_perimeter_only: "0"`); the file was restored from `target/pkt36/x1c_original.json` afterwards, so the vendor tree is unchanged.

### Model and configs

- `target/pkt36/make_model.py` → `target/pkt36/step_block.stl`: a 40 x 40 x 8 mm body, two 8 x 8 x 16 mm pillars, and a 40 x 8 x 2 mm slab bridging the 24 mm gap (48 triangles). Layers produce `;TYPE:Outer wall`, `Inner wall`, `Sparse infill`, `Internal solid infill`, `Internal Bridge`, `Top surface`, `Bridge`, `Ironing`, `Skirt`, `Brim`.
- Config B (`target/pkt36/base.json`, `wall_loops = 2`): outer wall 0.6 mm / 200 mm·s⁻¹, inner wall 0.45 mm / 120 mm·s⁻¹, sparse infill 0.4 mm / 30 mm·s⁻¹, `ironing_type = top`.
- Config A (`target/pkt36/A_base.json`, `wall_loops = 1`): same speeds/widths but the outer wall is *contiguous* with the shell fill (measured gap 1.26–1.37 mm < the 3 mm window), which is what makes the outer-wall retiming observable. `inner_wall` cannot appear at `wall_loops = 1`; the inner-wall arm of case 4 is measured on config B.

### Per-case results

| Case | CLI overrides (Pnp) | Observed (Pnp, config A unless noted) | OrcaSlicer 2.5.1 cross-check |
| --- | --- | --- | --- |
| Disabled default | `--config base.json` (slope `0`) | Byte-identical to the pre-module slice except the three `; <key> = <value>` config-comment lines the serializer emits for every declared module key (`cmp` first difference at line 17519; 17900 → 17903 lines, all three lines are config comments). Config B, baseline captured at `be21b5577` with `modules/core-modules/pressure-equalizer` moved aside. | `; max_volumetric_extrusion_rate_slope = 0`, 11656 `G1` lines, 47 distinct `F` values |
| Active smoothing | slope `5`, segment `3` | `Outer wall` goes from 2 distinct `F` (8150.04, 12000) to **112** distinct values spanning 900…12000, i.e. a monotone ramp: 974 outer-wall moves instead of 840. `Sparse infill` gains one retimed 1500 line. Total `E` 2573.358560 → 2573.358500 mm (\|Δ\| = 6.0e-5 mm, tolerance 1e-2). | slope `5`: 11864 `G1` lines, **96** distinct `F`; `Outer wall` 18 → **58**, `Inner wall` 17 → 30, `Sparse infill` 12 → 19 |
| Segment length | slope `5`, segment `1` vs `5` | `Outer wall` move count **1244 at 1 mm** vs **912 at 5 mm** (974 at 3 mm) → strictly more over the transition. Total `E` 2573.357730 / 2573.358640 mm, both within 1e-3 of the unsmoothed 2573.358560. | not driven (canonical CLI has no per-key override) |
| External-only gate | slope `5`, segment `3`, `extrusion_rate_smoothing_external_perimeter_only = 1` | `Outer wall` still retimed (same 112-value ramp, 974 moves); `Sparse infill` back to the single 1800 value; `Top surface`, `Bridge`, `Ironing` identical to the unsmoothed run. Config B: the gated slice is line-for-line identical to the disabled slice (17903 lines). | not driven |
| Bridge & ironing skip | slope `5`, segment `3`, gate `0` | `Bridge` `F` multiset `{1500 x31}` and `Ironing` `{1200 x1660, 1800 x240}` are identical to the unsmoothed run while the neighbouring `Sparse infill` line is retimed — the module is live in that region and still refuses those roles. | `Bridge` `F` set `{3000.0, 30000.0}` identical at slope `0` and slope `5` (the rig's preset has ironing off, so no `; FEATURE: Ironing` region exists) |

### Interpretation

- Canonical and the port agree on direction and on the skip list: retiming appears on walls/infill and never on `Bridge`/`Ironing`.
- Canonical OrcaSlicer additionally retimes `Inner wall`/`Sparse infill` on this model; PnP does not on config B, because PnP's outer-wall loop ends at one corner and the inner-wall loop starts at the opposite corner, so the intervening reposition move is 55 mm of XY travel. Canonical `PressureEqualizer::advance_segment_beyond_small_gap` deliberately ends the pressure window there (`max_ignored_gap_between_extruding_segments = 3` mm), i.e. PnP is applying the same rule to a different path order rather than diverging from it. On config A (`wall_loops = 1`, gap 1.3 mm) the same transition is inside the window and the port retimes it. No ticket is needed: this is geometry/ordering, not a canonical disagreement.
- `E` conservation: the port keeps `Move.e` absolute and re-emits the final segment on the exact original end point, so the total is conserved to 6e-5 mm. Canonical's text path rounds every emitted `E` to five decimals and loses 3.48 mm over ~12k moves on the same model — a formatting artefact, not a behavioural difference, and not reproduced here.
- Pre-existing noise: `machine-gcode-emit` emits `ERR_MALFORMED_LAYER_MARKER` warnings because its own `M73` pair lands between `;LAYER_CHANGE` and `;Z:`. Measured identically on the pre-module baseline (68 warnings, both runs), so it is unrelated to this packet.

### Gate verdicts (all exit 0)

| Gate | Result |
| --- | --- |
| `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` | fresh, exit 0 (63 guests) |
| `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` | regenerated; 3 keys added to `docs/15_config_keys_reference.md` |
| `cargo build --workspace` | ok |
| `cargo check --workspace --all-targets` | ok |
| `cargo check --target wasm32-unknown-unknown -p pnp-wasm` | ok |
| `cargo clippy --workspace --all-targets -- -D warnings` | clean |
| `cargo xtask check-literals` | 0 violations (watchlist 250 types) |
| `cargo xtask check-test-quality` | 0 findings (enforce mode) |
| `cargo xtask check-fmt` | 93 packages clean |
| `cargo test -p pressure-equalizer` | 8 passed (1 lib + 2 schema + 5 tdd) |
| `cargo test -p slicer-runtime --test contract -- integrated_parity_pressure_equalizer plugin_pages_pressure_equalizer` | 2 passed |
| `cargo test -p slicer-scheduler --test scheduler_contract -- core_module_ir_access_contract_tdd` | 11 passed |
| `cargo test -p slicer-scheduler` | 288 passed, 0 failed |
| `cargo test -p slicer-integrated-modules --features integrated-all` | 5 passed (roster now 43 modules) |
| `cargo xtask dist --edition integrated --debug` | staged `target/dist/integrated/pnp_cli` |

Seven `slicer-runtime` contract tests are red **independently of this packet**: `raft_object_bottom_tdd::object_bottom_predicates_are_raft_aware`, both `infill_postprocess_contract_tdd` cases, `integrated_parity_traditional_support`, `resolved_config_view_tdd::{guest_config_literal_fallback_census_is_zero, guest_config_reads_are_declared}`, and `wit_single_source_tdd::host_bindgen_paths_target_shared_root`. Each was re-run with this packet's tracked changes stashed at `be21b5577` and failed identically; the whole `slicer-runtime --test contract` binary is 328 passed / 7 failed before and after.

### In-tree infrastructure change required by AC-N2

`build_intra_stage_dag` (`crates/slicer-scheduler/src/dag.rs`) gave a mutual `GCodeIR` read-modify-write pair on `PostPass::GCodePostProcess` one synthetic `IrWriteRead` chain edge from the `CoreFirst` lexical tie-break (`com.core.machine-gcode-emit` < `com.core.pressure-equalizer`). Combined with `compatibility.before = ["com.core.machine-gcode-emit"]` that is a 2-cycle: the module tree then fails to load at all (`failed to load modules … contains a dependency cycle`, reproduced on the pre-patch build). The fix is `soft_order_declares_pair` (`crates/slicer-scheduler/src/dag.rs`): an explicit `compatibility.before` / `after` declaration already orders the pair, so no synthetic chain edge is emitted for it. It is applied at all four mutual-RMW sites (`build_intra_stage_dag`, `build_global_dag`, the `slicer-scheduler` instrumentation mirror and the `slicer-runtime` instrumentation mirror) and pinned by `pressure_equalizer_runs_before_machine_gcode_emit_without_a_cycle`, with a negative control for the undeclared lexical order.

`SHARED_PACKAGES` (`xtask/src/wit_verify.rs`) also gained `slicer:plugin-pages`: a `gcode-postprocess-plugin` component exports both its stage interface and `plugin-pages`, and without the entry `resolve_stage_from_world` reports the embedded world as ambiguous and `build-guests --check` fails.
