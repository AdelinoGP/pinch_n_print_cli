---
packet: rust-audit-remediation_05_module-canonical-parity
status: draft
---

# Module canonical parity: four core modules, four wrong inputs

## Goal

Four core WASM modules stop substituting an in-scope stand-in for the value canonical
passes: `traditional-support-planner` derives `expansion_to_slice` from the support
extrusion flow's scaled spacing, `fuzzy-skin` gives an inserted sample canonical's
segment-end width on both width channels, `gyroid-infill` feeds `bridging_flow` the
canonical round-thread base instead of the literal nozzle, and
`overhang-classifier-default` keeps the sign on discrete curvature so the convex-turn
bonus fires only on convex turns.

## Why

The census records four `M1` rows, all `CONFIRMED` `FIX` at `gcode_parity_risk: true`.
Re-reading each against live source at authoring time confirms every one, and each is
the same class of defect: a formula that is canonical in shape but fed a nearby value
instead of the canonical input. Nothing here is a redesign — three are one-line to
one-expression changes, and the fourth is a manifest declaration plus a resolution
step.

They are one packet because they are one audit finding class over one layer of the
stack (`modules/core-modules/**`), each independently verifiable, each touching exactly
one module and one guest. Per the plan's per-packet note for #5 they stay isolated: no
step mixes two modules, so a fixture diff in one cannot mask a regression in another.

- **`MX-003`** — `SupportPlanner::plan_candidate`'s `RasterizerMode::Agg` arm computes
  `offset_to_slice = mm_to_units(self.line_width_mm) / 2 + OFFSET_TO_SLICE_EPSILON`
  (`modules/core-modules/traditional-support-planner/src/lib.rs`). Canonical
  `SupportGridParams` derives the same quantity from the **support extrusion flow's**
  scaled spacing, not the object line width. The two differ by the flow's spacing
  correction, `layer_height * (1 - PI/4)` — 0.0429 mm at 0.4/0.2, so the half-spacing
  inset is 0.200 mm where canonical asks 0.179 mm. The module also never reads
  `support_line_width` at all, so a user who sets it gets no effect on this arm.
- **`MX-006`** — `apply_fuzzy_skin` (`modules/core-modules/fuzzy-skin/src/lib.rs`)
  interpolates the inserted sample's `Point3WithWidth::width` across the segment but
  pushes `seg_width` — the segment **start** width — into
  `WidthProfile::widths` for the same sample. `docs/02_ir_schemas.md` makes those two
  arrays parallel **by point**, so the loop emits two different widths for one vertex
  and whichever channel a consumer reads decides the extrusion. Canonical
  `fuzzy_extrusion_line`'s `FuzzySkinMode::Displacement` arm uses the segment **end**
  junction's width, so both channels are wrong in different directions.
- **`MX-008`** — `GyroidInfill::run_infill` calls
  `bridging_flow(flow_ratio, thick_bridge, region_width_context.nozzle_diameter,
  thread_base_width, layer_height)` (`modules/core-modules/gyroid-infill/src/lib.rs`).
  The third parameter is `slicer_core::flow::bridging_flow`'s `nozzle_diameter` slot,
  which the helper scales by `sqrt(bridge_flow_ratio)` to form the round thread's
  diameter. Canonical `LayerRegion::bridging_flow` passes `has_bridge_width ?
  bridge_width : nozzle_diameter` there. `rectilinear-infill` and `wave-overhangs`
  already pass the resolved base, so three infill modules disagree on one formula and
  gyroid is the odd one out. The fourth argument compounds it: gyroid passes
  `thread_base_width` where the round-thread area is normalised against the emitted
  bead, `bridge_width`.
- **`MX-011`** — `discrete_curvature` (`modules/core-modules/overhang-classifier-default/src/lib.rs`)
  computes canonical's `angle(back→current, current→front)` with `atan2(cross, dot)`
  and then returns `angle.abs() / arc_length`. `estimate_curled_up_height` gates its
  convex-turn bonus on `curvature > 0.01`, and ADR-0032 scopes that bonus to convex
  turns; with the magnitude the gate admits concave turns too, so a concave wall gets
  the curling-up term canonical reserves for convex ones. ADR-0032 already declares
  `discrete_curvature` a standard estimate rather than a verbatim port; a magnitude is
  not "functionally equivalent for the convex-turn bonus term", which is the exact
  property that consequence clause claims.

## Scope

- In: `traditional-support-planner.toml` gaining `support_line_width`,
  `nozzle_diameter` and `layer_height` declarations, and
  `SupportPlanner::from_config` resolving them into one `support_flow_spacing_mm`.
- In: the `RasterizerMode::Agg` arm's `offset_to_slice` base, switched from
  `self.line_width_mm` to that resolved spacing. `OFFSET_TO_SLICE_EPSILON` and the
  `max_in_cell_offset` clamp stay.
- In: `CONTROL_OFFSET_TO_SLICE_UNITS` in
  `crates/slicer-runtime/tests/integration/support_agg_rasterizer_tdd.rs`, replaced by a
  derivation from the run's own config, and the `control_drops` record it produced.
- In: `apply_fuzzy_skin`'s two width channels for inserted samples, and the normative
  sentence in `docs/02_ir_schemas.md` that currently describes the old asymmetry.
