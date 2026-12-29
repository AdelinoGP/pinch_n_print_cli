---
status: implemented
packet: orca-feature-gaps_47_interface-shells-classic-perimeters
legacy_id: 301-interface-shells-classic-perimeters (P76)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/83-author-packet-p76-multimaterial-multimaterial-advanced-classic-perimeters.md (wayfinder map: Close the OrcaSlicer FFF feature gap)
context_cost_estimate: M
copy_note: Queue packet from the wayfinder map "Close the OrcaSlicer FFF feature gap"; authored under ticket 83 (P76).
---

# Packet Contract: orca-feature-gaps_47_interface-shells-classic-perimeters

## Goal

Make the P76 `interface_shells` key drive the tree pipeline at canonical value semantics — intersecting bodies classify shells collectively unless the key forces each body self-standing — with zero declaration-only keys and byte-identical defaults on single-body prints.

## Scope Boundaries

P76 is one Tier B key owned by multimaterial advanced (`PrintObject.cpp` plus `PerimeterGenerator.cpp` in canonical: the same-region-vs-collective upper/lower arms), live in canonical's slicing pipeline and zero-occurrence as behaviour in this tree. Claim-time grounding (ticket 83) holds it in: no live decision point exists (the tree's `compute_region_updates` reads only same-timeline neighbours — the enabled shape hardcoded), no draft packet owns the decision (packets 299/300 name it as P76's non-borrow), and the tier-table owner is accurate but narrowed for this tree — the seam is the host prepass `commit_shell_classification_builtin`, never a module (the perimeter modules consume preclassified buckets; ticket-36 precedent). The packet wires it through one new `ResolvedConfig` bool (per-object via the existing overlay, explicitly not ticket 125's tool axis): the flag switches the neighbour source for the whole per-timeline computation between same-timeline polys (enabled, pre-packet shape) and the collective all-timelines union at the neighbour slice (disabled, canonical default). Rule 4 does not fire: the arms branch inside one prepass seam, not cross-module algorithm selection — there are no claim holders to create, mirroring the `seam_position` precedent in the map Notes.

## Prerequisites and Blockers

