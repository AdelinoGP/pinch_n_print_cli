---
status: implemented
packet: orca-feature-gaps_41_print-sequence-tool-ordering
legacy_id: 295-print-sequence-tool-ordering (P66)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/73-author-packet-p66-quality-layer-height-tool-ordering.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 73 (P66).
---

# Packet Contract: orca-feature-gaps_41_print-sequence-tool-ordering

## Goal

Make the P66 print-sequence trio drive per-layer tool visitation order at parity with canonical `ToolOrdering` — `first_layer_print_sequence` / `other_layers_print_sequence` as global tool-index lists plus `other_layers_print_sequence_nums` as the repeat count — ported as one sequence-driven stable re-sort inside the host emitter, with no new module, IR field, WIT change, or manifest row.

## Scope Boundaries

P66 is three Tier B keys whose canonical behaviour is global tool ordering in `ToolOrdering.cpp`, not purge accounting: the first-layer list re-sorts first-layer tools, the other-layer list plus repeat count override per-layer order for layer ranges. Claim-time grounding (ticket 73) holds all three in: each is live in canonical's slicing pipeline (no dead key, no alias) and zero-occurrence as behaviour in this tree (no `crates/`/`modules/`/`xtask/` read, no `ORCA_CONFIG_PADDING` row, no prior packet). The tier table's `tool-ordering` owner is corrected to `crates/slicer-gcode` (ticket-27/39/40 precedent): this tree has no `ToolOrdering` module — per-layer tool order is owned by the host emission stage (`DefaultGCodeEmitter::emit_gcode` over `LayerCollectionIR`, with the existing `apply_cross_layer_tool_rotation`), so the sequence sort lands there. The packet declares three scalar-global `ResolvedConfig` fields (canonical defaults `[0.0]` / `[0.0]` / `0`, inert via the ported ignore-conditions), stable-sorts each covered layer's tools by sequence position, and leaves geometry untouched (pure reorder — entities carrying an `order_lock` tag stay pinned at authored positions per ADR-0062, so locked blocks never split or interleave). Canonical per-object first-layer area ordering and grouping-record ranges are recorded simplifications (DEV-258(b)+(c)); canonical's unenforced bounds are deliberately enforced here (DEV-258(d)); the `coInts`-vs-`float-list` spelling is a recorded shape divergence (DEV-258(a)).

## Prerequisites and Blockers