- In: `GyroidInfill::run_infill`'s two `bridging_flow` arguments.
- In: `discrete_curvature`'s return value.
- Out: canonical's other two `SupportGridParams` inputs — `grid_resolution =
  support_base_pattern_spacing + support_flow.spacing()` and `extrusion_width =
  support_flow.spacing()`. This module feeds `GridParams::from_polygons` the base
  pattern spacing alone and `self.line_width_mm` respectively. Both are pre-existing
  and neither is a census row in this program; correcting them moves `pixel_size`,
  `oversampling` and the macro-block extent that `DEV-166` records and that
  `MacroBlockExtent::assert_consistent` re-derives, so they need their own landing and
  their own baseline. See Open questions.
- Out: `RasterizerMode::Agg`'s design itself — its opt-in default and its
  macro-block-snapping divergence stay exactly as `DEV-166` records them. This packet
  changes no default and enables no mode.
- Out: the support flow's **width** anywhere outside this arm. `self.line_width_mm`
  continues to feed `SupportGrid::new`'s `extrusion_width` argument, the
  `clip_to_territory` bar (`SupportPlanner::clip_to_territory` callers), and the
  contact-area guards; only `offset_to_slice` reads the new spacing.
- Out: `docs/02_ir_schemas.md`'s `feature_flags` half of the same paragraph — inserted
  samples keep the segment-start flag, which the `M-FUZZY-SPAN-PRESERVATION` oracle
  already accepts.
- Out: the `M-FUZZY-*`, `H-OVERHANG-SPEED`, `M-GYROID-*` and `M-SUPPORT-*` property
  charters. `test-properties.toml` needs no edit: the fuzzy oracle already accepts an
  inserted width equal to **either** source endpoint
  (`modules/core-modules/fuzzy-skin/src/property_tests.rs::parse_tail`), and the other
  records' production symbols are untouched.
- Out: correlating the three infill modules' `bridging_flow` call shape behind a shared
  helper. Packet 17 (`helper-dedup`) owns that; this packet only makes gyroid's call
  agree with the other two.

## Depends on

- `rust-audit-remediation_01_ci-gate-fail-closed` (`draft`): no Rust code symbol is
  consumed. Implementation must wait until that packet lands so
  `build-guests --check`, `check-literals`, `check-test-quality`, `gen-config-docs
  --check` and `test --summary` fail closed. Every one of this packet's four fixes
  changes a guest, and one of them adds manifest keys that only a fail-closed
  `gen-config-docs --check` catches: a stale `docs/15_config_keys_reference.md` table
  would otherwise pass silently, and a stale guest would let four module test binaries
  report green while the artifacts under test are the old code.

## Design notes

### `MX-003` — one new input, resolved once in `from_config`

Canonical builds the flow per object and passes it to every `SupportGridPattern`:

```
SupportParameters::SupportParameters(const PrintObject&)
  support_material_flow = support_material_flow(&object, slicing_params.layer_height)
Flow support_material_flow(const PrintObject*, float layer_height)          // Flow.cpp
  width = (support_line_width > 0) ? support_line_width : line_width
  Flow::new_from_config_width(frSupportMaterial, width, nozzle_diameter, layer_height)
    spacing = width - layer_height * (1 - PI/4)                            // rounded rectangle
SupportGridParams::SupportGridParams(object_config, support_material_flow)
  expansion_to_slice = coord_t(support_material_flow.scaled_spacing() / 2 + 5)
```

So the base is an **object-constant** quantity, not a per-layer one: canonical builds it
once from `slicing_params.layer_height`. Resolve it once, in `from_config`:

```
support_line_width_mm = config.require_abs_value("support_line_width", nozzle_diameter)?
                          .then canonical auto, `tree-support`'s chain verbatim:
                            resolved > 0.0                  -> resolved
                            else match config.get("line_width") {
                                Some(Float(w)) if w > 0.0   -> w
                                _ if nozzle_diameter > 0.0  -> nozzle_diameter
                                _                           -> 0.4
                            }
support_flow_spacing_mm = line_width_to_spacing(support_line_width_mm, layer_height_mm)
                            .unwrap_or(support_line_width_mm)
```

- The fallback chain is byte-for-byte `tree-support`'s
  (`modules/core-modules/tree-support/src/lib.rs::TreeSupport::from_config`), which is
  the same canonical rule in the same support family. Do not invent a second spelling,
  and do not drop the third arm: `nozzle_diameter` is declared `min = 0.0`, so
  `line_width` absent-or-non-positive together with `nozzle_diameter = 0.0` is what
  reaches `_ => 0.4`. Without it the chain yields `0.0`, `line_width_to_spacing` returns
  `Err` on that width, and `offset_to_slice` collapses to the `OFFSET_TO_SLICE_EPSILON`
  floor of one unit instead of canonical's nozzle-default spacing.
- `line_width_to_spacing` is `slicer_core::flow::line_width_to_spacing`; it returns
  `Err(NegativeSpacingError)` when `width <= layer_height * (1 - PI/4)`. The
  `.unwrap_or(support_line_width_mm)` mirrors
  `modules/core-modules/gyroid-infill/src/lib.rs`'s `line_width_to_spacing(bridge_width,
  layer_height).unwrap_or(bridge_width)` at the identical seam, and it keeps
  `offset_to_slice` non-negative for the degenerate-but-legal `support_line_width`
  range (`min = 0.0`), so the `clamp(0, max_offset)` below cannot newly raise a
  division-by-zero or a negative offset. Document the fallback in a comment; AC-N1
  pins it.
- `slicer-core` becomes a direct dependency of `traditional-support-planner/Cargo.toml`,
  declared exactly as `gyroid-infill/Cargo.toml` declares it. This is not a new node:
  `slicer-sdk` already depends on `slicer-core` in its unconditional `[dependencies]`
  table (`host-algos` is added only on `cfg(not(target_arch = "wasm32"))`, so no guest
  dep tree gains that feature), so every guest already compiles it. The edge only makes
  the import path nameable. **ADR-0050 §3's aside — "`slicer-core` is wrong at any
  point: guest modules deliberately do not depend on it" — is a historical note about the
  tree at that ADR's authoring time, not a live constraint.** Twelve modules under
  `modules/core-modules/**` already declare `slicer-core` directly
  (`rg -l 'slicer-core' modules/core-modules/*/Cargo.toml`); ADR-0008's
  algorithm-self-containment consequence is the same kind of note, scoped to
  `overhang-classifier-default`. Neither needs amending for this packet, and neither may
  be cited as a reason to route the spacing through `slicer-sdk` instead.
- The offset itself keeps its present shape with one operand swapped:

```
offset_to_slice = (mm_to_units(self.support_flow_spacing_mm) / 2 + OFFSET_TO_SLICE_EPSILON)
                    .clamp(0, max_offset)
