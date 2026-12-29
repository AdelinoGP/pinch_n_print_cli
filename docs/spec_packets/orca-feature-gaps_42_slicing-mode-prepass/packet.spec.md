---
status: implemented
packet: orca-feature-gaps_42_slicing-mode-prepass
legacy_id: 296-slicing-mode-prepass (P69)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/76-author-packet-p69-others-special-mode-layer-planner.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 76 (P69 remainder).
---

# Packet Contract: orca-feature-gaps_42_slicing-mode-prepass

## Goal

Make the P69 remainder `slicing_mode` drive mesh-slice fill rule at parity with canonical `PrintObjectSlice` — `regular` / `even_odd` as the existing union path and `close_holes` as a new Positive branch — ported in the slicer-core prepass with no new module, IR field, WIT change, or manifest row.

## Scope Boundaries

P69 was two Tier B keys; `print_sequence` folds into ticket 124 (sequential printing feature — the mode has no meaning without the clearance validator and ByObject emission that ticket owns) and is not in this packet. The remainder is one live canonical key (`PrintObjectConfig` coEnum, default `regular`) consumed by the `PrintObjectSlice.cpp` slicing-mode switch into `MeshSlicingParams` fill rule. Claim-time grounding (ticket 76) holds it in: live in `libslic3r/`, zero occurrences as behaviour in this tree (no `crates/`/`modules/`/`xtask/` read, no `ORCA_CONFIG_PADDING` row, no prior packet). The tier table's `layer-planner` owner is corrected to the slicer-core prepass (ticket-27 hazard): this tree has no slicing behaviour in `layer-planner-default` (uniform layer heights only) — the union site is `slice_mesh_ex` (`crates/slicer-core/src/triangle_mesh_slicer.rs`) fed by `execute_prepass_slice_single_layer_impl` (`crates/slicer-core/src/algos/prepass_slice.rs`), so the mode lands there behind the existing `slice_closing_radius` plumbing. The packet declares one `ResolvedConfig` field (canonical default `regular`, per-object via the existing overlay), threads it through the region-map `config_for` read, and adds a mode-aware slice entry that keeps `slice_mesh_ex` byte-identical for existing callers. Canonical `regular` (NonZero) versus the port's always-EvenOdd union is a recorded simplification (DEV-188(a) — identical for valid manifold meshes per the `polygons_to_expolygons` doc comment); unknown-value rejection is enforced here where canonical only hints (DEV-188(b)).

## Prerequisites and Blockers

