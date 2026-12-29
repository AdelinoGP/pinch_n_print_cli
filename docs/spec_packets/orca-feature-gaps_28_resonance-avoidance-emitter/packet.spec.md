---
status: implemented
packet: orca-feature-gaps_28_resonance-avoidance-emitter
legacy_id: 282-resonance-avoidance-emitter (P48)
task_ids: []
backlog_source: docs/07_implementation_status.md
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 55 (P48).
---

# Packet Contract: orca-feature-gaps_28_resonance-avoidance-emitter

## Goal

Make `resonance_avoidance`, `min_resonance_avoidance_speed`, and `max_resonance_avoidance_speed` drive host-emitter external-perimeter feedrate adjustment at parity with canonical `GCode::_extrude`.

## Scope Boundaries

P48 is three Tier B keys owned by the host emitter (`crates/slicer-gcode`). All three are zero-occurrence in `crates/`, `modules/`, and `xtask/` (only generated `target/*.gcode` CONFIG_BLOCK echoes); the packet builds the missing decision point inside `DefaultGCodeEmitter::resolve_feedrate` as scalar-global `ResolvedConfig` fields with a `host-keys.toml` mirror. No new module, no IR/WIT change, no per-tool vector model (canonical is scalar; the ticket-125 ruling is not engaged).

## Prerequisites and Blockers

- Depends on: none. Adjacent draft packets noted, not consumed: 267 (power-recovery envelope builder) and 281 (motion-limits envelope builder) — 281's requirements names M593 input-shaping as P48 scope, but canonical's P48 reads emit no M593, only feedrate adjustment, so there is no shared code surface.
- Unblocks: nothing downstream. P48 closes alone.
- Activation blockers: none. All symbols below are live on HEAD (verified 2026-09-07; implementation-time re-derivation and drift reconciliation in the closure record). The authored `DEV-174` reservation is stale — `DEV-174` is the landed tree-support-planner row and the log max was `DEV-259`; the implementation minted `DEV-260` (closure Drift 4).

## Acceptance Criteria

- **AC-1. Given** a default config, **when** the emitter schema is inspected, **then** `resonance_avoidance` (bool, default `false`), `min_resonance_avoidance_speed` (float, default `70.0`), and `max_resonance_avoidance_speed` (float, default `120.0`) are declared as scalar-global `HOST_RUNTIME_KEYS` rows carried in `ResolvedConfig::extensions` with typed accessors and matching `docs/config/host-keys.toml` `[host_runtime]` rows (reconciled from the authored typed `ResolvedConfig` fields; see closure record Drift 1). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd schema_declares_three_keys 2>&1 | tail -5`
- **AC-2. Given** default config (`resonance_avoidance = false`), **when** an OuterWall entity is emitted, **then** output feedrates are byte-identical to HEAD (avoidance off is identity). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd default_path_is_identity 2>&1 | tail -5`
- **AC-3. Given** `resonance_avoidance = true`, min `70.0`, max `120.0`, **when** an OuterWall move resolves at factored speed `80.0` (lower half, midpoint `95.0`), **then** the emitted feedrate uses `70.0` (`std::min(80, 70)` parity). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd lower_half_clamps_to_min 2>&1 | tail -5`
- **AC-4. Given** `resonance_avoidance = true`, min `70.0`, max `120.0`, **when** an OuterWall move resolves at factored speed `100.0` (upper half), **then** the emitted feedrate uses `120.0` (boost-to-max parity). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd upper_half_boosts_to_max 2>&1 | tail -5`
- **AC-5. Given** `resonance_avoidance = true`, **when** an OuterWall move resolves at factored speed `130.0` (above max `120.0`), **then** the emitted feedrate uses `130.0` unchanged (loop-disable parity). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd above_max_disables_avoidance 2>&1 | tail -5`
- **AC-6. Given** `resonance_avoidance = true`, min `70.0`, max `120.0`, **when** a non-OuterWall move (SparseInfill) resolves at `80.0`, **then** the emitted feedrate uses `80.0` unchanged (external-perimeter-only parity). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd non_outer_wall_unaffected 2>&1 | tail -5`
- **AC-7. Given** the generated config reference, **when** inspected after `cargo xtask gen-config-docs`, **then** the three keys appear with canonical defaults and no new default-deviation row (DEV-260 is a behaviour record, not a default mismatch). | `cargo test -p slicer-runtime --test unit host_keys_doc_lock 2>&1 | tail -3`

