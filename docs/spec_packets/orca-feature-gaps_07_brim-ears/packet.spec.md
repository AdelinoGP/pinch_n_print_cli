---
status: implemented
packet: orca-feature-gaps_07_brim-ears
legacy_id: 257b-brim-ears (P05)
task_ids: []
backlog_source: docs/specs/orca-feature-gap/issues/12-author-packet-p05-others-brim-skirt-brim.md (wayfinder map: Close the OrcaSlicer FFF feature gap — packet P05)
context_cost_estimate: M
---

# Packet Contract: orca-feature-gaps_07_brim-ears

# Goal

Ship `brim_type = brim_ears` as a real generator: detect ear anchors on the per-object contour that packet `257a` builds, and make both ear keys drive them — `brim_ears_detection_length` as the Douglas-Peucker decimation tolerance applied before detection, and `brim_ears_max_angle` as the corner-sharpness threshold that decides which vertices become ears. Neither key is read anywhere in the tree today; `brim_ears_max_angle` and `brim_ears_detection_length` have zero occurrences outside documentation.

## Scope Boundaries

The packet touches the `skirt-brim` core module only — its manifest, `src/lib.rs`, and its test directory — plus one bounds arm in `slicer-scheduler`. It adds a contour-decimation helper and a corner-detection helper, and dispatches `brim_type`'s `brim_ears` value (declared but rejected by `257a`) onto them. It adds no WIT type, no IR field, no `ResolvedConfig` field, and no module. It does not implement `brim_type = painted` (no point-valued paint carrier exists) and does not implement `brim_ears_outer_only`, which is not a ticket-12 key.

## Prerequisites and Blockers

- **Hard dependency: `orca-feature-gaps_06_brim-type-and-object-gap`** (`status: draft` at authoring time — this is a FORWARD-DEP, not a satisfied prerequisite). `257a` creates the per-object layer-0 contour that ear detection runs on, and the `brim_type` mode dispatch this packet extends. Ear anchors are vertices of that contour; without it there is nothing to detect corners on, because the pre-`257a` brim is a bounding-box rectangle whose only convex vertices are its four corners.
- Depends on: wayfinder ticket 06 (packet numbering — `257b` derived from disk at authoring time under the 210a/210b letter-suffix precedent); ticket 05 (packet-list P05 membership); ticket 04 (tier rubric — Tier **B**, see `design.md` § Tier Derivation).
- Activation blockers: `257a` must be implemented first. No `[BLOCK]` is open — see `design.md` § Open Questions.

## Acceptance Criteria

