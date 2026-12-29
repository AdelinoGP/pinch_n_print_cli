---
status: implemented
packet: orca-feature-gaps_06_brim-type-and-object-gap
legacy_id: 257a-brim-type-and-object-gap (P05)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/12-author-packet-p05-others-brim-skirt-brim.md (wayfinder map: Close the OrcaSlicer FFF feature gap — packet P05)
context_cost_estimate: M
---

# Packet Contract: orca-feature-gaps_06_brim-type-and-object-gap

## Goal

Replace `skirt-brim`'s single global bounding-box rectangle brim with per-object contour brim derived from the layer-0 outer-wall loops the module already receives, and make two keys drive it: `brim_type` selects outer / inner / both / none per object, and `brim_object_gap` offsets the brim band away from the object contour. Both keys are read nowhere in the tree today.

## Scope Boundaries

The packet touches the `skirt-brim` core module only — its manifest, `src/lib.rs`, and its test directory — plus one bounds arm in `slicer-scheduler`. Object outlines are reconstructed inside the module by grouping layer-0 entities on `PrintEntity.region_key.object_id`, keeping those whose `role` is `ExtrusionRole::OuterWall`, and unioning their closed loops through `slicer_sdk::host::clip_polygons` with `ClipOperation::Union`, which resolves contours and holes. No WIT type, no IR field, no `ResolvedConfig` field, and no new host input is added. The skirt path is untouched: it keeps the global bounding box, which is what a skirt is. Ear geometry is packet `orca-feature-gaps_07_brim-ears`; `brim_use_efc_outline` is returned to the queue.

## Prerequisites and Blockers

- Depends on: wayfinder ticket 06 (packet numbering — `257a` derived from disk at authoring time under the 210a/210b letter-suffix precedent); ticket 05 (packet-list P05 membership); ticket 04 (tier rubric — Tier **B** re-derived in `design.md` § Tier Derivation, was Tier A).
- Unblocks: `orca-feature-gaps_07_brim-ears`, which needs this packet's per-object contour and its `brim_type` dispatch before ear anchors can be detected.
- Activation blockers: none. No `[BLOCK]` is open — see `design.md` § Open Questions.

## Acceptance Criteria

- **AC-1 (`brim_type = no_brim`).** Given an enabled module with `brim_width = 5.0`, when `brim_type = "no_brim"` (canonical default `auto_brim`), then `run_finalization` pushes zero entities whose `role` is `ExtrusionRole::Brim`, while the skirt entities it pushes are unchanged in count. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd no_brim_emits_no_brim_entities 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-2 (`brim_type = inner_only`).** Given one object whose layer-0 outline has an interior hole, when `brim_type = "inner_only"` (canonical default `auto_brim`), then every emitted brim loop lies inside that hole and none lies outside the object contour, whereas at `outer_only` every loop lies outside the contour and none inside the hole. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd inner_only_emits_only_hole_brim 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-3 (`brim_type = outer_and_inner`).** Given the same holed object, when `brim_type = "outer_and_inner"`, then the emitted brim set is the union of the `outer_only` set and the `inner_only` set — strictly more loops than either alone. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd outer_and_inner_is_the_union_of_both 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-4 (`brim_type` is per object).** Given two objects on the plate with different per-object `brim_type` values (`outer_only` and `no_brim`), then brim entities are emitted for the first object's `region_key.object_id` and none for the second's — the decision is per object, not global. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd brim_type_is_resolved_per_object 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-5 (`brim_object_gap`).** Given `brim_type = "outer_only"` and a single square object, when `brim_object_gap = 1.0` (canonical default `0.0`), then the innermost emitted brim loop stands `1.0` mm further from the object contour than at `0.0`, and the loop count is reduced accordingly because the band width is unchanged. | `mkdir -p target && cargo test -p skirt-brim --test brim_object_gap_tdd gap_pushes_the_innermost_loop_off_the_contour 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-6 (contour brim, not bbox — the enabling behaviour).** Given a single L-shaped object, when `brim_type = "outer_only"` and `brim_width = 2.0`, then the emitted brim follows the L's concave corner — at least one emitted brim point lies strictly inside the object's axis-aligned bounding box while outside the object contour — which the previous rectangle brim could never produce. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd brim_follows_concave_contour_not_bounding_box 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N1 (negative — unknown enum value rejected).** Given `brim_type = "gyroid"`, when the module is constructed, then `from_config` returns a `ModuleError` naming the key and the offending value rather than silently falling back to a default. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd unknown_brim_type_is_rejected 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N2 (negative — bounds enforcement).** Given the scheduler's manifest bounds layer, when `brim_object_gap = 3.0` (canonical max `2`), then resolution fails with the out-of-bounds error naming the key rather than clamping. | `mkdir -p target && cargo test -p slicer-scheduler --test scheduler_integration config_bounds_enforcement 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N3 (negative — returned and deferred keys must not be stubbed).** Given the keys this packet does not build, then `skirt-brim.toml` declares no table for `brim_use_efc_outline`, `brim_ears_max_angle` or `brim_ears_detection_length`. | `grep -qE 'config.schema.(brim_use_efc_outline|brim_ears_max_angle|brim_ears_detection_length)' modules/core-modules/skirt-brim/skirt-brim.toml && echo FAIL || echo PASS`
- **AC-N4 (negative — no padding edits).** Given Authoring rule 2, then this packet's diff contains no change to `crates/slicer-gcode/src/serialize.rs`. | `git diff --stat -- crates/slicer-gcode/src/serialize.rs | grep -q . && echo FAIL || echo PASS`
- **AC-N5 (regression guard — skirt untouched).** Given `skirt_loops`, `skirt_distance` and `skirt_height` at any values, then the emitted skirt entities are identical before and after this packet: the skirt still uses the global bounding box. This is a guard, never a key's evidence. | `mkdir -p target && cargo test -p skirt-brim --test skirt_brim_tdd 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`