## Negative Test Cases

- **AC-N1. Given** `min_resonance_avoidance_speed = -1.0` (or max negative), **when** the emitter resolves, **then** the slice is rejected with a stable validation error (min-0 enforcement; canonical never enforces — DEV-260(a)). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd negative_speed_rejected 2>&1 | tail -5`
- **AC-N2. Given** `min_resonance_avoidance_speed = 130.0` above max `120.0`, **when** the emitter resolves, **then** the slice is rejected (inverted-range guard). | `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd inverted_range_rejected 2>&1 | tail -5`
- **AC-N3. Given** the packet lands, **when** `ORCA_CONFIG_PADDING` in `crates/slicer-gcode/src/serialize.rs` is inspected, **then** no resonance row was added (rule 2: padding is never evidence; keys thread via the resolved config). | `rg -q 'resonance_avoidance' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd 2>&1 | tail -5`

## Authoritative Docs

- `docs/00_project_overview.md` - delegated SUMMARY (modular pipeline + community extensibility constraints on emitter changes)
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` - direct range read of P48 rows only (tier B, owner `crates/slicer-gcode`)
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` - direct range read of P48 section only (3-key membership)

## Doc Impact Statement (Required)

- `docs/15_config_keys_reference.md` section "Host keys" - `rg -q 'resonance_avoidance' docs/15_config_keys_reference.md`
- `docs/config/host-keys.toml` section "[host_runtime]" - `rg -q 'min_resonance_avoidance_speed' docs/config/host-keys.toml`
- `docs/DEVIATION_LOG.md` section "DEV-260" - `rg -q 'DEV-260' docs/DEVIATION_LOG.md`

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — canonical declaration types + defaults for the three keys (already grounded: coBool false / coFloat 70 / coFloat 120)
- `OrcaSlicerDocumented/src/libslic3r/GCode.cpp` — `GCode::_extrude` resonance block: enable gate, max-disable, lower/upper-half adjustment, per-loop reset (already grounded verbatim at authoring)

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Closure record — implementation, Rule 8 live differential, and gates

Status: `implemented` (2026-12-29). Packet `orca-feature-gaps_28_resonance-avoidance-emitter` (P48; legacy id 282).

### Drift reconciliation (packet vs current master)

1. **S8 extension carrier instead of typed `ResolvedConfig` fields.** Current master freezes `RegionMapIR`'s Postcard layout (ADR-0075 / `region_map_versioned_decode_tdd`), so the authored `declare_resolved_config!` fields + `[resolved_config]` rows were reconciled to three `HOST_RUNTIME_KEYS` rows in `crates/slicer-ir/src/resolved_config.rs` carried in `ResolvedConfig::extensions`, with typed accessors `resonance_avoidance()`, `min_resonance_avoidance_speed()`, `max_resonance_avoidance_speed()`, and `resonance_avoidance_speeds()` (plus `DEFAULT_*` constants). `docs/config/host-keys.toml` rows live in `[host_runtime]` with `owner = "resolved_config.rs::HOST_RUNTIME_KEYS"`. `ResolvedConfig::to_config_map()` merges extensions unchanged; no `ORCA_CONFIG_PADDING` edit. AC-1 updated accordingly.
2. **`HOST_RUNTIME_KEYS` count.** 206 -> 209 (three rows appended after `bottom_shell_thickness`); `crates/slicer-config/tests/registry_census_tdd.rs` count/comment/ordered roster updated; `host_keys_doc_lock_tdd.rs` asserts the new rows against `HOST_RUNTIME_KEYS` and defaults; `docs/15_config_keys_reference.md` regenerated (`754 module keys, 227 host keys, 34 Orca deviation(s)`).
3. **`denied_scopes = ["extruder", "tool"]` / ADR-0075 rule.** Canonical declares all three on `MachineEnvelopeConfig` (`PrintConfig.hpp`), print-global — not `PrintObjectConfig`/`PrintRegionConfig`. Each row carries `WHOLE_PRINT_ONLY_SCOPES` = `["object", "layer_range", "modifier", "paint_semantic", "extruder", "tool"]` (including both `extruder` and `tool` per ADR-0075's tool-denial-must-name-extruder rule), matching `slow_down_layers`/`print_flow_ratio`; the three keys were added to `AC1_WHOLE_PRINT_ONLY` in both `crates/slicer-ir/src/resolved_config.rs` (inline test) and `crates/slicer-config/tests/scope_eligibility_tdd.rs` (not `AC1_EXTRUDER_AND_TOOL_DENIED`).
4. **Deviation ID.** Authored `DEV-174` is taken by the landed tree-support-planner row; implementation-time max over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` was `DEV-259`; minted `DEV-260` (clauses a/b/c: min-0 and inverted-range enforcement; in-block volumetric re-cap omitted; `ref_speed`/`speed` collapse to a pure per-point predicate). Packet references and `DEVIATION_LOG.md` updated.
5. **Seam/arithmetic reconciliation.** The authored hook on `DefaultGCodeEmitter::resolve_feedrate`'s OuterWall arm was applied to the factored mm/s speed after ADR-0052 `clamp(0.05, 5.0)` in both `resolve_feedrate` (public role/factor seam, AC tests) and `resolve_extrusion_feedrate` (the live per-move ADR-0072 emission seam). `resolve_feedrate` returns `None` on malformed/invalid resonance config; `resolve_extrusion_feedrate` and the emission preflight in `emit_from_reconciled_layers` return `GCodeEmitError::Config`, so negative/inverted configs reject the slice even on streams with no OuterWall entities. Negative speeds are also rejected at production config resolution via `HostKeyMeta { min: Some(0.0) }` -> `validate_extension` / `OutOfRange`; inverted range (`min > max`) is rejected by `ResolvedConfig::resonance_avoidance_speeds()` / emitter preflight. Canonical ordering confirmed live (case 9): first-layer/slow_down speed selection precedes the resonance block; `erExternalPerimeter` -> `ExtrusionRole::OuterWall` only, so `Custom`/`GapFill`/`RaftInfill` stay unadjusted.
6. **`ORCA_CONFIG_PADDING` count unchanged.** `crates/slicer-gcode/src/compat/orca.rs` keeps its 16 loadable padding rows (`compat/mod.rs` empty cfg mirror; the source comments' historical "29 rows" wording predates packet 46's deletion of two shell-thickness twins and is not the table length); no resonance row exists anywhere in `serialize.rs` or `ORCA_CONFIG_PADDING`. AC-N3 `rg -q 'resonance_avoidance' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0` exits 0 (no match).
7. **Pre-existing unrelated red.** `crates/slicer-config/tests/automatic_value_expansion_tdd.rs::registry_negative_sentinel_census_has_no_unowned_phase_c_candidate` fails on both `HEAD` and this branch on `skirt_start_angle` (`com.core.skirt-brim`, packet 08): its negative default/lower bound is not in the test's `NegativeSentinelOwner` roster. Not caused by this packet and left untouched (no check edit).
8. **IR/WIT untouched.** No `ResolvedConfig` typed field, no `SliceIR`/`InfillIR`/`RegionMapIR` schema bump, no WIT change; guest WASM rebuilds are from the `slicer-ir` source change only.

