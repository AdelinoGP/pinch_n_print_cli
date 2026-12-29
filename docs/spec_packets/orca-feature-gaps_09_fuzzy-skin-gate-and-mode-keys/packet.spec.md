---
status: implemented
packet: orca-feature-gaps_09_fuzzy-skin-gate-and-mode-keys
legacy_id: 259a-fuzzy-skin-gate-and-mode-keys (P07)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/14-author-packet-p07-others-fuzzy-skin-fuzzy-skin.md (wayfinder map: Close the OrcaSlicer FFF feature gap — packet P07; re-authored under the map's Authoring rules 1–6 and split 259a/259b, 210a/210b precedent)
context_cost_estimate: M
---

# Packet Contract: orca-feature-gaps_09_fuzzy-skin-gate-and-mode-keys

## Goal

Make OrcaSlicer's three fuzzy-skin *control* keys drive real decision points in the `fuzzy-skin` module. `fuzzy_skin` replaces the PnP-invented `apply_to_all` boolean with canonical's six-value loop-selection gate (`should_fuzzify`), deciding per wall loop whether it is fuzzified from the loop's contour/hole nature and its perimeter index. `fuzzy_skin_first_layer` gates layer 0. `fuzzy_skin_mode` selects between displacing the point (`displacement`), widening the extrusion without moving it (`extrusion`), and both (`combined`) — a switch canonical offers only on its Arachne path, which this port applies uniformly because `apply_fuzzy_skin` already owns the per-vertex width output. The packet also introduces the hole-loop distinction the gate needs, which the IR does not carry today.

## Scope Boundaries

The packet touches the `fuzzy-skin` core module (`modules/core-modules/fuzzy-skin/{fuzzy-skin.toml,src/lib.rs,tests/**}`), the `LoopType` enum and its schema version in `crates/slicer-ir/src/slice_ir.rs` together with its WIT mirror `enum wall-loop-type` in `crates/slicer-schema/wit/deps/ir-types.wit`, the perimeter generators that construct `WallLoop`s (`modules/core-modules/classic-perimeters/src/lib.rs`, `modules/core-modules/arachne-perimeters/src/lib.rs`), and one integration arm each in `slicer-scheduler` (bounds/enum enforcement) and `slicer-runtime` (CONFIG_BLOCK reachability). It does **not** touch `ORCA_CONFIG_PADDING` (`crates/slicer-gcode/src/serialize.rs`) — the previous revision's `fuzzy_skin` padding-value correction is deleted from scope under map Authoring rule 2. It does not implement coherent noise (`fuzzy_skin_noise_type`, `_octaves`, `_persistence`, `_scale` are packet **259b**'s scope), does not port canonical's painted-region promotion (`PrintApply.cpp` `generate_print_object_regions`, `apply_fuzzy_skin_segmentation`), and does not change `fuzzy_skin_thickness` / `fuzzy_skin_point_distance`, which are already live.

## Prerequisites and Blockers

- Depends on: wayfinder ticket 06 (packet numbering — 259a allocated by the approved 259a/259b split this session, re-derived from disk at authoring); ticket 103 (fuzzy-skin rename — resolved; the module already carries the Orca names `fuzzy_skin_thickness` / `fuzzy_skin_point_distance`).
- Unblocks: packet **259b**, which extracts this packet's gate and mode logic into a shared core crate that all six noise-generator modules reuse. 259b must land after this packet.
- Ordering, not gating: packets 253–258 precede this packet in the queue and touch different modules.
- **Activation blocker: one `[BLOCK]` in `design.md` (BLOCK-1 — `LoopType::Hole` is *both* an IR schema change and a WIT interface change; `enum wall-loop-type` in `crates/slicer-schema/wit/deps/ir-types.wit` mirrors `LoopType`, verified at authoring).** The packet stays `draft` and must not be activated until that block is resolved by the user or the architecture owner.

## Acceptance Criteria

