---
status: implemented
packet: orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower
legacy_id: 294-flush-into-purge-reuse-wipe-tower (P65)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/72-author-packet-p65-multimaterial-flush-options-tool-ordering.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 72 (P65).
---

# Packet Contract: orca-feature-gaps_40_flush-into-purge-reuse-wipe-tower

## Goal

Make the P65 flush-into trio drive purge reuse at parity with canonical `WipingExtrusions` — `flush_into_infill` / `flush_into_objects` / `flush_into_support` as scalar-global gates over which already-printed new-tool roles absorb purge volume — ported as one wiping-volume subtraction inside `wipe-tower`'s `run_finalization` path, with no new module, IR field, or WIT change.

## Scope Boundaries

P65 is three Tier B keys whose canonical behaviour is purge accounting in `ToolOrdering.cpp`, not ordering: marked extrusions print with the incoming tool and each decrements the remaining tower purge. Claim-time grounding (ticket 72) holds all three in: each is live in canonical's slicing pipeline (no dead key, no alias) and zero-occurrence as behaviour in this tree (no `crates/`/`modules/`/`xtask/` read, no `ORCA_CONFIG_PADDING` row, no prior packet). The tier table's `tool-ordering` owner is corrected to `wipe-tower` (ticket-27/39/40 precedent): this tree's ordering stage (`PathOptimizationDefault::group_then_nearest_neighbor`) ignores config entirely and owns only sequence, which flush-into does not change — the purge decision point (`WipeTower::purge_volume_for` → `purge_depth_for` → `generate_purge_paths`, emitted by `run_finalization`) is wipe-tower's. The packet declares the three bools on `wipe-tower.toml` (canonical defaults `false`/`false`/`true`), computes per-toolchange wiping volume from the layer's own post-anchor new-tool entities, and subtracts it from that toolchange's purge (floored at zero). Canonical per-object shape is a recorded simplification (DEV-186(a)); canonical's filament-assignment gating is a recorded non-borrow (DEV-186(b)); order is untouched (DEV-186(d)).

## Prerequisites and Blockers