### Acceptance criteria results

- **AC-1** `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd schema_declares_three_keys` — PASS (row/registry/accessor/seeded defaults for all three keys).
- **AC-2** `default_path_is_identity` — PASS (default vs explicit-off command streams byte-identical; OuterWall F4800, SparseInfill F6000).
- **AC-3** `lower_half_clamps_to_min` — PASS (OuterWall 80 mm/s -> F4200 in both direct and factored `160 x 0.5` forms; 60 mm/s stays F3600).
- **AC-4** `upper_half_boosts_to_max` — PASS (OuterWall 100 mm/s -> F7200 in both direct and factored `200 x 0.5` forms).
- **AC-5** `above_max_disables_avoidance` — PASS (130 mm/s -> F7800 unchanged).
- **AC-6** `non_outer_wall_unaffected` — PASS (InnerWall F6000, SparseInfill/GapFill/RaftInfill F4800, Custom("Wipe") F6000 while OuterWall F4200).
- **AC-7** `cargo test -p slicer-runtime --test unit host_keys_doc_lock` — PASS (18 passed, 0 failed; `docs/15_config_keys_reference.md` regenerated; no new default-deviation row).
- **AC-N1** `negative_speed_rejected` — PASS (registry `OutOfRange` naming key for `-1.0` min/max; emitter `GCodeEmitError::Config` with stable "outside allowed range" wording naming key).
- **AC-N2** `inverted_range_rejected` — PASS (registry resolves each key individually; `resonance_avoidance_speeds()` and emitter preflight reject `min=130 > max=120` naming both keys and "must not exceed"; `resolve_feedrate` returns `None`).
- **AC-N3** `rg -q 'resonance_avoidance' crates/slicer-gcode/src/serialize.rs` — no match; padding table untouched.
- Extra pins: `midpoint_boundary_takes_max_arm` (95.0 -> F7200, 94.5 -> F4200); full `cargo test -p slicer-gcode` (33 test binaries green); `cargo test -p slicer-ir` (30 test binaries green, `--lib` 97 passed; 1 integration test binary + doc test).

