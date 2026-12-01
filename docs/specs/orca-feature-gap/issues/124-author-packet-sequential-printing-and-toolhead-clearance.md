# 124 — Author packet — sequential printing (print-by-object) and toolhead clearance validation

Type: task
Status: resolved
Assignee: wayfinder session (2026-11-30)
Blocked by: 06, 156, 157 (all resolved; 157 unblocked this ticket on 2026-11-30)
Map: ../map.md

## Question

Author the spec packet (or packet series) that gives this port **sequential
printing — `print_sequence == ByObject` — and the toolhead-clearance validation
canonical attaches to it**, at parity with OrcaSlicer's behaviour.

Filed by [ticket 32](./32-author-packet-p25-extruder-nozzle-nozzle-skirt-brim.md),
which holds the read-site analysis and the from-disk evidence that none of this
exists here. **Read ticket 32's answer first**; it is not restated.

### Why this is a feature ticket and not three key tickets

Canonical's `Print::sequential_print_clearance_valid` reads `nozzle_height`,
`extruder_clearance_radius`, `extruder_clearance_height_to_rod` and
`extruder_clearance_height_to_lid` in one function, guarding one mode
(`print_sequence == PrintSequence::ByObject`). The queue splits those keys over
three packets with three different owners (P25 / P69 / P79), and no one of them
can close alone: the clearance keys have no validator without the mode, the mode
has no meaning without the clearance test, and `nozzle_height` feeds both. This
ticket owns the feature; the keys follow it.

### Keys this carries

- `nozzle_height` — folded in from P25, which is **dissolved** by ticket 32.
- From [76](./76-author-packet-p69-others-special-mode-layer-planner.md) (P69):
  `print_sequence`. `slicing_mode` is a separate question and P69 may keep it —
  that ticket's session decides, not this one.
- From [86](./86-author-packet-p79-printer-machine-print-volume-print-orchestration.md)
  (P79): `extruder_clearance_radius`, `extruder_clearance_height_to_rod`,
  `extruder_clearance_height_to_lid`.
- From [87](./87-author-packet-p80-quality-walls-and-surfaces-print-orchestration.md)
  (P80, **dissolved** 2026-09-10): `extruder` — canonical's per-object/volume tool
  assignment (`apply_to_print_region_config` + `normalize_fdm`, `PrintObject.cpp`;
  fans out onto the six `*_filament_id` selectors ticket 46 already resolves at
  this port's runtime entity-assembly seam). Read ticket 87's answer for the
  grounding and the named non-borrows (shared-object cache predicate,
  `auto_assign_extruders`, GUI arms); it is not restated here.

Re-derive membership from disk at authoring time; do not freeze it from here.
Adjacent keys that this feature *may* pull in — `skirt_type == stPerObject` (left
declared-with-gap by ticket 13 for want of per-object skirt grouping),
`bed_exclude_area` (packet 256, authored not merged) — are **not** claimed here.
Check at authoring whether canonical couples them tightly enough to belong, and
say so either way rather than silently absorbing them.

### What the packet must settle first

**Scope, with the human.** "Sequential printing" spans at least three separable
layers, cheapest first:

1. **Validation only** — accept the keys, run canonical's horizontal (convex-hull
   inflate by `obj_distance`) and vertical (`extruder_clearance_height_to_lid` /
   `_to_rod` against instance bounding boxes, ordered by arrange order) tests, and
   reject an unprintable arrangement with a structured error. This is the part
   `nozzle_height` and the `extruder_clearance_*` keys actually drive.
2. **Emission** — actually print object-by-object: one object's full height
   before the next starts, which reorders the whole layer loop.
3. **The GUI-side consumers** — `Arrange.cpp` / `ArrangeJob.cpp` /
   `GLCanvas3D.cpp`. This port is a CLI and has no arranger; these are almost
   certainly out of scope, but say so explicitly rather than by omission.

(1) is coherent on its own and closes every key in the list; (2) is a much larger
change to the layer loop and the emitter. **Get the ruling before authoring** —
the prime-tower precedent (ticket 29) is that this map takes scope rulings from
the human, and the answer determines whether this is one packet or a series.

### Authoring obligations

- Use `/spec-packet-generator`; the authoring gate is `/spec-review <packet>
  --preflight` (must pass). Packet number and status derived from disk at
  authoring time (ticket 06).
- **Authoring rules 1–6 bind.** In particular rule 1: a packet that declares
  `nozzle_height` and the clearance keys without building the validator they
  drive is exactly the packet ticket 32 refused to author.
- Rule 4 — the validation belongs where this tree puts validation
  (`crates/slicer-scheduler/src/validation.rs` already emits fatal structured
  errors for holder misconfiguration; confirm the seam from code rather than
  assuming it). The clearance test needs per-instance convex hulls and object
  heights, so verify at authoring what the prepass IR actually exposes about
  object placement.
- Apply ticket 02's parity-evidence standard — canonical function-read plus
  invariant tests. `OrcaSlicerDocumented/` is readable, not runnable.
- If scope lands on (2), split by layer with validation first and say so in the
  answer rather than authoring one packet that cannot close.

Resolved when the packet (or packet series) is authored, preflighted, and its
directory linked here.

### Premise update (applied by ticket 156, 2026-11-26)