- **AC-1. Given** the `fuzzy-skin` module manifest, **when** its `[config.schema]` is parsed, **then** it declares `fuzzy_skin` (`type = "enum"`, `values = ["none", "external", "hole", "all", "allwalls", "disabled_fuzzy"]`, `default = "disabled_fuzzy"`), `fuzzy_skin_first_layer` (`type = "bool"`, `default = false`), and `fuzzy_skin_mode` (`type = "enum"`, `values = ["displacement", "extrusion", "combined"]`, `default = "displacement"`) — each with a `display` name, `group = "Fuzzy Skin"`, and a `description` naming its canonical consumer function; and the PnP-invented `apply_to_all` key is **removed** from the manifest, because `fuzzy_skin = "allwalls"` is its canonical equivalent. | `cargo test -p fuzzy-skin --test fuzzy_config_schema_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-2. Given** a region carrying an outer contour loop (`perimeter_index` 0), an inner contour loop (`perimeter_index` 1), and a hole loop, **when** `FuzzySkinModule::run_wall_postprocess` executes at layer 1, **then** the set of perturbed loops is exactly canonical `should_fuzzify`'s: `"disabled_fuzzy"` and `"none"` perturb nothing; `"external"` perturbs only the outer contour; `"hole"` perturbs only the hole loop at `perimeter_index` 0; `"all"` perturbs the outer contour and the hole loop; `"allwalls"` perturbs every loop including `perimeter_index` 1. Every non-perturbed loop is byte-identical to its input. | `cargo test -p fuzzy-skin --test fuzzy_skin_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-3. Given** `fuzzy_skin = "external"`, **when** `run_wall_postprocess` executes, **then** with `fuzzy_skin_first_layer` absent (default `false`) every loop at layer 0 passes through byte-identical while the outer loop at layer 1 is perturbed; and with `fuzzy_skin_first_layer = true` the outer loop at layer 0 is perturbed as well (canonical `should_fuzzify` returns false when `layer_id <= 0 && !fuzzy_first_layer`). | `cargo test -p fuzzy-skin --test fuzzy_skin_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-4. Given** `fuzzy_skin = "external"` and a fixed seed, **when** `run_wall_postprocess` runs once per mode over the identical outer loop, **then** the three modes are distinguishable exactly as canonical `fuzzy_extrusion_line` defines them: under `"displacement"` (default) the emitted point coordinates differ from the input and every emitted `width_profile` entry equals its input width; under `"extrusion"` every emitted point coordinate is **unchanged** from the input while at least one `width_profile` entry differs, each perturbed width equal to `max(input_width + r + 0.01, 0.01)` for that vertex's noise sample `r`; under `"combined"` both the coordinates and the widths differ, with the perpendicular offset equal to `(perturbed_width - input_width) / 2`. | `cargo test -p fuzzy-skin --test fuzzy_skin_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-5. Given** a closed wall loop whose vertices wind clockwise (a hole) and one that winds counter-clockwise (a contour), **when** the perimeter generators emit them, **then** each `WallLoop` carries `loop_type` distinguishing the two, and `fuzzy-skin` reads that field rather than re-deriving it — asserted by constructing both windings through `classic-perimeters` and checking the emitted `loop_type`, and separately by `arachne-perimeters`. | `cargo test -p slicer-ir --test loop_type_hole_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-6. Given** the scheduler's config bounds index loaded from the real `fuzzy-skin.toml`, **when** `fuzzy_skin = "bogus"` or `fuzzy_skin_mode = "bogus"` is resolved, **then** each is rejected with the enum `TypeMismatch` error naming the key and its legal values, and each legal value of both enums resolves; `fuzzy_skin_first_layer = 3` is rejected with `TypeMismatch`. | `cargo test -p slicer-scheduler --test scheduler_integration config_bounds_enforcement 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-7. Given** a slice run whose resolved config carries an explicit `fuzzy_skin = "external"`, **when** the G-code CONFIG_BLOCK is emitted, **then** the line `; fuzzy_skin = external` appears exactly once (the pre-existing padding entry is dedup-suppressed by the emitted-key path in `serialize_config_block`), and the packet's diff to `crates/slicer-gcode/src/serialize.rs` is empty. | `cargo test -p slicer-runtime --test integration gcode_header_thumbnail_config_blocks 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-8. Given** `cargo xtask gen-config-docs` has run, **then** `docs/15_config_keys_reference.md`'s generated module-key table carries `fuzzy_skin`, `fuzzy_skin_first_layer`, and `fuzzy_skin_mode` with owner `fuzzy-skin` exactly once each, carries no `apply_to_all` row, and the generated deviations block has the same number of data rows as immediately before the packet's manifest edits (re-derive that number from disk at implementation time). | `cargo xtask gen-config-docs --check && [ "$(rg -c '^\| `fuzzy_skin_mode`' docs/15_config_keys_reference.md)" = "1" ] && ! rg -q '^\| `apply_to_all`' docs/15_config_keys_reference.md; echo "exit=$?"`

## Negative Test Cases