### Rule 8 live differential (OrcaSlicer 2.5.1)

- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header `; generated by OrcaSlicer 2.5.1 on 2026-12-29` (installed version 2.5.1).
- **Oracle source read (delegated):** `PrintConfig.cpp::PrintConfigDef::init_fff_params` (`resonance_avoidance` coBool false, `min_resonance_avoidance_speed` coFloat 70 min 0, `max_resonance_avoidance_speed` coFloat 120 min 0; `MachineEnvelopeConfig` print-global); `GCode.cpp::GCode::_extrude` (role speed + first-layer/slow_down selection + volumetric cap precede the resonance block; block gated only on `role == erExternalPerimeter && resonance_avoidance`; `ref_speed` pre-cap stash; `m_resonance_avoidance` reset per call).
- **Port:** `pnp_cli 0.1.0` (`target/debug/pnp_cli.exe`), modules from `modules/core-modules`, `--no-default-module-paths --no-progress-events`, config JSON snake_case per case.
- **Oracle presets:** `target/orca-vendor/BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`, `process/0.20mm Standard @BBL X1C.json`, `filament/Bambu PLA Basic @BBL X1C.json`.
- **Model:** synthetic binary STL `target/rule8/pkt28/models/cube_20x20x1.2.stl` (20 x 20 x 1.2 mm, 6 x 0.2 mm layers) written by the driver.
- **Commands:** Orca `orca-slicer.exe --slice 0 --load-settings "<machine>;<process>" --load-filaments "<filament>" --arrange 0 --outputdir <dir> --logfile <dir>/log.txt <overrides> <model>`; port `pnp_cli.exe slice --model <model> --config <case.json> --output <out.gcode> --module-dir modules/core-modules --no-default-module-paths --no-progress-events`.
- **Common overrides (both):** `layer_height=0.2`, `initial_layer_print_height=0.2`, `line_width=0.45` (+ all role line widths 0.45), `wall_loops=2`, `top_shell_layers=2`, `top_shell_thickness=0` (Orca), `bottom_shell_layers=2`, `sparse_infill_density=20%`, `enable_prime_tower=0`, `skirt_loops=1`, `skirt_distance=3`, `skirt_height=1`, `brim_width=0`, `enable_support=0`, `support_raft_layers=0`, `slow_down_layers=0`, `nozzle_diameter=0.4`, `filament_diameter=1.75`, `filament_max_volumetric_speed=21`, `filament_flow_ratio=1`, `initial_layer_speed=30`, `initial_layer_infill_speed=60`, `initial_layer_travel_speed=120`, `outer_wall_speed=60`, `inner_wall_speed=60`, `thin_wall_speed=30`, `top_surface_speed=100`, `bottom_surface_speed=60`, `sparse_infill_speed=100`, `internal_solid_infill_speed=100`, `gap_infill_speed=30`, `skirt_speed=50`, `travel_speed=120`, `bridge_speed=25`, `support_speed=80`, `support_interface_speed=80`; resonance defaults `false/70/120` unless overridden.
- **Artifacts (ignored, not committed):** `target/rule8/pkt28/run28.py`, `run28.log`, `summary28.json`, `out/<case>_{orca,pnp}/**`, `models/cube_20x20x1.2.stl`. Orca base CLI also passed `--slow-down-for-layer-cooling=0` to isolate resonance from the packet-56 cooling slow-down (see note below).