- **AC-1 (`brim_type = brim_ears` ships).** Given an object whose layer-0 contour is a plus/cross shape with four sharp convex corners, when `brim_type = "brim_ears"` (canonical default `auto_brim`), then brim entities are emitted only in the neighbourhood of those corners — the total emitted brim path length is strictly less than the same object's `outer_only` brim, and at least one corner has brim within one `line_width` of it. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd brim_ears_emits_only_at_convex_corners 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-2 (`brim_ears_max_angle` changes which corners qualify).** Given an object with one 90-degree corner and one 150-degree corner, when `brim_ears_max_angle = 100` (canonical default `125`), then only the 90-degree corner produces an ear; at the default `125` both do. The emitted ear count differs between the two runs. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd max_angle_selects_which_corners_become_ears 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-3 (`brim_ears_detection_length` suppresses noise corners).** Given a contour whose straight edge carries a shallow zig-zag of many near-collinear vertices, when `brim_ears_detection_length = 3.0` (canonical default `1.0`), then the decimation removes the zig-zag and no ear is emitted along that edge, whereas at `0.0` — canonical's decimation-disabled value — ears are emitted along it. The ear counts differ. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd detection_length_decimates_noise_before_detection 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-4 (`brim_ears_detection_length = 0` disables decimation).** Given the same noisy contour, when `brim_ears_detection_length = 0.0` (canonical's documented disable value, non-default), then no decimation runs and the ear set is exactly the set detected on the raw contour. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd zero_detection_length_disables_decimation 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-5 (ear geometry is annular, not a disc).** Given one detected ear, then the emitted geometry is the ear polygon minus the gap-offset object island — no emitted ear point lies inside the object contour offset by `brim_object_gap`. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd ear_geometry_excludes_the_object_island 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N1 (negative — decimation floor).** Given a contour of exactly 4 points and a `brim_ears_detection_length` large enough to decimate it below 4 points, then decimation is skipped and the original contour is used — canonical's documented guard — rather than yielding a degenerate contour. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd decimation_is_skipped_below_four_points 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N2 (negative — bounds enforcement).** Given the scheduler's manifest bounds layer, when `brim_ears_max_angle = 200` (canonical max `180`) or `brim_ears_detection_length = -1.0` (canonical min `0`), then resolution fails with the out-of-bounds error naming the key rather than clamping. | `mkdir -p target && cargo test -p slicer-scheduler --test scheduler_integration config_bounds_enforcement 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N3 (negative — `painted` still rejected).** Given `brim_type = "painted"`, then `from_config` still returns a `ModuleError` naming the missing point-valued paint carrier. This packet ships `brim_ears` and does not quietly enable `painted` alongside it. | `mkdir -p target && cargo test -p skirt-brim --test brim_ears_tdd painted_remains_rejected 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`
- **AC-N4 (negative — no padding edits).** Given Authoring rule 2, then this packet's diff contains no change to `crates/slicer-gcode/src/serialize.rs`. | `git diff --stat -- crates/slicer-gcode/src/serialize.rs | grep -q . && echo FAIL || echo PASS`
- **AC-N5 (regression guard — `257a`'s modes unchanged).** Given `brim_type` at `outer_only`, `inner_only`, `outer_and_inner` or `no_brim`, then the emitted brim is identical to `257a`'s output; the ear keys are inert outside `brim_ears`. This is a guard, never a key's evidence. | `mkdir -p target && cargo test -p skirt-brim --test brim_type_tdd 2>&1 | tee target/test-output.log; grep -q "test result: ok" target/test-output.log && echo PASS || echo FAIL`

## Gate Commands

- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo xtask build-guests --check` (inspect the exit code; `skirt-brim/src/**` feeds the guest build)

## Docs Impact

- `docs/15_config_keys_reference.md` — regenerate; two keys move from absent to live.
- `docs/adr/` — no new ADR. Ear detection is a pass inside one module; it introduces no seam and no cross-module contract.

<!-- snippet: orca-delegation -->
## OrcaSlicer Reference Obligations

All OrcaSlicer reads MUST be delegated to a sub-agent. Never load `OrcaSlicerDocumented/` into the implementer's own context. Dispatch contract: return `LOCATIONS` (file:line + 1-line context, ≤ 20 entries) or `SUMMARY` (≤ 200 words, no code unless asked). Code snippets in returns are capped at 30 lines.

Files to inspect for this packet:

- `OrcaSlicerDocumented/src/libslic3r/Brim.cpp` — `make_brim_ears_auto`, the whole algorithm: the `_douglas_peucker` decimation gated on `ear_detection_length > 0` and skipped below four points, the `angle_threshold = (180 - max_angle) * PI / 180` conversion, the `convex_points` / `concave_points` selection, and the per-ear regular polygon of `POLY_SIDE_COUNT` sides at radius `size_ear`.
- `OrcaSlicerDocumented/src/libslic3r/Brim.cpp` — `outer_inner_brim_area`, for how `size_ear` is computed by the caller (`brim_width_mod - brim_offset - flow.scaled_spacing()`) and how the gap-offset object island is subtracted to leave the annulus.
- `OrcaSlicerDocumented/src/libslic3r/Polygon.cpp` — `Polygon::convex_points` and `Polygon::concave_points`, for the exact angle convention the threshold is compared against.
- `OrcaSlicerDocumented/src/libslic3r/MultiPoint.cpp` — `MultiPoint::_douglas_peucker`, for the decimation semantics `brim_ears_detection_length` parameterises.

<!-- snippet: context-discipline -->
## Context Discipline Note

This packet was generated against the context_discipline preamble shared by `spec-packet-generator`, `swarm`, and `spec-review`. Downstream agents implementing or reviewing this packet must:

- treat `design.md`'s code change surface as the authoritative files-in-scope list
- honor `design.md`'s out-of-bounds list — those files must not be loaded directly
- delegate every cargo run and authoritative-doc fact-check
- obey the shared absolute context bands: 120k reading budget with hand-off at 150k (standard); the extended band (240k reading / 300k hard stop) only via swarm's escalation protocol

Aggregate context cost above is the sum of per-step costs in `implementation-plan.md`. If any single step is rated L, the packet must be split before activation (an extended-band run may carry a single L step only when `design.md` justifies why it cannot be split).

## Closure record

**Status.** Implemented on `pkt/07-brim-ears`. All acceptance criteria are green
in the packet-targeted suites, the scheduler bounds filter, the config registry
suites, and the workspace gates recorded below.

**What landed.**

- `modules/core-modules/skirt-brim/skirt-brim.toml` declares
  `brim_ears_max_angle` (float, default `125.0`, `[0.0, 180.0]`) and
  `brim_ears_detection_length` (float, default `1.0`, `min = 0.0`, no max), each
  with a `description` naming `make_brim_ears_auto` and
  `denied_scopes = ["extruder", "tool"]` (statable per object, matching
  canonical `PrintObjectConfig` and the whole-print/tool-denied rule).
- `skirt-brim/src/lib.rs` adds `BrimType::BrimEars` (parsed and accepted;
  `painted` still rejected naming the missing point-valued paint carrier),
  the two required-read `from_config` fields (with the degrees→radians
  turning-angle conversion `(180 - max_angle) * PI / 180` performed once in
  `from_config`), `decimate_contour` (canonical `MultiPoint::_douglas_peucker`
  with the `tolerance <= 0` disable guard and the below-four-points skip
  guard), `detect_ear_anchors` (canonical `Polygon::convex_points` /
  `concave_points` cross-sign and strict turning-angle comparison including the
  `nextafter` nudge and `EPSILON` bypass), `ear_polygon` (canonical
  `POLY_SIDE_COUNT = 24` regular polygon at radius
  `size_ear = quantised_width - brim_object_gap - flow_spacing`), the outer
  ear annulus (gap-offset island subtracted through
  `clip_polygons(..., Difference)`, support area also subtracted), and inner
  ears on reversed hole contours (concave-point selection, cavity intersection,
  deep-region subtraction). `257a`'s contour derivation and four non-ear mode
  arms are textually untouched; `brim_ears` is a preceding arm that `continue`s
  the per-object loop.
- All existing `skirt-brim` config fixtures (and
  `crates/slicer-runtime/tests/contract/integrated_parity_skirt_brim_tdd.rs`)
  seed the two new required keys; `docs/15_config_keys_reference.md` is
  regenerated with the two rows; `config_bounds_enforcement_tdd.rs` adds
  `p07_brim_ears_bounds` (defaults, `OutOfRange` naming each key, accepted
  bounds, object-scope overrides, `brim_ears` enum acceptance, tool/extruder
  denials for both keys).
- Net-new tests: `modules/core-modules/skirt-brim/tests/brim_ears_tdd.rs` with
  the seven named AC tests (`brim_ears_emits_only_at_convex_corners`,
  `max_angle_selects_which_corners_become_ears`,
  `detection_length_decimates_noise_before_detection`,
  `zero_detection_length_disables_decimation`,
  `ear_geometry_excludes_the_object_island`,
  `decimation_is_skipped_below_four_points`, `painted_remains_rejected`) plus
  `inner_ears_anchor_on_concave_hole_corner`; lib unit tests pin the two
  decimation guards directly. `brim_type_tdd`'s old unshipped-value test now
  asserts `brim_ears` is accepted while `painted` remains rejected by name.

### Rule 8 live differential

Oracle binary: `C:\Program Files\OrcaSlicer\orca-slicer.exe`, G-code header
`; generated by OrcaSlicer 2.5.1 on 2026-12-28`. Presets: `target/orca-vendor`
(`Bambu Lab X1 Carbon 0.4 nozzle`, `0.20mm Standard @BBL X1C`, `Bambu PLA
Basic @BBL X1C`). Script and raw output: `target/rule8/pkt07/run07.py`,
`target/rule8/pkt07/summary.json` (not committed). Models: `box_20.stl`
(20×20 mm), `plus_30.stl` (30×30 mm cross, 10 mm arms), `lshape_20.stl` (20 mm
L, 8 mm arm), `hex_r15.stl` (regular hexagon, circumradius 15 mm), and
`noisy_edge_20.stl` (20×20 mm rectangle whose top edge carries a 0.8 mm
sawtooth at 2 mm pitch), all 2 mm tall. Shared config: `layer_height` /
`initial_layer_print_height` 0.2, line widths 0.4, `wall_loops` 2, 2 top/bottom
shells, 20 % sparse infill, `skirt_loops` 0, `brim_width` 5,
`brim_object_gap` 0 (the Orca preset defaults `brim_object_gap` to 0.1, so
the differential passes `--brim-object-gap 0` explicitly), supports/raft/prime
tower off; Orca overrides passed through its CLI (`--brim-type`, `--brim-ears-
max-angle`, `--brim-ears-detection-length`, `--brim-object-gap`). Metric:
layer-0 Brim extrusion loops parsed from `; FEATURE: Brim` (Orca) and
`;TYPE:Brim` (PnP); runs = Brim loops, clusters = single-linkage groups of
Brim points at 5 mm, cluster centers measured relative to each file's Brim
bounding-box center (Orca's own Y translation is removed).

| Case | Model / keys | Orca runs | PnP runs | Orca clusters | PnP clusters | Orca length mm | PnP length mm | Length Δ | Max cluster-center Δ mm (relative to bbox center) | Verdict |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | --- |
| `box_ears` | box, `brim_ears` | 24 | 24 | 4 | 4 | 535.26 | 543.43 | +1.5 % | 0.24 | Match; 6 loops/corner, outer bbox 110.538..139.462 both |
| `plus_ears` | plus, `brim_ears` | 48 | 48 | 4 | 4 | 1070.78 | 1086.87 | +1.5 % | 0.24 | Match; 12 loops/arm-tip, bbox 105.538..144.462 both |
| `lshape_ears` | L, `brim_ears` | 24 | 24 | 3 | 3 | 657.37 | 667.95 | +1.6 % | 0.24 | Match; 5 convex corners merge into 3 ear clusters both |
| `hex_ears_125` | hex, max angle 125 | 36 | 36 | 6 | 6 | 715.85 | 728.11 | +1.7 % | 0.29 | Match; 6 corners emit ears in both |
| `hex_ears_100` | hex, max angle 100 | 0 | 0 | 0 | 0 | 0.0 | 0.0 | — | — | Match; 120° interior corners excluded at 100, included at 125 |
| `noisy_ears_default` | noisy, detection default 1.0 | 24 | 24 | 4 | 4 | 540.41 | 548.69 | +1.5 % | 0.24 | Match; sawtooth decimated, 4 corner ears |
| `noisy_ears_len3` | noisy, detection 3.0 | 24 | 24 | 4 | 4 | 540.41 | 548.69 | +1.5 % | 0.24 | Match; identical to default |
| `noisy_ears_raw` | noisy, detection 0.0 | 18 | 24 | 3 | 3 | 699.43 | 715.78 | +2.3 % | 0.28 | Match on 3 clusters/bbox/top-edge blob (center (−0.06, 11.17) vs (0.01, 11.44), radius 14.57 vs 14.55); loop split count differs |
| `plus_ears_gap1` | plus, gap 1.0 | 40 | 40 | 4 | 4 | 619.04 | 643.75 | +4.0 % | 0.09 | Match; 5 loops/ear, bbox 105.588..144.412 both |
| `plus_outer` | plus, `outer_only` regression control | 18 | 18 | 4 | 4 | 1831.26 | 1827.34 | −0.2 % | 0.38 | Match; band unchanged |

**Agreements.** Every `brim_type = brim_ears` case matches Orca 2.5.1 in ear
cluster count and arrangement, loop counts per ear (except the merged top-edge
blob in `noisy_ears_raw`, where overlapping sawtooth ears union into one blob
and split into 18 vs 24 loops), outer bounding-box extents to ≤ 0.01 mm, and
cluster centroids within 0.09–0.29 mm (relative to each file's bbox center).
`hex_ears_100` versus `hex_ears_125` confirms the angle sense live on 120°
corners: raising `brim_ears_max_angle` makes more corners qualify.
`noisy_ears_raw` versus `noisy_ears_len3`/default confirms the detection length
live: 0.0 exposes the sawtooth ears, 1.0 and 3.0 collapse them to the four
corner ears. `plus_ears_gap1` confirms the gap-offset island subtraction and
gap-offset anchor detection on the rounded contour.

**Disagreements, explained.**

1. **Inherited 257a fill-loop geometry (D-07-4).** Ear loops are emitted
   through packet 257a's `emit_band` (a single `-depth` offset per pass), while
   canonical `make_brim` alternates `-1.3*spacing`/`+0.3*spacing` and runs
   per-loop Douglas-Peucker. PnP brim path length is therefore 1.5–4.0 % longer
   than Orca on ear cases and PnP loops carry fewer vertices (moves 0.83–0.93×
   Orca). Outer bbox extents still match to ≤ 0.01 mm, and the same divergence
   is already documented in `skirt-brim/src/property_tests.rs` and packet 06's
   closure record; this packet does not alter `emit_band`.
2. **Requirement probe note — Orca preset gap 0.1.** An early differential
   run omitted `--brim-object-gap 0` on Orca; the preset's default gap 0.1
   rounded the offset island (`jtRound`) and, at `brim_ears_detection_length =
   0`, left every arc vertex below the 55° turn threshold so Orca emitted zero
   ears on all models, while PnP with gap 0 emitted raw sawtooth ears. Pinning
   both engines to gap 0 (and testing gap 1.0 explicitly) reproduces canonical
   behavior on both sides; no port change was needed.

### Mandatory Visual Debugger v2 self-QA

Review artifacts (not committed; for human visual check):

- `D:\slicerProject\review_artifacts\gcode\pkt07-pnp-*.gcode` and
  `pkt07-orca-*-v2.gcode` for `box_ears`, `plus_ears`, `lshape_ears`,
  `hex_ears_125`, `hex_ears_100`, `noisy_ears_default`, `noisy_ears_raw`,
  `noisy_ears_len3`, `plus_ears_gap1`, `plus_outer` (raw Orca exports also
  kept as `pkt07-orca-*.gcode`; `-v2` files are marker-translation-only copies
  mapping `; CHANGE_LAYER` → `;LAYER_CHANGE`, `; Z_HEIGHT:` → `;Z:`,
  `; FEATURE:` → `;TYPE:` with no motion line altered).

Primary command run:

`pnp_cli.exe visual-debug compare --pnp D:/slicerProject/review_artifacts/gcode/pkt07-pnp-plus_ears.gcode --ref D:/slicerProject/review_artifacts/gcode/pkt07-orca-plus_ears-v2.gcode --out D:/slicerProject/review_artifacts/visual_debug_v2_pkt07 --layers 0 --views shaded_beads`

Result: `layer_0_compare.png` + `compare_summary.md` + `compare_summary.json`
inspected directly. Layer 0: IoU **97.03 %**, PnP-only **2.95 %**, Orca-only
**0.02 %**, ΔZ 0.000 mm, raw XY shift `dx = +0.0000, dy = +2.0000` mm (Orca's
own output translation), warning flags **0**. The 3-panel PNG shows both
engines drawing the same six concentric ear rings around all eight arm-tip
corners of the cross, crisp part outline, and a coverage-diff panel that is
almost entirely green with only thin PnP-only ring-edge slivers (the inherited
`emit_band` spacing difference). No visible geometry or parity defect; no fix
required.

Additional comparisons run with the same command and inspected:

- `visual_debug_v2_pkt07_lshape`: IoU 96.59 %, PnP-only 3.40 %, Orca-only
  0.01 %, 0 warnings — L-shape ears match at all five convex corners.
- `visual_debug_v2_pkt07_hex125`: IoU 97.52 %, PnP-only 2.41 %, Orca-only
  0.07 %, 0 warnings — six regular-hexagon corner ears match.
- `visual_debug_v2_pkt07_noisy_raw`: IoU 96.69 %, PnP-only 3.23 %, Orca-only
  0.08 %, 0 warnings — raw sawtooth ears along the top edge match.
- `visual_debug_v2_pkt07_gap1`: IoU 96.06 %, PnP-only 3.93 %, Orca-only
  0.01 %, 0 warnings — gap-offset plus ears match.

### Deviations

- **D-07-1 — AC-2's 150-degree corner versus canonical turning-angle
  semantics.** Canonical `Polygon::convex_points` accepts a vertex when its
  turning angle is strictly greater than `angle_threshold = (180 - max_angle) *
  PI / 180` (equivalently interior angle strictly below `max_angle`). At the
  default `125` the threshold is 55°; a 150° *interior* corner turns only 30°
  and is excluded at both 100 and 125 (it never qualifies), contradicting
  AC-2's "at the default 125 both do". The implementation follows canonical;
  `max_angle_selects_which_corners_become_ears` uses a hexagon with 90, 110,
  120, 150 and 160° interior corners: at 100 only the two 90° corners qualify;
  at 125 the 90°, 110° and 120° corners qualify; the literal 150° corner (and
  160°) is kept as an excluded control at both settings. The test name and
  command are unchanged and the emitted ear count differs.
- **D-07-2 — Outer ear contour is reconstructed with miter joins and detected
  on the gap-offset island.** 257a's band contour (`offset(filled, 0.5 *
  anchor_width, Round)`) turns every convex corner into a round-join arc whose
  per-vertex turns (a few degrees) are far below any practical threshold, so
  reusing it directly would hide all ears at gap 0 (AC-1/AC-2). The ear pass
  reconstructs the same deposited outline with miter joins (miter limit 3.0,
  OrcaSlicer's default), preserving the original corner angles and positions
  (matching Orca's slice contour to the outer bbox). As in canonical
  `outer_inner_brim_area`, detection runs on `innerExpoly` — the contour offset
  by `brim_object_gap` with round joins (identity at gap 0) — and that same
  island is subtracted. This reproduces Orca's gap-1 anchoring within 0.09 mm
  cluster-center distance (Rule 8 `plus_ears_gap1`). 257a's own band contour
  and its four mode arms are untouched.
- **D-07-3 — Inner ears shipped because `brim_ears_outer_only` defaults to
  `false`.** Canonical `outer_inner_brim_area` sets `has_inner_brim =
  !brim_ears_outer_only` for `btEar`; the default is `false`, so DIV-3's
  "fix at canonical default" includes inner ears. The port implements them on
  reversed (CCW) hole contours using concave-point selection, cavity
  intersection and the `brim_width + brim_object_gap` deep-region subtraction
  (`inner_ear_areas`), pinned by
  `inner_ears_anchor_on_concave_hole_corner`. `brim_ears_outer_only` remains
  undeclared per the packet's out-of-scope list and is reported below.
- **D-07-4 — Inherited 257a ear-loop fill geometry.** See Rule 8 item 1:
  ear loops reuse `emit_band`; loop lengths are +1.5–4.0 % vs Orca and vertex
  counts lower, with bbox parity and 0 visual warnings. Not introduced by this
  packet.
- **D-07-5 — Outer ear anchor compensation.** Ear anchors sit on the deposited
  outline reconstructed from modal outer-wall widths (DIV-2), so a non-uniform
  Arachne wall's ear anchor follows 257a's uniform modal-width reconstruction
  rather than canonical's slice polygon; inherited from 257a's DIV-1.
- **AC-N4.** `git diff --stat -- crates/slicer-gcode/src/serialize.rs` is
  empty; no padding rows were added or removed for the two new keys (both were
  absent from `ORCA_CONFIG_PADDING`).

### Closing obligations (reported, not applied)

The map and tickets are out of bounds for this packet; the five items from
`design.md` § Map and Ticket Updates Required are restated for the coordinator:
(1) P05 / ticket 04 tier is **Tier B** for both split packets; (2) P05's packet
row should point at `orca-feature-gaps_06_brim-type-and-object-gap` and
`orca-feature-gaps_07_brim-ears`; (3) coverage counts are two keys each for
`257a` and `257b`, with `brim_use_efc_outline` leaving the P05 count; (4)
`brim_ears_outer_only` needs a queue row (DIV-3, currently fixed at canonical
default `false`); (5) reinforce in ticket 12 that the dead ruling applied only
to the `brim_ears` bool while the ears feature is live via
`brim_type == brim_ears` and is now built.