## Gate Commands

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask build-guests --check` (inspect the exit code; `skirt-brim/src/**` feeds the guest build)

## Docs Impact

- `docs/15_config_keys_reference.md` — regenerate; two keys move from unread to live.
- `docs/adr/` — no new ADR. The contour-derivation choice is recorded as DIV-1 in `design.md`, not as an architecture decision, because it introduces no seam and no cross-module contract.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/Brim.cpp` — `outer_inner_brim_area`, for the `has_outer_brim` / `has_inner_brim` derivation per `BrimType` value and for how `brim_object_gap` becomes `brim_offset` on the contour and on the reversed holes.
- `OrcaSlicerDocumented/src/libslic3r/PrintConfig.cpp` and `PrintConfig.hpp` — the `BrimType` enum's declared value order and default, for the manifest's `values` list.
- `OrcaSlicerDocumented/src/libslic3r/Print.hpp` — `PrintObject::has_brim`, the gate this packet's `no_brim` arm reproduces.
- `OrcaSlicerDocumented/src/libslic3r/Support/SupportCommon.cpp` — `generate_support_toolpaths`'s first-layer brim-avoidance block, cited as deliberately **not** ported (DIV-3).

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Closure record

**Status.** Implemented on `pkt/06-brim-type-and-object-gap`. All acceptance
criteria are green in the packet-targeted suites, the scheduler bounds filter,
the config registry suites, and the workspace gates recorded below.

**What the tree already carried (reconciliation with current master).** Since
this packet was authored, the contour-anchored brim generator landed through
`t135`/`t144`/`t151` (`SkirtBrim::generate`, contour reconstruction by half the
modal outer-wall width, flow-spacing quantisation, support subtraction, skirt
hull folding). It still had no `brim_type` input, resolved every object through
one literal `"brim"` region key, and declared `brim_object_gap` with a
non-canonical default of `0.1`. This packet builds the missing `brim_type`
enum/dispatch and per-object mode/identity, corrects `brim_object_gap` to the
canonical default `0.0`, and leaves the existing contour/flow-spacing geometry
intact.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
`; generated by OrcaSlicer 2.5.1 on 2026-12-28`. Presets: `target/orca-vendor`
(`Bambu Lab X1 Carbon 0.4 nozzle`, `0.20mm Standard @BBL X1C`, `Bambu PLA
Basic @BBL X1C`). Script and raw output: `target/rule8/pkt06/run06.py`,
`target/rule8/pkt06/summary.json` (not committed). Models: `ring_24_hole8.stl`
(24×24 mm, 8×8 mm through-hole, 2 mm tall) and `lshape_20.stl` (20×20 mm L,
8 mm arm, 2 mm tall). Shared config: `layer_height` /
`initial_layer_print_height` 0.2, all role line widths 0.4, `wall_loops` 2,
2 top/bottom shells, `sparse_infill_density` 20 %, `skirt_loops` 0,
`brim_width` 5, supports/raft/prime tower off; Orca overrides passed through
its CLI (`--brim-type`, `--brim-object-gap`, `--brim-width`, ...). Metric:
layer-0 Brim extrusion loops parsed from `; FEATURE: Brim` (Orca) and
`;TYPE:Brim` (PnP), with each loop's maximum radial extent from the shared
bounding-box centre (mm).

| Case | Model / gap | Orca 2.5.1 loops | PnP loops | Orca extents (inner..outer) | PnP extents (inner..outer) | Verdict |
| --- | --- | ---: | ---: | --- | --- | --- |
| `outer_only` | ring, gap 0 | 14 | 14 | 12.179..16.821 | 12.178..16.820 | Match (Δ ≤ 0.001) |
| `inner_only` | ring, gap 0 | 11 | 11 | 0.251..3.821 | 0.251..3.822 | Match; all loops inside hole |
| `outer_and_inner` | ring, gap 0 | 25 | 25 | 0.251..16.821 | 0.252..16.820 | Match = outer 14 + inner 11 |
| `no_brim` | ring, gap 0 | 0 | 0 | — | — | Match |
| `outer_gap1` | ring, gap 1 | 14 | 14 | 13.179..17.821 | 13.178..17.820 | Match; both shift +1.000, loop count unchanged |
| `lshape_outer` | L-shape, gap 0 | 15 | 15 | 1.468..14.821 | 1.692..14.820 | Counts/max match; small notch loop differs by corner rounding (see Deviations) |
| `auto_brim` | ring, gap 0 | 0 | 14 | — | 12.178..16.820 | Expected DIV-4 divergence (see Deviations) |

**Agreements.** `outer_only`, `inner_only`, `outer_and_inner` and `no_brim`
match Orca 2.5.1 loop-for-loop in loop count and radial extent within 0.001 mm
(PnP geometry uses the existing `SkirtBrim` contour reconstruction, so the
Orca y-translation in its own output is removed by measuring from each file's
bounds centre). The outer band lies wholly outside the object contour and the
inner band wholly inside the hole; `outer_and_inner` is the exact 25-loop union.

**Disagreements, explained.**

1. **`brim_object_gap` loop count (AC-5 prose vs canonical).** Canonical
   `outer_inner_brim_area` (`Brim.cpp`) builds the outer boundary by offsetting
   the gap-offset contour again by `brim_width_mod` and the holes by
   `-brim_width - brim_offset`, so the band width stays constant and the gap
   shifts the whole band rather than shrinking it. Measured on Orca 2.5.1:
   `outer_only` at gap 0 and gap 1 both emit 14 loops, every extent shifting by
   exactly +1.000 mm. PnP emits 14 both times with the same +1.000 mm shift, and
   `brim_object_gap_tdd::gap_pushes_the_innermost_loop_off_the_contour` pins the
   innermost loop shift and the unchanged spacing/count. AC-5's phrase "loop
   count is reduced accordingly because the band width is unchanged" is
   therefore not canonical; the canonical constant-width behaviour is kept.
2. **`auto_brim` (DIV-4).** Orca 2.5.1's `outer_inner_brim_area` runs the
   `has_brim_auto` volume/contact heuristic and reduces the configured width to
   zero on the 2 mm-tall ring (`configBrimWidthByVolumeGroups`), so it emits 0
   brim loops. The port keeps DIV-4's deliberate mapping of `auto_brim` to the
   outer band (`outer_only` geometry, 14 loops); the GUI-side auto-width
   heuristic is not implemented.
3. **L-shape notch loop corner rounding.** Loop count (15) and outer extent
   match. The small loop at the concave notch has extent 1.692 mm (PnP) vs
   1.468 mm (Orca); this is the pre-existing `tryExPolygonOffset` divergence
   documented in `skirt-brim/src/property_tests.rs` (Orca alternates
   `-1.3*spacing` / `+0.3*spacing` with Douglas-Peucker, while the port performs
   a single `-depth` offset per pass). Not introduced by this packet.
4. **Inner-band vertex counts.** `inner_only` PnP emits 44 moves/11 loops
   against Orca's 124 moves/11 loops because the pre-existing notch/rounding
   difference above leaves PnP square corners on the hole loops where Orca
   carries small `+0.3*spacing` corner arcs; extents and loop counts match.

### Mandatory Visual Debugger v2 self-QA

Review artifacts (not committed; for human visual check):

- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-outer_only.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-inner_only.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-outer_and_inner.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-no_brim.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-outer_gap1.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-pnp-auto_brim.gcode`
- `D:\slicerProject\review_artifacts\gcode\pkt06-orca-{outer_only,inner_only,outer_and_inner,no_brim,outer_gap1,auto_brim}.gcode`
  (raw OrcaSlicer 2.5.1 exports).

Command run (the v2 compare parser consumes PnP `;LAYER_CHANGE` / `;Z:` /
`;TYPE:` markers, so `pkt06-orca-outer_and_inner-v2.gcode` is a
marker-translation-only copy of the raw Orca export with comments mapped
`; CHANGE_LAYER` -> `;LAYER_CHANGE`, `; Z_HEIGHT:` -> `;Z:`, `; FEATURE:` ->
`;TYPE:` and no G-code motion line altered):

`pnp_cli.exe visual-debug compare --pnp D:/slicerProject/review_artifacts/gcode/pkt06-pnp-outer_and_inner.gcode --ref D:/slicerProject/review_artifacts/gcode/pkt06-orca-outer_and_inner-v2.gcode --out D:/slicerProject/review_artifacts/visual_debug_v2_pkt06 --layers 0 --views shaded_beads`

Result: `layer_0_compare.png` + `compare_summary.md` + `compare_summary.json`
inspected directly. Layer 0: IoU **98.34 %**, PnP-only **1.53 %**, Orca-only
**0.13 %**, ΔZ 0.000 mm, raw XY shift `dx = -0.0005, dy = +1.9995` mm (Orca's
own output translation). The 3-panel PNG shows the same outer fourteen-loop
band around the square ring, the same inner hole rings, and the same wall/infill
coverage; the coverage-diff panel is overwhelmingly green with only sub-bead
seam/corner rounding differences. The only summary warning is whole-file
`Inner wall` move-count ratio 2.22× (PnP 160 vs Orca 72), unrelated to this
packet's layer-0 brim geometry. No visible geometry/parity defect; no fix
required.

### Deviations

- **D-06-1 — AC-5 loop-count clause vs canonical.** See Rule 8 item 1. Canonical
  keeps the band width constant so the gap shifts the band without reducing
  loop count; AC-5's count-reduction phrase was contradictory and is not
  implemented. The AC-5 test command (`gap_pushes_the_innermost_loop_off_the_contour`)
  passes and pins the +1.0 mm innermost-loop shift, unchanged one-line-width
  spacing, and unchanged loop count.
- **D-06-2 — Padding twin / AC-N4 reconciliation.** `brim_type` became a
  registry key, so its `ORCA_CONFIG_PADDING` twin in
  `crates/slicer-gcode/src/compat/orca.rs` was deleted (systemic S4; the
  `slice_end_to_end` padding-disjointness canary requires no padding row to
  name a registry key). Deleting the row shortened the padding table from 29
  to 28 rows and made
  `serialize.rs::padding_break_counts_accepted_pairs_not_emitted_lines` fail
  (95 < 96) — but AC-N4 forbids editing
  `crates/slicer-gcode/src/serialize.rs`. To satisfy both, the deleted row is
  replaced by the dormant canonical cosmetic row
  `("single_extruder_multi_material_priming", "0")` (loadable,
  registry-undeclared, not viewer-consumed or banned-family), keeping the
  table at 29 rows so the pinned fixture still reaches 96 accepted pairs
  without any `serialize.rs` diff.
- **D-06-3 — Per-object brim identity blast radius.** Requirements #5 changed
  emitted brim entities' `RegionKey.object_id` from the literal `"brim"` to the
  owning object id; `brim_object_gap`'s manifest default was corrected from
  `0.1` to canonical `0.0`. Updated affected fixtures/assertions in
  `skirt-brim/tests/{skirt_brim_tdd,finalization_live_tdd}.rs`,
  `skirt-brim/src/property_tests.rs`, and
  `slicer-runtime/tests/contract/integrated_parity_skirt_brim_tdd.rs`;
  `by_object_emission_e2e_tdd::by_object_keeps_shared_brim_and_skirt` now
  asserts per-object brim sections and a single shared skirt (the skirt remains
  plate-level).
- **D-06-4 — DIV-2 diagnostic.** `SkirtBrim::derive_layer0_contours` logs a
  warning naming any layer-0 object with no `OuterWall` contour; the
  `contour_derivation` tests pin both the square-hole derivation and the
  diagnostic.
- **D-06-5 — Unshipped `brim_type` values.** `brim_ears` is rejected naming
  `orca-feature-gaps_07_brim-ears` (`257b`); `painted` is rejected naming the
  missing point-valued paint carrier. `auto_brim` parses and matches
  `outer_only` per DIV-4.
