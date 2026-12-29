---
status: implemented
packet: orca-feature-gaps_29_printer-timing-emitter
legacy_id: 283-printer-timing-emitter (P49)
task_ids: []
backlog_source: docs/07_implementation_status.md
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 56 (P49).
---

# Packet Contract: orca-feature-gaps_29_printer-timing-emitter

## Goal

Make `machine_load_filament_time`, `machine_unload_filament_time`, `machine_tool_change_time`, and `time_cost` drive host-side print-time estimation and footer statistics at parity with canonical `GCodeProcessor::process_filament_change` and `GCode::update_print_estimated_stats`.

## Scope Boundaries

P49 is four Tier B keys owned by the host emitter (`crates/slicer-gcode`). All four are zero-occurrence in `crates/`, `modules/`, and `xtask/`; the packet builds the missing decision points inside the print-time estimator (`estimate_command_deltas`'s `ToolChange` arm, today count-only) and the footer stats block (`filament_stats_comment_block`) as scalar-global `ResolvedConfig` fields in the adjacent machine-key shape (`cli_opt @printer`, `Option<f32> = None`). No new module, no IR/WIT change, no per-tool vector model (canonical declares all four scalar `coFloat`; the ticket-125 ruling is not engaged).

## Prerequisites and Blockers

- Depends on: none. No adjacent draft packet shares a code surface (`filament_cost` is Tier D deferred — this packet builds printer-cost only, not the canonical filament-cost total).
- Unblocks: nothing downstream. P49 closes alone.
- Activation blockers: none. All symbols below are live on HEAD (verified 2026-09-07); DEV-175 is the next collision-free ID (LOG + packets max DEV-174; drafts 276/277/281 propose DEV-171/172/173 and 282 proposes DEV-174).

## Acceptance Criteria

- **AC-1. Given** a default config, **when** the emitter schema is inspected, **then** `machine_load_filament_time`, `machine_unload_filament_time`, `machine_tool_change_time` (seconds) and `time_cost` (money/h) are declared as scalar-global `ResolvedConfig` fields defaulting to effective `0.0`, with matching `docs/config/host-keys.toml` `[resolved_config]` rows. | `cargo test -p slicer-gcode --test printer_timing_stats_tdd schema_declares_four_keys 2>&1 | tail -5`
- **AC-2. Given** default config (all four unset), **when** a multi-tool `GCodeIR` stream is estimated, **then** `total_time_s`, the per-command elapsed timeline, the footer comment block, and the CONFIG_BLOCK are byte-identical to HEAD (unset `None` is omitted from `to_config_map`, so no padding-twin shadowing is needed and none is added). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd default_path_is_identity 2>&1 | tail -5`
- **AC-3. Given** `machine_load_filament_time = 2.0`, `machine_unload_filament_time = 3.0`, `machine_tool_change_time = 5.0`, **when** a stream with exactly one `ToolChange` is estimated, **then** `total_time_s` exceeds the unset-config total by exactly `10.0` seconds (plain-sum PnP simplification of the canonical conditional table — DEV-175(a)). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd toolchange_adds_configured_sum 2>&1 | tail -5`
- **AC-4. Given** the AC-3 config, **when** the elapsed timeline is built, **then** every per-command elapsed value at and after the `ToolChange` index is shifted by exactly `10.0` seconds relative to the unset run (M73 `R`/`S` remaining minutes move with the estimate). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd elapsed_shifts_after_toolchange 2>&1 | tail -5`
- **AC-5. Given** `time_cost = 36.0` and a print whose estimated total is `T` seconds, **when** the footer stats block is built, **then** it contains a printer-cost line whose value equals `36.0 * T / 3600.0` formatted to two decimals (canonical `update_print_estimated_stats` formula verbatim). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd printer_cost_line_value 2>&1 | tail -5`
- **AC-6. Given** `time_cost` unset (default), **when** the footer stats block is built, **then** it contains no cost line (canonical emits no printer-cost footer label — the label is PnP-invented, DEV-175(b)). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd no_cost_line_at_default 2>&1 | tail -5`
- **AC-7. Given** the generated config reference, **when** inspected after `cargo xtask gen-config-docs`, **then** the four keys appear with effective default `0.0` and no new default-deviation row (DEV-175 is a behaviour record, not a default mismatch). | `cargo test -p slicer-runtime --test unit host_keys_doc_lock 2>&1 | tail -3`

## Negative Test Cases

- **AC-N1. Given** any of the three timing keys negative (e.g. `machine_tool_change_time = -1.0`), **when** the emitter resolves, **then** the slice is rejected with a stable validation error (min-0 enforcement; canonical never enforces — DEV-175(c)). | `cargo test -p slicer-gcode --test printer_timing_stats_tdd negative_time_rejected 2>&1 | tail -5`
- **AC-N2. Given** `time_cost = -5.0`, **when** the emitter resolves, **then** the slice is rejected with a stable validation error. | `cargo test -p slicer-gcode --test printer_timing_stats_tdd negative_time_cost_rejected 2>&1 | tail -5`
- **AC-N3. Given** the packet lands, **when** `ORCA_CONFIG_PADDING` in `crates/slicer-gcode/src/serialize.rs` is inspected, **then** no timing/cost row was added (rule 2: padding is never evidence; unset keys are omitted from the resolved config, set keys thread via `to_config_map`). | `rg -q 'machine_load_filament_time|machine_tool_change_time|machine_unload_filament_time|time_cost' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-gcode --test printer_timing_stats_tdd 2>&1 | tail -5`

## Authoritative Docs

- `docs/00_project_overview.md` - delegated SUMMARY (modular pipeline + community extensibility constraints on emitter changes)
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` - direct range read of P49 rows only (tier B, owner `crates/slicer-gcode (estimator.rs)`)
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` - direct range read of P49 section only (4-key membership)

## Doc Impact Statement (Required)

- `docs/15_config_keys_reference.md` section "Host keys" - `rg -q 'machine_tool_change_time' docs/15_config_keys_reference.md`
- `docs/config/host-keys.toml` section "[resolved_config]" - `rg -q 'machine_tool_change_time' docs/config/host-keys.toml`
- `docs/DEVIATION_LOG.md` section "DEV-175" - `rg -q 'DEV-175' docs/DEVIATION_LOG.md`

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params`: the four declarations (all `coFloat`, default `0.0`; already grounded at authoring)
- `OrcaSlicerDocumented/src/libslic3r/GCode/GCodeProcessor.cpp` — `GCodeProcessor::process_filament_change` (both overloads): the conditional per-change time composition quoted in `design.md`
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` — `GCode::update_print_estimated_stats`: the `time_cost * normal_print_time / 3600.0` printer-cost addition (already grounded verbatim at authoring)

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Implementation closure record (2026-12-29)

Implemented on branch `pkt/29-printer-timing-emitter`, based on `master` `0fd9ea2a4` (`git status --short` clean after the closure commit). Frontmatter `status` set to `implemented`.

### Implemented surface

- `crates/slicer-ir/src/resolved_config.rs`: added four `cli_opt @printer` scalar-global `Option<f32> = None` fields using `extract_float_or_first`: `machine_load_filament_time`, `machine_unload_filament_time`, `machine_tool_change_time`, `time_cost`. Added them to `host_key_denied_scopes` under `WHOLE_PRINT_ONLY_SCOPES` and to the `WHOLE_PRINT_ONLY_HOST_KEYS` scope-eligibility roster. The macro-generated `to_config_map` omits each key while `None` and emits it when set; no padding twin exists.
- `crates/slicer-gcode/src/estimator.rs`: added `EstimatorLimits::toolchange_time_s` (default `0.0`), populated in `EstimatorLimits::from_config` as `machine_load_filament_time + machine_unload_filament_time + machine_tool_change_time` (`unwrap_or(0.0)` each; DEV-260(a)). `collect_segments` records a positive charge on each `GCodeCommand::ToolChange` command index; `estimate_print` adds the charges to `total_time_s` and `estimate_print_with_elapsed` adds each charge to its command slot before the cumulative pass, shifting every per-command elapsed value (and therefore M73 `P/Q/R/S`) at and after the `ToolChange` by the exact sum.
- `crates/slicer-gcode/src/m73.rs`: preserved `filament_stats_comment_block` unchanged as a zero-cost wrapper and added `filament_stats_comment_block_with_time_cost(estimate, densities, costs, time_cost)`. When `time_cost > 0.0` it appends `; printer cost = {time_cost * (total_time_s / 3600.0):.2}` immediately before `; estimated printing time (normal mode)` (canonical `GCode::update_print_estimated_stats` arithmetic verbatim; PnP-invented label and no filament-cost total fold are DEV-260(b)/(d)).
- `crates/slicer-gcode/src/emit.rs`: added `validate_printer_timing_costs` as a fail-closed preflight in `emit_from_reconciled_layers`, rejecting any configured negative or non-finite value of the four keys with `GCodeEmitError::Config` prefixed by the stable code `PRINTER_TIMING_NEGATIVE` (from `crates/slicer-gcode/src/error.rs`, re-exported in `crates/slicer-gcode/src/lib.rs`) and naming the key; wired the footer call to `filament_stats_comment_block_with_time_cost` with `time_cost.unwrap_or(0.0)`.
- Tests: new auto-discovered `crates/slicer-gcode/tests/printer_timing_stats_tdd.rs` (9 tests: `schema_declares_four_keys`, `default_path_is_identity`, `toolchange_adds_configured_sum`, `elapsed_shifts_after_toolchange`, `printer_cost_line_value`, `no_cost_line_at_default`, `negative_time_rejected`, `negative_time_cost_rejected`, `padding_has_no_timing_or_cost_entries`). Extended `crates/slicer-ir/tests/resolved_config_eq_hash_cover_tdd.rs` mutate table for the four new `Option<f32>` fields and `crates/slicer-config/tests/scope_eligibility_tdd.rs` AC-1 whole-print-only roster; added four `unwrap_or(0.0)` arms to `resolved_num` in `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`.
- Docs: added four `[resolved_config]` mirror rows (default `0.0`, range `>= 0`, canonical provenance and DEV-260 notes) to `docs/config/host-keys.toml`; regenerated `docs/15_config_keys_reference.md` via `cargo xtask gen-config-docs`; filed `DEV-260` in `docs/DEVIATION_LOG.md` with clauses (a)-(d).

### Drift reconciled against current `master`

- **`DEV-175` already occupied.** On current `master`, `docs/DEVIATION_LOG.md` already carries `DEV-175` (packet 226 authored-coloring carrier). Re-derived the maximum over `docs/DEVIATION_LOG.md` plus every `docs/spec_packets/**/*.md` at implementation: max `DEV-259` in the log (packets max `DEV-255`), so this packet filed the next free id `DEV-260` and all implementation comments/doc rows cite `DEV-260`. The packet's authoring references to `DEV-175` are retained as historical packet text and map to `DEV-260` (a)/(b)/(c)/(d).
- **`estimate_command_deltas` does not exist on current `master`.** The estimator is now `collect_segments` + `estimate_print` / `estimate_print_with_elapsed` (`crates/slicer-gcode/src/estimator.rs`). The per-`ToolChange` charge is threaded through `EstimatorLimits::toolchange_time_s` (populated by `EstimatorLimits::from_config`) rather than a separate `TimingCosts` view; both public estimator entry points share `collect_segments`, so direct estimator tests and the emitter path agree. Existing `estimate_print` / `estimate_print_with_elapsed` signatures are unchanged.
- **`ResolvedConfig::to_config_map` and its Option loop are now macro-generated.** The current file uses `declare_resolved_config!` with a per-`cli_opt` `map_arms` emission loop and generated `Default`/`PartialEq`/`Hash`; adding the four `cli_opt` rows was sufficient (no hand-written map loop edit, and `legacy_to_config_map` is unchanged). The new `Option<f32>` fields required the `resolved_config_eq_hash_cover_tdd` mutate-table extension above; all other `ResolvedConfig` literal sites already use FRU / `..Default::default()` and compile unchanged.
- **`HOST_RUNTIME_KEYS` count unchanged at 206.** Current `master`'s `registry_census_tdd` pins `HOST_RUNTIME_KEYS.len() == 206` (the packet closure template's 202 was older); this packet adds four DSL `cli_opt` rows on `ResolvedConfig::host_config_keys()` only, so `HOST_RUNTIME_KEYS` is untouched and the census test passes. `gen-config-docs` reports 228 host keys after regeneration (754 module keys, 34 Orca deviations, no new default-deviation row).
- **`ORCA_CONFIG_PADDING` location and honest absence.** The padding table lives in `crates/slicer-gcode/src/compat/orca.rs` (re-exported through `compat::ORCA_CONFIG_PADDING` / `serialize::config_block_padding_rows`), not inside `crates/slicer-gcode/src/serialize.rs`; the packet's AC-N3 static `rg` check over `serialize.rs` passes (exit 0), and `padding_has_no_timing_or_cost_entries` pins the live padding accessor for all four keys. No row was added or removed.
- **Scope policy drift (`denied_scopes`).** The packet's `denied_scopes = ["extruder", "tool"]` shorthand is the object/region-capable policy used by e.g. `interface_shells`; the adjacent machine/emitter keys use `WHOLE_PRINT_ONLY_SCOPES` = `["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]`, which also satisfies the rule that a `tool` denial names `extruder` too. The four keys therefore carry `WHOLE_PRINT_ONLY_SCOPES`; both scope-eligibility test rosters were extended in lockstep (`crates/slicer-ir/src/resolved_config.rs` unit test and `crates/slicer-config/tests/scope_eligibility_tdd.rs`).
- **Footer signature stability.** `filament_stats_comment_block` keeps its three-argument signature and byte-identical default output; the time-cost parameter lives on the new companion function, so `crates/slicer-gcode/tests/m73.rs` and all ticket-179 callers remain untouched and green.
- **Effective default shape.** The four `ResolvedConfig` fields are `Option<f32> = None`; `Option<f32>`'s `HostWireField::wire_default` is `None` in `host_config_keys()` while the TOML mirror + lock-test `unwrap_or(0.0)` arms pin the effective canonical default `0.0` (matching the adjacent `machine_max_*` machine-key shape; unset keys stay omitted from `to_config_map` so `CONFIG_BLOCK` is byte-stable).

### Rule 8 live differential (OrcaSlicer 2.5.1)

- **Oracle:** installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; emitted header `; generated by OrcaSlicer 2.5.1 on 2026-12-29 at 02:5x:xx`; canonical behavior read only through a read-only sub-agent from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`PrintConfig.cpp` `PrintConfigDef::init_fff_params`, `GCodeProcessor.cpp` `GCodeProcessor::process_filament_change` both overloads, `GCode.cpp` `GCode::update_print_estimated_stats`). Presets from `target/orca-vendor` (`BBL` stamp `02.08.00.16`): `Bambu Lab X1 Carbon 0.4 nozzle.json`, `0.20mm Standard @BBL X1C.json`, `Bambu PLA Basic @BBL X1C.json` (4 filament copies).
- **Model:** `resources/cube_4color.3mf` (4-tool painted cube, 125 layers). For Orca the scratch copy `target/scratch/pkt29/cube_4color_noproj.3mf` strips the embedded `Metadata/project_settings.config` / `slice_info.config` (otherwise Orca CLI rejects the embedded `post_process` array at `normative_check: postprocess not supported, array size 1`); the port used the original `resources/cube_4color.3mf`. Both sides passed explicit per-case timing/cost overrides so the 3MF's embedded Prusa timing defaults (`machine_load_filament_time=17`, `machine_unload_filament_time=16` in the original project settings) do not confound the comparison.
- **Command shape:** Orca `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<4x filament>" --arrange 1 --outputdir <dir> --enable-prime-tower=0 --single-extruder-multi-material=0 --gcode-comments=1 --logfile <dir>/orca.log [--machine-load-filament-time=<v> --machine-unload-filament-time=<v> --machine-tool-change-time=<v> --time-cost=<v>] target/scratch/pkt29/cube_4color_noproj.3mf`; port `target/debug/pnp_cli.exe slice --model resources/cube_4color.3mf --config <case>/port.json --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <case>/port.gcode` with baseline `{"layer_height":0.2,"initial_layer_print_height":0.2,"line_width":0.42,"enable_prime_tower":false,"filament_diameter":1.75}` plus per-case keys. Script/results (ignored, not committed): `target/scratch/pkt29/run_rule8.py`, `target/scratch/pkt29/results.json`.
- **Metrics:** Orca header `; model printing time: ...; total estimated time: ...` (seconds) and `^T<n>` count (`334`); port footer `; estimated printing time (normal mode) = ...` (seconds), `; printer cost = ...`, `M73 P0 R...` first marker, and `^T<n>` count (`337`). All cases exit 0 unless marked rejected.

| Case | Overrides (Orca / port) | OrcaSlicer 2.5.1 measured | Port measured | Verdict (status: implemented) |
|---|---|---|---|---|
| D1 baseline zeros | load 0 / unload 0 / toolchange 0 / cost 0 on both | model 7008 s, total 7415 s; 334 `T`; no printer cost footer | 2976 s (`49m 36s`); `M73 P0 R50`…`M73 P100 R0`; 337 `T`; no cost line | Implemented: both zero overrides leave timing identity (baseline); port base differs from Orca by pre-existing G-code/profile cadence, not by P49 |
| D2 load + unload | load 2 / unload 3 / toolchange 0 / cost 0 on both | model 8658 s (+1650 s = 330×5 s), total 9067 s (+1652 s); 334 `T`; no cost line | 4661 s (`1h 17m 41s`, +1685 s = 337×5 s); `M73 P0 R78`; 337 `T`; no cost line | Implemented: both charge load+unload per filament change; Orca charged 330 actual filament changes, port charges all 337 `ToolChange` commands (pre-existing 3-command count delta + DEV-260(a) uniform charge) |
| D3 load + unload + tool change | load 2 / unload 3 / toolchange 5 / cost 0 on both | model 8658 s, total 9067 s — identical to D2; `machine_tool_change_time=5` not charged for same-extruder filament swaps | 6346 s (`1h 45m 46s`, +3370 s = 337×10 s); `M73 P0 R106`; 337 `T`; no cost line | Implemented: canonical same-extruder branch adds unload+load only while port plain-sum adds `load+unload+tool_change` on every `ToolChange` — exactly DEV-260(a); direction and M73 shift match |
| D4 time cost | timing 0 / time_cost 36 on both | model 7008 s, total 7415 s unchanged; CONFIG_BLOCK `time_cost = 36`; no printer-cost footer label (only unchanged `; filament cost = 0.12, 0.08, 0.11, 0.04`) | 2976 s (`49m 36s`); `; printer cost = 29.76` (= `36 × 2976 / 3600`); `M73 P0 R50`; no timing shift | Implemented: canonical `time_cost * (normal_print_time/3600)` arithmetic matches; label is PnP-invented and canonical emits no printer-cost footer (DEV-260(b)) |
| D5 timing + cost | load 2 / unload 3 / toolchange 5 / time_cost 36 on both | model 8658 s, total 9067 s identical to D3 (cost does not change time); no printer-cost footer label | 6346 s (`1h 45m 46s`); `; printer cost = 63.46` (= `36 × 6346 / 3600`); `M73 P0 R106`; 337 `T` | Implemented: cost prices the post-charge total (toolchange seconds included) at the canonical formula; no filament-cost fold (DEV-260(b)/(d)) |
| D6 negative tool change time | `machine_tool_change_time = -1` on both | CLI rejects at parameter parse: `machine_tool_change_time: -1 not in range [0, 3.40282e+38]`; nonzero exit; no G-code | exit 1; `GCodeEmitError::Config` `PRINTER_TIMING_NEGATIVE: machine_tool_change_time must be finite and non-negative, got -1`; no G-code | Implemented: both reject the slice; port validates at emit preflight with the stable code (DEV-260(c); live 2.5.1 CLI range check observed in addition to the source `Config.cpp` non-enforcement recorded in DEV-260(c)) |
| D7 negative time cost | `time_cost = -5` on both | CLI rejects at parameter parse: `time_cost: -5 not in range [0, 3.40282e+38]`; nonzero exit; no G-code | exit 1; `GCodeEmitError::Config` `PRINTER_TIMING_NEGATIVE: time_cost must be finite and non-negative, got -5`; no G-code | Implemented: both reject the slice; port stable validation code (DEV-260(c)) |

**Rule 8 conclusion:** the two engines agree on default identity, load/unload direction and per-change magnitude, tool-change plain-sum/conditional divergence direction, timing/elapsed/M73 propagation, and the printer-cost arithmetic `time_cost * total_time_s / 3600.0` at two decimals; every observed quantitative difference is the recorded DEV-260(a)/(b)/(d) divergence (or the pre-existing 337-vs-334 `T` count), not a new defect. All cases are closed as `status: implemented`.

### Review artifacts and timing-header verification

Copied to `D:\slicerProject\review_artifacts\gcode\` (10 files, each 0.9-1.6 MB): `pkt29-default-port.gcode`, `pkt29-default-orca.gcode`, `pkt29-timing-load-unload-port.gcode`, `pkt29-timing-load-unload-orca.gcode`, `pkt29-timing-load-unload-toolchange-port.gcode`, `pkt29-timing-load-unload-toolchange-orca.gcode`, `pkt29-time-cost-port.gcode`, `pkt29-time-cost-orca.gcode`, `pkt29-timing-and-cost-port.gcode`, `pkt29-timing-and-cost-orca.gcode`.

Verified on every artifact: Orca files carry `; generated by OrcaSlicer 2.5.1 ...` and a clean `; model printing time: ...; total estimated time: ...` header; port files carry a clean `; estimated printing time (normal mode) = ...` footer, `M73 P0 R<minutes>` first / `M73 P100 R0` last markers with `M73 Q* S*` mirroring `M73 P* R*` at every marker (102 / 115 / 121 markers depending on timing case), no `NaN`/`Inf` tokens, exact config-block echo of the case's four keys, and `; printer cost = ...` only when `time_cost > 0` (`29.76` at default timing, `63.46` with the 10 s toolchange charge). `M73 P0 R` moves `50 -> 78 -> 106` across D1/D2/D3 exactly with the estimator's rounded total minutes.

### Gates (closing tree)

- `cargo xtask build-guests --sync-locks` — exit 0 (`synced 66 lockfile(s), skipped 27 root-workspace member(s)`; no lockfile content change left in `git status`); `cargo xtask build-guests` — exit 0 (`built 93 guest(s)`); `cargo xtask build-guests --check` — exit 0.
- `cargo xtask gen-config-docs` and `--check` — exit 0 (`754 module keys, 228 host keys, 34 Orca deviation(s)`).
- `cargo test -p slicer-gcode --test printer_timing_stats_tdd` — 9 passed, 0 failed.
- `cargo test -p slicer-gcode` — 33 binaries, 405 passed, 0 failed (includes `estimator` 12, `m73` 10, `gcode_emit_tdd`, all pre-existing suites).
- `cargo test -p slicer-config --test registry_assembly_tdd --test scope_eligibility_tdd --test registry_census_tdd` — 60 passed (34 + 10 + 16), 0 failed.
- `cargo test -p slicer-ir` — 30 binaries, 247 passed, 0 failed (includes `resolved_config_eq_hash_cover_tdd` 3 passed after the mutate-table extension).
- `cargo test -p slicer-runtime --test unit host_keys_doc_lock` — 18 passed (full `--test unit`: 111 passed), 0 failed.
- `cargo test -p slicer-runtime --test integration gcode_header_thumbnail_config_blocks_tdd` — 29 passed, 0 failed.
- `cargo test -p pnp-cli --test m73_progress_tdd` (extra run) — 6 passed, 2 pre-existing failures unrelated to P49 (`multi_tool_print_prices_each_tool_slot_and_zero_fills`, `real_orca_3mf_metadata_slices_with_zero_config` abort in `com.core.wipe-tower` with `wipe_tower corner (156.346, 213.194) lies outside printable_area bed polygon` during `PostPass::LayerFinalization`; neither test reaches the timing estimator/footer, and the timing keys touch no wipe-tower geometry).
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 261 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`99 package(s) clean`).
- AC-N3 static check: `rg -q 'machine_load_filament_time|machine_tool_change_time|machine_unload_filament_time|time_cost' crates/slicer-gcode/src/serialize.rs` → no match (rg exit 1, AC passes).

### Packet-local risk

DEV-260(a) means a print whose canonical cost is on a same-extruder filament swap charges `machine_tool_change_time` in this port as part of the uniform plain sum (and charges every `ToolChange` command including the pre-existing extra toolchange commands); an extruder/nozzle-aware change model is the named future. DEV-260(b) means the footer label `; printer cost` is PnP-invented and appears only in the port's stats surface, and DEV-260(d) keeps `filament_cost`-driven totals (Tier D) out of scope. No IR/WIT/manifest schema changed (`HOST_RUNTIME_KEYS` remains 206; no guest contract bump), `ORCA_CONFIG_PADDING` is untouched, and `docs/07_implementation_status.md`, `docs/specs/orca-feature-gap/map.md`, and `docs/specs/orca-feature-gap/issues/` were not edited per the task brief; consequently the generated Open Deviation Map (`cargo xtask check-deviations`) may report stale after adding DEV-260 (same handling as packets 40 and 72).