Premise holds — the feature is entirely absent from the tree (verified): no
by-object emission mode and no toolhead-clearance validation exist anywhere in
source. `print_sequence` appears only as the `("print_sequence", "by layer")`
`ORCA_CONFIG_PADDING` row (`crates/slicer-gcode/src/serialize.rs` — rule 2: not
evidence); `nozzle_height` / `extruder_clearance_*` have zero occurrences under
`crates/*/src` and `modules/*/`; `ByObject` hits are the unrelated
`SortKey::ByObjectIdThenPriority`. Corroboration: `DEV-103`, packets 256/258's
requirements. **Packet-standard note:** authoring obligations are the two-file
`docs/spec_packets/orca-feature-gaps_<NN>_<slug>/` layout (`packet.spec.md` +
`implementation-plan.md`) under Authoring Rules 1–6 and `docs/22_test_quality.md`
— do **not** author a legacy 5-file packet. Related: the `bed_exclude_area`
object-footprint check folded into this ticket's validation question now also
appears as draft `orca-feature-gaps_05_wipe-tower-bed-exclude-area`'s `print-validator` module —
reconcile the seam at claim time (256's validation vs this ticket's sequential
clearance validator).

## Answer

**Scope: by-object emission is part of the feature (ruled 2026-12-01; the earlier
"validation only" framing is retired).** This ticket's validation half is packet
[`orca-feature-gaps_57_sequential-print-clearance-validation`](../../../spec_packets/orca-feature-gaps_57_sequential-print-clearance-validation/packet.spec.md)
(`packet.spec.md` + `implementation-plan.md`, `status: draft`), preflight PASS on
all 11 checklist items at commit `71b44bd1` after two cold review rounds. The
emission half is
[196](196-implement-by-object-emission.md). Number 57 was derived from disk at
authoring time.

### What the packet decides

- **Seam: host-side, not a `PrePass::MeshAnalysis` module.** The verdict's only
  consumer is the pre-slice abort path, and a mesh-analysis guest receives object
  ids plus a push-only output; its only mesh queries are `object-bounds` (AABB),
  `raycast-z-down` and `surface-normal-at`, with no hull, object order or bed. A
  module would need a new stage, a prepass output variant, a fatal-error variant,
  registration and a guest tree for one consumer. Canonical places the check in
  `Print::validate`; the port's existing precedent is the host-side
  `validate_printable_height` loop in `run_slice_shared`
  (`crates/slicer-runtime/src/run.rs`).
- **Five keys become live** as `HOST_RUNTIME_KEYS` rows plus a typed
  `ResolvedConfig::sequential_print_config()` accessor: `print_sequence`,
  `nozzle_height` (2.5), `extruder_clearance_radius` (40),
  `extruder_clearance_height_to_rod` (40), `extruder_clearance_height_to_lid` (120),
  all canonical bounds. The Postcard-frozen `ResolvedConfig` layout is untouched; the
  defaults ride `extensions` and are emitted from the resolved value. The
  `("print_sequence", "by layer")` padding twin is deleted.
- **Canonical arithmetic ported:** `d = max(2.0, S) - 0.1` when all objects are short,
  else `0.5·R + S - 0.1`; round-join inflation at 0.1 mm arc tolerance; one
  `TooClose` per object at the first earlier overlap; vertical deflation
  `0.5·R + S`; lid / rod / `printable_height` limits with a strictly positive
  Y-overlap test. `S = 0` at canonical defaults.
- **Fail-closed interim.** A validated by-object arrangement does not emit: the slice
  returns "by-object emission is not implemented" naming
  [196](196-implement-by-object-emission.md). No G-code can claim `by object` while
  printing layer-major.
- **`extruder` is not in the packet.** It does not drive the validator and its
  per-object tool subject is ADR-0075 / packet 54 territory;
  [198](198-implement-per-object-extruder-assignment.md) carries it.

### Recorded divergences and their carriers

1. No by-object emission → [196](196-implement-by-object-emission.md).
2. `S = 0` until per-object skirts and `draft_shield` exist (packet
   `orca-feature-gaps_08_skirt-type-and-draft-shield-keys`) →
   [197](197-compute-object-skirt-offset-in-sequential-validator.md).
3. No `bed_exclude_area` hull test (packet
   `orca-feature-gaps_05_wipe-tower-bed-exclude-area`).
4. One `ObjectMesh` per 3MF build item; document order stands in for canonical's
   `ModelObject` sort (whose multi-instance tie-break is unspecified).
5. Deterministic violation ordering and measured values in the messages.
6. The last-instance `printable_height` arm is unreachable end to end because
   `validate_printable_height` runs first; implemented for parity and unit-tested.
   The port's `printable_height` default stays 250 mm against canonical's 100 mm
   (pre-existing).
7. Smooth-timelapse / wrapping-detection rejects and the prime-tower-off
   normalization ride 196.
8. Unknown `print_sequence` spellings fail closed; canonical silently resets a
   rejected enum.

### Branch state folded into this session

The ticket was claimed on the `orca-feature-gaps` branch and the user asked for
`origin/master` to be merged first. That merge is part of this resolution:
`823b44f4` merged `origin/master` at `e5da8dca` (35 commits: belt-printer work, wasm
plugin-host ABI, proptest packets 15–17, test-quality packets), with one conflict in
`crates/slicer-runtime/src/run.rs` resolved by keeping the `with_filament_costs`,
`with_flavor` and `with_imex_plan` builder calls. Post-merge hygiene, all measured:
`cargo check --workspace --all-targets` green (6m49s); 49 guests rebuilt and
`build-guests --check` exit 0; `check-literals` fixed from 5 violations in 2 files
(FRU rests / `exhaustive` waivers in `crates/slicer-ir/src/imex.rs` and
`modules/core-modules/wipe-tower/tests/wipe_tower_tdd.rs`); `cargo xtask fmt` fixed
6 of 62 unformatted packages; `docs/15_config_keys_reference.md` regenerated (+25
lines of master's belt/flush-into keys); `check-test-quality --report` 0 findings.

**Not done here:** the packet's implementation. That is `/swarm` work and runs
off-map, per the map's execution rule. The map's `print_sequence` / clearance keys
are now carried by a passing packet, not by the queue.