```

  Canonical's `+5` orca nm is 0.05 PnP units and truncates to zero; `OFFSET_TO_SLICE_EPSILON
  = 1` is this port's documented rounding-up (the conservative direction: printed area may
  never under-cover) and is not part of this finding. Leave the constant and its comment.
- **Manifest declarations.** Copy `support_line_width`, `nozzle_diameter` and
  `layer_height` from `tree-support-planner.toml` / `traditional-support.toml`
  **verbatim**, including their comments:
  - `support_line_width`: `float_or_percent`, `base_key = "nozzle_diameter"`,
    `default = 0.0`, `min = 0.0`, `max = 1000.0`. The `max` must stay 1000.0 — it is the
    percent form's canonical bound.
  - `nozzle_diameter`: `float`, `vector_scope = "extruder"`, `default = 0.4`,
    `min = 0.0`, plus the ADR-0069 `denied_scopes` list.
  - `layer_height`: `float`, `default = 0.2`, `min = 0.01`, `max = 2.0`, `unit = "mm"`.
  Byte-identical declarations matter, for the opposite reason to the intuitive one:
  `ConfigBoundsIndex::from_modules` (`crates/slicer-scheduler/src/config_resolution.rs`)
  **intersects** declarations across modules — the largest declared `min` and the smallest
  declared `max` win — and `assemble_registry` (`crates/slicer-config/src/lib.rs`)
  emits a `RegistryWarning::BoundsIntersection` for every key with more than one bounded
  declarer. A looser copy therefore cannot widen the shared bound; a copy that drifts
  silently **tightens** it for every other declarer (`tree-support-planner`,
  `tree-support` and `traditional-support` already declare `support_line_width` at `min
  0.0` / `max 1000.0`), rejecting values those modules accept, and once the drift crosses
  another declarer's bound the intersection is empty and every value of the key is
  rejected. Copy verbatim so this declaration joins those three as a fourth identical
  declarer instead of moving the range. `cargo xtask gen-config-docs` must run in the same
  step (doc 15 lists per-module keys).
- **Locked assumption.** `layer_height` is the object's declared layer height, matching
  `slicing_params.layer_height`. It is *not* `support_layer_height_mm` (which is `0.0`
  as a "same as model" sentinel and is about support row spacing) and it is *not*
  `LayerPlanViewEntry::effective_layer_height` (per-layer, so it would make an
  object-constant quantity vary by layer). Do not substitute either.
- **Field and required-read fallout.** `SupportPlanner` gains one private field, so its one
  out-of-`from_config` struct-literal site
  (`modules/core-modules/traditional-support-planner/src/property_tests.rs::planner`) must be
  extended, and the three new keys are required reads, so all thirteen
  `ConfigView::from_map` planner fixtures in `tests/agg_rasterizer_tdd.rs` and
  `tests/traditional_family_tdd.rs` need the three manifest-default seeds. Both sets are
  enumerated in `implementation-plan.md` Step 2; land them in that step, not after it.

### `MX-006` — canonical's arm uses the segment end, so both channels take it

```
canonical fuzzy_extrusion_line, FuzzySkinMode::Displacement:
    out.emplace_back(pa + perp * r, p1.w, p1.perimeter_index);
```

`p1` is the segment's **end** junction; `pa` is the inserted position. There is no
interpolation anywhere in canonical: an inserted junction carries the end junction's
width verbatim. `fuzzy-skin` carries that width twice — `Point3WithWidth::width` and
`WidthProfile::widths[i]` — so both take `p1.width`:

```
out_points.push(Point3WithWidth { x, y, z: base_z, width: p1.width,
                                 flow_factor: <interpolated, unchanged>, ... });
out_widths.push(p1.width);
```

Two things deliberately do **not** change: `flow_factor` keeps interpolating (canonical
has no per-junction flow factor at this seam; the port's multiplicative model is
independent of this finding), and `feature_flags` keeps the segment-start flag (the
`M-FUZZY-SPAN-PRESERVATION` oracle accepts either endpoint for both, so the flag half is
not a defect and touching it would widen the diff for no parity gain).

Rejected alternative: leave `point.width` interpolating and only push `seg_width` into
the profile. That fixes the internal inconsistency in the direction of the port's own
invention rather than canonical's formula, and it leaves a real G-code delta
(per-sample width ramp on a varying-width wall) that canonical never emits.

`docs/02_ir_schemas.md` §"Classic-wall closure and fuzzy-skin span semantics
(packet proptest-openrscad_12)" states the current behaviour as normative
("flag/profile width come from the segment start, while point width/flow interpolate")
and must be corrected in the same step. That section is the only doc that asserts the
old rule; `docs/testing/properties.md`'s `M-FUZZY-SPAN-PRESERVATION` §Oracle already
reads "Inserted flags/profile widths must equal **a source endpoint**", which stays
true, and `test-properties.toml`'s `generator_version` stays `1` because the generator
does not change.

### `MX-008` — the helper's third slot is the thread base, not the nozzle

```
canonical LayerRegion::bridging_flow(FlowRole, bool thick_bridge):
    thread_diameter = has_bridge_width ? bridge_width : nozzle_diameter;
    if (bridge_flow_ratio > 0) thread_diameter *= sqrt(bridge_flow_ratio);
    bridge_flow = Flow::bridging_flow(thread_diameter, nozzle_diameter);
Flow::bridging_flow(dmr, nozzle_diameter):
    Flow { dmr, dmr, bridge_extrusion_spacing(dmr), nozzle_diameter, true }