- Depends on: nothing. All symbols below are live on HEAD (verified at authoring); the slice union site, the prepass region-map read, and the `declare_resolved_config!` seam are landed tree code, not packet dependencies.
- Related work, not a blocker: ticket 124 (sequential printing — `print_sequence` folds there; no shared helper, no dep); ticket 125 (per-tool model — explicitly NOT this packet's axis: `slicing_mode` is per-object `PrintObjectConfig`, carried by the existing per-object overlay, not the tool axis); ticket 132 (CONFIG_BLOCK reader contract — canonical spelling rides there; this packet leaves the padding table untouched).
- Unblocks: wayfinder ticket 76 (P69 closes with `print_sequence` folded to 124 and `slicing_mode` in here). No edge to any other draft packet.
- Activation blockers: none. DEV-188 is the next collision-free ID (LOG max DEV-171; drafts claim DEV-172–DEV-187 — re-derive `max(DEV-*)` over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` before writing the row).

## Acceptance Criteria

- **AC-1. Given** default config, **when** `ResolvedConfig` is inspected, **then** the `slicing_mode` key exists with canonical default `regular` (domain `regular`/`even_odd`/`close_holes`) and a `close_holes` config round-trips through `apply_cli_key` exactly. | `cargo test -p slicer-ir --test resolved_config_slicing_mode_tdd schema_declares_slicing_mode 2>&1 | tee target/test-output.log | tail -5`
- **AC-2. Given** default config (`regular`), **when** a valid manifold mesh (cube, annulus) is sliced, **then** the layer output is byte-identical to the pre-packet baseline, and `even_odd` slices the same mesh identically (regular/even_odd identity on valid meshes). | `cargo test -p slicer-core --test slicing_mode_fill_rule_tdd regular_and_even_odd_are_identity_on_valid_mesh 2>&1 | tee target/test-output.log | tail -5`
- **AC-3. Given** `slicing_mode = close_holes` over an annulus mesh (outer contour + hole), **when** the mode-aware slice entry runs, **then** every emitted `ExPolygon` carries zero holes and the filled area equals the outer-contour area within 1% (holes closed, islands stay solid). | `cargo test -p slicer-core --test slicing_mode_fill_rule_tdd close_holes_fills_annulus_hole 2>&1 | tee target/test-output.log | tail -5`
- **AC-4. Given** a region-map config with `slicing_mode = close_holes` over the same annulus object, **when** `execute_prepass_slice_single_layer_impl` runs, **then** the resulting `SliceIR` carries zero holes where the `regular` config carries one (region-map value reaches the slice, not just the unit kernel). | `cargo test -p slicer-core --test algo_prepass_slice_tdd slicing_mode_close_holes_changes_slice_ir 2>&1 | tee target/test-output.log | tail -5`

## Negative Test Cases

- **AC-N1. Given** `slicing_mode = diagonal`, **when** config resolution runs, **then** resolution rejects with a `TypeMismatch`-family error naming the key (unknown enum values never fall through; canonical never enforces — DEV-188(b)). | `cargo test -p slicer-ir --test resolved_config_slicing_mode_tdd unknown_slicing_mode_rejected 2>&1 | tee target/test-output.log | tail -5`
- **AC-N2. Given** the authored tree, **when** the CONFIG_BLOCK padding table is inspected, **then** no `slicing_mode` row exists in `ORCA_CONFIG_PADDING` and the table is untouched by this packet (host-only omission per the packet-287/288 precedent — per-object slicing directives need no reader-visible spelling; canonical spelling rides ticket 132). | `rg -q 'slicing_mode' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-core --test slicing_mode_fill_rule_tdd 2>&1 | tee target/test-output.log | tail -5`

## Authoritative Docs

- `docs/00_project_overview.md` - delegated SUMMARY (modular pipeline + community extensibility constraint on the prepass-seam shape)
- `docs/01_system_architecture.md` - delegated SUMMARY (prepass ownership only — the mode parameterises the existing slice stage; rule 4 trigger test does not fire: in-stage fill-rule parameter, not cross-module algorithm selection)
- `docs/03_wit_and_manifest.md` - delegated SUMMARY (`from_declared` whitelist section only — inapplicable by design: slicer-core reads `ResolvedConfig` via region-map, so no manifest row is declared; ticket-34 lesson cited as the reason no manifest work exists)

## Doc Impact Statement (Required)

- `docs/DEVIATION_LOG.md` section "DEV-188" - `rg -q 'DEV-188' docs/DEVIATION_LOG.md` (filed in Step 4 with (a)+(b) clauses)
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` section "Others / Special mode" - `rg -q 'slicing_mode.*slicer-core' docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` (Step 4 owner correction + P69 2→1 fold note)
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` section "P69" - `rg -q '296-slicing-mode' docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` (Step 4: 1 key in at packet 296, `print_sequence` folded to 124)

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params` (the `slicing_mode` coEnum declaration with `regular`/`even_odd`/`close_holes` and default `Regular`; borrow the default and domain exactly)
- `OrcaSlicerDocumented/src/libslic3r/PrintObjectSlice.cpp` — slicing-mode switch (borrow the Regular→Regular / EvenOdd→EvenOdd / CloseHoles→Positive mapping; port CloseHoles as the Positive branch)
- `OrcaSlicerDocumented/src/libslic3r/TriangleMeshSlicer.hpp` — `MeshSlicingParams::SlicingMode` (borrow the Regular/EvenOdd/Positive/PositiveLargestContour domain shape; PositiveLargestContour is spiral-only and explicitly not borrowed)
- `OrcaSlicerDocumented/src/libslic3r/Preset.cpp` — preset-plumbing entries (named non-borrow: GUI/preset routing, not slicing behaviour)

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

<!-- snippet: closure-record -->
## Closure record

**Status.** Implemented on `pkt/42-slicing-mode-prepass`. All acceptance
criteria and negative criteria are green, the Rule 8 live differential against
the installed OrcaSlicer 2.5.1 matches, and the mandatory Visual Debugger v2
self-QA is inspected and clean for the mode geometry.

### Reconciliation with current master (drift record)

- **Config carrier: no typed `ResolvedConfig` field.** Current master freezes
  the `RegionMapIR` Postcard layout (`region_map_versioned_decode_tdd`); since
  this packet was authored, new host keys ride `HOST_RUNTIME_KEYS` +
  `ResolvedConfig::extensions` + typed accessors (packets `_45`, `_73`
  precedent). `slicing_mode` therefore lives in `HOST_RUNTIME_KEYS`
  (`crates/slicer-ir/src/resolved_config.rs`: `field_type = "string"`,
  `wire_type = "enum"`, `values = ["regular", "even_odd", "close_holes"]`,
  `default = "regular"`, `scope = SCOPE_PRINT`, `denied_scopes = ["extruder",
  "tool"]`, `vector_scope = None`), with `ResolvedConfig::slicing_mode() ->
  Result<SlicingMode, ConfigResolutionError>` reading the extension carrier.
  The per-object overlay still reaches the slice: `resolve_scope_stack` with a
  `ConfigScope::Object` delta resolves `close_holes`, and
  `execute_prepass_slice_single_layer_impl` reads the per-region config via
  `RegionMapIR::config_for`. The `apply_cli_key` compatibility probe is pinned:
  an extension key returns `Ok(false)` (unknown-key fallback to extensions) and
  the value round-trips through `extensions` / `to_config_map`.
- **`SlicingMode` enum** in `crates/slicer-ir/src/slice_ir.rs`
  (`Regular`/`EvenOdd`/`CloseHoles`, `Default = Regular`, `as_canonical_str` +
  strict `from_canonical_str`, serde renames `regular`/`even_odd`/`close_holes`),
  re-exported at the crate root with `SLICING_MODE_VALUES`.
- **Strict unknown-value rejection** is enforced both at the accessor
  (`ResolvedConfig::slicing_mode`, `TypeMismatch` naming the key) and in
  `validate_extension` (`crates/slicer-config/src/resolution.rs`) for the
  resolution path, so `slicing_mode = diagonal` rejects with a
  `TypeMismatch`-family error before slicing (DEV-248(b)).
- **Ledger ID drift:** `DEV-188` was already taken on master by an unrelated
  F5 rib-pair entry. Re-derived `max(DEV-*)` = DEV-247 and filed the packet's
  recorded deviations as **DEV-248** in `docs/DEVIATION_LOG.md` ((a)
  Regular-as-EvenOdd simplification on valid meshes, (b) strict unknown-value
  rejection, plus the extension-carrier reconciliation). `04-asset-tier-assignment.md`
  and `05-asset-packet-list.md` updated (P69 2->1; owner corrected to
  slicer-core prepass; `print_sequence` folded to ticket 124). Per task
  instruction, `docs/specs/orca-feature-gap/map.md` and
  `docs/07_implementation_status.md` were not edited and no new numbered issue
  files were allocated.
- **Count/roster drift:** `HOST_RUNTIME_KEYS` count updated 198 -> 199 in
  `crates/slicer-config/tests/registry_census_tdd.rs`; `slicing_mode` added to
  the `AC1_EXTRUDER_AND_TOOL_DENIED` roster in `scope_eligibility_tdd.rs` and
  the host policy roster in `resolved_config.rs` (the stale internal roster
  also gained the pre-existing missing packet 24/31/37 keys so the check is
  green). `ORCA_CONFIG_PADDING` is untouched and contains no `slicing_mode`
  row; `crates/slicer-gcode/src/serialize.rs` is untouched (AC-N2).

### Acceptance evidence

- **AC-1 / AC-N1.** `cargo test -p slicer-ir --test resolved_config_slicing_mode_tdd`
  -> 2 passed, 0 failed (`schema_declares_slicing_mode`,
  `unknown_slicing_mode_rejected`). Resolution-path coverage:
  `cargo test -p slicer-config --test resolved_config_view_tdd slicing_mode`
  -> 2 passed (`slicing_mode_object_override_reaches_resolved_config`,
  `slicing_mode_unknown_value_is_rejected_at_resolution`).
- **AC-2 / AC-3.** `cargo test -p slicer-core --test slicing_mode_fill_rule_tdd`
  -> 2 passed (`regular_and_even_odd_are_identity_on_valid_mesh` pins
  byte-identical JSON output for `slice_mesh_ex` vs mode-Regular and
  Regular==EvenOdd on cube and annulus; `close_holes_fills_annulus_hole` pins
  zero holes and area 100 mm2 +/- 1% vs regular 84 mm2, plus solid-cube vertex
  preservation). Baseline kernel:
  `cargo test -p slicer-core --features host-algos --test triangle_mesh_slicer_tdd`
  -> 14 passed.
- **AC-4.** `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd slicing_mode`
  -> 2 passed (`slicing_mode_close_holes_changes_slice_ir` and
  `slicing_mode_default_reproduces_baseline`), covering both the direct
  mode-aware entry and the production batch-cache path
  (`batch_slice_objects_by_layer` + `execute_prepass_slice_single_layer_with_cache`).
- **AC-N2.** `rg -q 'slicing_mode' crates/slicer-gcode/src/serialize.rs && exit 1 || exit 0`
  -> exit 0 (zero matches; padding table untouched).

### Rule 8 live differential

- **Oracle:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, generated header
  `; generated by OrcaSlicer 2.5.1 on 2026-12-28`. Presets:
  `target/orca-vendor/BBL/machine/Bambu Lab X1 Carbon 0.4 nozzle.json`,
  `target/orca-vendor/BBL/process/0.20mm Standard @BBL X1C.json`,
  `target/orca-vendor/BBL/filament/Bambu PLA Basic @BBL X1C.json`.
- **Model:** synthetic STL `target/rule8/pkt42/models/ring_24_hole8_z1p2.stl`
  (outer 24x24 mm, through-hole 8x8 mm, 1.2 mm tall = 6 layers; centered at
  125,125 in the STL). Driver / raw logs:
  `target/rule8/pkt42/run42.py`, `run42.log`, `summary.json` (all gitignored
  under `target/`; no Orca outputs or goldens committed).
- **Shared overrides both engines:** `layer_height=0.2`,
  `initial_layer_print_height=0.2`, `line_width=0.4`, all role line widths 0.4,
  `wall_loops=1`, `top_shell_layers=6`, `bottom_shell_layers=6`,
  top/bottom shell thickness 0, `sparse_infill_density=20%` (all layers solid
  at 6 shells), `enable_support=0`, `enable_prime_tower=0`, `skirt_loops=0`,
  `brim_width=0`, `slow_down_layers=0`, `filament_max_volumetric_speed=21`,
  `filament_flow_ratio=1`, filament diameter 1.75, nozzle 0.4, the base role
  speeds from the packet driver. Per-case key: Orca `--slicing-mode
  regular|even_odd|close_holes`; port config `"slicing_mode": "..."`
  (`accept-cli` equivalent not used; the extension carrier is resolved through
  the normal config pipeline).
- **Metric:** parsed extrusion moves per layer; extrusion length (mm); minimum
  distance from the ring's bounding-box centre to any extrusion segment
  (`center_dist`); a layer counts as `center_filled` when `center_dist < 1.0
  mm` (hole half-width is 4.0 mm; open-ring nearest wall is ~4.2 mm).

| Case | Engine | Layers | Extrusion moves | Extrusion length (mm) | Center-filled layers | Per-layer `center_dist` (mm) | Verdict |
|---|---|---:|---:|---:|---:|---|---|
| `regular` | OrcaSlicer 2.5.1 | 6 | 1410 | 8612.396 | 0 | 4.35, 4.20, 4.20, 4.20, 4.20, 4.20 | Open hole (reference) |
| `regular` | PnP port | 6 | 1388 | 8263.046 | 0 | 4.20, 4.20, 4.20, 4.20, 4.20, 4.20 | Match: identical hole-open topology and winding class; length within 4.1% (baseline perimeter/infill split) |
| `even_odd` | OrcaSlicer 2.5.1 | 6 | 1410 | 8612.396 | 0 | 4.35, 4.20, 4.20, 4.20, 4.20, 4.20 | Identical to regular (reference) |
| `even_odd` | PnP port | 6 | 1388 | 8263.046 | 0 | 4.20, 4.20, 4.20, 4.20, 4.20, 4.20 | Identical to regular; matches Orca |
| `close_holes` | OrcaSlicer 2.5.1 | 6 | 1015 | 9674.009 | 6 | 0.00, 0.09, 0.09, 0.09, 0.09, 0.18 | Hole closed on every layer (reference); length rises +12.3% over regular |
| `close_holes` | PnP port | 6 | 924 | 9379.146 | 6 | 0.18, 0.17, 0.12, 0.12, 0.17, 0.18 | Match: hole closed on every layer; length rises +13.5% over regular; absolute length within 3.0% of Orca |

**Verdict.** Both engines agree on the mode semantics: `regular` and
`even_odd` are identical on this valid manifold ring and leave the 8x8 hole
open (centre never filled on any layer); `close_holes` fills the hole on all
six layers in both engines (plus the expected length increase from filling the
hole cross-section). The remaining ~3-4% total-length delta is the pre-existing
PnP-vs-Orca perimeter/infill boundary split, not a mode difference.

### Mandatory Visual Debugger v2 self-QA

- **Review `.gcode` artifacts** (`D:\slicerProject\review_artifacts\gcode\`):
  `pkt42-pnp-regular.gcode`, `pkt42-pnp-even_odd.gcode`,
  `pkt42-pnp-close_holes.gcode`, and the raw OrcaSlicer 2.5.1 exports
  `pkt42-orca-regular.gcode`, `pkt42-orca-even_odd.gcode`,
  `pkt42-orca-close_holes.gcode` (plus `-v2.gcode` marker-translated copies for
  the v2 comparator).
- **Compare commands:** `pnp_cli visual-debug compare --pnp
  <pnp.gcode> --ref <orca-v2.gcode> --out
  D:\slicerProject\review_artifacts\visual_debug_v2_pkt42 [--out .../regular |
  .../even_odd] --views shaded_beads`.
- **Root output (`...\visual_debug_v2_pkt42\compare_summary.md`, close_holes
  pair):** 6 layers compared, **0 warning flags**; IoU 97.25 / 99.61 / 96.36 /
  96.33 / 99.62 / 99.96%, raw XY shift dy = +2.000 mm (model placement
  difference, applied by compare), totals PnP 924 moves / 314.364 mm filament /
  756.1338 mm3 vs Orca 1015 moves / 287.894 mm / 692.4654 mm3. Inspected
  `layer_0_compare.png`, `layer_2_compare.png` (and the remaining layers):
  both panels show the same completely filled 24x24 square with matching
  perimeter and solid-infill hatch; the coverage-diff panel is green over the
  full area with only the baseline thin wall-border line.
- **`regular/` and `even_odd/` outputs** (`...\regular\compare_summary.md`,
  `...\even_odd\compare_summary.md`): identical to each other; 6 layers; IoU
  95.84 / 99.49 / 94.53 / 94.52 / 99.51 / 99.95%; totals PnP 1388 moves /
  276.875 mm / 665.9622 mm3 vs Orca 1410 moves / 256.282 mm / 616.4299 mm3.
  Inspected `layer_2_compare.png` for both: PnP and Orca both show the same
  24x24 ring with the 8x8 square hole (hole borders coincide); the only
  warnings are the Orca-only 5.45/5.46% thin wall-border band on layers 2/3
  (just over the 5% heuristic threshold; the same baseline perimeter width /
  inset difference, not a mode geometry defect). No mode-related geometry or
  parity defect was visible; no fix required.
- **PNG paths:** `D:\slicerProject\review_artifacts\visual_debug_v2_pkt42\layer_{0..5}_compare.png`,
  `...\regular\layer_{0..5}_compare.png`,
  `...\even_odd\layer_{0..5}_compare.png`; summaries at the three
  `compare_summary.md` paths above.

### Gates (all exit 0)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check`
  (final build rebuilt 91 guests; `--sync-locks` converged 64 guest lockfiles to
  bitflags 2.13.3; final `--check` exit 0 / fresh).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check`
  (723 module keys, 217 host keys, 35 Orca deviations).
- `cargo test -p slicer-ir --test resolved_config_slicing_mode_tdd` (2 passed);
  `cargo test -p slicer-ir --lib scope_eligibility_tests` (2 passed).
- `cargo test -p slicer-core --test slicing_mode_fill_rule_tdd` (2 passed);
  `cargo test -p slicer-core --features host-algos --test algo_prepass_slice_tdd slicing_mode`
  (2 passed); `cargo test -p slicer-core --features host-algos --test triangle_mesh_slicer_tdd`
  (14 passed).
- `cargo test -p slicer-config --test registry_census_tdd` (16 passed);
  `scope_eligibility_tdd` (10 passed); `registry_assembly_tdd` (34 passed);
  `resolved_config_view_tdd slicing_mode` (2 passed).
- `cargo test -p slicer-runtime --test unit slicing_mode_matches_host_runtime_declaration`
  (1 passed).
- `cargo check --workspace --all-targets` (exit 0);
  `cargo clippy --workspace --all-targets -- -D warnings` (exit 0);
  `cargo check --target wasm32-unknown-unknown -p pnp-wasm` (exit 0).
- `cargo xtask check-literals` (0 violations); `cargo xtask check-test-quality`
  (0 findings); `cargo xtask check-fmt` (97 packages clean).

**Remaining packet-local risk:** none material. The recorded DEV-248(a)
Regular-as-EvenOdd simplification is intentionally identical on valid manifold
meshes and diverges only on invalid self-overlapping loops (out of scope).