- **AC-N1. Given** default configuration (`fuzzy_skin` absent, therefore `disabled_fuzzy`), **when** a slice runs over the square fixture, **then** no wall loop is perturbed anywhere and the emitted G-code is byte-identical to the pre-packet baseline. This is an *additional* criterion; it is never the sole evidence for any key. | `cargo test -p slicer-runtime --test e2e slice_end_to_end 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-N2. Given** the `ORCA_CONFIG_PADDING` table (`crates/slicer-gcode/src/serialize.rs`), **when** the packet's diff is inspected, **then** it contains zero added, removed, or edited lines — in particular the previous revision's `("fuzzy_skin", "none")` → `"disabled_fuzzy"` correction is **not** a deliverable (map Authoring rule 2). | `git diff --unified=0 -- crates/slicer-gcode/src/serialize.rs | grep -cE "^[+-][^+-]"` (expect `0`)
- **AC-N3. Given** the removal of `apply_to_all`, **when** a config still supplies it, **then** resolution does not silently ignore it: the key is either rejected as unknown-to-the-module or mapped to `fuzzy_skin = "allwalls"` with a deprecation diagnostic — whichever the implementer chooses, the choice is asserted, and a run configured the old way never silently stops fuzzing. | `cargo test -p fuzzy-skin --test fuzzy_config_schema_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`
- **AC-N4. Given** `fuzzy_skin_mode = "extrusion"`, **when** a loop is perturbed, **then** the emitted point count equals the input point count for the perturbed span — extrusion mode must not insert the resampled subdivision points that displacement mode inserts, because it does not move anything. | `cargo test -p fuzzy-skin --test fuzzy_skin_tdd 2>&1 | tee target/test-output.log | grep -E "^test result"`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p fuzzy-skin --test fuzzy_skin_tdd` and `cargo test -p fuzzy-skin --test fuzzy_config_schema_tdd` (primary contracts), then `cargo xtask build-guests --check; echo "exit=$?"` — `fuzzy-skin`, `classic-perimeters`, `arachne-perimeters`, and every guest depending on `slicer-ir` are fingerprint-affected by the `LoopType` change, so this must return exit 0 before closure.

## Authoritative Docs

- `docs/03_wit_and_manifest.md` — `[config.schema]` type-table contract.
- `docs/04_host_scheduler.md` — config resolution and bounds enforcement.
- `docs/08_coordinate_system.md` — 1 unit = 100 nm; the displacement arithmetic is geometry.
- `docs/21_data_defaults_and_fixtures.md` — struct-literal churn gate, triggered by the `LoopType` variant addition.
- `docs/15_config_keys_reference.md` — generated.

## Doc Impact Statement (Required)

- `docs/15_config_keys_reference.md` — generated; gains three rows (owner `fuzzy-skin`) and **loses** the `apply_to_all` row. Verification: the AC-8 command.
- `docs/03_wit_and_manifest.md` — if the IR schema version is bumped for `LoopType::Hole`, its `min-ir-schema` / `max-ir-schema` guidance and any enumerated `LoopType` list must be updated in the same step. Verification: `rg -q 'LoopType' docs/03_wit_and_manifest.md` and a manual read of the surrounding paragraph by the implementing step.
- `docs/DEVIATION_LOG.md` — gains one row for the uniform-mode divergence (DIV-1 in `design.md`): canonical applies `fuzzy_skin_mode` only on its Arachne path, this port applies it on both. Re-derive the next free `D-` ID from the log at the moment of writing; never freeze it.
- `docs/07_implementation_status.md` — no new module; no inventory change.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/Feature/FuzzySkin/FuzzySkin.cpp` — `should_fuzzify` (the whole gate: the `None`/`Disabled_fuzzy` early false, the `layer_id <= 0 && !fuzzy_first_layer` false, the contour rule `loop_idx == 0 && type != Hole`, the `AllWalls` always-true, and the hole rule for `Hole`/`All`/`AllWalls`), `fuzzy_extrusion_line` (the `switch (cfg.mode)` over Displacement / Extrusion / Combined, including the `max(p1.w + r + 0.01, 0.01)` width and the `(rad - p1.w)/2` combined offset), `fuzzy_polyline` (the classic path, which has **no** mode switch — the divergence this packet records), `group_region_by_fuzzify` (the single site that reads every fuzzy-skin key into `FuzzySkinConfig`).
- `OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.hpp` — `struct FuzzySkinConfig` (the carrier: type, thickness, point_distance, fuzzy_first_layer, mode, noise fields, layer_id).
- `OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp` — `traverse_loops` and `traverse_extrusions` (the two `apply_fuzzy_skin` call sites, and where `is_contour` comes from).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params` plus `s_keys_map_FuzzySkinType` and `s_keys_map_FuzzySkinMode`: the six-value `fuzzy_skin` enum with default `Disabled_fuzzy`, `fuzzy_skin_first_layer` default false, and the three-value `fuzzy_skin_mode` with default `Displacement`.