- Depends on: nothing. All symbols below are live on HEAD (verified at authoring); the emission stage and `with_resolved_config` test seam are landed tree code, not packet dependencies.
- Related work, not a blocker: ticket 125 (per-tool model) — explicitly NOT this packet's axis (these are global ordered tool-index lists, not per-extruder vectors; sub-agent verified `coInts`/`coInt` scalar-global shape); ticket 122 (prime tower body) — ordering composes with any tower output, no sequencing edge; packet 294 (P65 flush-into) — purge-volume accounting, not order; no shared helper, no dep.
- Unblocks: wayfinder ticket 73 (P66 closes with all three keys in). No edge to any other draft packet.
- Activation blockers: none. DEV-258 is the next collision-free ID (LOG max DEV-171; drafts claim DEV-172–DEV-186 — re-derive `max(DEV-*)` over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` before writing the row).

## Acceptance Criteria

- **AC-1. Given** default config, **when** `ResolvedConfig` is inspected, **then** all three keys exist with canonical defaults — `first_layer_print_sequence = [0.0]`, `other_layers_print_sequence = [0.0]`, `other_layers_print_sequence_nums = 0` — and a `1,0` / `1,0` / `2` config round-trips through `apply_cli_key` exactly. (Reconciled to current master's `HOST_RUNTIME_KEYS` + `ResolvedConfig::extensions` carrier + typed accessors so the frozen `RegionMapIR` Postcard layout stays unchanged; see closure record.) | `cargo test -p slicer-ir --test resolved_config_print_sequence_tdd schema_declares_print_sequence_keys 2>&1 | tee target/test-output.log | tail -5`
- **AC-2. Given** default config, **when** a two-tool multi-layer print is emitted, **then** the emitted tool order per layer is byte-identical to the pre-packet baseline (defaults inert: first-layer list shorter than the layer's tool set, other-layer count zero). | `cargo test -p slicer-gcode --test print_sequence_ordering_tdd defaults_are_identity 2>&1 | tee target/test-output.log | tail -5`
- **AC-3. Given** `first_layer_print_sequence = [1, 0]` over a layer-0 carrying tools `{0, 1}`, **when** emission runs, **then** layer-0's tool visitation order is `[1, 0]` while layers ≥ 1 keep baseline order; and with the default `[0]` the order is unchanged from baseline. | `cargo test -p slicer-gcode --test print_sequence_ordering_tdd first_layer_sequence_resorts_layer_zero_only 2>&1 | tee target/test-output.log | tail -5`
- **AC-4. Given** `other_layers_print_sequence = [1, 0]` with `other_layers_print_sequence_nums = 1` over layers 1..2 carrying tools `{0, 1}`, **when** emission runs, **then** each covered layer's tool visitation order is `[1, 0]`; and with nums `0` the order is baseline (count-zero inert). | `cargo test -p slicer-gcode --test print_sequence_ordering_tdd other_layer_sequence_and_zero_count 2>&1 | tee target/test-output.log | tail -5`
- **AC-5. Given** `other_layers_print_sequence = [1, 0]` with `other_layers_print_sequence_nums = 2` over layers 1..4 carrying tools `{0, 1}`, **when** emission runs, **then** layers 1..2 (first cycle) and layers 3..4 (second cycle) each visit `[1, 0]`, while layer 5 (beyond `len(seq) × nums`) keeps baseline order. | `cargo test -p slicer-gcode --test print_sequence_ordering_tdd repeat_count_covers_first_n_cycles_only 2>&1 | tee target/test-output.log | tail -5`
- **AC-6. Given** `first_layer_print_sequence = [1, 0]` over a layer-0 whose tool-1 entities include a locked run (`path.order_lock = Some(tag)`) authored between two tool-0 entities, **when** emission runs, **then** every locked entity stays at its authored index while unlocked entities stable-partition around them (ADR-0062: locked blocks stay adjacent in authored order). | `cargo test -p slicer-gcode --test print_sequence_ordering_tdd locked_entities_pinned_at_authored_positions 2>&1 | tee target/test-output.log | tail -5`

## Negative Test Cases

- **AC-N1. Given** the authored tree, **when** the CONFIG_BLOCK padding table is inspected, **then** no `first_layer_print_sequence` / `other_layers_print_sequence` row exists in `ORCA_CONFIG_PADDING` and the table is untouched by this packet (host-only omission per the packet-287/288 precedent — ordering directives need no reader-visible spelling; canonical spelling rides ticket 132). (Reconciled from the authored bare `print_sequence` grep, which current master already matches for packet 57's unrelated sequential-print key in `serialize.rs`; see closure record.) | `rg -q 'first_layer_print_sequence|other_layers_print_sequence' crates/slicer-gcode/src/serialize.rs crates/slicer-gcode/src/compat/orca.rs && exit 1 || exit 0`
- **AC-N2. Given** `first_layer_print_sequence = [-1, 0]`, **when** config resolution runs, **then** resolution rejects with a `TypeMismatch`-family error naming the key (negatives are never tool indices; canonical never enforces — DEV-258(d)). | `cargo test -p slicer-ir --test resolved_config_print_sequence_tdd negative_sequence_entry_rejected 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-gcode --test print_sequence_ordering_tdd 2>&1 | tee target/test-output.log | tail -5`

## Authoritative Docs

- `docs/00_project_overview.md` - delegated SUMMARY (modular pipeline + community extensibility constraint on the host-emitter-seam shape)
- `docs/01_system_architecture.md` - delegated SUMMARY (emission-stage ownership only — the sequence sort parameterises the existing host ordering stage; rule 4 trigger test does not fire: in-stage ordering parameter, not cross-module algorithm selection)
- `docs/03_wit_and_manifest.md` - delegated SUMMARY (`from_declared` whitelist section only — inapplicable by design: host emitter reads `ResolvedConfig` directly, so no manifest row is declared; ticket-34 lesson cited as the reason no manifest work exists)

## Doc Impact Statement (Required)

- `docs/DEVIATION_LOG.md` section "DEV-258" - `rg -q 'DEV-258' docs/DEVIATION_LOG.md` (filed in Step 4 with (a)+(b)+(c)+(d)+(e) clauses; authored as DEV-187, re-derived to DEV-258)
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` section "Quality / Layer height" - `rg -q 'first_layer_print_sequence.*slicer-gcode' docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` (Step 4 owner correction)
- `docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` section "P66" - `rg -q '295-print-sequence' docs/specs/orca-feature-gap/issues/05-asset-packet-list.md` (Step 4: 3 keys in at packet 295)

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` — `PrintConfigDef::init_fff_params` (the two `coInts` + one `coInt` declarations with defaults `{0}`/`{0}`/`0`; borrow the defaults exactly — port spells the lists `float-list`, DEV-258(a))
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `apply_first_layer_order` (borrow the sort-by-position shape and the shorter-than-tool-order ignore-condition; port the stable-sort with absent-tools-last)
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `ToolOrdering::generate_first_layer_tool_order` (both overloads) (named non-borrow for the area-ordered base — the port has no per-object first-layer area computation; cite as the DEV-258(c) evidence)
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `ToolOrdering::get_recommended_filament_maps` (borrow the empty-input / zero-count ignore shape; grouping-record ranges named non-borrow — DEV-258(b) evidence)
- `OrcaSlicerDocumented/src/libslic3r/GCode/ToolOrdering.cpp` — `ToolOrdering::reorder_extruders_for_minimum_flush_volume` (borrow the repeated range/list record shape; flush-optimisation override named non-borrow — the port has no ordering optimisation to override, DEV-258(b) evidence)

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

**Status.** Implemented on `pkt/41-print-sequence-tool-ordering` (worktree
`D:\slicerProject\pinch_n_print_cli_6`). All acceptance criteria and negative
criteria are green (AC-N1's grep reconciled below), the Rule 8 live
differential against installed OrcaSlicer 2.5.1 is recorded, and the mandatory
Visual Debugger v2 self-QA is inspected and clean.

### Reconciliation with current master (drift record)

1. **Config carrier: no new typed `ResolvedConfig` field.** Current master
   freezes the `RegionMapIR` Postcard layout (`region_map_versioned_decode_tdd`),
   so new host keys ride `HOST_RUNTIME_KEYS` + `ResolvedConfig::extensions` +
   typed accessors (packets 42/47/73 precedent). The three keys are
   `HOST_RUNTIME_KEYS` rows (`crates/slicer-ir/src/resolved_config.rs`):
   `first_layer_print_sequence` / `other_layers_print_sequence` (`field_type =
   "float-list"`, `default = Some("0")`, `meta.min = Some(0.0)`) and
   `other_layers_print_sequence_nums` (`field_type = "int"`, `default =
   Some("0")`, `meta.min = Some(0.0)`), all `scope = SCOPE_PRINT`,
   `selector = false`, `vector_scope = None`, `omit_from_config_block = false`.
   Typed accessors `ResolvedConfig::first_layer_print_sequence()`,
   `other_layers_print_sequence()`, `other_layers_print_sequence_nums()` read
   the extension carrier (absent -> canonical `[0]` / `[0]` / `0`), round
   float-list entries to tool indices, and reject negative / non-finite entries
   with `ConfigResolutionError::TypeMismatch` naming the key. `apply_cli_key`
   returns `Ok(false)` for these extension keys and the value round-trips
   through `extensions` / `to_config_map`; `seed_registry_defaults` seeds
   `List([Float(0.0)])` / `List([Float(0.0)])` / `Int(0)` on resolved defaults.
   `validate_extension` (`crates/slicer-config/src/resolution.rs`) rejects
   negative sequence entries with the same `TypeMismatch` contract.
2. **`HOST_RUNTIME_KEYS` count.** 204 -> 207; `registry_census_tdd.rs` count,
   comment and ordered roster updated with the three keys.
3. **`denied_scopes = ["extruder", "tool"]` rule.** Canonical declares all
   three keys in `PrintConfig` (print-wide, not object/region). Current master's
   ADR-0075 whole-print policy (`WHOLE_PRINT_ONLY_SCOPES`) applies rather than
   the object-capable `["extruder", "tool"]` policy used by `slicing_mode` /
   `interface_shells`; the rows carry `WHOLE_PRINT_ONLY_SCOPES`, are listed in
   `WHOLE_PRINT_ONLY_HOST_KEYS` (`resolved_config.rs`) and `AC1_WHOLE_PRINT_ONLY`
   (`scope_eligibility_tdd.rs`), and an object-scope statement rejects as
   `ResolutionError::ScopeDenied` (covered in `resolved_config_view_tdd`).
4. **`ORCA_CONFIG_PADDING` count.** 16 rows; table and `serialize.rs` untouched
   by this packet. AC-N1's authored bare grep `print_sequence` in
   `serialize.rs` was already red on current master because packet 57's
   sequential-printing key `print_sequence` has a dedicated test and comments
   in that file; reconciled AC-N1 to grep the three packet keys across
   `serialize.rs` and `compat/orca.rs` (zero matches). No padding row added;
   the resolved keys emit naturally through the registry.
5. **Deviation ID.** Authored as `DEV-187`; re-derived `max(DEV-*)` over
   `docs/DEVIATION_LOG.md` + `docs/spec_packets/` = `DEV-257`; filed `DEV-258`
   with clauses (a)-(e). `04-asset-tier-assignment.md` Quality / Layer height
   rows and `05-asset-packet-list.md` P66 annotated with the 2026-12-29
   implementation record; `map.md`, `docs/07_implementation_status.md`, and new
   numbered issue files were not edited.
6. **IR / WIT / schema versions untouched.** Current
   `CURRENT_SLICE_IR_SCHEMA_VERSION` = 4.13.0,
   `CURRENT_INFILL_IR_SCHEMA_VERSION` = 1.3.0,
   `CURRENT_PERIMETER_IR_SCHEMA_VERSION` = 1.2.0,
   `CURRENT_REGION_MAP_IR_SCHEMA_VERSION` = 4.0.0,
   `CURRENT_LAYER_COLLECTION_IR_SCHEMA_VERSION` = 1.5.0; WIT packages unchanged
   (`slicer:root@1.0.0`, `slicer:ir-handles@2.0.0`, etc.). No taxonomy,
   manifest, or guest source change (`DEV-258` reconciliation).
7. **Canonical indexing, record ranges and downstream carry (Rule 8 measured).**
   Installed OrcaSlicer 2.5.1 treats `first_layer_print_sequence` entries as
   **1-based filament IDs** (`2,1` puts tool 1 first; `1,0` leaves the 2-tool
   order unchanged) while the port's `PrintEntity.tool_index` contract is
   0-based (`[1,0]` puts tool 1 first, pinned by AC-3). `other_layers_print_sequence`
   with `nums = N` splits the flat list into N records
   `[start_layer,end_layer,tool IDs...]` over 1-based inclusive layers
   (`get_recommended_filament_maps` / `reorder_extruders_for_minimum_flush_volume`),
   not `len(seq)`-layer cycles; and the port applies the sequence after
   `apply_cross_layer_tool_rotation`, so layers beyond a changed layer keep the
   port baseline phase (AC-3 pins baseline layers >= 1). DEV-258(e) records
   these measured divergences; Rule 8 configs are mapped (`PnP [1,0]` <->
   Orca `2,1`; `PnP other [1,0] nums=1` <-> Orca record `2,3,2,1` nums=1; n2
   <-> records `2,3,2,1,4,5,2,1` nums=2).
8. **Pre-existing `slicer-config` red.** Full-crate
   `cargo test -p slicer-config` has one pre-existing failure in
   `automatic_value_expansion_tdd::registry_negative_sentinel_census_has_no_unowned_phase_c_candidate`
   on `skirt_start_angle` (packet 08 module default `-135.0` / min `-180.0`
   unclassified in that test); unrelated to this packet (this packet's rows all
   have `min = Some(0.0)` and the file is untouched from HEAD). Every
   registry/scope/census test named for this packet passes.

### Acceptance evidence

- **AC-1.** `cargo test -p slicer-ir --test resolved_config_print_sequence_tdd
  schema_declares_print_sequence_keys` -> 1 passed (plus companion
  `negative_sequence_entry_rejected` -> 1 passed; file total 2 passed).
  Defaults, `apply_cli_key` extension round-trip (`1,0` / `1,0` / `2`),
  float-list rounding, and negative/wrong-type rejections pinned.
- **AC-2..AC-6.** `cargo test -p slicer-gcode --test
  print_sequence_ordering_tdd` -> 5 passed (`defaults_are_identity`,
  `first_layer_sequence_resorts_layer_zero_only`,
  `other_layer_sequence_and_zero_count`,
  `repeat_count_covers_first_n_cycles_only`,
  `locked_entities_pinned_at_authored_positions`, exit 0).
- **Kernel / rotation regression.** `cargo test -p slicer-gcode --lib emit` ->
  17 passed (including the six new kernel/ordering tests and all
  `apply_cross_layer_tool_rotation_*` tests).
- **AC-N1.** Reconciled grep
  `rg -q 'first_layer_print_sequence|other_layers_print_sequence'
  crates/slicer-gcode/src/serialize.rs crates/slicer-gcode/src/compat/orca.rs
  && exit 1 || exit 0` -> exit 0 (no matches; padding table untouched).
- **AC-N2.** Covered by `negative_sequence_entry_rejected` in
  `resolved_config_print_sequence_tdd`; resolution path covered by
  `cargo test -p slicer-config --test resolved_config_view_tdd print_sequence`
  -> 2 passed (`print_sequence_defaults_and_roundtrip_resolve`,
  `print_sequence_negative_entry_rejected_at_resolution`).
- **Config/docs locks.** `cargo test -p slicer-ir --test
  resolved_config_defaults_tdd` -> 10 passed; `cargo test -p slicer-ir --lib
  scope_eligibility_tests` -> 2 passed; `cargo test -p slicer-config --test
  registry_census_tdd` -> 16 passed; `scope_eligibility_tdd` -> 10 passed;
  `registry_assembly_tdd` -> 34 passed; `resolved_config_view_tdd` -> 17
  passed; `cargo test -p slicer-runtime --test unit host_keys_doc_lock_tdd` ->
  18 passed; `cargo test -p slicer-ir` -> all targets green;
  `cargo test -p slicer-gcode` -> all targets green; `cargo test -p
  slicer-runtime --test integration gcode_header_thumbnail_config_blocks_tdd`
  -> 29 passed.

### Rule 8 live differential (OrcaSlicer 2.5.1)

- **Oracle binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code
  header `; generated by OrcaSlicer 2.5.1 on 2026-12-29`.
- **Presets (vendor cache `target/orca-vendor/BBL`):** machine `Bambu Lab X1
  Carbon 0.4 nozzle.json`, process `0.20mm Standard @BBL X1C.json`, filaments
  `Bambu PLA Basic @BBL X1C.json` + `Bambu PLA Matte @BBL X1C.json`.
- **Model / driver (ignored scratch):**
  `target/rule8/pkt41/models/painted_two_tool_blocks.3mf` (one object, two
  disconnected 12x8x1.0 mm blocks painted `paint_color="4"` -> tool 0 and
  `paint_color="8"` -> tool 1, 5 layers at 0.2 mm), generated by
  `target/rule8/pkt41/make_painted_model.py`; driver
  `target/rule8/pkt41/run_pkt41.py`; results
  `target/rule8/pkt41/results.json`. Common overrides: 0.2 mm layers, 0.4 mm
  line width on all roles, 1 wall, 1 top / 1 bottom shell, 0 shell thickness,
  0% sparse infill, supports/prime tower/skirt/brim off, arc fitting off.
  Orca command uses `--load-settings` / `--load-filaments` / `--arrange=0`
  with hyphenated options; port command is `pnp_cli.exe slice --model ...
  --config ... --module-dir modules/core-modules --no-default-module-paths
  --no-progress-events --output ...`.
- **Measured per-layer tool visitation order** (layer 0..4; PnP from
  `; filament: tool=` comments, Orca from extruding X ranges mapped to the two
  blocks):

| Case | Port config | OrcaSlicer 2.5.1 config | PnP port orders | Orca orders | Verdict |
|---|---|---|---|---|---|
| `default` | defaults | defaults | `[0,1] [1,0] [0,1] [1,0] [0,1]` | `[0,1] [1,0] [0,1] [1,0] [0,1]` | **Exact match** all 5 layers (defaults inert; cross-layer alternation agrees) |
| `first-layer` | `first_layer_print_sequence=[1,0]` | `--first-layer-print-sequence=2,1 --first-layer-sequence-choice=Customize` | `[1,0] [1,0] [0,1] [1,0] [0,1]` | `[1,0] [0,1] [1,0] [0,1] [1,0]` | **Match on layer 0** (`[1,0]` -> tool 1 first). Layers >= 1 diverge in phase: port applies the sort after rotation (AC-3 pins baseline layers >= 1); canonical re-plans them (DEV-258(e)). Raw Orca `--first-layer-print-sequence=1,0` (0-based spelling) is a no-op (`[0,1]...`), evidencing canonical 1-based IDs. |
| `other-layers-n1` | `other_layers_print_sequence=[1,0]`, `nums=1` | `--other-layers-print-sequence=2,3,2,1 --other-layers-print-sequence-nums=1 --other-layers-sequence-choice=Customize` | `[0,1] [1,0] [1,0] [1,0] [0,1]` | `[0,1] [1,0] [1,0] [0,1] [1,0]` | **Match on covered layers 1..2** (`[1,0]`); layer 3..4 beyond coverage keep baseline with the downstream phase difference from the covered-layer ending tool (DEV-258(e)). |
| `other-layers-n2` | `other_layers_print_sequence=[1,0]`, `nums=2` | `--other-layers-print-sequence=2,3,2,1,4,5,2,1 --other-layers-print-sequence-nums=2 --other-layers-sequence-choice=Customize` | `[0,1] [1,0] [1,0] [1,0] [1,0]` | `[0,1] [1,0] [1,0] [1,0] [1,0]` | **Exact match** all 5 layers (full coverage removes the downstream carry difference) |

**Verdict.** Defaults and full-coverage other-layer ordering match canonical
layer-for-layer; first-layer ordering matches on the targeted layer; the
remaining phase differences and the 0-based vs 1-based / cycle-vs-record config
spellings are the documented simplifications in `DEV-258(b)+(e)`.

### Mandatory Visual Debugger v2 self-QA

- **Review `.gcode` artifacts** (`D:\slicerProject\review_artifacts\gcode\`):
  `pkt41-pnp-default.gcode`, `pkt41-pnp-first-layer.gcode`,
  `pkt41-pnp-other-layers-n1.gcode`, `pkt41-pnp-other-layers-n2.gcode`; raw
  Orca exports `pkt41-orca-default.gcode`,
  `pkt41-orca-first-layer.gcode`, `pkt41-orca-other-layers-n1.gcode`,
  `pkt41-orca-other-layers-n2.gcode`, plus `-v2.gcode` marker-translated
  copies for the comparator (`; CHANGE_LAYER` -> `;LAYER_CHANGE`,
  `; Z_HEIGHT:` -> `;Z:`, `; FEATURE:` -> `;TYPE:`, and the duplicate
  `; layer num/total_layer_count:` delimiter neutralized).
- **Compare commands:**
  `pnp_cli.exe visual-debug compare --pnp <pnp.gcode> --ref <orca-v2.gcode>
  --out D:\slicerProject\review_artifacts\visual_debug_v2_pkt41
  --views shaded_beads,isometric_3d` for the default pair; same command with
  subdirectories `...\first_layer`, `...\other_layers_n1`,
  `...\other_layers_n2` for the sequence cases.
- **Root output (`...\visual_debug_v2_pkt41\compare_summary.md`, default
  pair):** 5 layer pairs x 2 views = 10 rows, **0 warning flags**; IoU
  91.38%/92.93% (layer 0), 83.22%/96.16% (layer 1), 83.22%/96.29% (layer 2),
  83.22%/96.44% (layer 3), 97.55%/96.53% (layer 4); raw XY shift dy = +2.000
  mm (placement difference, applied); totals PnP 268 moves / 43.169 mm
  filament / 103.8343 mm3 vs Orca 246 moves / 37.635 mm / 90.5220 mm3.
  Sub-bundles (`first_layer`, `other_layers_n1`, `other_layers_n2`) report the
  same 10 rows / 0 warning flags and geometry totals (tool ordering changes
  do not alter geometry).
- **PNG inspection:** read
  `layer_0_shaded_beads_compare.png`, `layer_0_isometric_3d_compare.png`,
  `layer_1_shaded_beads_compare.png`, `layer_2_shaded_beads_compare.png`,
  `layer_4_isometric_3d_compare.png`, plus
  `other_layers_n2\layer_2_shaded_beads_compare.png` and
  `first_layer\layer_0_shaded_beads_compare.png`. Both panels show the same
  two 12x8 mm blocks at every layer: layer 0 bottom-surface hatch matches,
  layers 1-3 show coincident wall-only rings, layer 4 top-surface hatch
  matches; coverage-diff panels are green with only the thin wall-border band
  `PnP-only` (2.4-16.8%) and `Orca-only` 0-0.12% (no Orca-only gap). No
  ordering-induced geometry defect; no fix required.
- **PNG paths:** `D:\slicerProject\review_artifacts\visual_debug_v2_pkt41\layer_{0..4}_{shaded_beads,isometric_3d}_compare.png`,
  `...\first_layer\...`, `...\other_layers_n1\...`,
  `...\other_layers_n2\...`; summaries at the four `compare_summary.md`
  paths above.

### Gates (all exit 0 unless noted)

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo
  xtask build-guests --check` -> sync 65 lockfile(s) (27 root-workspace members
  skipped; `interlocking-beams/wit-guest/Cargo.lock` bitflags 2.13.2 ->
  2.13.3), built 82 guest(s), final `--check` exit 0 / fresh.
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` ->
  regenerated, `OK: doc 15 generated sections current (744 module keys, 225
  host keys, 35 Orca deviation(s))`.
- `cargo check --workspace --all-targets` -> exit 0.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` -> exit 0.
- `cargo clippy --workspace --all-targets -- -D warnings` -> exit 0.
- `cargo xtask check-literals` -> 0 violations (watchlist 261 types).
- `cargo xtask check-test-quality` -> 0 findings (enforce mode).
- `cargo xtask check-fmt` -> 98 package(s) clean.
- Packet and affected tests: `cargo test -p slicer-ir` -> all targets green;
  `cargo test -p slicer-gcode` -> all targets green; `cargo test -p
  slicer-config --test registry_census_tdd` -> 16 passed; `scope_eligibility_tdd`
  -> 10 passed; `registry_assembly_tdd` -> 34 passed;
  `resolved_config_view_tdd` -> 17 passed; `automatic_value_expansion_tdd` ->
  15 passed, 1 pre-existing unrelated failure recorded in drift item 8;
  `cargo test -p slicer-runtime --test unit host_keys_doc_lock_tdd` -> 18
  passed; `tool_ordering_tdd` -> 3 passed; `cargo test -p slicer-runtime --test
  integration gcode_header_thumbnail_config_blocks_tdd` -> 29 passed.

**Remaining packet-local risk:** none material beyond the recorded DEV-258
simplifications (0-based tool indices vs canonical 1-based filament IDs;
cycle-vs-record `other_layers_print_sequence_nums` model; by-layer-only
application after rotation; no per-object area-ordered first-layer base).