```

The helper's third parameter (`nozzle_diameter` in
`crates/slicer-core/src/flow.rs::bridging_flow`) is the value it multiplies by
`sqrt(bridge_flow_ratio)` to form the round thread's diameter, so it must receive
canonical's *pre-ratio* `thread_diameter`. The port already has that value as
`thread_base_width`, computed immediately above the call. `rectilinear-infill` and
`wave-overhangs` pass it in that slot; `gyroid-infill` passes
`region_width_context.nozzle_diameter`.

The fourth parameter is the flat bead the factor is normalised against: canonical's
round thread replaces a bead of the emitting width and layer height, so it is
`bridge_width` — again what the other two modules pass. The fix is therefore the whole
argument list, not one argument:

```
bridging_flow(flow_ratio, thick_bridge, thread_base_width, bridge_width, layer_height)
```

`thread_base_width` already exists in both tuple arms
(`region_width_context.bridge_line_width > 0.0 ? bridge_width : nozzle_diameter` for the
thick arm, `bridge_width` for the flat arm) and needs no new binding. The
`canonical_bridging_flow` call that produces `spacing_base_mm` is already canonical and
stays.

No existing gyroid test can see the defect: every bridge fixture sets
`bridge_line_width = 0.0`, which makes `thread_base_width == nozzle_diameter ==
bridge_width == 0.4`, so the buggy and canonical arguments are numerically identical.
The new criterion must set a `bridge_line_width` that differs from the nozzle.

The criterion must also drive the **internal** pair. `run_infill` selects
`(density, flow_ratio, thick_bridge)` per group, and the group carrying
`internal_bridge_areas` reads `internal_bridge_flow` / `thick_internal_bridges` while only
the external group reads `bridge_flow` / `thick_bridges`. A fixture with an internal-bridge
region that sets `bridge_flow` therefore exercises the seed, not the value under test —
which is exactly the mistake AC-6 and AC-N3 originally made.

### `MX-011` — delete the `abs`, keep everything else

Canonical `angle(v1, v2)` is `atan2(cross2(v1, v2), v1.dot(v2))` — signed. `discrete_curvature`
already computes exactly that `atan2`; it then discards the sign. The fix is the
removal of `.abs()` on the quotient:

```
discrete_curvature = angle / ((len1 + len2) / 2.0)
```

The consumer needs no change: `estimate_curled_up_height`'s `curvature > 0.01` gate and
`radius = 1.0 / curvature` are already written as if the value were signed, and the
`(radius / 100.0).sqrt()` term is only reached through that gate, so a negative
curvature can never produce a NaN there.

ADR-0032's consequence "`discrete_curvature` … is functionally equivalent for
`estimate_curled_up_height`'s convex-turn bonus term" is the normative clause this fix
restores; the ADR's "not a byte-identical port" framing still holds (the arc-length
normaliser differs from canonical's `window_size`), so **no ADR amendment is required**
and none may be filed for the sign. Do not "fix" the rest of the estimator toward
`estimate_points_properties` in this packet.

Sign convention, for the criterion author: for consecutive directions `d1 = curr - prev`
and `d2 = next - curr`, a left turn (`cross > 0`) is positive, so a
counter-clockwise-wound square has four convex turns and the same square traversed
clockwise has four concave ones. Canonical's comment names the positive branch "convex
turns", which is the convention the port must match.

### Test isolation

Each module is fixed and verified in its own step, against its own module binary. Do not
compose a shared fixture across modules: `M-SUPPORT-GRID`, `M-FUZZY-SPAN-PRESERVATION`
and `H-OVERHANG-SPEED` each drive a different private kernel through a different module
entry point, and a combined fixture would make a regression in one look like a
fixture-authoring error in another.

<!-- snippet: wasm-staleness -->
- Feeds guest WASM: run `cargo xtask build-guests --check` after edits and judge by exit code (0 fresh, 1 stale, 3 infrastructure error) before interpreting any guest test failure (AGENTS.md §Guest WASM Staleness).

<!-- snippet: coord-system -->
- Units: 1 unit = 100 nm (10⁻⁴ mm), not OrcaSlicer's 1 nm; divide OrcaSlicer constants by 100 and convert with `Point2::from_mm` / `mm_to_units()` (`docs/08_coordinate_system.md`).

  Applies to `MX-003` only. `fuzzy-skin` and `gyroid-infill` work in millimetres end to
  end (`Point3WithWidth` millimetres, `RoleWidthContext` millimetres), and
  `overhang-classifier-default`'s curvature is `1/mm` over millimetre arc length, so
  neither crosses the unit boundary.

<!-- snippet: parity-evidence -->
Parity evidence, per key: cite the canonical consumer (file + function) and describe its behaviour. Pin behaviour with invariant or property tests, or with ported `OrcaSlicerDocumented/tests/fff_print/` assertions (porting header per `docs/ORCASLICER_ATTRIBUTION.md`), never golden G-code. A plumbing key needs the canonical default plus a test that the value reaches its consumer. Behaviour that cannot be verified goes to the human first; only with their sign-off file a `docs/DEVIATION_LOG.md` row.

- `support_line_width` (new to `traditional-support-planner`): canonical
  `Flow::support_material_flow` (`Flow.cpp`) falls back `support_line_width → line_width →
  nozzle_diameter`; reached here through `SupportGridParams`'s `expansion_to_slice`. AC-1
  proves the value reaches the printed area; AC-2 pins the resolved spacing.
- `nozzle_diameter` (new): the percent base for `support_line_width` and the last-resort
  width. AC-2's `"50%"` case pins it.
- `layer_height` (new): `slicing_params.layer_height` is the flow's height argument in
  `SupportParameters::SupportParameters` (`SupportParameters.hpp`). AC-2 pins the resolve
  at the declared default; AC-N1 pins the degenerate spacing below the correction term.
- No `docs/DEVIATION_LOG.md` row is filed by this packet: all four findings are fixed to
  canonical, and `DEV-166` (the `agg` mode's opt-in macro-block divergence) is
  unchanged by it.

<!-- snippet: orca-delegation -->
## OrcaSlicer references

`OrcaSlicerDocumented/` is not present in this checkout. Canonical was read directly in
the sibling checkout at `D:\slicerProject\pinch_n_print_cli_2\OrcaSlicerDocumented\`;
cite by file + function, never line number. If no checkout is available to you, cite the
function names below — they are stable across revisions.

- `Support/SupportMaterial.cpp` `SupportGridParams::SupportGridParams`: builds
  `expansion_to_slice` from `support_material_flow.scaled_spacing() / 2 + 5` and
  `expansion_to_propagate = -3`. Borrowed: the base is the support flow's scaled spacing
  (MX-003).
- `Support/SupportMaterial.cpp` `fill_contact_layer`: constructs one `SupportGridParams`
  per layer from the caller's `support_material_flow` reference and extracts
  `expansion_to_slice` / `expansion_to_propagate` through `SupportGridPattern::extract_support`.
  Confirms the parameter is a single flow value threaded from object scope, not
  recomputed per layer.
- `Support/SupportParameters.hpp` `SupportParameters::SupportParameters`: sets
  `support_material_flow = support_material_flow(&object, float(slicing_params.layer_height))`.
  Borrowed: the flow's height input is the object's layer height.
- `Flow.cpp` `support_material_flow`: `support_line_width.value > 0 ? support_line_width :
  line_width`. Borrowed: the resolution chain in `from_config` (MX-003).
- `Feature/FuzzySkin/FuzzySkin.cpp` `fuzzy_extrusion_line`: the
  `FuzzySkinMode::Displacement` arm emplaces `(pa + perp * r, p1.w, p1.perimeter_index)`.
  Borrowed: an inserted sample takes the segment-end width on both channels (MX-006).
  Not borrowed: the `Extrusion` / `Combined` modes' width inflation (this port emits pure
  XY displacement), `min_extrusion_width`, and the `out.size() < 3` back-fill.
- `LayerRegion.cpp` `LayerRegion::bridging_flow`: `thread_diameter = has_bridge_width ?
  bridge_width : nozzle_diameter`, then `*= sqrt(bridge_flow_ratio)`, then
  `Flow::bridging_flow(thread_diameter, nozzle_diameter)`. Borrowed: which value lands in
  the round-thread base (MX-008).
- `Flow.hpp` `Flow::bridging_flow`: `Flow { dmr, dmr, bridge_extrusion_spacing(dmr),
  nozzle_diameter, true }`, so the round thread's width *and* spacing are the ratio-scaled
  base diameter. Confirms the base is pre-ratio inside canonical and post-ratio in this
  port's helper — hence the argument that must change.
- `Support/SupportSpotsGenerator.cpp` `estimate_curled_up_height`: gates the convex-turn
  bonus on `if (curvature > 0.01)`, commented "On convex turns, there is larger tension on
  the floating edge". Borrowed: the gate is a sign test, not a magnitude test (MX-011).
- `Point.hpp` `angle`: `atan2(cross2(v1, v2), v1.dot(v2))`, signed. Borrowed: the sign
  convention `discrete_curvature` must preserve; not borrowed: canonical's
  `window_size`-based normaliser (see ADR-0032).
- `GCode/ExtrusionProcessor.hpp` `estimate_points_properties`: `new_curvature =
  angle(back→current, current→front) / window_size`. Deliberately not ported in full —
  it needs the `AABBTreeLines` annotation infrastructure ADR-0032 rules out of scope.

## Acceptance criteria

- **AC-1** `support_line_width` reaches the `agg` printed area through the new resolution
  chain. On the existing `tests/agg_rasterizer_tdd.rs` single-blocker `agg` fixture with
  `support_base_pattern_spacing = 2.5`, `line_width = 0.4`, `layer_height = 0.2`,
  `nozzle_diameter = 0.4`,
  `SupportPlanner::run_support_geometry_with_analysis` emits a strictly larger total body
  area at `support_line_width = 0.45` than at `support_line_width = 0.0` (the manifest's
  auto sentinel), and the `0.0` case equals the area at an explicit
  `support_line_width = 0.4`. The fixture must be driven through
  `run_support_geometry_with_analysis` with `analysis_fixture_single_blocker`:
  `run_support_geometry` supplies `&SupportAnalysisView::default()` and so emits no
  candidate geometry at all. Areas are summed with the file's existing `area_by_layer`
  helper over every emitted entry and every `roles` region. The test derives both cell
  offsets from the fixture (`mm_to_units(width - layer_height * (1 - PI/4)) / 2 + 1`) and
  asserts they differ and both sit strictly below
  `agg_raster::max_in_cell_offset(pixel_size)`, so neither fixture is silently
  clamp-saturated (2082 at this profile, where `0.45` gives 2036 and the fallback chain
  gives 1786). `0.8` would clamp and must not be used.
  `cargo test -p traditional-support-planner --test agg_rasterizer_tdd -- support_line_width_reaches_the_agg_offset`
- **AC-2** The resolved spacing is canonical's rounded-rectangle spacing, pinned as an
  analytic literal (not a call to `line_width_to_spacing`): at `line_width = 0.4`,
  `layer_height = 0.2`, `nozzle_diameter = 0.4`, `SupportPlanner::from_config` yields
  `support_flow_spacing_mm == 0.357_079_63` within `1e-6` for an auto `support_line_width`
  (`0.4 - 0.2 * (1 - PI/4)`), `0.757_079_63` at `support_line_width = 0.8`, and
  `0.157_079_63` at `support_line_width = "50%"` (percent of the 0.4 mm nozzle).
  `cargo test -p traditional-support-planner --lib -- support_flow_spacing_matches_canonical_rounded_rectangle`
- **AC-3** `crates/slicer-runtime/tests/integration/support_agg_rasterizer_tdd.rs` derives
  the control offset from the configuration the run used instead of a module-level
  constant: `control_offset_to_slice_units(config: &HashMap<String, ConfigValue>) -> i64`
  returns `mm_to_units(<that config's support flow spacing>) / 2 + 1`, mirroring
  `macro_block_extent`'s "derive it from the config the run actually used" shape, and at
  the tracked `crates/slicer-runtime/tests/fixtures/support-family/orca-matched-config.json`
  profile (`line_width = 0.4`, `layer_height = 0.2`, and `support_line_width` either
  absent from the map or the auto sentinel `0.0`, both of which resolve to `line_width`)
  it returns `1786`, replacing `CONTROL_OFFSET_TO_SLICE_UNITS = 2001`. `1786` is
  `mm_to_units(0.357_079_63) / 2 + 1 = 3571 / 2 + 1`; re-derive it against the profile
  actually loaded rather than trusting this number.
  `cargo test -p slicer-runtime --test integration -- support_agg_rasterizer_tdd::agg_printed_area_exceeds_global_offset_control`
- **AC-4** `agg_printed_area_exceeds_global_offset_control`'s pinned `control_drops` record
  (and `agg_drops` in both `agg_printed_area_exceeds_global_offset_control` and
  `agg_column_continuity_measurement_beats_baseline`, plus their doc-comment record, if
  the agg arm's `2001 -> 1786` offset move shifts `agg_drops`) are re-measured against the
  derived offset and recorded with provenance (the `git rev-parse HEAD`, uncommitted paths,
  profile and features of the run that produced it, per `docs/spec_packets/README.md`
  gotcha 9) replacing the `DEV-202` note; each assertion survives as an exact equality
  against the new record, not a relaxed bound, and the three surrounding invariants
  (`legacy_drops > 0`, `compared_layers > 0`, `grid_contribution > offset_contribution`)
  are unchanged. `cargo test -p slicer-runtime --test integration -- support_agg_rasterizer_tdd:: 2>&1 | tee target/test-output.log`
- **AC-N1** The degenerate flow spacing falls back instead of panicking or inverting.
  `tests/agg_rasterizer_tdd.rs` is an external integration binary and cannot read the
  private `support_flow_spacing_mm` field, so the criterion splits across the two binaries
  that can observe each half.
  - In `--lib`, the crate's `#[cfg(test)] mod tests`
    (`modules/core-modules/traditional-support-planner/src/lib.rs`, beside AC-2):
    `SupportPlanner::from_config` at `support_line_width = 0.02` with
    `layer_height = 0.2` (`0.02 < 0.2 * (1 - PI/4)`, so `line_width_to_spacing` returns
    `Err`) yields `support_flow_spacing_mm == 0.02` exactly, and the `agg` arm's offset
    derivation applied to that field,
    `mm_to_units(planner.support_flow_spacing_mm) / 2 + OFFSET_TO_SLICE_EPSILON`, equals
    `101` and is therefore non-negative.
  - In `--test agg_rasterizer_tdd`, the same `support_line_width = 0.02` and
    `layer_height = 0.2` construct a planner without panicking, and
    `run_support_geometry_with_analysis` still emits a non-empty `agg` plan — no panicking
    unwrap, and no NaN spacing that would drop every island in `extract_islands`.
  `cargo test -p traditional-support-planner --lib -- sub_correction_support_line_width_falls_back 2>&1 | tee target/test-output.log`
  `cargo test -p traditional-support-planner --test agg_rasterizer_tdd -- sub_correction_support_line_width_still_emits_agg 2>&1 | tee target/test-output.log`
- **AC-5** Every inserted fuzzy-skin sample carries the segment-end width on both
  channels. For an `Outer` `WallLoop` with
  `points[i].width == width_profile.widths[i] == [0.4, 0.6, 0.4, 0.6, 0.4]` and
  `fuzzy_skin` set on segment 0, `FuzzySkinModule::run_wall_postprocess` emits at least one
  inserted sample on segment 0, each carrying `0.6` — the segment endpoint, not the start
  `0.4` — and for every emitted index `k` across the whole loop
  `path.points[k].width == width_profile.widths[k]`, which is the parallel-by-point
  contract `docs/02_ir_schemas.md` states.
  `cargo test -p fuzzy-skin --test fuzzy_skin_tdd -- inserted_sample_carries_segment_end_width_on_both_channels`
- **AC-N2** Fuzzy-skin preserves what it must: for the same loop, `feature_flags` at every
  inserted index equals the segment-start flag, inserted `flow_factor` is still
  interpolated (equal to `p0.flow_factor + (p1.flow_factor - p0.flow_factor) * t` within
  `1e-6`, distinct from both endpoints when they differ), and the unselected segment's two
  endpoints are bit-exact in point, flag and profile width.
  `cargo test -p fuzzy-skin --test fuzzy_skin_tdd -- unselected_span_stays_bit_exact_and_inserted_flow_still_interpolates`
- **AC-6** The thick gyroid bridge's `flow_factor` is canonical's round-thread area over
  the emitted bead. At `bridge_line_width = 0.6`, `line_width = 0.4`,
  `internal_bridge_flow = 1.0`, `thick_internal_bridges = true`,
  `effective_layer_height = 0.2`, an internal-bridge region
  produces `flow_factor == PI * 0.6 * 0.6 / (4 * 0.6 * 0.2)` within `1e-3` (`2.35619`), not
  the pre-fix `PI * 0.4 * 0.4 / (4 * 0.6 * 0.2)` (`1.04720`), and fewer bridge paths than the
  same fixture with `thick_internal_bridges = false`, because the thread's spacing is
  `canonical_bridging_flow(0.6, 1.0, 0.4).spacing_mm == 0.65` mm against the flat path's
  `line_width_to_spacing(0.6, 0.2)`.
  `cargo test -p gyroid-infill --test gyroid_infill_tdd -- thick_bridge_thread_base_is_the_resolved_bridge_width`
- **AC-N3** The flat and unset-width paths are unchanged: with
  `thick_internal_bridges = false` and `internal_bridge_flow = 0.7` the emitted
  `flow_factor` stays `0.7` exactly (the helper's non-thick arm returns the ratio), and
  with `thick_internal_bridges = true`, `internal_bridge_flow = 1.0` and
  `bridge_line_width = 0.0` the factor stays `PI * 0.4 * 0.4 / (4 * 0.4 * 0.2)` (`1.5708`)
  because the thread base falls back to the nozzle.
  `cargo test -p gyroid-infill --test gyroid_infill_tdd -- flat_and_unset_bridge_width_paths_are_unchanged`
- **AC-7** `discrete_curvature` keeps its sign: for `prev = (0.0, 0.0)`, `curr = (1.0, 0.0)`,
  `next = (1.0, 1.0)` it returns `+PI / 2 / 1.0` within `1e-5`, for the mirror
  `next = (1.0, -1.0)` it returns `-PI / 2` within `1e-5`, and for a collinear
  `next = (2.0, 0.0)` it returns exactly `0.0`.
  `cargo test -p overhang-classifier-default --lib -- discrete_curvature_keeps_its_sign`
- **AC-8** The sign reaches the emitted speed factors. Take
  `basic_tdd::curled_edge_triggers_slowdown_on_next_layer`'s three-layer shape (layer 0's
  `OuterWall` square at `0,0`–`10,10`; layer 1's shifted to `0.3,0`–`10.3,10` and at
  `z = 0.2`; layer 2 observing at `z = 0.4`), which lands layer 1's vertices inside
  `estimate_curled_up_height`'s malformation band. Run it twice, once with layer 1's
  square wound counter-clockwise (`0,0 → 10,0 → 10,10 → 0,10`, every turn convex) and once
  wound clockwise (the same four vertices in reverse, every turn concave). The
  counter-clockwise run's minimum `SetPointSpeedFactors` factor on layer 2 is strictly
  smaller than the clockwise run's, and both windings keep every factor finite and in
  `(0.0, 1.0]`.
  `cargo test -p overhang-classifier-default --test basic_tdd -- concave_winding_earns_no_convex_curl_bonus`
- **AC-N4** A concave turn costs exactly the swelling-only height, measured through the
  curvature the pipeline actually produces. Take the two mirror corners AC-7 pins —
  `prev = (0.0, 0.0)`, `curr = (1.0, 0.0)`, `next = (1.0, 1.0)` (convex) and
  `next = (1.0, -1.0)` (concave) — feed each one's `discrete_curvature` straight into
  `estimate_curled_up_height` with `distance = 0.4`, `layer_height = 0.2`,
  `flow_width = 0.4` and `prev_line_curled_height = 0.0` (`distance` sits inside the
  malformation band `(0.2 * flow_width, 1.1 * flow_width) = (0.08, 0.44)`, and the
  `distance.abs() < 3.0 * flow_width` branch contributes `0.0`, so the height is the
  swelling term plus the convex bonus only). Then `discrete_curvature` at the concave
  corner is strictly negative, `estimate_curled_up_height` at the concave corner equals
  its value at `curvature == 0.0` for otherwise identical inputs, and it is strictly
  smaller than at the convex corner. So the fix removes the concave bonus without
  changing the convex or the flat case.
  `cargo test -p overhang-classifier-default --lib -- concave_corner_earns_swelling_only_height`

  This criterion is RED only because it reads the curvature through the kernel.
  `estimate_curled_up_height` already tests `curvature > 0.01`, so a hand-written
  `curvature == -0.5` literal never reaches the bonus at HEAD; that is why the earlier
  formulation of this criterion passed before the fix and pinned nothing. Through
  `discrete_curvature` the live kernel reports the concave corner as `+PI / 2` (the
  deleted `.abs()`), both corners hand the estimator `1.570_796`, and the concave height
  comes back equal to the convex one. Derived values, for the implementation: swelling-only
  `((0.2 + 0.4) / 2 - 0.2) / 2 == 0.05`, convex bonus `sqrt(0.4² - (sqrt(1 / 1.570_796 /
  100) * 0.4)²) == 0.398_72`, so `0.05` against `0.448_72`. Re-derive rather than trusting
  these digits.

## Verification

- `cargo build --workspace`
- `cargo check --workspace --all-targets`
- `cargo clippy --workspace --all-targets -- -D warnings`
- `cargo test -p traditional-support-planner -p fuzzy-skin -p gyroid-infill -p overhang-classifier-default`
  (every binary in all four modules: `traditional-support-planner`'s `traditional_family_tdd`
  and `agg_rasterizer_tdd`, `fuzzy-skin`'s `fuzzy_skin_tdd`, `closed_loop_tdd` and
  `slicer_module_binding_tdd`, `gyroid-infill`'s `gyroid_infill_tdd` and
  `slicer_module_binding_tdd`, `overhang-classifier-default`'s `basic_tdd` and
  `slicer_module_binding_tdd`) `2>&1 | tee target/test-output.log`
- `cargo xtask build-guests` then `cargo xtask build-guests --check` (exit 0; exit 3 is an
  infrastructure error, not a pass)
- `cargo test -p slicer-runtime --test integration -- support_agg_rasterizer_tdd::`
- `cargo xtask test --summary --properties --property M-SUPPORT-GRID --property
  M-FUZZY-SPAN-PRESERVATION --property M-FUZZY-DISPLACEMENT --property M-GYROID-PHASE
  --property H-OVERHANG-SPEED --tier extended`
  (this lane is what runs `overhang-classifier-default`'s `property_overhang_speed` target:
  `H-OVERHANG-SPEED` is that binary's `proptest_overhang_speed_sections`, it is gated
  `required-features = ["property_testing"]` in the module's `Cargo.toml`, and the lane
  passes `overhang-classifier-default/property_testing`. The bare `cargo test -p
  overhang-classifier-default` above never compiles it, so this bullet is the only place
  `H-OVERHANG-SPEED` is verified — do not drop it because the module's tests are green)
- `cargo xtask gen-config-docs` then `cargo xtask gen-config-docs --check`
- `cargo xtask check-literals`, `cargo xtask check-test-quality`,
  `cargo xtask check-deviations --check`
- `cargo xtask test --summary --workspace` (closure gate only, after every narrower command
  above is green, per AGENTS.md §Test Discipline)

## Docs impact

- `docs/02_ir_schemas.md` §"Classic-wall closure and fuzzy-skin span semantics (packet
  proptest-openrscad_12)" — replace "flag/profile width come from the segment start, while
  point width/flow interpolate and overhang annotations reset" with the corrected rule: the
  inserted sample's flag comes from the segment start, its width and profile width from the
  segment end (canonical `fuzzy_extrusion_line`, `FuzzySkinMode::Displacement`), its
  `flow_factor` interpolates, and overhang annotations reset. Locate the stale sentence with
  `rg -n 'profile width come from the segment start' docs/02_ir_schemas.md` rather than a
  line pin. `rg -q 'width and profile width from the segment end' docs/02_ir_schemas.md`
- `docs/15_config_keys_reference.md` — regenerated, never hand-edited: the three new
  `traditional-support-planner` declarations (`support_line_width`, `nozzle_diameter`,
  `layer_height`) appear in its per-module generated table.
  `cargo xtask gen-config-docs --check`
- `docs/testing/properties.md` — no edit required. `M-FUZZY-SPAN-PRESERVATION` §Oracle
  already reads "Inserted flags/profile widths must equal a source endpoint" and its
  §Contract already exempts "Synthetic inserted overhang/flow metadata"; verify the two
  clauses survived. Both wrap across a newline in the file (`source` / `endpoint`, and
  `overhang/flow` / `metadata`), so a single-line `rg -q` over the whole clause exits 1 on
  text that is present. Use `-U` so the pattern may cross the wrap:
  `rg -Uq 'Inserted flags/profile widths must equal a source\s+endpoint' docs/testing/properties.md`
  and
  `rg -Uq 'Synthetic inserted overhang/flow\s+metadata is not claimed preserved' docs/testing/properties.md`
- `docs/DEVIATION_LOG.md` — no row added or edited. Confirm the ledger did not grow from
  this packet, and that `DEV-166`'s statement about `agg`'s macro-block extent is still
  accurate (this packet changes `offset_to_slice`, not `pixel_size` or `oversampling`).
  `rg -q 'DEV-166' docs/DEVIATION_LOG.md && cargo xtask check-deviations --check`
- `docs/07_implementation_status.md` — regenerated by `cargo xtask check-deviations`; never
  hand-edited. `cargo xtask check-deviations --check`

## Open questions

- `[FWD]` Canonical's other two `SupportGridParams` inputs are still non-canonical in the
  `agg` arm: `grid_resolution` should be `support_base_pattern_spacing +
  support_flow.spacing()` (this module passes the base spacing alone) and
  `extrusion_width` should be the support flow's spacing (this module passes
  `self.line_width_mm`). They are outside the census, and correcting them moves
  `pixel_size`, `oversampling` and the macro-block extent that `DEV-166`,
  `MacroBlockExtent::assert_consistent` and three measured `agg_*` records pin. Resolve by
  either (a) leaving them and filing a follow-up census row that names both — the
  recommended path, since the fix is then a self-contained landing with its own baseline —
  or (b) filing a `docs/DEVIATION_LOG.md` row recording them as a known `agg`-mode gap.
  Either way do not change them inside this packet's steps.
- `[FWD]` A cross-module consistency test asserting that `rectilinear-infill`,
  `wave-overhangs` and `gyroid-infill` all pass the same four arguments to `bridging_flow`
  is the obvious guard against the same drift recurring. Decide whether it belongs here.
  Recommended: no — a cross-module check would have to reach into three crates' private
  call sites, and a source-grep version is a source-grep assertion
  (`docs/22_test_quality.md` §2.5). Packet 17 (`helper-dedup`) collapses the three call
  sites onto one owner, which makes the question moot; until then each module's own test
  pins its own argument list, and AC-6 against AC-N3 does that for gyroid.
- `[FWD]` `modules/core-modules/gyroid-infill/src/lib.rs`'s `RoleWidthContext` hardcodes
  `nozzle_diameter: 0.4` with a comment naming it "this module's fixed 0.4 mm nozzle",
  where `traditional-support-planner` is about to read a declared `nozzle_diameter`. That
  is a third, uncensused plumbing gap in the same family. Leave it to the ticket that owns
  the width-context model; record the observation on that ticket rather than widening this
  packet.

## Deviations

Recorded at closure (step 10). No step changed the packet's scope, no
`docs/DEVIATION_LOG.md` row was filed (the first open question's option (b) was not
chosen; the two non-canonical `SupportGridParams` inputs remain `[FWD]`), and
`test-properties.toml` is unchanged.

- Steps 2, 5 and 8 — property-lane invocation (packet defect in the plan's verify
  commands): the literal
  `cargo test -p <crate> --features property_testing --lib -- property_tests::`
  commands cannot pass as written, because the `proptest_*` bodies call
  `PropertyRun::new`, which requires `PNP_PROPERTY_CONTEXT` — set only by the
  registry-backed lane — and panic `missing_property_context` otherwise (the panic
  message names the registry command). The affected properties were run and passed
  through the registry lane instead: step 2's `M-SUPPORT-*` properties, step 5's
  `M-FUZZY-REPEATABILITY` / `M-FUZZY-SPAN-PRESERVATION` / `M-FUZZY-DISPLACEMENT` at
  `--tier routine` (VERDICT: PASS), and step 10's five closure properties at
  `--tier extended`.
- Step 8 — the plan-literal `cargo test -p overhang-classifier-default` stops after
  the failing `--lib` target and never reaches `basic_tdd`; the step's three required
  REDs were captured in one run with `--no-fail-fast` (same tests, no weakening) so
  AC-7, AC-N4 and AC-8 all appear together.
- Pre-existing out-of-scope failure (recorded at closure, mirroring packet
  `rust-audit-remediation_01_ci-gate-fail-closed`, which recorded the same gate): 
  `cargo xtask check-deviations --check` exits `2` on
  `docs/DEVIATION_LOG.md:22: duplicate deviation ID 'DEV-209'`. Both `DEV-209` rows
  (line 20, packet `support-generation-remediation_07_organic-tree-engine`,
  2026-12-07; line 22, wayfinder ticket 179 export statistics, 2026-11-30) already
  exist at this packet's base commit
  `14fd322f9db5b098374cd1366e92d43b0b5a09ff`, and no commit of this packet touches
  `docs/DEVIATION_LOG.md` or the checker (`git diff 14fd322f..HEAD --
  docs/DEVIATION_LOG.md` is empty). Packet 01 left the duplicate for a separate
  ledger cleanup; this packet does the same — renumbering either row would alter
  another workstream's recorded deviation and its citations in
  `docs/07_implementation_status.md`. The real-tree proof this verify line exists
  for, `cargo xtask gen-config-docs --check`, exits `0`.