Note: in this clone the checkout is the sibling `..\pinch_n_print_cli\OrcaSlicerDocumented` (pinned by wayfinder ticket 08's ledger note) — workers must resolve `OrcaSlicerDocumented/` against that absolute sibling path.

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Implementation Closure Record — 2026-12-28

Implemented on branch `pkt/09-fuzzy-skin-gate-and-mode-keys` (base `d6a900ecb`).

BLOCK-1 was resolved in the activation brief by taking the authoritative packet
surface: add `LoopType::Hole` (peer variant) and its WIT mirror `hole` in
`enum wall-loop-type`, bump `CURRENT_PERIMETER_IR_SCHEMA_VERSION` 1.1.0 -> 1.2.0
(additive; global `SliceIR` version and every manifest `min-ir-schema` /
`max-ir-schema` range unchanged), and populate it from both perimeter
generators (classic: hole rings; Arachne: closed counter-clockwise input
winding). Both generators emit `Outer` contour rings and `Hole` hole rings on a
contour+hole fixture, pinned by `crates/slicer-ir/tests/loop_type_hole_tdd.rs`.

### Files changed

- `crates/slicer-ir/src/slice_ir.rs`: `LoopType::Hole` variant; additive
  `CURRENT_PERIMETER_IR_SCHEMA_VERSION` 1.1.0 -> 1.2.0 doc comment + constant.
- `crates/slicer-schema/wit/deps/ir-types.wit` (and the community
  `dragon-curve/wit/deps/ir-types/ir-types.wit` snapshot copy):
  `enum wall-loop-type` gains `hole`.
- `crates/slicer-macros/src/lib.rs`, `crates/slicer-wasm-host/src/marshal/leaf.rs`:
  bidirectional `LoopType::Hole` <-> `WallLoopType::Hole` conversion arms.
- `crates/slicer-sdk/src/test_support/fixtures.rs`: `wall_loop_base` maps
  `Hole` to the outer-wall role.
- `modules/core-modules/classic-perimeters/src/lib.rs`: hole rings emit
  `LoopType::Hole`; precise-outer-wall depth reorder keys on `perimeter_index`
  so hole depth-0 rings behave as before.
- `modules/core-modules/arachne-perimeters/src/lib.rs`: closed CCW lines emit
  `LoopType::Hole`; thin-wall flag derived from the classified role; bridge
  flag still follows OuterWall/InnerWall role; wall-sequence orientation
  helper treats depth-0 hole rings as outermost (behaviour preserved).
- `modules/core-modules/fuzzy-skin/fuzzy-skin.toml`: removed `apply_to_all`;
  declared `fuzzy_skin`, `fuzzy_skin_first_layer`, `fuzzy_skin_mode` with
  canonical enum values/defaults/display/group/descriptions naming
  `should_fuzzify` / `fuzzy_extrusion_line`, `denied_scopes = ["extruder",
  "tool"]` (canonical `PrintRegionConfig` scope), updated region-split comment.
- `modules/core-modules/fuzzy-skin/src/lib.rs`: `FuzzySkinType` / `FuzzySkinMode`
  parsers; canonical `should_fuzzify(layer_index, perimeter_index, loop_type)`;
  whole-loop gate replaces the `Outer`-only + `apply_to_all` heuristic;
  `apply_fuzzy_skin` mode switch (displacement unchanged; extrusion perturbs
  existing end-vertex widths with no subdivision; combined adds the
  `(perturbed_width - input_width) / 2` perpendicular offset); pass-through
  clones preserve path `tool_index` / `order_lock`; retired `apply_to_all`
  rejected loudly if a config view carries it.
- `modules/core-modules/fuzzy-skin/Cargo.toml`: `toml = "0.8"` and `slicer-config`
  dev-dependencies.
- `modules/core-modules/fuzzy-skin/tests/fuzzy_skin_tdd.rs`: AC-2/AC-3/AC-4/AC-N4
  plus parallel-array, determinism, finite, degenerate-input and closed-loop
  tests.
- `modules/core-modules/fuzzy-skin/tests/fuzzy_config_schema_tdd.rs`: net-new
  AC-1 manifest guard and AC-N3 retirement assertions (ingestion emits
  `UnrecognizedKey` naming `apply_to_all` and drops it; manual ConfigView with
  the retired key is fatally rejected naming `allwalls`; old-only config fails
  its required read).
- `modules/core-modules/fuzzy-skin/tests/closed_loop_tdd.rs`,
  `crates/slicer-runtime/tests/contract/integrated_parity_fuzzy_skin_tdd.rs`:
  configs migrated from `apply_to_all` to canonical keys.
- `modules/core-modules/fuzzy-skin/src/property_tests.rs`,
  `modules/core-modules/{classic,arachne}-perimeters/src/property_tests.rs`:
  updated for the added mode argument and `LoopType::Hole` oracle.
- `crates/slicer-scheduler/tests/integration/config_bounds_enforcement_tdd.rs`:
  `p09_fuzzy_skin_enum_and_bounds` (AC-6: defaults, both enum domains reject
  `bogus` with enum `TypeMismatch`, every legal value resolves,
  `fuzzy_skin_first_layer = 3` rejects as `Bool TypeMismatch`, object override
  binds, tool/extruder scopes denied).
- `crates/slicer-runtime/tests/integration/gcode_header_thumbnail_config_blocks_tdd.rs`:
  `gcode_header_thumbnail_config_blocks_explicit_fuzzy_skin_once` (AC-7:
  explicit `fuzzy_skin = external` appears once, legacy padding twin suppressed,
  `fuzzy_skin_mode` default once, no `apply_to_all`); the minimum-key-gate test
  now measures the production registry-constructed block (legacy Noop block
  cannot reach the floor after prior padding shrinks).
- `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs`: padding canary
  allows only the two AC-N2 dedup-suppressed rows (`fuzzy_skin`,
  `fuzzy_skin_mode`), asserts each is emitted exactly once; wall-loop canary
  ignores pure-E retract/unretract commands when counting wall runs.
- `crates/slicer-gcode/src/compat/orca.rs`: removed retired `apply_to_all` from
  `ORCA_CONFIG_REJECTED_KEYS` (production block no longer emits it);
  `ORCA_CONFIG_PADDING` unchanged (AC-N2: `serialize.rs` diff is zero).
- `docs/02_ir_schemas.md`, `docs/03_wit_and_manifest.md`,
  `docs/15_config_keys_reference.md` (regenerated), `docs/DEVIATION_LOG.md`
  (`DEV-248`).

### Acceptance evidence

- AC-1 / AC-N3: `cargo test -p fuzzy-skin --test fuzzy_config_schema_tdd` — 3
  passed, 0 failed.
- AC-2 / AC-3 / AC-4 / AC-N4: `cargo test -p fuzzy-skin --test fuzzy_skin_tdd`
  — 14 passed, 0 failed. Full `cargo test -p fuzzy-skin` — 22 passed, 0 failed
  (2 unit + 2 closed_loop + 3 config schema + 14 tdd + 1 binding).
- AC-5: `cargo test -p slicer-ir --test loop_type_hole_tdd` — 3 passed, 0
  failed (classic and Arachne contour+hole + serde wire variant).
- AC-6: `cargo test -p slicer-scheduler --test scheduler_integration
  config_bounds_enforcement` — 48 passed, 0 failed.
- AC-7: `cargo test -p slicer-runtime --test integration
  gcode_header_thumbnail_config_blocks` — 27 passed, 0 failed.
- AC-8: `cargo xtask gen-config-docs` regenerated docs/15 (725 module keys, 216
  host keys, 35 Orca deviations — deviations data-row count unchanged at 35
  before/after); `gen-config-docs --check` + `rg -c '^| \`fuzzy_skin_mode\`'` ==
  1 + no `apply_to_all` row = exit 0.
- AC-N1: `cargo test -p slicer-runtime --test e2e slice_end_to_end` — **34
  passed / 1 failed** (exit 101): the sole failure is the documented
  pre-existing `wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers` MVP
  blocker (slope-lift travel Z; packets 30/31 closure notes).
  `wedge_per_region_config_delivery_structural_canary` passes after the pure-E
  retract counting fix. Default `fuzzy_skin = disabled_fuzzy` perturbs no loop
  (r8_default / r8_none below: outer/hole/inner move counts equal non-fuzzy
  baseline on both engines).
- Gates: `cargo xtask build-guests --sync-locks` exit 0; `cargo xtask
  build-guests` exit 0; `cargo xtask build-guests --check` exit 0 (fresh);
  `cargo xtask gen-config-docs` exit 0 / `--check` exit 0; `cargo check
  --target wasm32-unknown-unknown -p pnp-wasm` exit 0; `cargo clippy
  --workspace --all-targets -- -D warnings` exit 0; `cargo xtask
  check-literals` exit 0 (0 violations); `cargo xtask check-test-quality` exit 0
  (0 findings); `cargo xtask check-fmt` exit 0 (97 packages clean).
- AC-N2: `git diff --unified=0 -- crates/slicer-gcode/src/serialize.rs` — 0
  diff lines.
- `cargo test -p slicer-config --test registry_census_tdd` — 16 passed;
  `scope_eligibility_tdd` — 10 passed; `registry_assembly_tdd` — 34 passed.
- `cargo test -p slicer-runtime --test contract integrated_parity_fuzzy_skin` —
  2 passed.

### Rule 8 live differential (OrcaSlicer 2.5.1)

- Oracle: installed `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
  `; generated by OrcaSlicer 2.5.1`.
- Presets: `target/orca-vendor` — `BBL/machine/Bambu Lab X1 Carbon 0.4
  nozzle.json`, `BBL/process/0.20mm Standard @BBL X1C.json`, `BBL/filament/Bambu
  PLA Basic @BBL X1C.json`.
- Models: synthetic `rule8/pkt09/models/cube20.stl` (20 mm square prism, 1.2 mm
  tall = 6 layers) and `frame20.stl` (20 mm square frame with 8 mm square hole,
  1.2 mm tall). Driver/evidence: `rule8/pkt09/run_pkt09.py`, `results.json`,
  per-case `out/<tag>/{orca,pnp}/`.
- Base overrides on both engines: `layer_height 0.2`, `line_width /
  outer_wall_line_width / inner_wall_line_width 0.4`, `wall_loops 2`,
  `sparse_infill_density 0%`, supports/prime-tower/brim off, `skirt_loops 0`,
  `fuzzy_skin_thickness 0.3`, `fuzzy_skin_point_distance 0.6`; PnP config adds
  `nozzle_diameter 0.4`, `printable_area 180x180`, `gcode_flavor marlin`.
- Metric extraction: per layer/role/loop-side extruding move count, diagonal
  segment count, outer-wall span (mm), and ΔE-derived bead width min/max/std.
  All 15 cases returned rc 0 on both engines; no PnP G-code contained
  `; apply_to_all`.

| Case (layer 0.4 unless noted) | Overrides | OrcaSlicer 2.5.1 measured | PnP port measured | Verdict |
|---|---|---|---|---|
| `r8_default` | none (fuzzy_skin default) | outer 4 moves/0 diag; hole outer 12/8; contour inner 4/0; hole inner 17/13 | outer 4/0; hole outer 16/15; contour inner 4/0; hole inner 24/23 (same baseline move counts as non-fuzzy layer 0) | Match: no loop perturbed by default |
| `r8_none` | `fuzzy_skin=none` | identical to default | identical to default | Match: none perturbs nothing |
| `r8_external_arachne` | `fuzzy_skin=external`, Arachne | contour outer 139 moves/139 diag, span 20.165; hole outer 12/8, hole inner 17/13 unperturbed; layer 0.2 contour outer 4/0 | contour outer 133/133 span 20.157; hole outer 16/15, contour inner 4/0, hole inner 24/23 baseline; layer 0.2 contour outer 4/0 | Match: outer contour only |
| `r8_external_classic` | `fuzzy_skin=external`, classic | contour outer 150/150 span 20.164; hole/inner baseline (4/0, 4/0, 4/0) | contour outer 128/128 span 20.166; hole/inner baseline | Match: outer contour only |
| `r8_hole_arachne` | `fuzzy_skin=hole`, Arachne | contour outer 4/0; hole outer 67/67 span 8.931; inner baseline | contour outer 4/0; hole outer 85/85 span 8.992; inner baseline | Match: hole loop 0 only |
| `r8_all_arachne` | `fuzzy_skin=all`, Arachne | contour outer 143/143; hole outer 64/64; contour inner 5/0; hole inner 17/12 baseline-ish | contour outer 133/133; hole outer 85/85; contour inner 4/0; hole inner 24/23 baseline | Match: contour + hole outer loops only |
| `r8_allwalls_arachne` | `fuzzy_skin=allwalls`, Arachne | all four loops perturbed (contour outer 136/136, hole outer 60/60, contour inner 119/119, hole inner 55/54) | all four loops perturbed (133/133, 85/85, 121/121, 110/109) | Match: every loop including inner depth 1 |
| `r8_allwalls_classic` | `fuzzy_skin=allwalls`, classic | all four loops perturbed (141, 61, 121, 60 all diagonal) | all four loops perturbed (128, 70, 128, 70 all diagonal) | Match: every loop |
| `r8_first_layer_off` | `external`, `first_layer=0` | layer 0.2 contour outer 4/0 (span 19.3); layer 0.4 149/149 | layer 0.2 4/0 (span 19.6); layer 0.4 133/133 | Match: layer 0 suppressed |
| `r8_first_layer_on` | `external`, `first_layer=1` | layer 0.2 contour outer 125/125 span 19.875; hole 12/8 baseline | layer 0.2 contour outer 124/124 span 20.162; hole 16/15 baseline | Match: layer 0 outer perturbed |
| `r8_mode_displacement` | `cube20`, `external`, mode displacement, Arachne | outer 143/143, span 20.174, width 0.3925..0.3932 (std 0.0001) | outer 128/128, span 20.166, width 0.4421..0.4436 (std 0.0003) | Match: point displacement, width constant |
| `r8_mode_extrusion` | `cube20`, `external`, mode extrusion, Arachne | outer 621 moves, 17 diag, span 19.6 (on original square), width 0.1886..0.7280 mean 0.4518 std 0.1259 | outer 4 moves, 0 diag, span 19.6 (coordinates bit-unchanged), width 0.1760..0.4429 mean 0.2584 std 0.1083; point count == input | Match qualitatively: width-only, coordinates unchanged; see notes 2-3 |
| `r8_mode_combined` | `cube20`, `external`, mode combined, Arachne | outer 576 moves, 575 diag, span 19.941, width 0.1724..0.7308 mean 0.4634 std 0.1279 | outer 122 moves, 122 diag, span 19.873, width 0.1553..0.7517 mean 0.4638 std 0.1731 | Match qualitatively: displaced + width-varying; see notes 2-3 |
| `r8_mode_extrusion_classic` | `cube20`, classic, mode extrusion | outer 155/155 diag, span 20.185, width constant 0.3924..0.3935 (classic ignores mode: displaces) | outer 4 moves/0 diag, span 19.6, width varies 0.1760..0.4429 (DIV-1 applies extrusion on classic) | Expected DIV-1 divergence (port applies mode uniformly) |
| `r8_mode_combined_classic` | `cube20`, classic, mode combined | outer 140/140 diag, span 20.179, width constant 0.3926..0.3933 (ignores mode) | outer 122/122 diag, span 19.873, width 0.1553..0.7517 (DIV-1) | Expected DIV-1 divergence |

Observations and explained differences:

1. **Gate selection is exact on both wall generators.** `disabled_fuzzy`/`none`,
   `external`, `hole`, `all`, `allwalls` and both `fuzzy_skin_first_layer`
   states match OrcaSlicer's `should_fuzzify` loop sets across contour, hole and
   inner loops. Orca's stochastic `classic` noise is itself non-deterministic
   across runs (e.g. `external_classic` 150 moves vs probe 145 moves), so move
   counts differ slightly while the loop-selection pattern is identical.
2. **Mode semantics.** Installed Orca 2.5.1 changes only widths (coordinates
   remain on the square, span 19.6) in `extrusion` on Arachne and adds
   perpendicular displacement plus width variation in `combined`; the port does
   the same (`extrusion` span 19.6, coordinates unchanged; `combined` span
   19.873, coordinates and widths changed). Canonical still resamples collinear
   junctions in `extrusion` (621 moves vs 4 input vertices); AC-N4 explicitly
   requires the port to emit no resampled subdivision points in extrusion mode
   (4 moves, point count equal to input). `combined` similarly uses port
   resampling spacing rather than canonical's junction resampling.
3. **Width formula floor and base-width drift.** AC-4 pins
   `max(input_width + r + 0.01, 0.01)`, while canonical `fuzzy_extrusion_line`
   uses `min_extrusion_width = layer_height * (1 - 0.25*pi) * 1.05`
   (~0.0435 mm at layer_height 0.2); combined with the pre-existing PnP-vs-Orca
   base width offset (PnP 0.4429 vs Orca 0.3929 from the line-width/spacing
   model), width ranges differ (PnP extrusion 0.1760..0.4429 vs Orca
   0.1886..0.7280) while both are width-perturbation-only with overlapping
   dynamic range. Combined means match closely (0.4638 vs 0.4634).
4. **DIV-1 confirmed live.** Orca's classic path ignores `fuzzy_skin_mode`
   (extrusion/combined outputs remain displaced with constant width); the port
   applies `extrusion`/`combined` on classic too, as recorded in `DEV-248`.
5. **Base width drift is pre-existing.** Layer-1 non-fuzzy widths measure
   0.3929 mm (Orca) vs 0.4429 mm (PnP) on the same 0.4 mm nominal line width;
   this is the existing line-width/spacing model difference, not this packet.

### Mandatory Visual Debugger v2 Self-QA

Review G-code artifacts (not committed; for human visual check) in
`D:\slicerProject\review_artifacts\gcode\`:
`pkt09-{pnp,orca}-{none,contour,all,allwalls,first-layer-off,first-layer-on,mode-extrusion,mode-combined}.gcode`
(raw Orca exports) plus `pkt09-orca-*-v2.gcode` marker-translation-only copies
(`; CHANGE_LAYER` -> `;LAYER_CHANGE`, `; Z_HEIGHT:` -> `;Z:`, `; FEATURE:` ->
`;TYPE:`; no motion line altered) that the v2 compare parser consumes.

Primary compare command:

`pnp_cli.exe visual-debug compare --pnp D:/slicerProject/review_artifacts/gcode/pkt09-pnp-contour.gcode --ref D:/slicerProject/review_artifacts/gcode/pkt09-orca-contour-v2.gcode --out D:/slicerProject/review_artifacts/visual_debug_v2_pkt09 --layers 0,1,3 --views shaded_beads,isometric_3d`

Result (inspected `compare_summary.md`, JSON and 3-panel PNGs directly):
layers 0/1/3 shaded_beads IoU **93.55 / 80.66 / 79.46 %**, isometric_3d IoU
**94.33 / 95.71 / 96.06 %**; ΔZ 0.000, raw XY shift `dx = -9.9985, dy =
-7.9980` mm (Orca output translation). The panels show identical outer
contour-only fuzzy jitter with smooth hole and inner loops; layer 0 is smooth
on both engines; coverage-diff interior is green. The two shaded warnings
(Orca-only 7.17 % at layer 1 and 7.99 % at layer 3) are explained by the
independent RNG sequences (PnP xorshift32 vs Orca uniform RNG), the AC-4 width
floor, and the pre-existing 0.3929 vs 0.4429 base-width offset; isometric
coverage stays >=95.7 % and no geometry defect was visible. No production fix
required.

Additional sub-compares under `visual_debug_v2_pkt09/<case>/` all inspected:

| Case | Layer | shaded_beads IoU / PnP-only / Orca-only | isometric_3d IoU | Visual finding |
|---|---:|---|---:|---|
| `allwalls` | 3 | 58.42 % / 24.84 % / 16.75 % | 95.94 % | All four loops (outer contour, hole outer, contour inner, hole inner) fuzzy on both panels; stochastic jitter accounts for shaded overlap; interior green |
| `extrusion` | 3 | 87.80 % / 3.85 % / 8.36 % | 97.92 % | Both panels show straight square coordinates; Orca local width bumps vs PnP per-vertex width segments; Orca 2620 vs PnP 24 outer moves (expected AC-N4 no-subdivision + canonical resampling); no displacement |
| `combined` | 3 | 82.50 % / 7.82 % / 9.69 % | 97.70 % | Both panels show displaced outer contour plus width variation; geometry aligned |
| `first-layer-on` | 0 | 91.48 % / 7.55 % / 0.96 % | 92.72 % | Layer-0 outer contour fuzzy on both engines; hole/inner smooth |
| `first-layer-off` | 0 | 93.55 % / 6.44 % / 0.01 % | 94.33 % | Layer-0 outer contour smooth on both engines; hole/inner smooth |
| `contour` (primary) | 0,1,3 | 93.55 / 80.66 / 79.46 % | 94.33 / 95.71 / 96.06 % | Outer contour only; layer 0 suppressed; hole/inner smooth |

### Deviations / pre-existing notes

- `docs/DEVIATION_LOG.md` gains `DEV-248` for DIV-1 (uniform
  `fuzzy_skin_mode` on both wall generators; Orca classic ignores it).
- DIV-2 (degenerate thickness/point-distance unchanged at point of use) remains
  the pre-existing `apply_fuzzy_skin` non-finite/non-positive early return; DIV-3
  (`apply_to_all` retired in favour of `allwalls`) is enforced by the manifest
  guard and AC-N3 tests.
- AC-N2 reconciliation: `ORCA_CONFIG_PADDING` rows `("fuzzy_skin",
  "disabled_fuzzy")` and `("fuzzy_skin_mode", "displacement")` remain in
  `crates/slicer-gcode/src/compat/orca.rs` (zero diff in
  `crates/slicer-gcode/src/serialize.rs`); they are dedup-suppressed by the
  emitted-key path (`serialize_config_block` `emit_config_kv`) and AC-7 pins a
  single explicit `; fuzzy_skin = external` line. `apply_to_all` was removed
  from `ORCA_CONFIG_REJECTED_KEYS` because the retired key is no longer
  emitted by the production block.
- `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` has one
  pre-existing failure carried on master: `wedge_mvp_layer_z_is_monotonic_with_two_distinct_layers`
  (slope-lift travel Z before the next layer header; documented in packets
  30 and 31 closure notes). The padding-disjointness and wall-structure canary
  pass; the canary's wall-run counter ignores pure-E retract/unretract commands
  so the base branch's packet-06 brim-retract pattern does not fabricate an
  extra inner-wall run.
- `dragon-curve/wit/deps/ir-types/ir-types.wit` was refreshed from canonical
  along with the `hole` enum addition so the committed snapshot-parity test
  (`dragon_curve_vendored_wit_matches_canonical`) stays green.