- Depends on: nothing. All symbols below are live on HEAD (verified at authoring); ticket 30's `purge_volume_for` is landed tree code, not a packet dependency.
- Related work, not a blocker: ticket 122 (prime tower body) — purge-only tower suffices here (less purge = fewer scan lines from the existing generator), so no sequencing edge; ticket 125 (per-tool model) — explicitly NOT this packet's axis (per-tool/extruder vectors vs per-object scalars are different dimensions; DEV-186(a)).
- Unblocks: wayfinder ticket 72 (P65 closes with all three keys in). No edge to any other draft packet.
- Activation blockers: none. DEV-186 is the next collision-free ID (LOG max DEV-171; drafts claim DEV-172–DEV-185 — re-derive `max(DEV-*)` over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` before writing the row).

## Acceptance Criteria

- **AC-1. Given** default config, **when** the wipe-tower schema is inspected, **then** all three keys are declared bool with canonical defaults — `flush_into_infill = false`, `flush_into_objects = false`, `flush_into_support = true` — and `WipeTower::from_config` reads each (a `true`/`true`/`false` config flips all three fields). | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd schema_declares_flush_into_keys 2>&1 | tee target/test-output.log | tail -5`
- **AC-2. Given** default config (support gate `true`) with a toolchange layer carrying only wall + sparse entities and no support entities, **when** `run_finalization` emits, **then** tower inserts are identical to the all-flags-false baseline (the `true` default is inert without its subject); and with support entities of measured volume `V_s` present, the emitted purge depth equals `(45.0 − V_s) / (line_width × layer_height × tower_width)` within `1e-3`. | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd default_support_gate_is_subject_gated 2>&1 | tee target/test-output.log | tail -5`
- **AC-3. Given** `flush_into_infill = true` with post-anchor new-tool sparse entities of measured volume `V`, **when** `run_finalization` emits, **then** that toolchange's purge depth equals `(45.0 − V) / cross_section` within `1e-3`; and with only wall entities present the depth is unchanged from baseline (infill flag opens sparse only). | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd infill_flag_absorbs_sparse_only 2>&1 | tee target/test-output.log | tail -5`
- **AC-4. Given** `flush_into_objects = true` with post-anchor wall + solid entities of measured volume `V`, **when** `run_finalization` emits, **then** that toolchange's purge depth equals `(45.0 − V) / cross_section` within `1e-3` (walls and solids count; support roles do not unless the support flag is also set). | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd objects_flag_absorbs_walls_and_solids 2>&1 | tee target/test-output.log | tail -5`
- **AC-5. Given** `flush_into_support = false` with support entities present, **when** `run_finalization` emits, **then** the purge depth equals the all-flags-false baseline exactly (support entities ignored); the `true`→`false` flip is the support key's non-default behaviour pin. | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd support_false_ignores_support_entities 2>&1 | tee target/test-output.log | tail -5`

## Negative Test Cases

- **AC-N1. Given** the authored tree, **when** the CONFIG_BLOCK padding table is inspected, **then** no `flush_into_*` row exists in `ORCA_CONFIG_PADDING` and the table is untouched by this packet (honest absence per the packet-260/261 precedent — module keys with no host twin). | `rg -q 'flush_into' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0`
- **AC-N2. Given** `flush_into_objects = true` with post-anchor bridge entities (`BridgeInfill`, `InternalBridgeInfill`) present, **when** `run_finalization` emits, **then** the purge depth equals baseline (bridge roles never count — DEV-186(c)). | `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd bridge_roles_never_count 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd 2>&1 | tee target/test-output.log | tail -5`

## Authoritative Docs

- `docs/00_project_overview.md` - delegated SUMMARY (modular pipeline + community extensibility constraint on the wipe-tower-seam shape)
- `docs/01_system_architecture.md` - delegated SUMMARY (Claim System section only — three bools parameterise one module over roles it already sees; rule 4 trigger test does not fire: in-module purge parameter, not cross-module algorithm selection)
- `docs/03_wit_and_manifest.md` - delegated SUMMARY (manifest `[config.schema]` bool-row shape + `from_declared` whitelist section only — declaration is required for the read to fire, ticket-34 lesson)

## Doc Impact Statement (Required)

- `docs/DEVIATION_LOG.md` section "DEV-186" - `rg -q 'DEV-186' docs/DEVIATION_LOG.md` (filed in Step 4 with (a)+(b)+(c)+(d) clauses)
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` section "Multimaterial / Flush options" - `rg -q 'flush_into_infill.*wipe-tower' docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` (Step 4 owner correction)
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` section "P65" - `rg -q '294-flush-into' docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` (Step 4: 3 keys in at packet 294)

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.hpp` — `PrintObjectConfig` declares the three scalar `ConfigOptionBool` keys (borrow the per-object shape note + canonical defaults infill `false` / objects `false` / support `true`; port scalar-global, DEV-186(a))
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params` (the three `coBool` declarations + prime-tower-enabled tooltip prerequisite; borrow the enable-gating shape — the port's `!enabled` early return already matches)
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `WipingExtrusions::is_overriddable` (borrow the role gate: objects-flag opens any entity, else infill-flag opens only `erInternalInfill`; port the role table, DEV-186(c))
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `WipingExtrusions::is_support_overriddable` (borrow the support gate including its `support_filament` conditions; port bool-only — filament assignment is invisible at the finalization seam, DEV-186(b))
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `WipingExtrusions::mark_wiping_extrusions` (borrow the walk shape — purge objects first, infill pass, perimeter pass iff objects-flag, support pass iff support-flag — and the purge-decrement accounting; port volume-subtraction only, no re-sort, DEV-186(d))
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `WipingExtrusions::ensure_perimeters_infills_order` (named non-borrow — the port never reorders; cite as the order-untouched evidence for DEV-186(d))
- `OrcaSlicerDocumented/src/libslic3r/Print.cpp` + `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `invalidate_state_by_config_options` (named non-borrow — the port recomputes `run_finalization` per slice from live config with no purge cache; cite as the no-invalidation evidence)

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Implementation closure record (2026-12-29)

Implemented on branch `pkt/40-flush-into-purge-reuse-wipe-tower` off `master`.

### Implemented surface

- `modules/core-modules/wipe-tower/wipe-tower.toml`: reconciled the three existing `flush_into_*` schema rows to canonical defaults (`flush_into_infill` `false`, `flush_into_objects` `false`, `flush_into_support` `true`) and added `vector_scope = "none"` plus the whole-print `denied_scopes = ["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]` roster (ADR-0075: every `tool` denial names `extruder` too). Descriptions name the canonical `coBool` key and the sparse-only infill subject.
- `modules/core-modules/wipe-tower/src/lib.rs`: replaced the `.unwrap_or(false)` reads with explicit `match config.get(...) { Some(ConfigValue::Bool(v)) => *v, _ => <canonical default> }` (only `flush_into_support` defaults true); added `flush_into_infill()`, `flush_into_support()` and `flush_into_objects()` accessors; replaced `absorbed_flush_volume` with `counts_for_role` + `wiping_volume_for` + `entity_volume` beside the purge path. The role gate accepts `SparseInfill` only under `flush_into_infill` (canonical `erInternalInfill`; `InternalSolidInfill` is canonical `erSolidInfill` and no longer passes), the three support roles under `flush_into_support`, and every other role except `BridgeInfill` / `InternalBridgeInfill` / `WipeTower` / `PrimeTower` under `flush_into_objects`. Volume summation is positional (`after_entity_index + 1` onward) over `tool_index == to_tool` entities without stopping at an interleaved other-tool entity. Absorbed volume still feeds `effective_purge_volume` (`max(minimal_purge_for(to_tool), planned − absorbed)`) in both `plan_tower_depths` (so `TowerPlan::max_depth` / bed validation shrink) and `run_finalization`; no entity moves and `ToolChange` anchors are unchanged.
- Tests: new `modules/core-modules/wipe-tower/tests/flush_into_purge_reuse_tdd.rs` (8 tests): `schema_declares_flush_into_keys` (AC-1, incl. `from_declared` whitelist), `default_support_gate_is_subject_gated` (AC-2), `infill_flag_absorbs_sparse_only` (AC-3, incl. `InternalSolidInfill` rejection), `objects_flag_absorbs_walls_and_solids` (AC-4, support gate off/on), `support_false_ignores_support_entities` (AC-5), `bridge_roles_never_count` (AC-N2), `self_roles_never_count`, and `absorbed_volume_shrinks_the_planned_max_depth` (pins the footprint/max-depth reduction).
- Docs: `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` three Flush-options rows updated to implemented-at-packet-294 with canonical defaults/role gates and owner `wipe-tower`; `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` P65 annotated with `294-flush-into` / DEV-255 / canonical defaults and live parity; `docs/DEVIATION_LOG.md` gained `DEV-255` with clauses (a)–(d); `docs/15_config_keys_reference.md` regenerated.

### Drift reconciled against current `master`

- **Keys already live off-map.** Master already carried `flush_into_*` from the upstream belt work (`absorbed_flush_volume`, manifest rows all `default = false`). This packet closes the canonical parity gaps rather than re-declaring the keys: support default `false → true`; infill gate `SparseInfill + InternalSolidInfill → SparseInfill`; objects gate `!Skirt/Brim/WipeTower → all non-support/non-bridge/non-self roles`; `.unwrap_or(false)` fallbacks removed; skipped contiguous-tool break removed per the packet helper contract.
- **`max_purge_depth` / `purge_depth_for` drift.** Master's rust-audit packet 04 already refactored the old `purge_depth_for` / `max_purge_depth` into `plan_tower_depths` → `TowerPlan::max_depth` + `block_depth_for`; the absorbed volume already reaches both the plan and `run_finalization`. The packet's max-depth obligation is therefore satisfied through `plan_tower_depths`, pinned by `absorbed_volume_shrinks_the_planned_max_depth` (`(10 − 7) × 0.6 = 1.8` mm shrink).
- **AC depth-formula wording.** The packet's `(45 − V) / (line_width × layer_height × tower_width)` is a continuous depth quotient written against pre-packet-04 geometry. Current canonical `WipeTower2::get_wipe_depth` rounds to `int(volume / cross_section) + 1` scan rows at the scan pitch (`block_depth_for`); the guard tests assert the continuous quotient against `effective_purge_volume / cross_section` within `1e-3` **and** assert the emitted scan-row count (`7` vs baseline `10`) and emitted box depth (`rows × 0.6` mm) on `run_finalization`. No production formula was weakened.
- **Legacy `process()` gone.** Master retired `WipeTower::process`; all new and existing flush/minimal-purge tests drive `run_finalization` / `MergeOp::InsertEntityAt`.
- **DEV ID.** `DEV-186` is already occupied by packet 238c (`support_density` retirement). Re-derived the next free ID over `docs/DEVIATION_LOG.md` + packet drafts (max `DEV-254`) and filed the packet's (a)–(d) row as `DEV-255`; 04/05 annotations cite DEV-255.
- **No contract/host-doc churn.** `HOST_RUNTIME_KEYS` unchanged at 202 (registry census test green); no `ResolvedConfig`/host-keys/`ORCA_CONFIG_PADDING` edit; `ORCA_CONFIG_PADDING` has zero `flush_into_*` rows and `rg -q 'flush_into' crates/slicer-gcode/src/serialize.rs` exits 1 as required by AC-N1. `SliceIR` / `InfillIR` / `PerimeterIR` versions, WIT files and guest worlds are untouched; `wipe-tower.wasm` was rebuilt from the edited guest source. `toml` was already present in `modules/core-modules/wipe-tower/Cargo.toml` dev-dependencies.
- **Guest lockfiles.** `cargo xtask build-guests --sync-locks` refreshed 65 guest lockfiles (`bitflags 2.13.2 → 2.13.3`, the only change); 27 root-workspace members were skipped. All 92 guests were rebuilt once, then `build-guests` no-op and `--check` exit 0.
- **`docs/07_implementation_status.md` untouched** per the task brief; consequently `cargo xtask check-deviations --check` reports the generated Open Deviation Map in sync check as stale after adding DEV-255 (same handling as packet 72). `docs/specs/orca-feature-gap/map.md` was not edited.

### Rule 8 live differential (OrcaSlicer 2.5.1)

- **Oracle:** installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`; emitted header `; generated by OrcaSlicer 2.5.1 on 2026-12-29 …`; canonical behavior read from `D:\slicerProject\pinch_n_print_cli\OrcaSlicerDocumented` (`WipingExtrusions::is_overriddable` / `is_support_overriddable` / `mark_wiping_extrusions` in `GCode/ToolOrdering.cpp`, `PrintConfig.cpp::init_fff_params`, `PrintObject::object_config_from_model_object`).
- **Presets:** `target/orca-vendor` (`BBL.json` `02.08.00.16`): `BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`, `BBL/filament/Bambu PLA Basic @BBL X1C.json` × 2. Common overrides: `--enable-prime-tower=1 --enable-support=1 --flush-volumes-matrix 0,200,200,0 --flush-multiplier 0.3 --wipe-tower-x=20 --wipe-tower-y=180 --prime-tower-width=40 --gcode-comments=1 --single-extruder-multi-material=0 --machine-start-gcode START --machine-end-gcode END --change-filament-gcode CHANGE`; Orca default layer-change gcode retained so `; layer num/total_layer_count:` markers are present for visual-debug parsing.
- **Models/scripts (ignored under `target/scratch/pkt40/`):** `models/two_t_supports.3mf` — two T-shaped objects (stem 10×20×8 mm, cap 22×20×4 mm) on extruders 1/2 (tools 0/1), forcing overhang support for both tools; `two_t_same_tool.3mf` for the alternate infill probe. `make_model.py`, `final_cases.py`, `final/results.json`.
- **Port invocation:** `target/debug/pnp_cli.exe slice --model <model> --config <case>/config.json --module-dir modules/core-modules --no-default-module-paths --no-progress-events --output <case>/port.gcode`; port config mirrors the presets (`prime_volume=45`, matrix `[0,200,200,0]`, `flush_multiplier=0.3`, `support_type=normal(auto)`, `support_filament=2`, `support_interface_filament=1`; `single_extruder_multi_material=false`, `retract_length=0`, `retract_length_toolchange=0` for clean visual comparison; `outer_wall_filament_id=1`, `inner_wall_filament_id=1` on the infill pair so incoming-tool sparse infill satisfies canonical `is_extruder_order(wall_extruder, new_extruder)`).
- **Metrics:** positive-E tower moves/E summed under `; FEATURE: Prime tower` / `;TYPE:Prime tower`; `support` = Support feature markers; `tc` = `; CP TOOLCHANGE START` (Orca) / `T<n>` lines (port). All cases exit 0 on both binaries.

| Case | Overrides (Orca / port) | OrcaSlicer 2.5.1 measured | Port measured | Verdict |
|---|---|---|---|---|
| D1 default (subject gated, `enable_support=0`) | no flush flags | `filament: 1,2`; support 0; tower E 1268.62, rows 4174, maxY 199.667, tc 60 | `filament: 1,2`; support 0; tower E 2076.832, rows 3888, maxY 194.357, tc 247 | Default `flush_into_support=true` is inert without support subjects; identical to explicit all-false (`subject_off`: Orca E 1268.62/maxY 199.667/support 0; port E 2076.832/rows 3888/support 0). AC-2 live-gated |
| D2 support off | `flush_into_support=0`, support on | support 58; tower E 1268.62, rows 4174, maxY 202.853, tc 60 | support 36; tower E 2076.828, rows 3888, maxY 194.357, tc 259 | Baseline for support flip |
| D3 support on / default | `flush_into_support=1` (or omitted) | support 40; tower E 1268.62, rows 4174, maxY 199.667–202.853 (object-order run variance), tc 60; default identical config `flush_into_support=1` | support 36; tower E 1875.671 (−9.68%), rows 3744 (−3.70%), maxY 194.357, tc 259; default identical to explicit on | Both engines absorb support into the tower purge; Orca also reassigns marked support extrusions to the incoming tool (support markers 58→40); port volume-only subtraction (DEV-255(b)/(d)) |
| D4 infill off → on | `flush_into_infill=0/1`, wall selector = tool 0, sparse infill = tool 1 | off E 1268.62 / rows 4174 / tc 60 → on E 704.051 (−44.5%) / rows 2518 (−39.7%) / tc 14; maxY 202.853→199.667 | off E 2076.828 / rows 3888 / tc 259 → on E 1952.5 (−6.0%) / rows 3799 (−2.3%) / tc 259; maxY 194.357 | Both shrink tower purge on `flush_into_infill=1`; canonical also reassigns/reorders marked infill (tc 60→14) while port keeps entities/order (DEV-255(d)). Without the wall selector Orca absorbs nothing (canonical `wipe_into_infill_only && !is_infill_first` requires `is_extruder_order(wall_extruder, new)`), observed and reconciled in `counts_for_role`/AC-3 subject |
| D5 objects off → on | `flush_into_objects=0/1` | off `filament: 1,2`, tower E 1268.62, rows 4174, maxY 202.853, tc 60 → on `filament: 1` only (all fills/perimeters reassigned), 0 tc, 0 tower rows/E | off E 2076.828 / rows 3888 / maxY 194.357 / tc 259 → on E 2521.211 / rows 3749 (−3.6%) / maxY 191.837 (−2.52 mm) / tc 259 | Canonical per-object flag with entity tool reassignment collapses the tool change when applied globally or to the flagged first object (DEV-255(a)/(d)); port scalar-global volume-only subtraction keeps both tools and shrinks the planned footprint. AC-4 role gate is pinned by unit tests (`objects_flag_absorbs_walls_and_solids`) |
| D6 bridge/self roles | unit pins (no live bridge model) | `mark_wiping_extrusions` never selects bridge roles under objects flag; support/self roles excluded by packet role table | `bridge_roles_never_count` / `self_roles_never_count` green | AC-N2 green; canonical role table ported (DEV-255(c)) |

**Rule 8 conclusion:** default/subject-gated support behavior, support absorption, and infill absorption match canonical direction and mechanism; the two quantitative divergences (canonical entity reassignment/reordering and canonical per-object objects-flag shape) are exactly the recorded DEV-255(a)/(d) deviations, not port geometry defects.

### Visual Debugger v2 self-QA

- **Artifacts** copied to `D:\slicerProject\review_artifacts\gcode\`: `pkt40-support-off.gcode`, `pkt40-support-on.gcode`, `pkt40-default.gcode`, `pkt40-infill-off.gcode`, `pkt40-infill-on.gcode`, `pkt40-objects-off.gcode`, `pkt40-objects-on.gcode`, plus Orca references `pkt40-support-orca-off.gcode`, `pkt40-support-orca-on.gcode`, `pkt40-default-orca.gcode`, `pkt40-infill-orca-off.gcode`, `pkt40-infill-orca-on.gcode`, `pkt40-objects-orca-off.gcode`, `pkt40-objects-orca-on.gcode`.
- **Primary compare command:** `pnp_cli visual-debug compare --pnp D:\slicerProject\review_artifacts\gcode\pkt40-support-on.gcode --ref D:\slicerProject\review_artifacts\gcode\pkt40-support-orca-on.gcode --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt40 --views shaded_beads,isometric_3d --color-by tool`; additional representative pairs under `...\visual_debug_v2_pkt40\{support_off,infill_off,infill_on,objects_off,objects_on}` with the same views.
- **Summary:** support/off, support/on, infill/off, infill/on compare 120 layer/view pairs each with exact Z alignment (ΔZ 0.000) and ~127–128 warnings; mean `isometric_3d` IoU 55.7% (support/infill cases) and mean `shaded_beads` 15–21% (role/width differences). `objects_on` reports 0% IoU because the Orca reference (`DEV-255` global objects flag) collapses to one tool and emits no prime tower, shifting the centroid (raw XY shift 33.5/44.9 mm) while the PnP reference keeps both tools and the tower.
- **Inspection:** viewed `layer_0_shaded_beads_compare.png`, `layer_0_isometric_3d_compare.png`, `layer_5_isometric_3d_compare.png`, `infill_on/layer_5_isometric_3d_compare.png`, `objects_on/layer_5_isometric_3d_compare.png` and each `compare_summary.md`. The two T-shapes/support footprints align in position and scale (green matched interiors); warnings come from pre-existing differences outside this packet: PnP's rectangular 40 mm tower body vs Orca's narrower rounded `WipeTower2` tower (`wipe_tower_wall_type=rib` geometry), PnP's sparse/internal-solid role split, and PnP's support rendering; `DEV-229` tower-local Y is avoided in review artifacts via `single_extruder_multi_material=false` and toolchange retract lengths 0. No new flush-into geometry defect was found: tower footprint/rows shrink monotonically for support/infill/objects (the objects-on tower E rise is the `grid_spacing_for` dense-grid branch as depth crosses the 10 mm bridging span, while the footprint `maxY` drops 2.52 mm and plan depth drops in the unit pin).

### Gates (closing tree)

- `cargo xtask build-guests --sync-locks` — exit 0 (`synced 65 lockfile(s), skipped 27 root-workspace member(s)`); `cargo xtask build-guests` — exit 0 (`built 0 guest(s)` after the initial 92-guest rebuild); `cargo xtask build-guests --check` — exit 0.
- `cargo xtask gen-config-docs` and `--check` — exit 0 (`742 module keys, 220 host keys, 34 Orca deviation(s)`; `flush_into_support` deviation row removed).
- `cargo test -p wipe-tower --test flush_into_purge_reuse_tdd` — 8 passed, 0 failed.
- `cargo test -p wipe-tower` — 114 passed across 11 binaries (14+15+1+11+8+3+1+15+5+34+7), 0 failed, 0 ignored, doc-tests 0.
- `cargo test -p slicer-config --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd` — 60 passed (34+16+10), 0 failed.
- `cargo test -p slicer-ir` — all binaries green (96 lib passed; every integration target 0 failed).
- `cargo test -p slicer-runtime --test contract -- integrated_parity_wipe_tower` — 1 passed.
- `cargo test -p slicer-runtime --test executor -- finalization_live_tdd cube_4color_gcode_output_tdd` — 10 passed, 1 failed: `cube_4color_per_layer_outer_walls_fragment_by_color_with_tool_changes` (painted outer-wall contour closure gap 60.347 mm at layer 18; unrelated pre-existing painted-contour failure — cube_4color has no support subjects and all three flush flags default inert, so the flush path emits zero absorbed volume and cannot alter perimeter loops; reproduces deterministically alone).
- `cargo check --workspace --all-targets` — exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` — exit 0.
- `cargo xtask check-literals` — exit 0 (`0 violation(s) in 0 file(s) (watchlist: 261 types)`).
- `cargo xtask check-test-quality` — exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt` — exit 0 (`98 package(s) clean`).
- AC-N1 static check: `rg -q 'flush_into' crates/slicer-gcode/src/serialize.rs` → no match (exit 1 from `rg`, PASS).

### Packet-local risk

The recorded DEV-255(a) scalar-global shape means a print needing flush-into on one object but not another cannot express it at the finalization seam; DEV-255(b) means role rather than filament-assignment is the subject signal; the live Orca objects-flag comparison confirms canonical per-object entity reassignment is not mirrored by this volume-only subtraction. No new module, IR field, WIT change, host key, or CONFIG_BLOCK padding row was added.