- Depends on: nothing. All symbols below are live on HEAD (verified at authoring); `commit_shell_classification_builtin`, `compute_region_updates`, `resolve_shell_counts`, `clone_region_polys`, `build_region_timelines`, the `declare_resolved_config!` macro, `region_map.config_for`, `RegionMapIR::intern_config`, `split_top_surfaces`, and the arachne `only_one_wall_top` second pass are landed tree code, not packet dependencies. Exact canonical formulas the wiring mirrors are borrowed via implementer-side delegated oracle reads (design.md lists them).
- Related work, not a blocker: draft packet 299 (P73 — the same prepass file gains vertical-shell/extra-solid/combination stages; this packet's resolver call and `compute_region_updates` argument merge with — never duplicate — its edits; sequencing is file-merge order, not an activation dep); ticket 122 (prime-tower body — no shared helper, no dep); ticket 124 (sequential-printing validator — the `Print.cpp` reslice-invalidation entries ride it, named non-borrow); ticket 125 (per-tool model — explicitly NOT this packet's axis: the key is a canonical scalar, carried by the existing per-object overlay, 290/291/296 precedent); ticket 132 (CONFIG_BLOCK reader contract — the padding twin is untouched and the true-value spelling rides there; the `to_config_map` arm shadows the twin with the live value, 284–286 precedent); packet 264 (top-bottom surfaces — no shared helper, no dep).
- Unblocks: wayfinder ticket 83 (P76 closes when this packet is authored). No edge to any other draft packet (packets 299/300 mention the key only as P76's non-borrow — a handoff, not ownership).
- Activation blockers: none. One deviation ID is minted (DEV-192, verified absent from the log and all drafts at authoring); if implementation surfaces another, re-derive `max(DEV-*)` over `docs/DEVIATION_LOG.md` + `docs/spec_packets/*/` before writing the row.

## Acceptance Criteria

- **AC-1. Given** `crates/slicer-ir/src/resolved_config.rs`, **when** the `HOST_RUNTIME_KEYS` table and `ResolvedConfig::interface_shells` accessor are inspected, **then** `interface_shells` is declared as `bool` default `"false"` with `scope: SCOPE_PRINT` and `denied_scopes = ["extruder", "tool"]`, the accessor reads the `ResolvedConfig::extensions` carrier defaulting to `false`, and the live `ConfigValue::Bool` reaches `to_config_map`. (Reconciled from the authored `declare_resolved_config!` typed-field/`to_config_map` arm to master's S8 `HOST_RUNTIME_KEYS` + `extensions` carrier so the frozen `RegionMapIR` postcard layout stays unchanged; see closure record.) | `rg -q 'key: "interface_shells"' crates/slicer-ir/src/resolved_config.rs && rg -q 'pub fn interface_shells' crates/slicer-ir/src/resolved_config.rs && cargo test -p slicer-ir --lib interface_shells 2>&1 | tee target/test-output.log | tail -3`
- **AC-2. Given** a two-layer two-object fixture where object `b`'s upper layer covers object `a`'s exposed ring (object `a` lower full / upper left-half, object `b` lower full / upper full), sliced with `interface_shells = true` versus `false` (counts `1`/`1`, all else default), **when** their committed `SliceIR` vectors are compared, **then** the `false` run stamps empty `top_solid_fill` on `a`'s lower layer (the ring is covered by `b`'s upper layer) while the `true` run stamps the `x in [10, 20]` mm strip (self-standing, pre-packet shape), and repeated `false` runs are identical. | `cargo test -p slicer-runtime --lib interface_shells_false_uses_collective_upper_cover 2>&1 | tee target/test-output.log | tail -5`
- **AC-3. Given** the mirrored fixture where object `a`'s upper layer overhangs its own lower layer but is supported by object `b`'s lower layer, **when** `true` versus `false` runs are compared, **then** the `true` run stamps the overhang strip as `bottom_solid_fill` on `a`'s upper layer (bottom resting on other material — the canonical extra bottom) while the `false` run stamps it empty. | `cargo test -p slicer-runtime --lib interface_shells_true_marks_bottom_on_other_material 2>&1 | tee target/test-output.log | tail -5`
- **AC-4. Given** a single-object cuboid fixture sliced with the key unset (canonical default `false`) versus `true` (all else default), **when** the committed `SliceIR` vectors are compared, **then** they are byte-identical to each other and to the pre-packet baseline (one timeline: the collective union equals the region's own polys, so the default changes nothing on single-body prints). | `cargo test -p slicer-runtime --lib interface_shells_defaults_are_identity_single_region 2>&1 | tee target/test-output.log | tail -5`
- **AC-5. Given** the packet's disposition table and the deviation log, **when** they are read, **then** the table lists exactly the 1 P76 key, wired, with zero declaration-only keys, `DEV-249` names this packet's divergences in `docs/DEVIATION_LOG.md`, the regenerated `docs/15` tables contain the new key, and the doc-15 freshness gate passes. (DEV-192 was taken on master; re-derived max `DEV-*` = 248, minted `DEV-249`.) | `rg -q 'declaration-only keys: 0' docs/spec_packets/orca-feature-gaps_47_interface-shells-classic-perimeters/requirements.md && rg -q 'DEV-249' docs/DEVIATION_LOG.md && rg -q 'interface_shells' docs/15_config_keys_reference.md && cargo xtask gen-config-docs --check 2>&1 | tee target/test-output.log | tail -5`

## Negative Test Cases

- **AC-N1. Given** a two-layer two-object fixture with disjoint footprints (no XY overlap), **when** `false` versus `true` runs are compared, **then** they are identical (the collective union of disjoint bodies changes no difference — the all-timelines scope cannot leak across separate bodies). | `cargo test -p slicer-runtime --lib interface_shells_disjoint_objects_unaffected 2>&1 | tee target/test-output.log | tail -5`

## Verification

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p slicer-runtime --lib interface_shells 2>&1 | tee target/test-output.log | tail -5`

## Authoritative Docs

- `docs/01_system_architecture.md` - delegated SUMMARY (prepass vs module seam placement; rule-4 trigger test does not fire).
- `docs/03_wit_and_manifest.md` - delegated SUMMARY (manifest stanza shape; `ConfigView::from_declared` whitelist does not apply to host-prepass keys).
- `docs/04_host_scheduler.md` - delegated SUMMARY (prepass ordering: ShellClassification runs before PaintSegmentation, so the gate sees BASE timelines).
- `docs/DEVIATION_LOG.md` - direct read of DEV-166 bool-default precedent + DEV-171 scalar-vs-vector precedent + ID-convention sample.

## Doc Impact Statement (Required)

- `docs/DEVIATION_LOG.md` section "DEV-249" - `rg -q 'DEV-249' docs/DEVIATION_LOG.md`.
- `docs/15_config_keys_reference.md` generated tables gain the 1 key - `rg -q 'interface_shells' docs/15_config_keys_reference.md`.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `detect_surfaces_type` same-region-vs-collective upper/lower arms plus the extra non-bridging bottom and the `!spiral_mode` conjunct (borrow the gate shape; the spiral conjunct is explicitly NOT borrowed).
- `OrcaSlicerDocumented/src/libslic3r/PrintObject.cpp` — `discover_vertical_shells` `top_bottom_surfaces_all_regions` merge scope (NOT borrowed as a second site — draft-299 merge note; this packet's collective index is the horizontal analog).
- `OrcaSlicerDocumented/src/libslic3r/PerimeterGenerator.cpp` — `split_top_surfaces` and `process_arachne` same-region upper masks (NOT borrowed as separate arms — inherited via the prepass buckets both modules already consume).
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` + `PrintConfig.hpp` + `Preset.cpp` — canonical declaration (coBool, default `false`, print-object scope; borrowed exactly).

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Implementation closure record (2026-12-28)

Branch: `pkt/47-interface-shells-classic-perimeters` in worktree
`D:\slicerProject\pinch_n_print_cli_3` (clean from `master` at `94628db15`).

### What changed

- `crates/slicer-ir/src/resolved_config.rs`: added the
  `interface_shells` `HOST_RUNTIME_KEYS` row (`field_type: "bool"`,
  `scope: SCOPE_PRINT`, default `"false"`, `display: "Interface shells"`,
  `group: "Multimaterial"`, `description: "Solid shells between adjacent
  materials/volumes."`, `selector: false`, `denied_scopes: &["extruder",
  "tool"]`, `vector_scope: VectorScope::None`, emitted in CONFIG_BLOCK).
  Added `ResolvedConfig::interface_shells()` reading the
  `ResolvedConfig::extensions` carrier (Bool, Int 0/1, String true/false
  spellings; absent/malformed reads `false`). Added unit test
  `interface_shells_extension_defaults_false_and_reaches_config_map` and
  extended the host-policy roster `EXTRUDER_AND_TOOL_DENIED_HOST_KEYS` with
  `"interface_shells"`.
- `crates/slicer-runtime/src/slice_postprocess_prepass.rs`:
  - `collective_neighbour_polygons` precomputes one collective neighbour set
    per snapshot slice index over every region's reference footprint
    (`uncompensated_polygons` when present, else `polygons`). Single-
    contributor slices return the raw footprint unchanged (no clipper
    normalisation), keeping the canonical default byte-identical on
    single-body prints.
  - `resolve_interface_shells` is the first-timeline-entry
    `region_map.config_for` sibling of `resolve_shell_counts`; returns
    `config.interface_shells() && !spiral_mode` (canonical
    `detect_surfaces_type` conjunct; see drift reconciliation item 6).
  - `compute_region_updates_for_mode` takes `interface_shells: bool` and
    `collective_polys: &[Vec<ExPolygon>]`. Pass 1 upper/lower sources:
    `false` (canonical default) reads the collective union at the adjacent
    slice; `true` reads only the same-timeline region polygons (pre-packet
    self-standing shape, and canonical's same-region lower diff unioned with
    its extra non-bridging bottom). `commit_shell_classification_builtin`
    computes `collective_polys` once before the per-timeline loop; the
    `#[cfg(test)] compute_region_updates` wrapper resolves both from the
    supplied map/snapshot.
  - Unit tests `interface_shells_false_uses_collective_upper_cover` (AC-2,
    includes repeated-`false` byte equality),
    `interface_shells_true_marks_bottom_on_other_material` (AC-3),
    `interface_shells_defaults_are_identity_single_region` (AC-4),
    `interface_shells_disjoint_objects_unaffected` (AC-N1), and
    `interface_shells_resolves_per_region_with_spiral_conjunct` (per-region
    config + `!spiral_mode` conjunct).
- `crates/slicer-runtime/tests/unit/host_keys_doc_lock_tdd.rs`: added
  `p76_interface_shells_matches_host_runtime_declaration` locking the
  `docs/config/host-keys.toml` `[host_runtime]` row (`type = "bool"`,
  `default = false`) to `HOST_RUNTIME_KEYS`, the accessor default, and
  `to_config_map` `ConfigValue::Bool` emission.
- `docs/config/host-keys.toml`: added the `[host_runtime]` `interface_shells`
  row; `cargo xtask gen-config-docs` added the generated table row in
  `docs/15_config_keys_reference.md` (725 module keys, 221 host keys, 35 Orca
  deviations).
- `crates/slicer-gcode/src/compat/orca.rs`: deleted the
  `("interface_shells", "0")` row from `ORCA_CONFIG_PADDING` (registry key
  disjointness, drift reconciliation item 4). `crates/slicer-gcode/src/serialize.rs`:
  updated `padding_break_counts_accepted_pairs_not_emitted_lines`'s fixture
  from 17 padding rows / `.take(79)` to 16 rows / `.take(80)` so it still
  reaches `CONFIG_BLOCK_ACCEPTED_TARGET = 96`.
- `crates/slicer-config/tests/registry_census_tdd.rs`: `HOST_RUNTIME_KEYS`
  count 202 -> 203, comment and ordered key roster updated with
  `interface_shells`. `crates/slicer-config/tests/scope_eligibility_tdd.rs`:
  added `interface_shells` to `AC1_EXTRUDER_AND_TOOL_DENIED`.
- `crates/slicer-runtime/tests/executor/prepass_slice_and_shell_tdd.rs`:
  `make_region_map` pins `ensure_vertical_shell_thickness = "none"` so the
  legacy Pass-2 depth-index assertions exercise horizontal scattering after
  packet 45's canonical `ensure_all` default (measured justification: under
  `ensure_all`, Pass 2 is bypassed and those fixtures leave
  `bottom_shell_index`/`top_shell_index` at `None`; no assertion weakened).
- `docs/DEVIATION_LOG.md`: appended `DEV-249` (re-derived max `DEV-*` = 248;
  `DEV-192` was already taken) covering the cross-object collective scope,
  vertical-shell collective-merge non-borrow, perimeter-mask inheritance,
  `Print.cpp` reslice-invalidation ticket-124 non-borrow, BASE-timeline scope,
  and noting the `!spiral_mode` conjunct is now borrowed.
- `docs/specs/orca-feature-gap/issues/04-asset-tier-assignment.md` and
  `05-asset-packet-list.md`: P76 `interface_shells` marked implemented by
  packet `orca-feature-gaps_47` / `DEV-249`. No `map.md`,
  `docs/07_implementation_status.md`, or new numbered issue files touched.
- 64 guest `Cargo.lock` files: `bitflags` 2.13.2 -> 2.13.3, produced by the
  mandated `cargo xtask build-guests --sync-locks` gate; kept so the final
  `cargo xtask build-guests --check` is fresh (reverting them makes the built
  guest artifacts report `fingerprint mismatch`, exit 1).

### Drift reconciliation (packet vs current master)

1. **S8 extensions carrier instead of typed `ResolvedConfig` field.** Current
   master's frozen `RegionMapIR` postcard layout forbids new typed
   `ResolvedConfig` fields (ticket 158 S8; packet 45/48/73 precedent). AC-1
   and the implementation were reconciled from the authored
   `declare_resolved_config!` bool row + custom `to_config_map` arm to the
   `HOST_RUNTIME_KEYS` + `ResolvedConfig::extensions` carrier (`interface_shells`
   accessor), with the live `ConfigValue::Bool` emitted through the generated
   `to_config_map` extension merge. AC-1 text/command updated accordingly;
   Postcard layout untouched.
2. **`HOST_RUNTIME_KEYS` count.** 202 -> 203; `registry_census_tdd.rs` count,
   comment, and `host_runtime_step_2a_rows_are_registered_with_option_defaults`
   ordered roster updated.
3. **`denied_scopes = ["extruder", "tool"]` rule.** Canonical
   `interface_shells` is a print-object scalar (not per-tool/per-extruder);
   ADR-0075's object-capable/tool-denial rule applies. Row carries
   `&["extruder", "tool"]` (matching `seam_gap`); both host-policy rosters in
   `resolved_config.rs` and `slicer-config/tests/scope_eligibility_tdd.rs`
   updated.
4. **Padding twin deletion (S4).** Authored plan said shadow the frozen
   `("interface_shells", "0")` row; current master's e2e canary forbids a
   padding row naming any registry key. Row deleted from
   `crates/slicer-gcode/src/compat/orca.rs`; padding count 17 -> 16 and the
   `serialize.rs` fixture 79 -> 80 real keys (still 96 accepted pairs). The
   resolved config emits `interface_shells = 0/1` once.
5. **Deviation ID.** `DEV-192` is taken by `relative_bridge_angle`; current
   max was `DEV-248`; minted `DEV-249`. AC-5 and Doc Impact reconciled to
   `DEV-249`.
6. **`spiral_mode` is live on master (packet 25).** The authored non-borrow of
   canonical's `!spiral_mode` conjunct is stale; `resolve_interface_shells`
   now ANDs `config.interface_shells()` with `!spiral_mode`, pinned by
   `interface_shells_resolves_per_region_with_spiral_conjunct` and Rule 8 case
   `modifier_spiral`.
7. **AC-2 object-label typo.** Object `a` (lower full / upper left-half)
   carries the exposed right-half ring; object `b` (lower full / upper full)
   covers it. The implementation/test asserts the strip on `a`'s lower layer
   (and `b`'s lower is empty); AC-2 text corrected to `a`/`b`.
8. **IR/WIT versions untouched.** Current `CURRENT_SLICE_IR_SCHEMA_VERSION` =
   4.13.0 and `CURRENT_INFILL_IR_SCHEMA_VERSION` = 1.3.0; no `SliceIR`,
   `InfillIR`, or WIT change (`slicer:ir-handles@2.0.0`, `slicer:root@1.0.0`
   etc. unchanged). Note: `crates/slicer-ir/tests/ir_tests.rs` has a
   pre-existing stale assertion message saying `(4, 12, 0)` while asserting
   4.13.0; left untouched (outside packet).
9. **Prepass shape drift (packets 45/60).** Master's Pass 1 lives in
   `compute_region_updates_for_mode` with `ensure_vertical_shell_thickness`
   mode handling (default `ensure_all`) and `object_reference_footprint` for
   the lower neighbour. The gate uses the reference footprint (uncompensated
   when present) for the collective index and keeps the single-contributor
   fast path for byte-identical default output; `true` lower source is the
   same-timeline region's raw `polygons`.
10. **Existing executor shell fixtures.** The two
    `prepass_slice_and_shell_tdd` Pass-2 depth-index tests were red at branch
    base under packet 45's `ensure_all` default (not caused by this packet;
    single-body gate is identity); fixture opts into `"none"` with measured
    justification above.

### Acceptance criteria results

- **AC-1** `rg -q 'key: "interface_shells"' ... && rg -q 'pub fn interface_shells' ... && cargo test -p slicer-ir --lib interface_shells` — PASS (1 passed).
- **AC-2** `interface_shells_false_uses_collective_upper_cover` — PASS.
- **AC-3** `interface_shells_true_marks_bottom_on_other_material` — PASS.
- **AC-4** `interface_shells_defaults_are_identity_single_region` — PASS.
- **AC-5** `declaration-only keys: 0`, `DEV-249`, `interface_shells` in
  `docs/15`, `cargo xtask gen-config-docs --check` — PASS (`725 module keys,
  221 host keys, 35 Orca deviation(s)`).
- **AC-N1** `interface_shells_disjoint_objects_unaffected` — PASS.
- `cargo test -p slicer-runtime --lib interface_shells` — 5 passed, 0 failed.

### Rule 8 live differential (OrcaSlicer 2.5.1)

- **Oracle binary:** `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code
  header `; generated by OrcaSlicer 2.5.1 on 2026-12-28`.
- **Oracle source read (delegated):** `PrintObject.cpp`
  `PrintObject::detect_surfaces_type` — effective flag
  `!spiral_mode && m_config.interface_shells`; false subtracts
  `upper_layer->lslices` (collective), true subtracts same-region slices and
  adds the extra bottom
  `current-region ∩ lower_layer->lslices − lower_layer->region(region_id)->slices`;
  `discover_vertical_shells` merges top/bottom across all regions when
  `num_printing_regions() > 1 && !interface_shells` (named non-borrow).
- **Presets:** `target/orca-vendor/BBL` — machine
  `Bambu Lab X1 Carbon 0.4 nozzle.json`, process
  `0.20mm Standard @BBL X1C.json`, filament
  `Bambu PLA Basic @BBL X1C.json`.
- **Models/scripts (ignored scratch):** `target/rule8/pkt47/models/*.3mf`
  (`flat_box`, `two_obj_cover`, `two_obj_other_material`,
  `two_obj_three_layer`, `one_obj_modifier`), built by
  `target/rule8/pkt47/make_models.py` and `make_modifier.py`;
  driver/analyzer `target/rule8/pkt47/run_rule8.py`; raw JSON
  `target/rule8/pkt47/results.json`.
- **Common config:** 0.2 mm layers, 0.45 mm line widths, 2 walls, 1 top /
  1 bottom shell, 0% sparse infill, supports/prime-tower/skirt/brim off, no
  arc fitting, classic walls. Metric: extruding path length (mm) per role
  parsed from both G-code formats (E-tracking with `G92` resets); `moves` is
  the extruding move count.
- **Orca CLI reconciliation:** Orca 2.5.1 rejects intersecting separate
  plate objects (rc `-101`), so the two-object fixtures are PnP-only. The
  installed orca-slicer CLI requires hyphenated option names
  (`--interface-shells=0|1`, `--spiral-mode=1`).

| Case | OrcaSlicer 2.5.1 (off -> on) | PnP port (off -> on) | Verdict |
| --- | --- | --- | --- |
| `flat_box` (single object 20x10x0.4) | identical: moves 139, top 468.6, bottom 311.5, outer 114.9, inner 52.8 | identical: moves 178, top 376.8, bottom 376.8, outer 116.3, inner 109.8 | Match: default and true are identity on a single body on both engines (absolute differences pre-existing wall/infill geometry) |
| `modifier_interface` (single object, modifier covers upper left half, `wall_loops=1`) | off: moves 158, top 457.6, bottom 311.5, outer 133.1, inner 52.8 -> on: moves 210, top 228.8, bottom 549.4, outer 133.1, inner 33.1 (extra bottom on the modifier first layer) | off == on: moves 197, top 374.5, bottom 376.8, outer 116.3, inner 109.8 | **Expected divergence (DEV-249(e)):** PnP splits modifier sub-regions in `PrePass::PaintSegmentation` after `ShellClassification` (BASE timelines), so the modifier's first layer is not a separate timeline at the shell gate; recorded, not tuned |
| `modifier_spiral` (`spiral_mode=1`, `wall_loops=1`, top/bottom shells 0) | off == on: moves 9, outer 117.0 (interface shells disabled by `!spiral_mode`) | off == on: moves 9, outer 126.3 | Match on conjunct: the key has no effect under spiral mode on either engine; absolute outer delta is pre-existing width geometry |
| `two_obj_three_layer` (PnP-only, intersecting bodies; layer 0/1 full, layer 2 A left-half + B full) | not sliceable (rc -101, intersecting plate objects) | off: moves 336, top 547.1, bottom 753.7, outer 329.0, inner 309.4; on: moves 389, top 734.6, bottom 753.7, outer 329.0, inner 309.4; on adds a Top surface strip on z 0.4 x [110.04, 119.05] mm (right half of object A, 10x10 mm) | PnP multi-body contract (DEV-249(a)): AC-2 direction visible in G-code once the layer is not also an exposed bottom |
| `two_obj_cover` (PnP-only, 2 layers: A lower full/upper left-half, B full both) | not sliceable | off == on in G-code (moves 320, top 547.1, bottom 753.7) | Committed `SliceIR` `top_solid_fill` differs per AC-2, but layer 0 is also an exposed bottom and `region_partition` precedence (bridge > bottom > top) masks the top strip in G-code; explains why the 3-layer fixture above carries the visible G-code evidence |
| `two_obj_other_material` (PnP-only, A upper overhang rests on B lower) | not sliceable | off: moves 238, top 188.0, bottom 547.1; on: moves 237, top 187.4, bottom 547.1; Bridge 178.1 both | AC-3 `bottom_solid_fill` stamp confirmed in committed SliceIR; downstream bridge precedence removes it from the extruded bottom role; minor top path-order delta (clipper order from the extra bottom carrier) |

### Mandatory Visual Debugger v2 self-QA

Review artifacts (not committed; under `D:\slicerProject\review_artifacts\`):

- `gcode\pkt47-pnp-flat-box-off.gcode`, `pkt47-pnp-flat-box-on.gcode`
- `gcode\pkt47-orca-flat-box-off.gcode`, `pkt47-orca-flat-box-on.gcode`
  (`-v2` marker-translated copies for the compare parser: `; CHANGE_LAYER` ->
  `;LAYER_CHANGE`, `; Z_HEIGHT:` -> `;Z:`, `; FEATURE:` -> `;TYPE:`, no motion
  line changed)
- `gcode\pkt47-pnp-modifier-interface-off.gcode`, `pkt47-pnp-modifier-interface-on.gcode`
- `gcode\pkt47-orca-modifier-interface-off.gcode`, `pkt47-orca-modifier-interface-on.gcode`
  (+ `-v2` copies)
- `gcode\pkt47-pnp-modifier-spiral-off.gcode`, `pkt47-pnp-modifier-spiral-on.gcode`
  (+ Orca raw/`-v2` copies)
- `gcode\pkt47-pnp-two-obj-cover-{off,on}.gcode`,
  `pkt47-pnp-two-obj-other-material-{off,on}.gcode`,
  `pkt47-pnp-two-obj-three-layer-{off,on}.gcode`
- Compare bundles: `visual_debug_v2_pkt47\` (flat-box default off) and
  `visual_debug_v2_pkt47_modifier_interface\` (modifier interface on), each
  with `compare_summary.{md,json}` and
  `layer_{0,1}_{shaded_beads,isometric_3d}_compare.png`.

CLI flag reconciliation: the installed `pnp_cli visual-debug compare`
accepts `--out <DIR>` and `--views <list>` (not `--out-dir` / repeated
`--view`); commands run:

```text
pnp_cli.exe visual-debug compare --pnp pkt47-pnp-flat-box-off.gcode --ref pkt47-orca-flat-box-off-v2.gcode --out visual_debug_v2_pkt47 --views shaded_beads,isometric_3d
pnp_cli.exe visual-debug compare --pnp pkt47-pnp-modifier-interface-on.gcode --ref pkt47-orca-modifier-interface-on-v2.gcode --out visual_debug_v2_pkt47_modifier_interface --views shaded_beads,isometric_3d
```

Inspected `compare_summary.md` and the PNGs directly (shaded_beads and
isometric_3d for layers 0 and 1 of both bundles):

- **flat_box default:** layer 0 IoU 93.27% shaded / 94.66% isometric
  (PnP-only 6.63% / 5.30%, Orca-only 0.11% / 0.04%); layer 1 IoU 99.39% /
  97.13% (PnP-only 0.50% / 2.87%, Orca-only 0.11% / 0.00%); ΔZ 0.000 mm,
  Orca's own +2.0 mm Y translation removed by alignment. Coverage-diff panels
  are overwhelmingly green (same outer rectangle, same wall bands, same
  diagonal top infill); only the pre-existing `Inner wall` 2.09x volume
  warning (PnP 8 moves vs Orca 4, pre-existing width/turn geometry). No
  geometry defect.
- **modifier interface on:** layer 0 IoU 93.04% / 94.23%, layer 1 IoU 99.20%
  / 97.12% (PnP-only 0.65% / 2.88%, Orca-only 0.14% / 0.00%); ΔZ 0.000 mm.
  Coverage diff green; PnP shows one rectangular top fill, Orca shows the
  modifier-split left/right regions on the top layer (`Inner wall` 3.33x,
  `Top surface` 3.00x moves / 2.05x volume warnings). This is the recorded
  DEV-249(e) BASE-timeline scope difference measured by Rule 8 case
  `modifier_interface`, not a gate or clipping defect; no fix required.

### Verification gates

- `cargo xtask build-guests --sync-locks && cargo xtask build-guests && cargo xtask build-guests --check` — PASS (64 lockfiles synced, 27 root-workspace members skipped, 91 guests built, final `--check` exit 0; re-checked after final tree state).
- `cargo xtask gen-config-docs && cargo xtask gen-config-docs --check` — PASS (`725 module keys, 221 host keys, 35 Orca deviation(s)`).
- `cargo test -p slicer-runtime --lib interface_shells` — 5 passed, 0 failed.
- `cargo test -p slicer-ir` — all target results green (242 tests across 28 bins; 0 failed).
- `cargo test -p slicer-config --lib --test registry_census_tdd --test scope_eligibility_tdd --test registry_assembly_tdd` — 12 + 16 + 10 + 34 passed, 0 failed.
- `cargo test -p slicer-runtime --test unit host_keys` — 16 passed, 0 failed.
- `cargo test -p slicer-runtime --test executor -- prepass_slice_and_shell uncompensated_footprint_readers` — 20 passed, 0 failed.
- `cargo test -p slicer-gcode --lib` — 45 passed, 0 failed.
- `cargo test -p slicer-runtime --lib` — 184 passed, 0 failed.
- `cargo check --workspace --all-targets` — PASS.
- `cargo check --target wasm32-unknown-unknown -p pnp-wasm` — PASS (pre-existing wasm-target warnings in `slicer-wasm-host` only).
- `cargo clippy --workspace --all-targets -- -D warnings` — PASS.
- `cargo xtask check-literals` — PASS (0 violations, watchlist 259 types).
- `cargo xtask check-test-quality` — PASS (0 findings, enforce mode).
- `cargo xtask check-fmt` — PASS (97 packages clean after `cargo xtask fmt`).
- Observation (pre-existing at branch base, not caused by this packet):
  `cargo test -p slicer-runtime --test e2e -- wedge_per_region_config_delivery_structural_canary`
  passes all CONFIG_BLOCK/padding/rejected-key assertions (including the new
  `interface_shells` row and deleted padding twin) but fails later at
  `crates/slicer-runtime/tests/e2e/slice_end_to_end_tdd.rs` wall-structure
  counting: layer 0 has 241 maximal Inner-wall extruding runs vs 240 expected
  because the path optimizer's travel-retract block (packet 24) splits the
  first-layer inner wall before an unretract `G1 E0.80000`; output differs
  from the pre-packet-24 `pkt73-top-expansion-0mm.gcode` artifact in the same
  way. Unrelated to `interface_shells`; left untouched.
- `git diff --check` — PASS.