| Case | Overrides | OrcaSlicer 2.5.1 measured (OuterWall F) | Port measured (OuterWall F) | Verdict |
|---|---|---|---|---|
| 1 `c1_off_100` | off, outer 100 | L0 1800; L1-5 6000 | L0 1800; L1-5 6000 | Match |
| 2 `c2_on_80_lower` | on, outer/inner/sparse 80 | L0 1800; L1-5 4200 (InnerWall/Sparse 4800) | L0 1800; L1-5 4200 (Inner/Sparse 4800) | Match |
| 3 `c3_on_100_upper` | on, outer 100 | L0 1800; L1-5 7200 | L0 1800; L1-5 7200 | Match |
| 4 `c4_on_130_above_max` | on, outer 130 | L0 1800; L1-5 7800 | L0 1800; L1-5 7800 | Match (above-max bypass) |
| 5 `c5_on_50_below_min` | on, outer 50 | L0 1800; L1-5 3000 | L0 1800; L1-5 3000 | Match (`min(speed, min)` keeps 50) |
| 6 `c6_on_95_midpoint` | on, outer 95 | L0 1800; L1-5 7200 | L0 1800; L1-5 7200 | Match (strict `<` midpoint -> max arm) |
| 7 `c7_on_band60_100_80` | on, min 60 max 100, outer 80 | L0 1800; L1-5 6000 | L0 1800; L1-5 6000 | Match (midpoint 80 -> upper arm) |
| 8 `c8_on_band60_100_79` | on, min 60 max 100, outer 79 | L0 1800; L1-5 3600 | L0 1800; L1-5 3600 | Match (below midpoint -> min 60) |
| 9 `c9_on_first_layer_100_outer80` | on, initial_layer_speed 100, outer 80 | L0 7200; L1-5 4200; InnerWall L0 6000, L1+ 3600 | L0 7200; L1-5 4200; InnerWall L0 6000, L1+ 3600 | Match (first-layer selection before resonance; OuterWall only) |

Measured note: the initial live run without `--slow-down-for-layer-cooling=0` showed Orca z=0.6 OuterWall F7002/7003 in cases 3/4/6 because the BBL preset sets `slow_down_for_layer_cooling=1` (`slow_down_layer_time=4`) and Orca's CoolingBuffer lowered the short layer's outer-wall speed after resonance; disabling that Orca cooling gate (the port has no layer-time cooling model; packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model` owns it) yielded the exact matches above. Role-presence differences at z=0.8/1.2 (port lacks SparseInfill at z=0.8 / has InnerWall at z=1.2 where Orca does not) are pre-existing shell/layer-layout differences unrelated to feedrate selection; all shared roles' F values match.

### Review artifacts (not committed; `D:\slicerProject\review_artifacts\gcode\`)

- `pkt28-pnp-off.gcode` / `pkt28-orca-off.gcode`: L0 OuterWall F1800, L1+ F6000.
- `pkt28-pnp-on-lower.gcode` / `pkt28-orca-on-lower.gcode`: L0 F1800, L1+ F4200 (80 -> 70 mm/s).
- `pkt28-pnp-on-upper.gcode` / `pkt28-orca-on-upper.gcode`: L0 F1800, L1+ F7200 (100 -> 120 mm/s).
- `pkt28-pnp-on-above.gcode` / `pkt28-orca-on-above.gcode`: L0 F1800, L1+ F7800 (130 unchanged).

Verified with `run28.parse_layer_roles`: outer-wall bands match Orca on every layer for all four pairs; non-OuterWall roles stay on role speeds in all artifacts.

### Gate evidence (final run 2026-12-29, all commands exit 0 unless noted)

- `cargo xtask build-guests --sync-locks`: exit 0 (`synced 66 lockfile(s), skipped 27 root-workspace member(s)`, no lock diff committed).
- `cargo xtask build-guests`: exit 0 (`built 93 guest(s)`).
- `cargo xtask build-guests --check`: exit 0 (fresh).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`: exit 0 (`754 module keys, 227 host keys, 34 Orca deviation(s)`).
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm`: exit 0 (pre-existing `slicer-wasm-host` dead-code warnings only).
- `cargo check --workspace --all-targets`: exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings`: exit 0.
- `cargo xtask check-literals`: exit 0 (`0 violation(s) in 0 file(s) (watchlist: 261 types)`).
- `cargo xtask check-test-quality`: exit 0 (`0 finding(s) in 0 file(s) [enforce mode]`).
- `cargo xtask check-fmt`: exit 0 (`99 package(s) clean`).
- `cargo test -p slicer-gcode --test resonance_avoidance_emission_tdd`: 9 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_feedrate_emission_tdd`: 19 passed, 0 failed.
- `cargo test -p slicer-gcode --test gcode_emit_tdd`: 73 passed, 0 failed.
- `cargo test -p slicer-gcode`: 33 test binaries green.
- `cargo test -p slicer-ir`: 30 test binaries green (`--lib`: 97 passed).
- `cargo test -p slicer-config --test registry_census_tdd`: 16 passed, 0 failed.
- `cargo test -p slicer-config --test scope_eligibility_tdd`: 10 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit host_keys_doc_lock`: 18 passed, 0 failed (93 filtered out).
- `cargo test -p slicer-runtime --test e2e wedge_per_region_config_delivery_structural_canary`: 1 passed, 0 failed.
- Known pre-existing red (not this packet): `cargo test -p slicer-config --test automatic_value_expansion_tdd` -> 15 passed, 1 failed (`registry_negative_sentinel_census_has_no_unowned_phase_c_candidate`, `skirt_start_angle`, packet 08).

### Rule 9 deferral candidates (unnumbered — coordinator assigns IDs)

1. Canonical in-block volumetric re-cap (`GCode::_extrude` resonance block's `FILAMENT_CONFIG(filament_max_volumetric_speed) / _mm3_per_mm` cap, DEV-260(b)): deferred pending per-filament volumetric cap semantics; measured not triggered in Rule 8 (default `filament_max_volumetric_speed=21`, line 0.45 x layer 0.2 gives a 233 mm/s cap above every case's <=130 mm/s).
2. No others within packet scope; the cooling layer-time slowdown interaction observed in the first live run belongs to packet `orca-feature-gaps_56_cooling-layer-slowdown-and-layer-time-model`.
